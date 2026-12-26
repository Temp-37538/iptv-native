//! What plays in the window: the thread that runs it, and its state for the
//! player to show.
use crate::{
    app::{App, Key, Peek, Route},
    bridge::{self, Receiver},
    native::Place,
    with,
};
use iptv_core::{
    Item, Kind, Target,
    playback::{TrackChoice, remember_track},
};
use iptv_player::{Entry, Notice, Output, Remote, Track};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use zgx::reactive::{Effect, Signal};
use zgx_desktop::{WindowContext, WindowFactory, WindowHandle, WindowInfo};

type Message = Result<Notice, String>;

/// A shorter wait for data shows nothing.
const WAIT_SHOWN_AFTER: Duration = Duration::from_millis(300);

#[derive(Debug, Clone, PartialEq)]
pub struct Playing {
    pub source_id: i64,
    pub name: String,
    pub target: Target,
}

impl Playing {
    pub fn live(&self) -> bool {
        matches!(self.target, Target::Live { .. })
    }

    /// Whether this is `item`, or an episode of it.
    pub fn is_of(&self, item: &Item) -> bool {
        let (kind, id) = match &self.target {
            Target::Live { id } | Target::CatchUp { id, .. } => (Kind::Live, id),
            Target::Movie { id } => (Kind::Movie, id),
            Target::Episode { series_id, .. } => (Kind::Series, series_id),
        };
        (self.source_id, kind, id) == (item.source_id, item.kind, &item.id)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    Loading,
    Playing,
    /// The channel dropped and is tried again.
    Retrying,
    Ended,
    Failed(String),
}

/// The titles before and after the one that plays.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Around {
    pub previous: Option<Entry>,
    pub next: Option<Entry>,
}

pub struct Playback {
    /// `None` while the player is closed.
    pub playing: Signal<Option<Playing>>,
    pub stage: Signal<Stage>,
    /// The picture has stood still for a moment, for want of data.
    pub waiting: Signal<bool>,
    waiting_turn: Rc<Cell<u64>>,
    pub paused: Signal<bool>,
    /// Seconds.
    pub position: Signal<f32>,
    /// Seconds, 0 when unknown.
    pub duration: Signal<f32>,
    pub audio: Signal<Vec<Track>>,
    pub subtitles: Signal<Vec<Track>>,
    pub around: Signal<Around>,
    /// 0 to 100, linear in amplitude.
    pub volume: Signal<f32>,
    pub muted: Signal<bool>,
    pub fullscreen: Signal<bool>,
    /// What plays shows in a small window of its own.
    pub pip: Signal<bool>,
    pub pip_window: RefCell<Option<WindowHandle>>,
    /// The page that what is in picture in picture comes back to.
    pub pip_page: RefCell<Option<Route>>,
    pub windows: WindowFactory,
    pub window_info: WindowInfo,
    pub window: WindowHandle,
    /// Before the full screen, for the window to come back to it.
    place: Rc<RefCell<Option<Place>>>,
    _place_restored: Effect,
    remote: RefCell<Arc<Remote>>,
    thread: RefCell<Option<(Arc<AtomicBool>, JoinHandle<()>)>>,
    /// What the thread says, with the source of what it plays.
    messages: RefCell<Option<(i64, Rc<Receiver<Message>>)>>,
    /// Counts the times the picture must be drawn again.
    pub redraw: Signal<u64>,
    /// What an earlier playback still says is dropped.
    turn: Cell<u64>,
    volume_turn: Rc<Cell<u64>>,
}

impl Playback {
    pub fn new(cx: &WindowContext, volume: f32) -> Self {
        let r = &cx.ui.runtime;
        // What the window did, after `fullscreen` asked.
        let window_fullscreen = cx.window_info.fullscreen.clone();
        let fullscreen = r.signal(false);
        let place: Rc<RefCell<Option<Place>>> = Rc::default();
        let place_restored = r.effect(with!([fullscreen, place] move || {
            if window_fullscreen.get() || fullscreen.get_untracked() {
                return;
            }
            let before = place.take();
            if let Some(before) = before {
                before.restore();
            }
        }));
        Self {
            playing: r.signal(None),
            stage: r.signal(Stage::Loading),
            waiting: r.signal(false),
            waiting_turn: Rc::default(),
            paused: r.signal(false),
            position: r.signal(0.),
            duration: r.signal(0.),
            audio: r.signal(Vec::new()),
            subtitles: r.signal(Vec::new()),
            around: r.signal(Around::default()),
            volume: r.signal(volume),
            muted: r.signal(false),
            fullscreen,
            pip: r.signal(false),
            pip_window: RefCell::default(),
            pip_page: RefCell::default(),
            windows: cx.windows.clone(),
            window_info: cx.window_info.clone(),
            window: cx.window.clone(),
            place,
            _place_restored: place_restored,
            remote: RefCell::new(Arc::new(Remote::new(|| {}))),
            thread: RefCell::default(),
            messages: RefCell::default(),
            redraw: r.signal(0),
            turn: Cell::new(0),
            volume_turn: Rc::default(),
        }
    }

    pub fn remote(&self) -> Arc<Remote> {
        self.remote.borrow().clone()
    }

    pub fn set_fullscreen(&self, on: bool) {
        if !self.fullscreen.set(on) {
            return;
        }
        // Still there when the full screen was left an instant ago.
        if on && self.place.borrow().is_none() {
            let place = Place::leave();
            self.place.replace(place);
        }
        // The shadow takes a line of pixels at the top.
        self.window.set_shadow(!on);
        self.window.set_fullscreen(on);
        // Its size may not change on the way out: nothing else would tell.
        self.window.refresh_window_info();
    }

    pub fn seek_to(&self, seconds: f32) {
        self.position.set(seconds);
        self.remote().seek_to(seconds.into());
    }

    pub fn toggle_mute(&self) {
        let muted = !self.muted.get_untracked();
        self.muted.set(muted);
        self.remote().set_muted(muted);
    }

    /// A new title: nothing is known of it yet.
    fn reset(&self, playing: Playing) {
        self.playing.set(Some(playing));
        self.stage.set(Stage::Loading);
        self.data_came();
        self.paused.set(false);
        self.position.set(0.);
        self.duration.set(0.);
        self.audio.set(Vec::new());
        self.subtitles.set(Vec::new());
        self.around.set(Around::default());
    }

    fn data_came(&self) {
        self.waiting_turn.set(self.waiting_turn.get() + 1);
        self.waiting.set(false);
    }

    fn stop(&self) {
        if let Some((stop, _)) = &*self.thread.borrow() {
            stop.store(true, Relaxed);
        }
    }
}

/// Marks the track `id` as the one, and gives what to remember of it.
fn choose(tracks: &Signal<Vec<Track>>, id: Option<i64>) -> Option<TrackChoice> {
    tracks.update(|tracks| {
        for track in tracks {
            track.selected = Some(track.id) == id;
        }
    });
    let chosen = tracks.with_untracked(|tracks| tracks.iter().find(|t| t.selected).map(iptv_player::language_track));
    remember_track(chosen.as_ref())
}

/// Has the picture drawn again for each one that comes, and a first time for
/// the box to tell a new playback its size: without it, mpv draws nothing.
async fn show(pictures: Receiver<()>, redraw: Signal<u64>) {
    loop {
        redraw.update(|count| *count += 1);
        if pictures.next().await.is_none() {
            return;
        }
        // Only the latest can be shown.
        while pictures.ready().is_some() {}
    }
}

impl App {
    /// Plays in the window. What was playing stops and saves first.
    pub fn play(&self, source_id: i64, name: &str, target: Target) {
        let playback = &self.playback;
        playback.stop();
        let before = playback.thread.take();
        let turn = playback.turn.get() + 1;
        playback.turn.set(turn);
        playback.reset(Playing { source_id, name: name.into(), target: target.clone() });

        let (came, pictures) = bridge::channel::<()>();
        let remote = Arc::new(Remote::new(move || came.send(())));
        playback.remote.replace(remote.clone());
        // Ends with `remote`.
        self.tasks.spawn(show(pictures, playback.redraw.clone()));
        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = bridge::channel::<Message>();
        let receiver = Rc::new(receiver);
        playback.messages.replace(Some((source_id, receiver.clone())));
        let (engine, name) = (self.engine.clone(), name.to_owned());
        let thread = std::thread::Builder::new().name("lecture".into()).spawn({
            let stop = stop.clone();
            move || {
                if let Some((_, thread)) = before {
                    let _ = thread.join();
                }
                if stop.load(Relaxed) {
                    return;
                }
                let tell = |notice| sender.send(Ok(notice));
                let output = Output::Embedded(&remote);
                let played = crate::libmpv::ready()
                    .and_then(|()| iptv_player::play(&engine, source_id, &name, target, output, &stop, &tell));
                if let Err(error) = played {
                    sender.send(Err(error));
                }
            }
        });
        match thread {
            Ok(thread) => *playback.thread.borrow_mut() = Some((stop, thread)),
            Err(error) => {
                playback.stage.set(Stage::Failed(error.to_string()));
                return;
            }
        }

        let app = self.clone();
        self.tasks.spawn(async move {
            while let Some(message) = receiver.next().await {
                if app.playback.turn.get() == turn {
                    app.heard(source_id, message);
                }
            }
            let failed = app.playback.stage.with_untracked(|stage| matches!(stage, Stage::Failed(_)));
            if app.playback.turn.get() == turn && !failed {
                app.playback.stage.set(Stage::Ended);
            }
            app.changed();
        });
    }

    /// Stands in for the tasks and the frames while a window moves: what plays
    /// is heard and shown.
    pub fn keep_playing(&self) {
        let messages = self.playback.messages.borrow().clone();
        if let Some((source_id, messages)) = messages {
            while let Some(message) = messages.ready() {
                self.heard(source_id, message);
            }
        }
        self.playback.redraw.update(|count| *count += 1);
    }

    fn heard(&self, source_id: i64, message: Message) {
        let playback = &self.playback;
        match message {
            Ok(Notice::Started { name, target, from }) => {
                playback.reset(Playing { source_id, name: name.clone(), target: target.clone() });
                playback.position.set(from.unwrap_or_default() as f32);
                let remote = playback.remote();
                remote.set_volume(playback.volume.get_untracked().into());
                remote.set_muted(playback.muted.get_untracked());
                self.look_around(source_id, name, target);
                // The episode before this one was saved.
                self.changed();
            }
            Ok(Notice::Playing) => {
                playback.stage.set(Stage::Playing);
            }
            Ok(Notice::Retrying) => {
                playback.stage.set(Stage::Retrying);
            }
            Ok(Notice::Waiting(true)) => self.wait_for_data(),
            Ok(Notice::Waiting(false)) => playback.data_came(),
            Ok(Notice::Paused(paused)) => {
                playback.paused.set(paused);
            }
            Ok(Notice::At { position, duration }) => {
                playback.position.set(position as f32);
                playback.duration.set(duration as f32);
            }
            Ok(Notice::Tracks { audio, subtitles }) => {
                playback.audio.set(audio);
                playback.subtitles.set(subtitles);
            }
            Ok(Notice::NotSaved(error)) => self.warn("Progress not saved", error),
            Err(error) => {
                playback.stage.set(Stage::Failed(error));
            }
        }
    }

    /// Says so only if it lasts: most seeks are over at once.
    fn wait_for_data(&self) {
        let turn = self.playback.waiting_turn.get() + 1;
        self.playback.waiting_turn.set(turn);
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(WAIT_SHOWN_AFTER).await;
            if app.playback.waiting_turn.get() == turn {
                app.playback.waiting.set(true);
            }
        });
    }

    /// Finds the episodes on each side of the one that plays.
    fn look_around(&self, source_id: i64, name: String, target: Target) {
        let Target::Episode { series_id, .. } = &target else { return };
        let (series_id, playing) = (series_id.clone(), target.clone());
        let page = (source_id, Kind::Series, series_id.clone());
        self.when(
            self.read_page(page, move |engine| {
                let series = engine.series_kept(source_id, &series_id)?;
                let (previous, next) = iptv_player::neighbors(&series, &name, &target);
                Ok(Around { previous, next })
            }),
            move |app, around| {
                let same = app.playback.playing.with_untracked(|now| now.as_ref().is_some_and(|n| n.target == playing));
                // Without them the two buttons stay off: nothing to report.
                if let (true, Ok(around)) = (same, around) {
                    app.playback.around.set(around);
                }
            },
        );
    }

    /// The same once the page of a series changed, if it is the one that plays.
    pub fn look_around_again(&self, (source, kind, id): &Key) {
        let Some(Playing { source_id, name, target }) = self.playback.playing.get_untracked() else { return };
        let same = matches!(&target, Target::Episode { series_id, .. } if series_id == id);
        if same && (source_id, Kind::Series) == (*source, *kind) {
            self.look_around(source_id, name, target);
        }
    }

    /// Pauses or goes on; starts over once the end was reached.
    pub fn toggle_play(&self) {
        match self.playback.stage.get_untracked() {
            Stage::Ended | Stage::Failed(_) => self.play_again(),
            _ => self.playback.remote().pause(!self.playback.paused.get_untracked()),
        }
    }

    /// The same title from where it was left, or its beginning once watched.
    pub fn play_again(&self) {
        if let Some(Playing { source_id, name, target }) = self.playback.playing.get_untracked() {
            self.play(source_id, &name, target);
        }
    }

    pub fn select_audio(&self, id: i64) {
        self.playback.remote().select_audio(id);
        let choice = choose(&self.playback.audio, Some(id));
        self.change_settings(move |settings| settings.audio = choice);
    }

    pub fn select_subtitle(&self, id: Option<i64>) {
        self.playback.remote().select_subtitle(id);
        let choice = choose(&self.playback.subtitles, id);
        self.change_settings(move |settings| settings.subtitle = choice);
    }

    /// Heard at once, kept once it settles: for the next title, and the next
    /// start of the app.
    pub fn volume_changed(&self) {
        let playback = &self.playback;
        let volume = f64::from(playback.volume.get_untracked());
        playback.remote().set_volume(volume);
        let turn = playback.volume_turn.get() + 1;
        playback.volume_turn.set(turn);
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(Duration::from_millis(500)).await;
            let kept = app.settings.with_untracked(|settings| settings.volume);
            if app.playback.volume_turn.get() == turn && kept != volume {
                app.change_settings(move |settings| settings.volume = volume);
            }
        });
    }

    /// Closes the player; the position is saved.
    pub fn close_player(&self) {
        self.playback.stop();
        self.playback.messages.take();
        self.playback.turn.set(self.playback.turn.get() + 1);
        self.playback.set_fullscreen(false);
        self.end_pip();
        self.playback.playing.set(None);
    }

    /// Before the program ends: the volume and the position of what plays are
    /// saved.
    pub fn finish(&self) {
        // Changed an instant ago, it was not kept yet.
        let volume = f64::from(self.playback.volume.get_untracked());
        let place = self.place();
        let _ = self.engine.update_settings(|settings| (settings.volume, settings.place) = (volume, place));
        let Some((stop, thread)) = self.playback.thread.take() else { return };
        stop.store(true, Relaxed);
        let limit = Instant::now() + Duration::from_secs(3);
        while !thread.is_finished() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use zgx::{reactive::Runtime, task::LocalExecutor};

    #[test]
    fn the_picture_is_drawn_again_only_when_one_came() {
        let (came, pictures) = bridge::channel::<()>();
        let (redraw, mut tasks) = (Runtime::new().signal(0), LocalExecutor::new());
        tasks.spawn(show(pictures, redraw.clone()));
        let drawn = |tasks: &mut LocalExecutor| {
            tasks.tick();
            redraw.get_untracked()
        };
        assert_eq!(drawn(&mut tasks), 1, "a new playback learns its size");
        assert_eq!(drawn(&mut tasks), 1, "paused");
        came.send(());
        assert_eq!(drawn(&mut tasks), 2);
        // Faster than the screen, or while a window moves.
        std::thread::scope(|scope| {
            scope.spawn(|| (0..100).for_each(|_| came.send(())));
        });
        assert_eq!(drawn(&mut tasks), 3);
        assert_eq!(drawn(&mut tasks), 3);
        came.send(());
        drop(came);
        assert_eq!(drawn(&mut tasks), 4, "the last one is shown");
        assert!(tasks.is_empty());
    }
}
