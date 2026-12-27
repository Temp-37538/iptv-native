//! mpv inside the application's own window: where it draws, and what the
//! controls ask of it.
use iptv_core::playback::mpv_volume;
use mpv_engine::{Player, SoftwareRenderer};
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
    /// `wanted` changed, even if it has since come back to what it was: the
    /// picture drawn at that size may have gone to another box.
    resized: AtomicBool,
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

    fn draw(&self, mut renderer: SoftwareRenderer, came: &dyn Fn()) {
        while !self.stop.load(Relaxed) {
            {
                let waiting = self.wake.wait_timeout_while(lock(&self.dirty), Duration::from_millis(200), |d| !*d);
                *waiting.unwrap_or_else(PoisonError::into_inner).0 = false;
            }
            let resized = self.resized.swap(false, Relaxed);
            let size = *lock(&self.wanted);
            let fresh = renderer.needs_frame();
            if size.0 == 0 || size.1 == 0 || !(fresh || resized) {
                continue;
            }
            let mut pixels = std::mem::take(&mut *lock(&self.spare));
            if renderer.render(size.0, size.1, &mut pixels).is_err() {
                continue;
            }
            self.show(Picture { size, pixels });
            came();
        }
    }

    fn show(&self, picture: Picture) {
        let unseen = lock(&self.latest).replace(picture);
        if let Some(unseen) = unseen {
            *lock(&self.spare) = unseen.pixels;
        }
    }
}

/// What the application holds of a playback shown in its window. Does nothing
/// while no player is open.
pub struct Remote {
    screen: Arc<Screen>,
    came: Arc<dyn Fn() + Send + Sync>,
    player: Mutex<Weak<Player>>,
}

impl Remote {
    /// `came` is called from another thread, once each new picture is there to
    /// take.
    pub fn new(came: impl Fn() + Send + Sync + 'static) -> Self {
        Self { screen: Arc::default(), came: Arc::new(came), player: Mutex::default() }
    }

    /// The size mpv must draw at, in device pixels.
    pub fn resize(&self, size: (u32, u32)) {
        let changed = std::mem::replace(&mut *lock(&self.screen.wanted), size) != size;
        if changed {
            self.screen.resized.store(true, Relaxed);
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
        self.ask(|player| player.seek(seconds));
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
            let (screen, came) = (screen.clone(), self.came.clone());
            move || screen.draw(renderer, &*came)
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

#[cfg(test)]
mod tests {
    use super::*;
    use mpv_engine::{Library, PlayerOptions};
    use std::sync::mpsc::{Receiver, channel};

    #[test]
    fn the_latest_picture_replaces_one_nobody_took() {
        let screen = Screen::default();
        let picture = |shade| Picture { size: (1, 1), pixels: vec![shade; 4] };
        screen.show(picture(1));
        screen.show(picture(2));
        assert_eq!(lock(&screen.latest).take().unwrap().pixels, [2; 4]);
        assert_eq!(*lock(&screen.spare), [1; 4]);
    }

    /// As when paused: mpv has nothing new, only the box changes.
    #[test]
    fn a_still_picture_comes_again_only_for_a_new_size() {
        // Not every machine that runs the tests has it.
        let Ok(library) = Library::open_default() else { return };
        let extra = [("vo", "libmpv"), ("ao", "null")].map(|(key, value)| (key.to_owned(), value.to_owned()));
        let options = PlayerOptions { extra: extra.into(), ..Default::default() };
        let player = Arc::new(Player::new(library, &options).unwrap());
        let (sender, came) = channel();
        let remote = Remote::new(move || sender.send(()).unwrap());
        let _drawing = remote.attach(&player).unwrap();
        let settled = |came: &Receiver<()>| {
            let mut count = 0;
            while came.recv_timeout(Duration::from_millis(500)).is_ok() {
                count += 1;
            }
            count
        };
        assert_eq!(settled(&came), 0, "no size yet");

        for size in [(320, 180), (640, 360)] {
            remote.resize(size);
            assert!(settled(&came) > 0);
            assert_eq!(remote.take_picture().unwrap().size, size);
        }
        remote.resize((640, 360));
        assert_eq!(settled(&came), 0, "the same size");

        // Two boxes at once, as between a page and picture in picture.
        remote.resize((320, 180));
        remote.resize((640, 360));
        assert!(settled(&came) > 0);
        assert_eq!(remote.take_picture().unwrap().size, (640, 360));
    }
}
