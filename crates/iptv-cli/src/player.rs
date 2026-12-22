//! La lecture dans la fenêtre de mpv, avec la reprise et l'épisode suivant.
use crate::console::clean;
use iptv_core::{
    Engine, Target,
    playback::{LIVE_RETRY_RESET, live_retry, mpv_volume},
    progress::{NextKind, Pace, episode_label},
    time::{now_ms, timestamp},
};
use mpv_engine::{EndReason, Event, Library, Player, PlayerOptions, PropValue};
use std::time::Instant;

pub fn play(engine: &Engine, source_id: i64, name: &str, target: Target) -> Result<(), String> {
    let library = Library::open_default().map_err(|_| "libmpv-2.dll est introuvable à côté du programme.")?;
    let extra = [
        ("force-window", "yes"),
        ("autofit-larger", "90%x90%"),
        ("osc", "yes"),
        ("input-default-bindings", "yes"),
        ("input-vo-keyboard", "yes"),
    ];
    let mut extra: Vec<(String, String)> = extra.map(|(key, value)| (key.into(), value.into())).into();
    // For trials: "vo=x11,ao=null".
    let trial = std::env::var("IPTV_MPV").unwrap_or_default();
    extra.extend(
        trial.split(',').filter_map(|option| option.split_once('=')).map(|(key, value)| (key.into(), value.into())),
    );
    let player =
        Player::new(library, &PlayerOptions { extra, ..Default::default() }).map_err(|error| error.to_string())?;
    let volume = engine.settings().map_err(|error| error.to_string())?.volume;
    let _ = player.set_volume(mpv_volume(volume));
    println!("Dans la fenêtre : espace pour la pause, flèches pour avancer, f pour le plein écran, q pour fermer.");

    let (mut name, mut target) = (name.to_owned(), target);
    while let Some((next_name, next)) = play_one(engine, &player, source_id, &name, &target)? {
        (name, target) = (next_name, next);
    }
    Ok(())
}

/// Plays one title. The next one to play, if there is one.
fn play_one(
    engine: &Engine,
    player: &Player,
    source_id: i64,
    name: &str,
    target: &Target,
) -> Result<Option<(String, Target)>, String> {
    let say = |error: iptv_core::Error| error.to_string();
    let live = matches!(target, Target::Live { .. });
    let start = engine.resume(source_id, target).map_err(say)?.filter(|entry| !entry.completed && entry.position > 0);
    match &start {
        Some(entry) => println!("{} à partir de {}", clean(name), timestamp(entry.position)),
        None => println!("{}", clean(name)),
    }
    let address = engine.address(source_id, target).map_err(say)?;
    let load = |from: Option<f64>| player.load(address.reveal(), from).map_err(|error| error.to_string());
    load(start.map(|entry| entry.position as f64))?;

    let mut pace = Pace::default();
    let (mut position, mut duration) = (0., 0.);
    let (mut attempt, mut playing_since) = (0, None::<Instant>);
    let mut save = |position: f64, duration: f64, force: bool, ended: bool| {
        if live {
            return;
        }
        if let Some(at) = pace.tick(now_ms(), position, duration, force, ended)
            && let Err(error) = engine.save_progress(source_id, target, at, duration)
        {
            println!("Position non enregistrée : {error}");
        }
    };
    loop {
        if attempt > 0 && playing_since.is_some_and(|since| since.elapsed() >= LIVE_RETRY_RESET) {
            attempt = 0;
        }
        match player.next_event(0.5) {
            Event::Property { name, value: PropValue::Double(value) } if name == "time-pos" => {
                position = value;
                save(position, duration, false, false);
            }
            Event::Property { name, value: PropValue::Double(value) } if name == "duration" => duration = value,
            Event::Property { name, value: PropValue::Bool(true) } if name == "pause" => {
                save(position, duration, true, false)
            }
            Event::PlaybackRestart => playing_since = Some(Instant::now()),
            Event::Shutdown | Event::EndFile { reason: EndReason::Quit | EndReason::Stop, .. } => {
                save(position, duration, true, false);
                return Ok(None);
            }
            Event::EndFile { reason: EndReason::Eof, .. } if !live => {
                save(position, duration, true, position >= duration * 0.9);
                return next(engine, source_id, name, target);
            }
            Event::EndFile { reason: reason @ (EndReason::Eof | EndReason::Error), error } => {
                playing_since = None;
                let wait = if live { live_retry(attempt) } else { None };
                if let Some(wait) = wait {
                    attempt += 1;
                    println!("La chaîne a coupé, nouvel essai...");
                    std::thread::sleep(wait);
                    load(None)?;
                    continue;
                }
                save(position, duration, true, false);
                let http = player.last_http_status().map(|code| format!(" (HTTP {code})")).unwrap_or_default();
                let error = error.filter(|_| reason == EndReason::Error).unwrap_or_else(|| "flux interrompu".into());
                return Err(format!("Lecture impossible : {error}{http}"));
            }
            _ => {}
        }
    }
}

fn next(engine: &Engine, source_id: i64, name: &str, target: &Target) -> Result<Option<(String, Target)>, String> {
    let Target::Episode { series_id, .. } = target else { return Ok(None) };
    let say = |error: iptv_core::Error| error.to_string();
    if !engine.settings().map_err(say)?.auto_next {
        return Ok(None);
    }
    let series = engine.series(source_id, series_id).map_err(say)?;
    let Some((id, NextKind::Next | NextKind::Resume)) = engine.next_episode(source_id, &series).map_err(say)? else {
        return Ok(None);
    };
    if matches!(target, Target::Episode { id: played, .. } if *played == id) {
        // Cut before its end: it is not watched, and must not loop.
        return Ok(None);
    }
    let Some((season, episode)) = series.episodes().find(|(_, episode)| episode.id == id) else { return Ok(None) };
    // The name ends with the label of the episode just played.
    let show = if series.details.name.is_empty() { name } else { &series.details.name };
    let name = format!("{show} {}", episode_label(season.number, episode.number));
    Ok(Some((name, Target::Episode { series_id: series_id.clone(), id })))
}
