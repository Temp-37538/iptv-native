//! mpv inside the application's own window: where it draws, and what the
//! controls ask of it.
use iptv_core::playback::mpv_volume;
use mpv_engine::{Player, SeekMode, SoftwareRenderer};
use std::{
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError, Weak,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::Duration,
};

/// One frame: `size.0 * 4` bytes a row, as B, G, R and a byte without meaning.
pub struct Picture {
    pub size: (u32, u32),
    pub pixels: Vec<u8>,
}

/// Between mpv's threads and the window: only the latest picture matters.
#[derive(Default)]
struct Screen {
    /// The box's size in device pixels, set by the window.
    wanted: Mutex<(u32, u32)>,
    latest: Mutex<Option<Picture>>,
    /// A used buffer, to be filled again.
    spare: Mutex<Vec<u8>>,
    dirty: Mutex<bool>,
    wake: Condvar,
    stop: AtomicBool,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Each value is replaced whole: a panic elsewhere left nothing half done.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Screen {
    fn wake(&self) {
        *lock(&self.dirty) = true;
        self.wake.notify_one();
    }

    fn draw(&self, mut renderer: SoftwareRenderer) {
        let mut last_size = (0, 0);
        while !self.stop.load(Relaxed) {
            {
                let waiting = self.wake.wait_timeout_while(lock(&self.dirty), Duration::from_millis(200), |d| !*d);
                *waiting.unwrap_or_else(PoisonError::into_inner).0 = false;
            }
            let size = *lock(&self.wanted);
            let fresh = renderer.needs_frame();
            if size.0 == 0 || size.1 == 0 || (!fresh && size == last_size) {
                continue;
            }
            last_size = size;
            let mut pixels = std::mem::take(&mut *lock(&self.spare));
            if renderer.render(size.0, size.1, &mut pixels).is_err() {
                continue;
            }
            let unseen = lock(&self.latest).replace(Picture { size, pixels });
            if let Some(unseen) = unseen {
                *lock(&self.spare) = unseen.pixels;
            }
        }
    }
}

/// What the application holds of a playback shown in its window. Does nothing
/// while no player is open.
#[derive(Default)]
pub struct Remote {
    screen: Arc<Screen>,
    player: Mutex<Weak<Player>>,
}

impl Remote {
    /// The size mpv must draw at, in device pixels.
    pub fn resize(&self, size: (u32, u32)) {
        let changed = std::mem::replace(&mut *lock(&self.screen.wanted), size) != size;
        if changed {
            self.screen.wake();
        }
    }

    /// The latest picture, if there is one since the last call.
    pub fn take_picture(&self) -> Option<Picture> {
        lock(&self.screen.latest).take()
    }

    /// Gives back a picture's memory once shown.
    pub fn recycle(&self, picture: Picture) {
        *lock(&self.screen.spare) = picture.pixels;
    }

    pub fn pause(&self, paused: bool) {
        self.ask(|player| player.pause(paused));
    }

    pub fn seek_to(&self, seconds: f64) {
        self.ask(|player| player.seek(seconds, SeekMode::Absolute));
    }

    pub fn seek_by(&self, seconds: f64) {
        self.ask(|player| player.seek(seconds, SeekMode::Relative));
    }

    /// 0 to 100, linear in amplitude.
    pub fn set_volume(&self, slider: f64) {
        self.ask(|player| player.set_volume(mpv_volume(slider)));
    }

    pub fn set_muted(&self, muted: bool) {
        self.ask(|player| player.set_muted(muted));
    }

    pub fn select_audio(&self, id: i64) {
        self.ask(|player| player.select_audio(Some(id)));
    }

    /// `None` turns the subtitles off.
    pub fn select_subtitle(&self, id: Option<i64>) {
        self.ask(|player| player.select_subtitle(id));
    }

    /// mpv refuses what makes no sense yet, such as a seek before the file is
    /// open: nothing to report.
    fn ask(&self, what: impl FnOnce(&Player) -> mpv_engine::Result<()>) {
        let player = lock(&self.player).upgrade();
        if let Some(player) = player {
            let _ = what(&player);
        }
    }

    /// Draws `player` here until the answer is dropped.
    pub(crate) fn attach(&self, player: &Arc<Player>) -> Result<Drawing, String> {
        let screen = self.screen.clone();
        let renderer = SoftwareRenderer::new(player.clone(), {
            let screen = screen.clone();
            move || screen.wake()
        })
        .map_err(|error| error.to_string())?;
        let thread = std::thread::Builder::new().name("image".into()).spawn({
            let screen = screen.clone();
            move || screen.draw(renderer)
        });
        let thread = Some(thread.map_err(|error| error.to_string())?);
        *lock(&self.player) = Arc::downgrade(player);
        Ok(Drawing { screen, thread })
    }
}

/// The thread that draws. mpv wants it gone before the player.
pub(crate) struct Drawing {
    screen: Arc<Screen>,
    thread: Option<JoinHandle<()>>,
}

impl Drop for Drawing {
    fn drop(&mut self) {
        self.screen.stop.store(true, Relaxed);
        self.screen.wake();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
