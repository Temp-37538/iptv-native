//! What the screens share: the engine, where the user is, what is playing.
use crate::{bridge, media::Images};
use iptv_core::{Engine, Error, Item, ItemQuery, Kind, Settings, Sort, Source, Target, time::timestamp};
use iptv_player::Notice;
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    future::Future,
    ops::Deref,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering::Relaxed},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};
use zgx::{
    background::BackgroundPool,
    compose::Context,
    reactive::{Runtime, Signal},
    scene::Rect,
};
use zgx_components::{Toast, ToastKind, Toaster};
use zgx_desktop::TaskSpawner;

/// Clones the named handles for a closure to own.
#[macro_export]
macro_rules! with {
    ([$($name:ident),* $(,)?] $body:expr) => {{ $(let $name = $name.clone();)* $body }};
}

const PAGE: u64 = 240;

/// A title, wherever it is listed.
pub type Key = (i64, Kind, String);

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    Home,
    /// The categories of a part of the catalogue.
    Browse(Kind),
    /// The titles of one category.
    Category {
        kind: Kind,
        id: String,
        name: String,
    },
    Title(Rc<Item>),
    Search,
    Favorites,
    WatchLater,
    Settings,
}

/// What a worker answers, for a screen to show.
pub enum Load<T> {
    Wait,
    Ready(Rc<T>),
    Failed(String),
}

impl<T> Clone for Load<T> {
    fn clone(&self) -> Self {
        match self {
            Self::Wait => Self::Wait,
            Self::Ready(value) => Self::Ready(value.clone()),
            Self::Failed(error) => Self::Failed(error.clone()),
        }
    }
}

impl<T> PartialEq for Load<T> {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Wait, Self::Wait) => true,
            (Self::Ready(a), Self::Ready(b)) => Rc::ptr_eq(a, b),
            (Self::Failed(a), Self::Failed(b)) => a == b,
            _ => false,
        }
    }
}

/// One part of the catalogue as it was left: coming back to it finds the
/// same category, scrolled to the same place.
#[derive(Clone)]
pub struct Shelf {
    pub kind: Kind,
    /// The one its titles are from, `None` until one is opened.
    pub category: Signal<Option<String>>,
    pub sort: Signal<Sort>,
    pub items: Signal<Vec<Rc<Item>>>,
    pub offset: Signal<f32>,
    pub categories_offset: Signal<f32>,
    /// Typed above the categories, and above the titles of one.
    pub filter: Signal<String>,
    pub search: Signal<String>,
    pub loaded: Signal<bool>,
    pub error: Signal<Option<String>>,
    complete: Rc<Cell<bool>>,
    busy: Rc<Cell<bool>>,
    /// Answers to an earlier choice are dropped.
    turn: Rc<Cell<u64>>,
}

#[derive(Clone, PartialEq)]
pub struct Playing {
    pub name: String,
    pub state: String,
}

/// Which source the form edits.
#[derive(Clone, PartialEq)]
pub enum Form {
    Add,
    Change(Source),
}

pub struct Shared {
    pub engine: Arc<Engine>,
    pub images: Images,
    pub runtime: Runtime,
    pub tasks: TaskSpawner,
    pub viewport: Signal<(f32, f32)>,
    /// The window's own buttons, over the header.
    pub controls: Signal<Option<Rect>>,
    pool: BackgroundPool,

    pub route: Signal<Route>,
    history: RefCell<Vec<Route>>,
    pub can_go_back: Signal<bool>,

    pub sources: Signal<Vec<Source>>,
    pub source: Signal<Option<i64>>,
    /// The source being synchronised and how far it is.
    pub syncing: Signal<Option<(i64, String)>>,
    pub form: Signal<Option<Form>>,
    pub settings: Signal<Settings>,
    pub sidebar_folded: Signal<bool>,
    /// The parts whose links are unfolded in the sidebar.
    pub sidebar_parts: Signal<Vec<Kind>>,
    pub favorites: Signal<HashSet<Key>>,
    pub watch_later: Signal<HashSet<Key>>,
    /// Bumped when the catalogue or what was watched changes.
    pub version: Signal<u64>,

    shelves: [Shelf; 3],
    pub query: Signal<String>,
    pub query_kind: Signal<Option<Kind>>,
    pub search_offset: Signal<f32>,

    pub playing: Signal<Option<Playing>>,
    playback: RefCell<Option<(Arc<AtomicBool>, JoinHandle<()>)>>,
    playback_turn: Cell<u64>,
}

#[derive(Clone)]
pub struct App(Rc<Shared>);

impl Deref for App {
    type Target = Shared;
    fn deref(&self) -> &Shared {
        &self.0
    }
}

impl App {
    pub fn new(
        engine: Arc<Engine>,
        images: Images,
        runtime: Runtime,
        tasks: TaskSpawner,
        viewport: Signal<(f32, f32)>,
        controls: Signal<Option<Rect>>,
    ) -> Result<Self, String> {
        let sources = engine.sources().map_err(say)?;
        let settings = engine.settings().map_err(say)?;
        let r = &runtime;
        let shelf = |kind| Shelf {
            kind,
            category: r.signal(None),
            sort: r.signal(Sort::default()),
            items: r.signal(Vec::new()),
            offset: r.signal(0.),
            categories_offset: r.signal(0.),
            filter: r.signal(String::new()),
            search: r.signal(String::new()),
            loaded: r.signal(false),
            error: r.signal(None),
            complete: Rc::default(),
            busy: Rc::default(),
            turn: Rc::default(),
        };
        let app = Self(Rc::new(Shared {
            pool: BackgroundPool::new(4, 256).map_err(|error| error.to_string())?,
            route: r.signal(Route::Home),
            history: RefCell::default(),
            can_go_back: r.signal(false),
            source: r.signal(sources.first().map(|source| source.id)),
            sources: r.signal(sources),
            syncing: r.signal(None),
            form: r.signal(None),
            sidebar_folded: r.signal(settings.sidebar_folded),
            sidebar_parts: r.signal(settings.sidebar_parts.clone()),
            settings: r.signal(settings),
            favorites: r.signal(HashSet::new()),
            watch_later: r.signal(HashSet::new()),
            version: r.signal(0),
            shelves: [shelf(Kind::Live), shelf(Kind::Movie), shelf(Kind::Series)],
            query: r.signal(String::new()),
            query_kind: r.signal(None),
            search_offset: r.signal(0.),
            playing: r.signal(None),
            playback: RefCell::default(),
            playback_turn: Cell::new(0),
            engine,
            images,
            tasks,
            viewport,
            controls,
            runtime: runtime.clone(),
        }));
        app.refresh_lists();
        if let Some(id) = app.source.get()
            && app.engine.needs_sync(id).unwrap_or(false)
        {
            app.sync(id);
        }
        Ok(app)
    }

    pub fn shelf(&self, kind: Kind) -> Shelf {
        self.shelves.iter().find(|shelf| shelf.kind == kind).expect("a shelf for each kind").clone()
    }

    // ------------------------------------------------------------- working --

    /// Runs `work` on a worker thread.
    fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    ) -> impl Future<Output = Result<T, String>> + 'static {
        let engine = self.engine.clone();
        let job = self.pool.spawn(move || work(&engine));
        async move {
            let job = job.map_err(|_| "Trop de demandes en même temps, réessayez.".to_owned())?;
            job.await.map_err(|_| "Erreur inattendue du moteur.".to_owned())?.map_err(say)
        }
    }

    /// Asks the engine again each time what `ask` reads changes. The answer
    /// goes with the component.
    pub fn watch<T, W>(&self, cx: &mut Context, mut ask: impl FnMut() -> W + 'static) -> Signal<Load<T>>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        let answer = cx.state(Load::Wait);
        let (app, tasks, turn) = (self.clone(), cx.tasks(), Rc::new(Cell::new(0_u64)));
        let effect = self.runtime.effect(with!([answer] move || {
            let work = ask();
            turn.set(turn.get() + 1);
            let (mine, turn, answer) = (turn.get(), turn.clone(), answer.clone());
            let job = app.run(work);
            tasks.spawn(async move {
                let result = job.await;
                if turn.get() == mine {
                    answer.set(match result {
                        Ok(value) => Load::Ready(Rc::new(value)),
                        Err(error) => Load::Failed(error),
                    });
                }
            });
        }));
        cx.retain(effect);
        answer
    }

    /// Does something the user asked for, whatever screen is shown by the
    /// time it ends. An error shows as a message.
    pub fn act<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, T) + 'static,
    ) {
        let (app, job) = (self.clone(), self.run(work));
        self.tasks.spawn(async move {
            match job.await {
                Ok(value) => then(&app, value),
                Err(error) => app.warn("Action impossible", error),
            }
        });
    }

    /// Like `act`, told the error too.
    pub fn attempt<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, Result<T, String>) + 'static,
    ) {
        let (app, job) = (self.clone(), self.run(work));
        self.tasks.spawn(async move { then(&app, job.await) });
    }

    pub fn warn(&self, title: &str, error: String) {
        let toast = Toast::new(title).body(error).kind(ToastKind::Error).duration(Duration::from_secs(10));
        Toaster::of(&self.runtime).show(toast);
    }

    pub fn tell(&self, message: impl Into<String>) {
        Toaster::of(&self.runtime).show(Toast::new(message).duration(Duration::from_secs(4)));
    }

    fn changed(&self) {
        self.version.update(|version| *version += 1);
    }

    // ---------------------------------------------------------- navigation --

    pub fn go(&self, route: Route) {
        let current = self.route.get_untracked();
        if current == route {
            return;
        }
        self.history.borrow_mut().push(current);
        self.can_go_back.set(true);
        self.route.set(route);
    }

    pub fn back(&self) {
        let previous = self.history.borrow_mut().pop();
        if let Some(previous) = previous {
            self.can_go_back.set(!self.history.borrow().is_empty());
            self.route.set(previous);
        }
    }

    pub fn search_in(&self, kind: Option<Kind>) {
        self.query_kind.set(kind);
        self.go(Route::Search);
    }

    pub fn fold_sidebar(&self, folded: bool) {
        self.sidebar_folded.set(folded);
        self.change_settings(move |settings| settings.sidebar_folded = folded, false);
    }

    /// Unfolds or folds the links of a part of the catalogue.
    pub fn unfold_part(&self, kind: Kind, unfolded: bool) {
        self.sidebar_parts.update(|parts| {
            parts.retain(|part| *part != kind);
            if unfolded {
                parts.push(kind);
            }
        });
        let parts = self.sidebar_parts.get_untracked();
        self.change_settings(move |settings| settings.sidebar_parts = parts, false);
    }

    // ------------------------------------------------------------- sources --

    pub fn select_source(&self, id: i64) {
        if self.source.get_untracked() == Some(id) {
            return;
        }
        self.use_source(Some(id));
        if self.engine.needs_sync(id).unwrap_or(false) {
            self.sync(id);
        }
    }

    fn use_source(&self, id: Option<i64>) {
        self.history.borrow_mut().clear();
        self.can_go_back.set(false);
        for shelf in &self.shelves {
            shelf.category.set(None);
            shelf.categories_offset.set(0.);
        }
        match self.route.get_untracked() {
            Route::Title(_) => {
                self.route.set(Route::Home);
            }
            Route::Category { kind, .. } => {
                self.route.set(Route::Browse(kind));
            }
            _ => {}
        }
        self.source.set(id);
        self.reload();
    }

    pub fn refresh_sources(&self) {
        match self.engine.sources() {
            Ok(sources) => {
                self.sources.set(sources);
            }
            Err(error) => self.warn("Sources illisibles", say(error)),
        }
    }

    /// After the form added or changed a source.
    pub fn source_ready(&self, id: i64) {
        self.refresh_sources();
        self.form.set(None);
        if self.source.get_untracked() != Some(id) {
            self.use_source(Some(id));
        }
        self.sync(id);
    }

    pub fn remove_source(&self, id: i64) {
        self.act(
            move |engine| engine.remove_source(id),
            move |app, ()| {
                app.refresh_sources();
                if app.source.get_untracked() == Some(id) {
                    app.use_source(app.sources.with_untracked(|all| all.first().map(|source| source.id)));
                } else {
                    app.reload();
                }
            },
        );
    }

    pub fn sync(&self, id: i64) {
        if self.syncing.with_untracked(Option::is_some) {
            self.tell("Une mise à jour est déjà en cours.");
            return;
        }
        self.syncing.set(Some((id, "Connexion au fournisseur".into())));
        let (sender, receiver) = bridge::channel();
        let job = self.run(move |engine| {
            engine.sync(id, |kind| {
                sender.send(match kind {
                    Kind::Live => "Téléchargement des chaînes",
                    Kind::Movie => "Téléchargement des films",
                    Kind::Series => "Téléchargement des séries",
                })
            })
        });
        let app = self.clone();
        self.tasks.spawn(async move {
            while let Some(part) = receiver.next().await {
                app.syncing.set(Some((id, part.into())));
            }
            let result = job.await;
            app.syncing.set(None);
            app.refresh_sources();
            match result {
                Ok(report) => {
                    let count = report.live + report.movies + report.series;
                    app.tell(format!("Catalogue à jour : {} titres", crate::ui::thousands(count as u64)));
                    app.reload();
                }
                Err(error) => app.warn("Catalogue non mis à jour", error),
            }
        });
    }

    /// Everything read from the catalogue again.
    pub fn reload(&self) {
        for shelf in &self.shelves {
            self.reload_shelf(shelf);
        }
        self.refresh_lists();
        self.changed();
    }

    // ------------------------------------------------------------- shelves --

    pub fn choose_category(&self, shelf: &Shelf, id: &str) {
        if shelf.category.set(Some(id.to_owned())) {
            shelf.search.set(String::new());
            self.reload_shelf(shelf);
        }
    }

    pub fn choose_sort(&self, shelf: &Shelf, sort: Sort) {
        if shelf.sort.set(sort) {
            self.reload_shelf(shelf);
        }
    }

    fn reload_shelf(&self, shelf: &Shelf) {
        shelf.turn.set(shelf.turn.get() + 1);
        shelf.busy.set(false);
        shelf.complete.set(false);
        shelf.loaded.set(false);
        shelf.error.set(None);
        shelf.items.set(Vec::new());
        shelf.offset.set(0.);
        // Read when it is shown, and now if it is.
        if matches!(self.route.get_untracked(), Route::Category { kind, .. } if kind == shelf.kind) {
            self.more(shelf);
        }
    }

    /// The next page of a shelf, if there is one and it is not on its way.
    pub fn more(&self, shelf: &Shelf) {
        let Some(source_id) = self.source.get_untracked() else { return };
        if shelf.busy.get() || shelf.complete.get() {
            return;
        }
        shelf.busy.set(true);
        let (kind, sort, category) = (shelf.kind, shelf.sort.get_untracked(), shelf.category.get_untracked());
        let offset = shelf.items.with_untracked(Vec::len) as u64;
        let job = self.run(move |engine| {
            let category = category.as_deref();
            engine.items(&ItemQuery { source_id, kind, category, sort, offset, limit: PAGE })
        });
        let (shelf, turn) = (shelf.clone(), shelf.turn.get());
        self.tasks.spawn(async move {
            let result = job.await;
            if shelf.turn.get() != turn {
                return;
            }
            shelf.busy.set(false);
            match result {
                Ok(page) => {
                    shelf.complete.set((page.len() as u64) < PAGE);
                    shelf.items.update(|items| items.extend(page.into_iter().map(Rc::new)));
                }
                Err(error) => {
                    shelf.error.set(Some(error));
                }
            }
            shelf.loaded.set(true);
        });
    }

    // ----------------------------------------------------------- favourites --

    fn refresh_lists(&self) {
        self.act(
            |engine| {
                let keys = |list: Vec<iptv_core::Listed>| -> HashSet<Key> {
                    list.into_iter().map(|entry| (entry.item.source_id, entry.item.kind, entry.item.id)).collect()
                };
                Ok((keys(engine.favorites()?), keys(engine.watch_later()?)))
            },
            |app, (favorites, watch_later)| {
                app.favorites.set(favorites);
                app.watch_later.set(watch_later);
            },
        );
    }

    pub fn toggle_favorite(&self, key: &Key) {
        self.toggle(key, true);
    }

    pub fn toggle_watch_later(&self, key: &Key) {
        self.toggle(key, false);
    }

    fn toggle(&self, key: &Key, favorite: bool) {
        let list = if favorite { &self.favorites } else { &self.watch_later };
        let on = !list.with_untracked(|keys| keys.contains(key));
        let (source_id, kind, id) = key.clone();
        self.act(
            move |engine| match favorite {
                true => engine.set_favorite(source_id, kind, &id, on),
                false => engine.set_watch_later(source_id, kind, &id, on),
            },
            |app, ()| {
                app.refresh_lists();
                app.changed();
            },
        );
    }

    pub fn change_settings(&self, change: impl FnOnce(&mut Settings) + Send + 'static, reload: bool) {
        self.act(
            move |engine| engine.update_settings(change),
            move |app, settings| {
                app.settings.set(settings);
                if reload {
                    app.reload();
                }
            },
        );
    }

    /// Something was watched, marked or forgotten.
    pub fn progress_changed(&self) {
        self.changed();
    }

    // ------------------------------------------------------------ playback --

    /// Plays in mpv's window. What was playing stops and saves first.
    pub fn play(&self, source_id: i64, name: &str, target: Target) {
        let before = self.playback.take();
        if let Some((stop, _)) = &before {
            stop.store(true, Relaxed);
        }
        let turn = self.playback_turn.get() + 1;
        self.playback_turn.set(turn);
        self.playing.set(Some(Playing { name: name.into(), state: "Ouverture".into() }));

        let stop = Arc::new(AtomicBool::new(false));
        let (sender, receiver) = bridge::channel::<Result<Notice, String>>();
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
                if let Err(error) = iptv_player::play(&engine, source_id, &name, target, &stop, &tell) {
                    sender.send(Err(error));
                }
            }
        });
        match thread {
            Ok(thread) => *self.playback.borrow_mut() = Some((stop, thread)),
            Err(error) => self.warn("Lecture impossible", error.to_string()),
        }

        let app = self.clone();
        self.tasks.spawn(async move {
            let mut from = None;
            while let Some(message) = receiver.next().await {
                if app.playback_turn.get() != turn {
                    continue;
                }
                let state = |state: &str| {
                    app.playing.update(|playing| {
                        if let Some(playing) = playing {
                            playing.state = state.into();
                        }
                    });
                };
                match message {
                    Ok(Notice::Started { name, from: at, .. }) => {
                        from = at;
                        app.playing.set(Some(Playing { name, state: "Ouverture".into() }));
                    }
                    Ok(Notice::Playing) => match from.take() {
                        Some(at) => state(&format!("Lecture reprise à {}", timestamp(at))),
                        None => state("Lecture en cours"),
                    },
                    Ok(Notice::Retrying) => state("La chaîne a coupé, nouvel essai"),
                    Ok(Notice::NotSaved(error)) => app.warn("Position non enregistrée", error),
                    Err(error) => app.warn("Lecture impossible", error),
                }
            }
            if app.playback_turn.get() == turn {
                app.playing.set(None);
            }
            app.progress_changed();
        });
    }

    pub fn stop(&self) {
        if let Some((stop, _)) = &*self.playback.borrow() {
            stop.store(true, Relaxed);
        }
    }

    /// Before the program ends: the position of what plays is saved.
    pub fn finish(&self) {
        let Some((stop, thread)) = self.playback.take() else { return };
        stop.store(true, Relaxed);
        let limit = Instant::now() + Duration::from_secs(3);
        while !thread.is_finished() && Instant::now() < limit {
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

pub fn say(error: Error) -> String {
    error.to_string()
}

pub fn key(item: &Item) -> Key {
    (item.source_id, item.kind, item.id.clone())
}

/// Reading a signal without following it.
pub trait Peek<T> {
    fn get_untracked(&self) -> T;
}

impl<T: Clone + 'static> Peek<T> for Signal<T> {
    fn get_untracked(&self) -> T {
        self.with_untracked(T::clone)
    }
}
