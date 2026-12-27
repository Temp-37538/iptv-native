//! Posters and logos: downloaded once, then read from the disk.
use crate::{app::App, downloads::Downloads, with};
use iptv_core::Engine;
use std::{
    fs,
    future::Future,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
    sync::Arc,
    task::{self, Poll, Waker},
    time::SystemTime,
};
use zgx::{
    background::BackgroundPool,
    compose::prelude::*,
    image::{Decoding, ImageData},
    image_cache::{ImageCache, ImageLoadError, ImageRequest},
    reactive::Signal,
};

const DISK_BUDGET: u64 = 400 * 1024 * 1024;
const MEMORY_BUDGET: usize = 64 * 1024 * 1024;

pub struct Images {
    cache: ImageCache,
    /// Reads the disk only: what is there never waits for the network.
    disk: BackgroundPool,
    downloads: Downloads<Arc<ImageData>>,
    folder: Arc<Path>,
}

impl Images {
    pub fn new(folder: PathBuf) -> std::io::Result<Self> {
        let folder: Arc<Path> = folder.into();
        // Room for all that a fast scroll asks for then drops.
        let disk = BackgroundPool::new(2, 4096)?;
        let to_prune = folder.clone();
        std::thread::spawn(move || {
            let _ = fs::create_dir_all(&to_prune);
            prune(&to_prune, DISK_BUDGET);
        });
        Ok(Self { cache: ImageCache::new(MEMORY_BUDGET), disk, downloads: Downloads::new()?, folder })
    }

    fn request(&self, engine: &Arc<Engine>, address: String) -> ImageRequest {
        let (engine, folder) = (engine.clone(), self.folder.clone());
        let (disk, downloads) = (self.disk.clone(), self.downloads.clone());
        let wanted = address.clone();
        self.cache.load(address, move || async move {
            let path = folder.join(file_name(&wanted));
            let job = disk.spawn(with!([path] move || on_disk(&path)));
            let job = job.map_err(|_| ImageLoadError::from("queue full"))?;
            if let Some(image) = job.await.map_err(|_| ImageLoadError::from("dropped"))? {
                return Ok(image);
            }
            let address = wanted.clone();
            let job = downloads.run(&wanted, move |answered| download(&engine, &path, &address, answered));
            job.await.map_err(ImageLoadError::from)
        })
    }
}

/// Deletes the oldest files until the folder holds at most `budget` bytes.
fn prune(folder: &Path, budget: u64) {
    let Ok(entries) = fs::read_dir(folder) else { return };
    let mut files: Vec<(SystemTime, u64, PathBuf)> = entries
        .flatten()
        .filter_map(|entry| {
            let data = entry.metadata().ok()?;
            data.is_file().then(|| (data.modified().unwrap_or(SystemTime::UNIX_EPOCH), data.len(), entry.path()))
        })
        .collect();
    let mut total: u64 = files.iter().map(|file| file.1).sum();
    files.sort();
    for (_, size, path) in files {
        if total <= budget {
            break;
        }
        if fs::remove_file(path).is_ok() {
            total -= size;
        }
    }
}

fn file_name(address: &str) -> String {
    let hash = |salt: u8| {
        let mut hasher = DefaultHasher::new();
        (salt, address).hash(&mut hasher);
        hasher.finish()
    };
    format!("{:016x}{:016x}", hash(0), hash(1))
}

fn decode(bytes: Vec<u8>) -> Result<Arc<ImageData>, String> {
    zgx_gpu::assets::decode_image_kept(bytes.into()).map_err(|error| error.to_string())
}

fn on_disk(path: &Path) -> Option<Arc<ImageData>> {
    decode(fs::read(path).ok()?).ok()
}

fn download(engine: &Engine, path: &Path, address: &str, answered: &dyn Fn()) -> Result<Arc<ImageData>, String> {
    // It may have come while this one waited: asked for, dropped, asked again.
    if let Some(image) = on_disk(path) {
        return Ok(image);
    }
    let bytes = engine.image(address, answered).map_err(|error| error.to_string())?;
    let image = decode(bytes.clone())?;
    // Written aside first: a file cut short would be read as a broken image.
    let aside = path.with_extension(format!("{:?}", std::thread::current().id()));
    if fs::write(&aside, bytes).is_err() || fs::rename(&aside, path).is_err() {
        let _ = fs::remove_file(&aside);
    }
    Ok(image)
}

/// The image at `address` filling a box of this size, or `missing` while it
/// loads and when there is none.
pub fn picture(
    app: &App,
    address: Option<&str>,
    fit: ObjectFit,
    size: (f32, f32),
    radius: f32,
    missing: impl Fn() -> View + 'static,
) -> View {
    loaded(app, address, fit, size, radius, missing, None)
}

/// A picture that grows by 5 % as `zoom` goes to 1.
pub fn growing_picture(
    app: &App,
    address: Option<&str>,
    fit: ObjectFit,
    size: (f32, f32),
    missing: impl Fn() -> View + 'static,
    zoom: Signal<f32>,
) -> View {
    loaded(app, address, fit, size, 0., missing, Some(zoom.clone()))
        .reactive_style(move || Styles::new().scale(1. + 0.05 * zoom.get()))
}

fn loaded(
    app: &App,
    address: Option<&str>,
    fit: ObjectFit,
    size: (f32, f32),
    radius: f32,
    missing: impl Fn() -> View + 'static,
    zoom: Option<Signal<f32>>,
) -> View {
    let address = address.filter(|address| address.starts_with("http")).map(str::to_owned);
    let app = app.clone();
    let (width, height) = size;
    component(move |cx| {
        let shown = cx.state(None::<Arc<ImageData>>);
        if let Some(address) = address {
            let request = app.images.request(&app.engine, address);
            let mut request = Box::pin(request);
            // One already in memory shows at once: a screen built again, for
            // another width or another theme, does not blink. Drawn larger, as
            // when the sidebar folds, it is decoded again: within the frame too.
            match request.as_mut().poll(&mut task::Context::from_waker(Waker::noop())) {
                Poll::Ready(Ok(image)) => {
                    image.set_decoding(Decoding::Sync);
                    shown.set(Some(image));
                }
                Poll::Ready(Err(_)) => {}
                Poll::Pending => cx.tasks().spawn(with!([shown] async move {
                    if let Ok(image) = request.await {
                        shown.set(Some(image));
                    }
                })),
            }
        }
        if let Some(zoom) = zoom {
            // zgx decodes a picture again when it first grows, and draws
            // nothing meanwhile: it is to do so within the frame.
            let effect = app.runtime.effect(with!([shown] move || {
                if zoom.get() > 0. {
                    shown.with(|image| image.iter().for_each(|image| image.set_decoding(Decoding::Sync)));
                }
            }));
            cx.retain(effect);
        }
        switch(
            move || shown.get(),
            move |pixels, _| match pixels {
                Some(pixels) => image("", pixels).size(width, height).object_fit(fit).rounded(radius),
                None => missing().size(width, height).rounded(radius),
            },
        )
        .size(width, height)
        .shrink_0()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_oldest_images_go_first() {
        let folder = std::env::temp_dir().join(format!("iptv-images-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for (age, name) in [(30, "old"), (20, "middle"), (10, "new")] {
            let file = fs::File::create(folder.join(name)).unwrap();
            file.set_len(100).unwrap();
            file.set_modified(SystemTime::now() - std::time::Duration::from_secs(age)).unwrap();
        }
        prune(&folder, 200);
        assert!(!folder.join("old").exists() && folder.join("middle").exists() && folder.join("new").exists());
        fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_name_on_disk_says_nothing_of_the_address() {
        let name = file_name("http://example.test/user/pass/1.png");
        assert_eq!(name.len(), 32);
        assert_ne!(name, file_name("http://example.test/user/pass/2.png"));
    }

    /// A PNG of one grey pixel.
    const PIXEL: &[u8] = b"\x89PNG\x0d\x0a\x1a\x0a\x00\x00\x00\x0dIHDR\x00\x00\x00\x01\x00\x00\x00\x01\x08\x00\x00\x00\x00:~\x9bU\x00\x00\x00\x0aIDATx\x9cch\x00\x00\x00\x82\x00\x81w\xcdr\xb6\x00\x00\x00\x00IEND\xaeB`\x82";

    /// Posters of `host` numbered from 0.
    fn posters(host: &str, count: usize) -> Vec<String> {
        (0..count).map(|n| format!("http://{host}/{n}.png")).collect()
    }

    #[test]
    fn a_poster_on_the_disk_does_not_wait_for_silent_hosts() {
        let folder = std::env::temp_dir().join(format!("iptv-silent-{}", std::process::id()));
        fs::create_dir_all(folder.join("images")).unwrap();
        let vault = Arc::new(iptv_core::vault::MemoryVault::default());
        let engine = Arc::new(Engine::open(folder.join("db"), vault, Default::default()).unwrap());
        let images = Images::new(folder.join("images")).unwrap();
        // They take the connection and say nothing.
        let silent: Vec<_> = (0..8).map(|_| std::net::TcpListener::bind("127.0.0.1:0").unwrap()).collect();
        let kept = "http://good.test/kept.png".to_owned();
        fs::write(folder.join("images").join(file_name(&kept)), PIXEL).unwrap();

        let mut tasks = zgx::task::LocalExecutor::new();
        for address in silent.iter().flat_map(|host| posters(&host.local_addr().unwrap().to_string(), 8)) {
            let request = images.request(&engine, address);
            tasks.spawn(async move { drop(request.await) });
        }
        tasks.tick();
        let (shown, was_shown) = std::sync::mpsc::channel();
        let request = images.request(&engine, kept);
        tasks.spawn(async move { shown.send(request.await.is_ok()).unwrap() });
        let started = std::time::Instant::now();
        let result = loop {
            tasks.tick();
            if let Ok(result) = was_shown.try_recv() {
                break result;
            }
            assert!(started.elapsed().as_secs() < 5, "it waits behind the network");
            std::thread::sleep(std::time::Duration::from_millis(1));
        };
        assert!(result);
        let _ = fs::remove_dir_all(&folder);
    }
}
