//! Without a playlist there is nothing to open: the first one is added, and
//! its catalogue read, before the app shows.
use crate::{
    app::{App, Peek, Route},
    bridge, with,
};
use iptv_core::{Access, Engine, Error, Progress, SourceType};
use std::{
    cell::{Cell, RefCell},
    ops::ControlFlow,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    time::Duration,
};
use zgx::reactive::{Runtime, Signal};

/// How long the final count stays before the app opens.
const READY_FOR: Duration = Duration::from_millis(1600);

#[derive(Debug, Clone, PartialEq)]
pub enum Stage {
    /// What to add is being typed.
    Form,
    /// The provider is asked whether it is right.
    Checking,
    Loading,
    /// It stopped on the way, and why.
    Stopped(String),
    Ready,
}

/// What is typed: it stays until the catalogue is there.
#[derive(Clone)]
pub struct Typed {
    pub kind: Signal<SourceType>,
    pub server: Signal<String>,
    pub username: Signal<String>,
    pub password: Signal<String>,
    pub address: Signal<String>,
    /// What to call it, or nothing.
    pub name: Signal<String>,
}

pub struct Setup {
    /// It takes the whole window, and the app is out of reach.
    pub open: Signal<bool>,
    pub stage: Signal<Stage>,
    pub typed: Typed,
    /// Why the form was refused.
    pub error: Signal<Option<String>>,
    pub progress: Signal<Progress>,
    /// The source added, its catalogue still to come. It outlives the app: a
    /// start finds it and goes on.
    pending: Cell<Option<i64>>,
    /// Tells the work under way to stop. Each has its own.
    stop: RefCell<Arc<AtomicBool>>,
}

/// What the worker says on its way.
enum News {
    Added(i64),
    At(Progress),
}

impl Setup {
    pub fn new(r: &Runtime) -> Self {
        let empty = || r.signal(String::new());
        Self {
            open: r.signal(false),
            stage: r.signal(Stage::Form),
            typed: Typed {
                kind: r.signal(SourceType::Xtream),
                server: empty(),
                username: empty(),
                password: empty(),
                address: empty(),
                name: empty(),
            },
            error: r.signal(None),
            progress: r.signal(Progress::default()),
            pending: Cell::default(),
            stop: RefCell::default(),
        }
    }

    /// Whatever runs is to stop, and is not listened to any more.
    pub fn abandon(&self) {
        self.stop.borrow().store(true, Relaxed);
    }
}

impl Typed {
    /// The account as typed, or what is missing.
    fn access(&self) -> Result<Access, &'static str> {
        let read = |field: &Signal<String>| field.with_untracked(|text| text.trim().to_owned());
        match self.kind.get_untracked() {
            SourceType::Xtream => {
                let (server, username, password) = (read(&self.server), read(&self.username), read(&self.password));
                if server.is_empty() || username.is_empty() || password.is_empty() {
                    return Err("Fill in the server URL, the username and the password.");
                }
                Ok(Access::Xtream { server, username, password })
            }
            SourceType::M3u => {
                let url = read(&self.address);
                if url.is_empty() { Err("Fill in the M3U URL.") } else { Ok(Access::M3u { url }) }
            }
        }
    }

    fn fill(&self, access: Access) {
        match access {
            Access::Xtream { server, username, password } => {
                self.kind.set(SourceType::Xtream);
                self.server.set(server);
                self.username.set(username);
                self.password.set(password);
            }
            Access::M3u { url } => {
                self.kind.set(SourceType::M3u);
                self.address.set(url);
            }
        }
    }

    fn clear(&self) {
        for field in [&self.server, &self.username, &self.password, &self.address, &self.name] {
            field.set(String::new());
        }
    }
}

impl App {
    /// Closes the app behind the setup when no source can be browsed: none is
    /// left, or the only one never got its catalogue. True when it did.
    pub fn set_up_if_needed(&self) -> bool {
        let sources = self.sources.get_untracked();
        // An account just changed waits for its refresh, with the catalogue of
        // before.
        let usable = |id| self.engine.has_catalog(id).unwrap_or(true);
        if sources.iter().any(|source| source.synced_at.is_some() || usable(source.id)) {
            return false;
        }
        if self.playback.playing.with_untracked(Option::is_some) {
            self.close_player();
        }
        self.editing.set(None);
        self.show(Route::Home);
        let setup = &self.setup;
        setup.error.set(None);
        setup.stage.set(Stage::Form);
        setup.open.set(true);
        if let Some(source) = sources.first() {
            if let Ok(access) = self.engine.access(source.id) {
                // The name of a host was not typed.
                setup.typed.name.set(if source.name == access.host() { String::new() } else { source.name.clone() });
                setup.typed.fill(access);
            }
            setup.pending.set(Some(source.id));
            self.retry_setup();
        }
        true
    }

    /// Adds what is typed, in the place of what was added before.
    pub fn submit_setup(&self) {
        let setup = &self.setup;
        if matches!(setup.stage.get_untracked(), Stage::Checking | Stage::Loading) {
            return;
        }
        let access = match setup.typed.access() {
            Ok(access) => access,
            Err(missing) => {
                setup.error.set(Some(missing.into()));
                return;
            }
        };
        let name = setup.typed.name.get_untracked();
        let before = setup.pending.take();
        self.load(Stage::Checking, move |engine, news, stop| {
            if let Some(id) = before {
                engine.remove_source(id)?;
            }
            let source = match &access {
                Access::Xtream { server, username, password } => {
                    engine.add_xtream(&name, server, username, password)?
                }
                Access::M3u { url } => engine.add_m3u(&name, url, tell(news, stop))?,
            };
            news.send(News::Added(source.id));
            read_catalog(engine, source.id, news, stop)
        });
    }

    /// Reads the catalogue again, from its start.
    pub fn retry_setup(&self) {
        match self.setup.pending.get() {
            Some(id) => {
                self.load(Stage::Loading, move |engine, news, stop| read_catalog(engine, id, news, stop));
            }
            // An M3U file is read before it is added.
            None => self.submit_setup(),
        }
    }

    /// Back to the form, as it was typed.
    pub fn change_setup(&self) {
        self.setup.abandon();
        self.setup.error.set(None);
        self.setup.stage.set(Stage::Form);
        if let Some(id) = self.setup.pending.take() {
            // Already gone if the work under way saw it first.
            self.attempt(move |engine| engine.remove_source(id), |_, _| {});
        }
    }

    fn load(
        &self,
        stage: Stage,
        work: impl FnOnce(&Engine, &bridge::Sender<News>, &AtomicBool) -> Result<i64, Error> + Send + 'static,
    ) {
        let setup = &self.setup;
        let stop = Arc::new(AtomicBool::new(false));
        setup.abandon();
        setup.stop.replace(stop.clone());
        setup.error.set(None);
        setup.progress.set(Progress::default());
        setup.stage.set(stage);
        let (news, receiver) = bridge::channel();
        let job = self.run(with!([stop] move |engine| work(engine, &news, &stop)));
        let app = self.clone();
        self.tasks.spawn(async move {
            let setup = &app.setup;
            while let Some(news) = receiver.next().await {
                if stop.load(Relaxed) {
                    continue;
                }
                match news {
                    News::Added(id) => {
                        setup.pending.set(Some(id));
                        setup.stage.set(Stage::Loading);
                    }
                    News::At(progress) => {
                        setup.progress.set(progress);
                        // The address of a file is right once titles come.
                        if progress.total() > 0 {
                            setup.stage.set(Stage::Loading);
                        }
                    }
                }
            }
            let result = job.await;
            if stop.load(Relaxed) {
                return;
            }
            match result {
                Ok(id) => app.finish_setup(id).await,
                Err(error) if setup.stage.get_untracked() == Stage::Checking => {
                    setup.error.set(Some(error));
                    setup.stage.set(Stage::Form);
                }
                Err(error) => {
                    setup.stage.set(Stage::Stopped(error));
                }
            }
        });
    }

    async fn finish_setup(&self, id: i64) {
        self.setup.pending.set(None);
        self.setup.stage.set(Stage::Ready);
        self.refresh_sources();
        self.use_source(Some(id));
        self.check_account(id);
        zgx::timer::sleep(READY_FOR).await;
        self.setup.typed.clear();
        self.setup.open.set(false);
        // The app came in softly, once: not again when the theme changes.
        zgx::timer::sleep(READY_FOR).await;
        if self.setup.stage.get_untracked() == Stage::Ready {
            self.setup.stage.set(Stage::Form);
        }
    }
}

fn tell<'a>(news: &'a bridge::Sender<News>, stop: &'a AtomicBool) -> impl FnMut(Progress) -> ControlFlow<()> + 'a {
    move |progress| {
        news.send(News::At(progress));
        if stop.load(Relaxed) { ControlFlow::Break(()) } else { ControlFlow::Continue(()) }
    }
}

/// A source given up on its way is not kept.
fn read_catalog(engine: &Engine, id: i64, news: &bridge::Sender<News>, stop: &AtomicBool) -> Result<i64, Error> {
    let read = engine.sync(id, tell(news, stop));
    if stop.load(Relaxed) {
        let _ = engine.remove_source(id);
    }
    read?;
    Ok(id)
}
