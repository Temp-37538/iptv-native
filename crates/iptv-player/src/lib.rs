//! La lecture d'un titre, dans la fenêtre de l'application ou dans celle de
//! mpv, avec la reprise et l'épisode suivant. Bloquante : sur un fil à elle.
mod awake;
mod remote;

use awake::Awake;
use iptv_core::{
    Engine, Episode, Season, Series, Target,
    playback::{LIVE_RETRY_RESET, LanguageTrack, TrackChoice, choose_track, live_retry, mpv_volume},
    progress::{Pace, episode_label},
    time::now_ms,
};
use mpv_engine::{EndReason, Event, Library, Player, PlayerOptions, PropValue};
pub use mpv_engine::{Track, TrackKind};
pub use remote::{Picture, Remote};
use std::{
    path::Path,
    sync::{
        Arc, OnceLock,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};

/// What happens during a playback, for the interface to show.
#[derive(Debug, Clone)]
pub enum Notice {
    /// A title starts, from this many seconds when it was left part way.
    Started {
        name: String,
        target: Target,
        from: Option<i64>,
    },
    /// The picture is there.
    Playing,
    /// The channel dropped and is tried again.
    Retrying,
    /// The picture stands still until data arrives: the network is late, or the
    /// playback was moved.
    Waiting(bool),
    /// The position could not be saved.
    NotSaved(String),
    Paused(bool),
    /// Where it is, in seconds, a few times a second. No duration: 0.
    At {
        position: f64,
        duration: f64,
    },
    /// The languages and subtitles of the title, once it is open.
    Tracks {
        audio: Vec<Track>,
        subtitles: Vec<Track>,
    },
}

/// Where the picture goes.
pub enum Output<'a> {
    /// A window of mpv's, with mpv's own controls.
    Window,
    /// The application's window, which draws the picture and the controls.
    Embedded(&'a Remote),
}

/// How often `Notice::At` is sent.
const POSITION_EVERY: Duration = Duration::from_millis(250);

static LIBRARY: OnceLock<Arc<Library>> = OnceLock::new();

/// Plays with this libmpv from now on, rather than one found next to the
/// program or on the system.
pub fn use_library(path: &Path) -> Result<(), String> {
    let library = Library::open(path).map_err(|error| error.to_string())?;
    let _ = LIBRARY.set(library);
    Ok(())
}

/// Plays `target`, then the next episodes if the settings say so, until the
/// window is closed, `stop` is set or nothing follows.
pub fn play(
    engine: &Engine,
    source_id: i64,
    name: &str,
    target: Target,
    output: Output<'_>,
    stop: &AtomicBool,
    tell: &dyn Fn(Notice),
) -> Result<(), String> {
    let library = match LIBRARY.get() {
        Some(library) => library.clone(),
        None => Library::open_default().map_err(|_| "libmpv-2.dll is missing next to the program.")?,
    };
    let own_window = [
        ("force-window", "yes"),
        ("autofit-larger", "90%x90%"),
        ("osc", "yes"),
        ("input-default-bindings", "yes"),
        ("input-vo-keyboard", "yes"),
        ("title", "${media-title}"),
    ];
    let options: &[(&str, &str)] = match output {
        Output::Window => &own_window,
        Output::Embedded(_) => &[],
    };
    let owned = |(key, value): (&str, &str)| (key.to_owned(), value.to_owned());
    let mut extra: Vec<(String, String)> = options.iter().copied().map(owned).collect();
    // For trials: "vo=x11,ao=null".
    let trial = std::env::var("IPTV_MPV").unwrap_or_default();
    extra.extend(trial.split(',').filter_map(|option| option.split_once('=')).map(owned));
    let mut options = PlayerOptions { extra, ..Default::default() };
    if let Output::Embedded(_) = output {
        options.extra.push(("vo".into(), "libmpv".into()));
        // The picture is needed in memory: hardware decoders that copy back.
        options.hwdec = "auto-copy-safe".into();
    }
    let player = Arc::new(Player::new(library, &options).map_err(|error| error.to_string())?);
    let _drawing = match output {
        Output::Window => None,
        Output::Embedded(remote) => Some(remote.attach(&player)?),
    };
    let volume = engine.settings().map_err(|error| error.to_string())?.volume;
    let _ = player.set_volume(mpv_volume(volume));

    let awake = Awake;
    let playback = Playback { engine, player: &player, source_id, stop, tell, awake };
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
    awake: Awake,
}

/// What tells a track apart from one title to the next.
pub fn language_track(track: &Track) -> LanguageTrack {
    LanguageTrack { id: track.id, language: track.lang.clone(), title: track.title.clone() }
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
        // mpv would keep the number of the track chosen in the title before.
        let _ = self.player.select_default_audio();
        load(start.map(|seconds| seconds as f64))?;

        let mut pace = Pace::default();
        let (mut position, mut duration) = (0., 0.);
        let mut told = None::<Instant>;
        let (mut attempt, mut playing_since) = (0, None::<Instant>);
        let (mut starved, mut seeking, mut waiting) = (false, false, false);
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
                    if told.is_none_or(|at| at.elapsed() >= POSITION_EVERY) {
                        told = Some(Instant::now());
                        (self.tell)(Notice::At { position, duration });
                    }
                }
                Event::Property { name, value: PropValue::Double(value) } if name == "duration" => duration = value,
                Event::Property { name, value: PropValue::Bool(paused) } if name == "pause" => {
                    if paused {
                        save(position, duration, true, false);
                    }
                    self.awake.keep(!paused);
                    (self.tell)(Notice::Paused(paused));
                }
                // Without a value while nothing is open.
                Event::Property { name, value } if name == "paused-for-cache" => {
                    starved = value == PropValue::Bool(true);
                }
                Event::Seek => seeking = true,
                Event::FileLoaded => self.opened()?,
                Event::PlaybackRestart => {
                    seeking = false;
                    playing_since = Some(Instant::now());
                    (self.tell)(Notice::Playing);
                }
                Event::Shutdown | Event::EndFile { reason: EndReason::Quit | EndReason::Stop, .. } => {
                    save(position, duration, true, false);
                    return Ok(None);
                }
                Event::EndFile { reason: EndReason::Eof, .. } if !live => {
                    // Cut before its end, it is not watched and nothing follows.
                    let ended = position > 0. && position >= duration * 0.9;
                    save(position, duration, true, ended);
                    return if ended { self.next(name, target) } else { Ok(None) };
                }
                Event::EndFile { reason: reason @ (EndReason::Eof | EndReason::Error), error } => {
                    playing_since = None;
                    seeking = false;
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
                        None => format!("The stream stopped{http}"),
                        Some("loading failed") => format!("The stream does not open{http}"),
                        Some(error) => format!("The player reported an error: {error}{http}"),
                    });
                }
                _ => {}
            }
            if waiting != (starved || seeking) {
                waiting = !waiting;
                (self.tell)(Notice::Waiting(waiting));
            }
        }
    }

    /// Takes the language and the subtitles last chosen, then tells what the
    /// title has.
    fn opened(&self) -> Result<(), String> {
        let tracks = |kind| {
            let all = self.player.tracks().unwrap_or_default();
            all.into_iter().filter(|track| track.kind == kind).collect::<Vec<_>>()
        };
        let settings = self.engine.settings().map_err(say)?;
        let find = |kind, choice: Option<&TrackChoice>| {
            choose_track(&tracks(kind).iter().map(language_track).collect::<Vec<_>>(), choice)
        };
        // Without that language, the audio stays the title's own choice.
        if let Some(id) = find(TrackKind::Audio, settings.audio.as_ref()) {
            let _ = self.player.select_audio(Some(id));
        }
        let _ = self.player.select_subtitle(find(TrackKind::Sub, settings.subtitle.as_ref()));
        (self.tell)(Notice::Tracks { audio: tracks(TrackKind::Audio), subtitles: tracks(TrackKind::Sub) });
        Ok(())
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
        Ok(neighbors(&series, name, target).1)
    }
}

/// `name` is what the series is called when its provider does not say.
fn episode_name(series: &Series, name: &str, season: &Season, episode: &Episode) -> String {
    let show = if series.details.name.is_empty() { name } else { &series.details.name };
    format!("{show} {}", episode_label(season.number, episode.number))
}

/// A title and how to play it.
pub type Entry = (String, Target);

/// The episodes before and after `target`, in watching order, from one season
/// to the next. Nothing before the first nor after the last: the specials,
/// kept after the last season, only follow each other.
pub fn neighbors(series: &Series, name: &str, target: &Target) -> (Option<Entry>, Option<Entry>) {
    let Target::Episode { series_id, id } = target else { return (None, None) };
    let Some((current, _)) = series.episodes().find(|(_, episode)| episode.id == *id) else { return (None, None) };
    let special = |season: &Season| season.number == 0;
    let episodes: Vec<_> = series.episodes().filter(|(season, _)| special(season) == special(current)).collect();
    let Some(at) = episodes.iter().position(|(_, episode)| episode.id == *id) else { return (None, None) };
    let entry = |at: usize| {
        let (season, episode) = episodes.get(at)?;
        let target = Target::Episode { series_id: series_id.clone(), id: episode.id.clone() };
        Some((episode_name(series, name, season, episode), target))
    };
    (at.checked_sub(1).and_then(entry), entry(at + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn episodes_follow_each_other_across_seasons() {
        let season = |number, ids: &[&str]| Season {
            number,
            episodes: ids
                .iter()
                .zip(1..)
                .map(|(id, number)| Episode { id: id.to_string(), number, ..Default::default() })
                .collect(),
            ..Default::default()
        };
        let mut series = Series {
            seasons: vec![season(1, &["a", "b"]), season(2, &["c"]), season(0, &["x", "y"])],
            ..Default::default()
        };
        series.details.name = "Le Bureau".into();
        let target = |id: &str| Target::Episode { series_id: "7".into(), id: id.into() };
        let around = |id: &str| neighbors(&series, "", &target(id));
        assert_eq!(around("a"), (None, Some(("Le Bureau S1 E02".into(), target("b")))));
        assert_eq!(
            around("b"),
            (Some(("Le Bureau S1 E01".into(), target("a"))), Some(("Le Bureau S2 E01".into(), target("c"))))
        );
        assert_eq!(around("c"), (Some(("Le Bureau S1 E02".into(), target("b"))), None));
        assert_eq!(around("x"), (None, Some(("Le Bureau S0 E02".into(), target("y")))), "the specials");
        assert_eq!(around("gone"), (None, None));
        assert_eq!(neighbors(&series, "", &Target::Movie { id: "a".into() }), (None, None));
    }
}
