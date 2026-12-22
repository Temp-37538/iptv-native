//! Ce que les deux tests vidéo ont en commun : mpv dessine en mémoire dans un
//! fil à part, la fenêtre prend la dernière image et l'affiche.
pub use mpv_engine;
use mpv_engine::{Event, Library, Player, PlayerOptions, SoftwareRenderer};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

pub type Failure = Box<dyn std::error::Error>;

pub struct Picture {
    pub size: (u32, u32),
    pub pixels: Vec<u8>,
}

/// What the video thread and the window share.
#[derive(Default)]
pub struct Shared {
    /// The box's size in device pixels, set by the window.
    pub wanted: Mutex<(u32, u32)>,
    /// The latest picture, until the window takes it.
    pub latest: Mutex<Option<Picture>>,
    /// A used buffer, to be filled again.
    pub spare: Mutex<Vec<u8>>,
    pub dirty: Mutex<bool>,
    wake: Condvar,
    pub stop: AtomicBool,
    pub drawn: AtomicU64,
    pub shown: AtomicU64,
    pub render_micros: AtomicU64,
    pub upload_micros: AtomicU64,
    pub message: Mutex<String>,
}

impl Shared {
    pub fn wake(&self) {
        *self.dirty.lock().unwrap() = true;
        self.wake.notify_one();
    }
}

fn video_thread(mut renderer: SoftwareRenderer, shared: Arc<Shared>) {
    let mut last_size = (0, 0);
    while !shared.stop.load(Relaxed) {
        {
            let dirty = shared.dirty.lock().unwrap();
            let (mut dirty, _) = shared
                .wake
                .wait_timeout_while(dirty, Duration::from_millis(200), |dirty| !*dirty)
                .unwrap();
            *dirty = false;
        }
        let size = *shared.wanted.lock().unwrap();
        let fresh = renderer.needs_frame();
        if size.0 == 0 || size.1 == 0 || (!fresh && size == last_size) {
            continue;
        }
        last_size = size;
        let mut pixels = std::mem::take(&mut *shared.spare.lock().unwrap());
        let start = Instant::now();
        if let Err(error) = renderer.render(size.0, size.1, &mut pixels) {
            *shared.message.lock().unwrap() = format!("Rendu mpv : {error}");
            continue;
        }
        shared.render_micros.store(start.elapsed().as_micros() as u64, Relaxed);
        shared.drawn.fetch_add(1, Relaxed);
        let unseen = shared.latest.lock().unwrap().replace(Picture { size, pixels });
        if let Some(unseen) = unseen {
            *shared.spare.lock().unwrap() = unseen.pixels;
        }
    }
}

pub fn open(player: &Player, source: &str) -> Result<(), mpv_engine::Error> {
    if source.contains("://") {
        player.load(source.trim(), None)
    } else {
        player.load_file(Path::new(source.trim().trim_matches('"')))
    }
}

pub fn beside_program(name: &str) -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join(name)))
        .unwrap_or_else(|| name.into())
}


pub struct Arguments {
    pub source: String,
    pub quit_after: Option<u64>,
}

/// `[fichier ou adresse] [--quitter=N]` ; sans source, `test.mp4` à côté du
/// programme.
pub fn arguments() -> Result<Arguments, Failure> {
    let mut source = None;
    let mut quit_after = None;
    for argument in std::env::args().skip(1) {
        match argument.strip_prefix("--quitter=") {
            Some(seconds) => quit_after = Some(seconds.parse::<u64>()?),
            None => source = Some(argument),
        }
    }
    let source = source.unwrap_or_else(|| beside_program("test.mp4").display().to_string());
    Ok(Arguments { source, quit_after })
}

/// Runs a test; the error goes to `erreur.txt`, a Windows program having no
/// console.
pub fn report(run: impl FnOnce() -> Result<(), Failure>) {
    if let Err(error) = run() {
        let text = error.to_string();
        eprintln!("{text}");
        let _ = std::fs::write(beside_program("erreur.txt"), text);
        std::process::exit(1);
    }
}

/// mpv and its two threads.
pub struct Playback {
    pub player: Arc<Player>,
    pub shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
}

impl Playback {
    pub fn start(source: &str) -> Result<Self, Failure> {
        let player = Arc::new(Player::new(
            Library::open_default()?,
            &PlayerOptions {
                // The picture is needed in memory: hardware decoders that copy back.
                hwdec: "auto-copy-safe".into(),
                extra: vec![("vo".into(), "libmpv".into()), ("loop-file".into(), "inf".into())],
                ..Default::default()
            },
        )?);
        let shared = Arc::new(Shared::default());
        let renderer = SoftwareRenderer::new(player.clone(), {
            let shared = shared.clone();
            move || shared.wake()
        })?;
        let video = std::thread::spawn({
            let shared = shared.clone();
            move || video_thread(renderer, shared)
        });
        let events = std::thread::spawn({
            let (player, shared) = (player.clone(), shared.clone());
            move || {
                while !shared.stop.load(Relaxed) {
                    match player.next_event(0.2) {
                        Event::EndFile { error: Some(error), .. } => {
                            let http = player.last_http_status().map(|code| format!(" (HTTP {code})"));
                            *shared.message.lock().unwrap() =
                                format!("Lecture impossible : {error}{}", http.unwrap_or_default());
                        }
                        Event::FileLoaded => shared.message.lock().unwrap().clear(),
                        _ => {}
                    }
                }
            }
        });
    open(&player, source)?;
        Ok(Self { player, shared, threads: vec![video, events] })
    }

    pub fn meter(&self) -> Meter {
        Meter { player: self.player.clone(), shared: self.shared.clone(), before: (0, 0, Instant::now()) }
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.shared.stop.store(true, Relaxed);
        self.shared.wake();
        for thread in self.threads.drain(..) {
            let _ = thread.join();
        }
    }
}

/// The line of figures under the picture.
pub struct Meter {
    player: Arc<Player>,
    shared: Arc<Shared>,
    before: (u64, u64, Instant),
}

impl Meter {
    /// Figures since the last call, or the current error.
    pub fn line(&mut self) -> String {
        let shared = &self.shared;
        let now = (shared.drawn.load(Relaxed), shared.shown.load(Relaxed), Instant::now());
        let seconds = now.2.duration_since(self.before.2).as_secs_f64();
        let property = |name: &str| self.player.property(name).unwrap_or_else(|| "?".into());
        let size = *shared.wanted.lock().unwrap();
        let message = shared.message.lock().unwrap().clone();
        let line = if message.is_empty() {
            format!(
                "{} | décodage {} | source {}x{} à {} i/s | rendu {}x{} : {:.0} i/s, affichées {:.0} i/s | mpv {:.1} ms, envoi {:.1} ms | perdues {}",
                property("video-format"),
                property("hwdec-current"),
                property("width"),
                property("height"),
                property("container-fps").split('.').next().unwrap_or("?"),
                size.0,
                size.1,
                (now.0 - self.before.0) as f64 / seconds,
                (now.1 - self.before.1) as f64 / seconds,
                shared.render_micros.load(Relaxed) as f64 / 1000.,
                shared.upload_micros.load(Relaxed) as f64 / 1000.,
                property("frame-drop-count"),
            )
        } else {
            message
        };
        self.before = now;
        println!("{line}");
        line
    }
}
