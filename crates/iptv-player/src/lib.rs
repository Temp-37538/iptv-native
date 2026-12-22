//! La lecture d'un titre dans la fenêtre de mpv, avec la reprise et l'épisode
//! suivant. Bloquante : sur un fil à elle.
use iptv_core::{
    Engine, Target,
    playback::{LIVE_RETRY_RESET, live_retry, mpv_volume},
    progress::{NextKind, Pace, episode_label},
    time::now_ms,
};
use mpv_engine::{EndReason, Event, Library, Player, PlayerOptions, PropValue};
use std::{
    sync::atomic::{AtomicBool, Ordering::Relaxed},
    time::{Duration, Instant},
};

/// What happens during a playback, for the interface to show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// A title starts, from this many seconds when it was left part way.
    Started { name: String, target: Target, from: Option<i64> },
    /// The picture is there.
    Playing,
    /// The channel dropped and is tried again.
    Retrying,
    /// The position could not be saved.
    NotSaved(String),
}

/// Plays `target`, then the next episodes if the settings say so, until the
/// window is closed, `stop` is set or nothing follows.
pub fn play(
    engine: &Engine,
    source_id: i64,
    name: &str,
    target: Target,
    stop: &AtomicBool,
    tell: &dyn Fn(Notice),
) -> Result<(), String> {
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
    extra.push(("title".into(), "${media-title}".into()));
    let player =
        Player::new(library, &PlayerOptions { extra, ..Default::default() }).map_err(|error| error.to_string())?;
    let volume = engine.settings().map_err(|error| error.to_string())?.volume;
    let _ = player.set_volume(mpv_volume(volume));

    let playback = Playback { engine, player: &player, source_id, stop, tell };
    let (mut name, mut target) = (name.to_owned(), target);
    while let Some((next_name, next)) = playback.one(&name, &target)? {
        (name, target) = (next_name, next);
    }
    Ok(())
}

struct Playback<'a> {
    engine: &'a Engine,
    player: &'a Player,
    source_id: i64,
    stop: &'a AtomicBool,
    tell: &'a dyn Fn(Notice),
}

fn say(error: iptv_core::Error) -> String {
    error.to_string()
}

impl Playback<'_> {
    /// Plays one title. The next one to play, if there is one.
    fn one(&self, name: &str, target: &Target) -> Result<Option<(String, Target)>, String> {
        let live = matches!(target, Target::Live { .. });
        let start = self.engine.resume(self.source_id, target).map_err(say)?;
        let start = start.filter(|entry| !entry.completed && entry.position > 0).map(|entry| entry.position);
        (self.tell)(Notice::Started { name: name.into(), target: target.clone(), from: start });
        let address = self.engine.address(self.source_id, target).map_err(say)?;
        let _ = self.player.set_title(name);
        let load = |from: Option<f64>| self.player.load(address.reveal(), from).map_err(|error| error.to_string());
        load(start.map(|seconds| seconds as f64))?;

        let mut pace = Pace::default();
        let (mut position, mut duration) = (0., 0.);
        let (mut attempt, mut playing_since) = (0, None::<Instant>);
        let mut save = |position: f64, duration: f64, force: bool, ended: bool| {
            if live {
                return;
            }
            if let Some(at) = pace.tick(now_ms(), position, duration, force, ended)
                && let Err(error) = self.engine.save_progress(self.source_id, target, at, duration)
            {
                (self.tell)(Notice::NotSaved(error.to_string()));
            }
        };
        loop {
            if self.stop.load(Relaxed) {
                save(position, duration, true, false);
                return Ok(None);
            }
            if attempt > 0 && playing_since.is_some_and(|since| since.elapsed() >= LIVE_RETRY_RESET) {
                attempt = 0;
            }
            match self.player.next_event(0.25) {
                Event::Property { name, value: PropValue::Double(value) } if name == "time-pos" => {
                    position = value;
                    save(position, duration, false, false);
                }
                Event::Property { name, value: PropValue::Double(value) } if name == "duration" => duration = value,
                Event::Property { name, value: PropValue::Bool(true) } if name == "pause" => {
                    save(position, duration, true, false)
                }
                Event::PlaybackRestart => {
                    playing_since = Some(Instant::now());
                    (self.tell)(Notice::Playing);
                }
                Event::Shutdown | Event::EndFile { reason: EndReason::Quit | EndReason::Stop, .. } => {
                    save(position, duration, true, false);
                    return Ok(None);
                }
                Event::EndFile { reason: EndReason::Eof, .. } if !live => {
                    save(position, duration, true, position >= duration * 0.9);
                    return self.next(name, target);
                }
                Event::EndFile { reason: reason @ (EndReason::Eof | EndReason::Error), error } => {
                    playing_since = None;
                    if let Some(wait) = if live { live_retry(attempt) } else { None } {
                        attempt += 1;
                        (self.tell)(Notice::Retrying);
                        self.wait(wait);
                        load(None)?;
                        continue;
                    }
                    save(position, duration, true, false);
                    let http = self.player.last_http_status().map(|code| format!(" (HTTP {code})")).unwrap_or_default();
                    let error = error.filter(|_| reason == EndReason::Error);
                    return Err(match error.as_deref() {
                        None => format!("Le flux s'est interrompu{http}"),
                        Some("loading failed") => format!("Le flux ne s'ouvre pas{http}"),
                        Some(error) => format!("Le lecteur a rendu une erreur : {error}{http}"),
                    });
                }
                _ => {}
            }
        }
    }

    fn wait(&self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end && !self.stop.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    fn next(&self, name: &str, target: &Target) -> Result<Option<(String, Target)>, String> {
        let Target::Episode { series_id, .. } = target else { return Ok(None) };
        if !self.engine.settings().map_err(say)?.auto_next {
            return Ok(None);
        }
        let series = self.engine.series(self.source_id, series_id).map_err(say)?;
        let next = self.engine.next_episode(self.source_id, &series).map_err(say)?;
        let Some((id, NextKind::Next | NextKind::Resume)) = next else { return Ok(None) };
        if matches!(target, Target::Episode { id: played, .. } if *played == id) {
            // Cut before its end: it is not watched, and must not loop.
            return Ok(None);
        }
        let Some((season, episode)) = series.episodes().find(|(_, episode)| episode.id == id) else {
            return Ok(None);
        };
        // The name ends with the label of the episode just played.
        let show = if series.details.name.is_empty() { name } else { &series.details.name };
        let name = format!("{show} {}", episode_label(season.number, episode.number));
        Ok(Some((name, Target::Episode { series_id: series_id.clone(), id })))
    }
}
