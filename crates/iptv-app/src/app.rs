//! What the screens share: the engine, where the user is, what is playing.
use crate::{
    bridge,
    media::Images,
    playback::Playback,
    screens::shell::{SIDEBAR_FOLDED, SIDEBAR_WIDTH},
    setup::Setup,
    toaster::{self, Toast, Toasts},
    workers::{Lane, Workers},
};
use iptv_core::{
    Account, Before, Continue, Engine, Error, Item, ItemQuery, Kind, Listed, Place, Screen, Settings, Sort, Source,
    SourceType, Step, Target,
};
use std::{
    cell::{Cell, RefCell},
    collections::{HashMap, HashSet, VecDeque},
    future::Future,
    ops::{ControlFlow, Deref},
    rc::Rc,
    sync::{Arc, Weak},
    time::{Duration, Instant},
};
use zgx::{
    compose::Context,
    reactive::{Runtime, Signal},
};
use zgx_desktop::{TaskSpawner, WindowContext};

/// Clones the named handles for a closure to own.
#[macro_export]
macro_rules! with {
    ([$($name:ident),* $(,)?] $body:expr) => {{ $(let $name = $name.clone();)* $body }};
}

const PAGE: u64 = 240;
/// How long what a provider said of an account is good for.
const ACCOUNT_FRESH: Duration = Duration::from_secs(600);

/// How long a channel is watched before it counts as such.
const CHANNEL_WATCHED: Duration = Duration::from_secs(5);

/// How often the age of the catalogue shown is looked at.
const LOOK_AT_AGE: Duration = Duration::from_secs(600);

/// A title, wherever it is listed.
pub type Key = (i64, Kind, String);

/// The two lists the user keeps.
#[derive(Clone, Copy, PartialEq)]
pub enum List {
    Favorites,
    WatchLater,
}

impl List {
    pub fn title(self) -> &'static str {
        match self {
            List::Favorites => "Favorites",
            List::WatchLater => "Watch Later",
        }
    }

    pub fn route(self) -> Route {
        match self {
            List::Favorites => Route::Favorites,
            List::WatchLater => Route::WatchLater,
        }
    }

    pub fn read(self, engine: &Engine) -> Result<Vec<Listed>, Error> {
        match self {
            List::Favorites => engine.favorites(),
            List::WatchLater => engine.watch_later(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Route {
    Home,
    /// The way into the source shown.
    Source,
    /// The categories of a part of the catalogue.
    Browse(Kind),
    /// The titles of one category.
    Category {
        kind: Kind,
        id: String,
        name: String,
    },
    Title(Rc<Item>),
    /// A channel, with the id and the name of the category it was opened from.
    Channel {
        item: Rc<Item>,
        category: Option<(String, String)>,
    },
    Search,
    Favorites,
    WatchLater,
    Settings,
    /// Which kind of source to add, then its form.
    AddSource(Option<SourceType>),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AdultCode {
    /// The one the lock is to have.
    Choose,
    /// The one it has.
    Enter,
}

/// How many titles a row of the home page holds at most.
const HOME_ROW: usize = 20;

/// The rows of the home page, read ahead of it: it opens whole, with nothing
/// to wait for.
pub struct Home {
    /// Whether they were read once.
    pub ready: Signal<bool>,
    pub continued: Signal<Vec<Continue>>,
    pub channels: Signal<Vec<Item>>,
    pub favorites: Signal<Vec<Item>>,
    pub films: Signal<Vec<Item>>,
    pub series: Signal<Vec<Item>>,
    /// Answers to an earlier read are dropped.
    turn: Cell<u64>,
    /// The providers are being asked for new episodes.
    asking: Cell<bool>,
}

impl Route {
    /// What to open at the next start.
    fn screen(self) -> Screen {
        match self {
            // A form is not come back to.
            Route::Home | Route::AddSource(_) => Screen::Home,
            Route::Source => Screen::Source,
            Route::Browse(kind) => Screen::Browse(kind),
            Route::Category { kind, id, .. } => Screen::Category { kind, id },
            Route::Title(item) => Screen::Title { source_id: item.source_id, kind: item.kind, id: item.id.clone() },
            // Its page would play it: the list it was opened from.
            Route::Channel { category: Some((id, _)), .. } => Screen::Category { kind: Kind::Live, id },
            Route::Channel { category: None, .. } => Screen::Browse(Kind::Live),
            Route::Search => Screen::Search,
            Route::Favorites => Screen::Favorites,
            Route::WatchLater => Screen::WatchLater,
            Route::Settings => Screen::Settings,
        }
    }

    /// The way back to `screen`: the home page when what it showed is gone or
    /// locked since.
    fn to(screen: Screen, engine: &Engine, source: Option<i64>) -> Self {
        let found = match screen {
            Screen::Home => None,
            Screen::Source => source.map(|_| Route::Source),
            Screen::Browse(kind) => Some(Route::Browse(kind)),
            Screen::Category { kind, id } => source
                .and_then(|source| engine.category_name(source, kind, &id).ok()?)
                .map(|name| Route::Category { kind, id, name }),
            Screen::Title { source_id, kind, id } => {
                engine.item(source_id, kind, &id).ok().flatten().map(|item| Route::Title(Rc::new(item)))
            }
            Screen::Search => Some(Route::Search),
            Screen::Favorites => Some(Route::Favorites),
            Screen::WatchLater => Some(Route::WatchLater),
            Screen::Settings => Some(Route::Settings),
        };
        found.unwrap_or(Route::Home)
    }
}

/// What scrolls and is found again where it was left, until the app closes.
#[derive(Clone, PartialEq, Eq, Hash)]
pub enum Spot {
    Sidebar,
    Home,
    /// A row of the home page, by its title.
    HomeRow(&'static str),
    Source,
    Favorites,
    WatchLater,
    Settings,
    Title(Key),
    Channel,
}

/// What a worker answers, for a screen to show.
pub enum Load<T> {
    Wait,
    Ready(Rc<T>),
    Failed(String),
}

impl<T> Load<T> {
    pub fn waits(&self) -> bool {
        matches!(self, Self::Wait)
    }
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
    pub items: Signal<Vec<Rc<Item>>>,
    pub offset: Signal<f32>,
    pub categories_offset: Signal<f32>,
    /// Typed above the categories, and above the titles of one.
    pub filter: Signal<String>,
    pub search: Signal<String>,
    pub search_offset: Signal<f32>,
    /// The channel last watched and its category, which brings it in sight.
    pub reveal: Rc<RefCell<Option<(String, String)>>>,
    tab: Rc<RefCell<Tab>>,
    pub loaded: Signal<bool>,
    pub error: Signal<Option<String>>,
    complete: Rc<Cell<bool>>,
    busy: Rc<Cell<bool>>,
    /// Answers to an earlier choice are dropped.
    turn: Rc<Cell<u64>>,
}

/// Where a part of the catalogue was left, for its link in the sidebar.
struct Tab {
    /// Its categories, or the titles of one.
    list: Route,
    /// The page of the title opened from there.
    title: Option<Route>,
}

impl Tab {
    fn new(kind: Kind) -> Self {
        Self { list: Route::Browse(kind), title: None }
    }

    /// `route` shows after `before`.
    fn follow(&mut self, before: &Route, route: &Route) {
        match route {
            Route::Browse(_) | Route::Category { .. } => *self = Self { list: route.clone(), title: None },
            // One opened from another screen is not of this part.
            Route::Title(_) if *before == self.list || self.title.as_ref() == Some(before) => {
                self.title = Some(route.clone());
            }
            Route::Channel { category: Some((id, name)), .. } => {
                let list = Route::Category { kind: Kind::Live, id: id.clone(), name: name.clone() };
                *self = Self { list, title: None };
            }
            _ => {}
        }
    }

    /// Where its link leads from `now`: to where it was left, then a step up
    /// each time, to its categories.
    fn open(&self, kind: Kind, now: &Route) -> Route {
        if *now == self.list {
            return Route::Browse(kind);
        }
        match &self.title {
            Some(title) if title != now => title.clone(),
            _ => self.list.clone(),
        }
    }
}

pub struct Shared {
    pub engine: Arc<Engine>,
    pub setup: Setup,
    pub images: Images,
    pub runtime: Runtime,
    pub tasks: TaskSpawner,
    pub viewport: Signal<(f32, f32)>,
    workers: Workers,

    pub route: Signal<Route>,
    history: RefCell<Vec<Route>>,
    /// The screens left by going back.
    ahead: RefCell<Vec<Route>>,

    /// The one its page plays: the page stays from one channel to the next.
    pub channel: Signal<Option<Rc<Item>>>,

    pub sources: Signal<Vec<Source>>,
    /// What the provider last said of each account, and when it was asked.
    accounts: Signal<HashMap<i64, Load<Option<Account>>>>,
    accounts_asked: RefCell<HashMap<i64, Instant>>,
    pub source: Signal<Option<i64>>,
    /// The source being synchronised and how far it is.
    pub syncing: Signal<Option<(i64, String)>>,
    /// Those to synchronise after it, one at a time, and whether the user is
    /// told how it went.
    to_sync: RefCell<VecDeque<(i64, bool)>>,
    /// The source whose name or account is being changed.
    pub editing: Signal<Option<Source>>,
    /// The source asked to be deleted, until it is confirmed.
    pub deleting: Signal<Option<Source>>,
    /// The code that closes or opens the adult lock is being asked for.
    pub adult_code: Signal<Option<AdultCode>>,
    /// The theme was just changed by its button, which turns once redrawn.
    pub theme_turns: Cell<bool>,
    pub toasts: Toasts,
    pub settings: Signal<Settings>,
    pub sidebar_folded: Signal<bool>,
    /// How wide it is now, between folded and unfolded as it moves.
    pub sidebar_width: Signal<f32>,
    /// The parts whose links are unfolded in the sidebar.
    pub sidebar_parts: Signal<Vec<Kind>>,
    pub favorites: Signal<HashSet<Key>>,
    pub watch_later: Signal<HashSet<Key>>,
    /// Bumped when the catalogue or what was watched changes.
    pub version: Signal<u64>,
    /// Bumped when a provider changed a page kept for too long.
    pages: Signal<u64>,

    pub home: Home,
    shelves: [Shelf; 3],
    offsets: RefCell<HashMap<Spot, Signal<f32>>>,
    pub query: Signal<String>,
    pub query_kind: Signal<Option<Kind>>,
    pub search_offset: Signal<f32>,

    pub playback: Playback,
    /// Bumped when a film or an episode is asked for: its page brings the
    /// player in sight.
    pub title_asked: Signal<u64>,
    /// The last of these the page answered.
    pub title_shown: Cell<u64>,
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
    pub fn new(engine: Arc<Engine>, images: Images, cx: &WindowContext) -> Result<Self, String> {
        let sources = engine.sources().map_err(say)?;
        let settings = engine.settings().map_err(say)?;
        let Place { source: chosen, screen } = settings.place.clone();
        let kept = sources.iter().find(|source| Some(source.id) == chosen);
        let source = kept.or(sources.first()).map(|source| source.id);
        // What was shown was of the source chosen then.
        let route = if kept.is_some() { Route::to(screen, &engine, source) } else { Route::Home };
        let r = &cx.ui.runtime;
        let shelf = |kind| Shelf {
            kind,
            category: r.signal(None),
            items: r.signal(Vec::new()),
            offset: r.signal(0.),
            categories_offset: r.signal(0.),
            filter: r.signal(String::new()),
            search: r.signal(String::new()),
            search_offset: r.signal(0.),
            reveal: Rc::default(),
            tab: Rc::new(RefCell::new(Tab::new(kind))),
            loaded: r.signal(false),
            error: r.signal(None),
            complete: Rc::default(),
            busy: Rc::default(),
            turn: Rc::default(),
        };
        let playback = Playback::new(cx, settings.volume as f32);
        let app = Self(Rc::new(Shared {
            workers: Workers::new().map_err(|error| error.to_string())?,
            route: r.signal(route.clone()),
            channel: r.signal(None),
            history: RefCell::default(),
            ahead: RefCell::default(),
            source: r.signal(source),
            sources: r.signal(sources),
            accounts: r.signal(HashMap::new()),
            accounts_asked: RefCell::default(),
            syncing: r.signal(None),
            to_sync: RefCell::default(),
            editing: r.signal(None),
            deleting: r.signal(None),
            adult_code: r.signal(None),
            theme_turns: Cell::new(false),
            sidebar_folded: r.signal(settings.sidebar_folded),
            sidebar_width: r.signal(if settings.sidebar_folded { SIDEBAR_FOLDED } else { SIDEBAR_WIDTH }),
            sidebar_parts: r.signal(settings.sidebar_parts.clone()),
            toasts: Toasts::new(r),
            settings: r.signal(settings),
            favorites: r.signal(HashSet::new()),
            watch_later: r.signal(HashSet::new()),
            version: r.signal(0),
            pages: r.signal(0),
            home: Home {
                ready: r.signal(false),
                continued: r.signal(Vec::new()),
                channels: r.signal(Vec::new()),
                favorites: r.signal(Vec::new()),
                films: r.signal(Vec::new()),
                series: r.signal(Vec::new()),
                turn: Cell::new(0),
                asking: Cell::new(false),
            },
            shelves: [shelf(Kind::Live), shelf(Kind::Movie), shelf(Kind::Series)],
            offsets: RefCell::default(),
            query: r.signal(String::new()),
            query_kind: r.signal(None),
            search_offset: r.signal(0.),
            playback,
            title_asked: r.signal(0),
            title_shown: Cell::new(0),
            setup: Setup::new(r),
            engine,
            images,
            tasks: cx.tasks.clone(),
            viewport: cx.viewport.clone(),
            runtime: r.clone(),
        }));
        app.follow_tab(&Route::Home, &route);
        app.refresh_lists();
        app.refresh_home();
        if !app.set_up_if_needed()
            && let Some(id) = app.source.get()
            && app.engine.needs_sync(id).unwrap_or(false)
        {
            app.sync(id);
        }
        app.refresh_with_time();
        Ok(app)
    }

    pub fn shelf(&self, kind: Kind) -> Shelf {
        self.shelves.iter().find(|shelf| shelf.kind == kind).expect("a shelf for each kind").clone()
    }

    // ------------------------------------------------------------- working --

    /// Runs `work`, which asks no provider, on a worker thread.
    pub fn run<T, W>(&self, work: W) -> impl Future<Output = Result<T, String>> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        self.run_on(Lane::Local, work)
    }

    /// Like `run`, for what asks a provider while the user waits.
    pub fn ask<T, W>(&self, work: W) -> impl Future<Output = Result<T, String>> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        self.run_on(Lane::Asked, work)
    }

    /// Like `run`, for what asks a provider and can wait.
    fn ask_behind<T, W>(&self, work: W) -> impl Future<Output = Result<T, String>> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        self.run_on(Lane::Behind, work)
    }

    /// Like `run`, for what reads the page of a title: only one that is not
    /// kept waits for its turn to ask the provider.
    pub fn read_page<T, W>(&self, page: Key, work: W) -> impl Future<Output = Result<T, String>> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        let app = self.clone();
        let kept = self.run(move |engine| engine.has_page(page.0, page.1, &page.2));
        async move {
            let lane = if kept.await? { Lane::Local } else { Lane::Asked };
            app.run_on(lane, work).await
        }
    }

    fn run_on<T, W>(&self, lane: Lane, work: W) -> impl Future<Output = Result<T, String>> + use<T, W>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        let engine = self.engine.clone();
        let job = self.workers.run(lane, move || work(&engine));
        async move {
            let job = job.map_err(|_| "Too many requests at once. Try again.".to_owned())?;
            job.await.map_err(|_| "Unexpected error.".to_owned())?.map_err(say)
        }
    }

    /// Asks the engine again each time what `ask` reads changes. The answer
    /// goes with the component.
    pub fn watch<T, W>(&self, cx: &mut Context, mut ask: impl FnMut() -> W + 'static) -> Signal<Load<T>>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        let app = self.clone();
        self.follow(cx, move || app.run(ask()))
    }

    /// Like `watch`, for what `read_page` reads. A page kept for too long shows
    /// at once, and its provider is asked behind it.
    pub fn watch_page<T, W>(&self, cx: &mut Context, page: Key, mut ask: impl FnMut() -> W + 'static) -> Signal<Load<T>>
    where
        T: Send + 'static,
        W: FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
    {
        let (app, open) = (self.clone(), Arc::new(()));
        self.follow(cx, move || {
            app.pages.get();
            app.renew_page(page.clone(), Arc::downgrade(&open));
            app.read_page(page.clone(), ask())
        })
    }

    /// Nothing is asked once the page is no longer `open`. Asked before that,
    /// the answer serves whatever shows the page by then.
    fn renew_page(&self, page: Key, open: Weak<()>) {
        let (source, kind, id) = page.clone();
        let renewed = self.ask(move |engine| Ok(open.strong_count() > 0 && engine.renew_page(source, kind, &id)?));
        self.when(renewed, move |app, changed| {
            // A failure leaves the page as it was: nothing to report.
            if changed == Ok(true) {
                app.pages.update(|pages| *pages += 1);
                app.look_around_again(&page);
            }
        });
    }

    fn follow<T, F>(&self, cx: &mut Context, mut start: impl FnMut() -> F + 'static) -> Signal<Load<T>>
    where
        T: 'static,
        F: Future<Output = Result<T, String>> + 'static,
    {
        let answer = cx.state(Load::Wait);
        let (tasks, turn) = (cx.tasks(), Rc::new(Cell::new(0_u64)));
        let effect = self.runtime.effect(with!([answer] move || {
            let job = start();
            turn.set(turn.get() + 1);
            let (mine, turn, answer) = (turn.get(), turn.clone(), answer.clone());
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
        self.attempt(work, |app, answer| match answer {
            Ok(value) => then(app, value),
            Err(error) => app.warn("Something went wrong", error),
        });
    }

    /// Like `act`, told the error too.
    pub fn attempt<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Engine) -> Result<T, Error> + Send + 'static,
        then: impl FnOnce(&App, Result<T, String>) + 'static,
    ) {
        self.when(self.run(work), then);
    }

    /// Goes on with the answer of `job`, whatever screen is shown by then.
    pub fn when<T: 'static>(
        &self,
        job: impl Future<Output = Result<T, String>> + 'static,
        then: impl FnOnce(&App, Result<T, String>) + 'static,
    ) {
        let app = self.clone();
        self.tasks.spawn(async move { then(&app, job.await) });
    }

    /// Like `act`, for a change the user may take back: `message` says it was
    /// done, next to an "Undo" button. `after` runs either way.
    pub fn act_undoable(
        &self,
        work: impl FnOnce(&Engine) -> Result<Before, Error> + Send + 'static,
        message: String,
        after: fn(&App),
    ) {
        self.act(work, move |app, before| {
            after(app);
            let undo = with!([app] move || {
                let before = before.clone();
                app.act(move |engine| engine.restore(before), move |app, ()| after(app));
            });
            app.tell_undoable(message, undo);
        });
    }

    pub fn warn(&self, title: &str, error: String) {
        self.toast(toaster::Kind::Failed, title.to_owned(), Some(error), None, 10);
    }

    pub fn tell(&self, message: impl Into<String>) {
        self.toast(toaster::Kind::Done, message.into(), None, None, 4);
    }

    /// A little longer, for the time to press "Undo".
    pub fn tell_undoable(&self, message: impl Into<String>, undo: impl Fn() + 'static) {
        self.toast(toaster::Kind::Done, message.into(), None, Some(Rc::new(undo)), 6);
    }

    fn toast(&self, kind: toaster::Kind, title: String, about: Option<String>, undo: Option<Rc<dyn Fn()>>, stays: u64) {
        self.toasts.show(self, Toast { kind, title, about, undo, stays: Duration::from_secs(stays) });
    }

    /// Something was saved, watched, marked or forgotten.
    pub fn changed(&self) {
        self.version.update(|version| *version += 1);
        self.refresh_home();
    }

    // ----------------------------------------------------------- home page --

    /// Reads the rows of the home page again, all in one answer. Each is drawn
    /// again only when it changed.
    fn refresh_home(&self) {
        let turn = self.home.turn.get() + 1;
        self.home.turn.set(turn);
        self.attempt(
            |engine| {
                Ok((
                    engine.continue_watching_kept(HOME_ROW)?,
                    engine.recent_channels(HOME_ROW)?,
                    engine.favorites_available(HOME_ROW)?,
                    engine.recently_added(Kind::Movie, HOME_ROW)?,
                    engine.recently_added(Kind::Series, HOME_ROW)?,
                ))
            },
            move |app, answer| {
                let home = &app.home;
                if home.turn.get() != turn {
                    return;
                }
                match answer {
                    Ok((continued, channels, favorites, films, series)) => {
                        home.continued.set(continued);
                        home.channels.set(channels);
                        home.favorites.set(favorites);
                        home.films.set(films);
                        home.series.set(series);
                        app.look_for_episodes();
                    }
                    Err(error) => app.warn("Unable to read the home page", error),
                }
                home.ready.set(true);
            },
        );
    }

    /// Asks the providers for the episodes that follow those watched. They may
    /// be slow to answer: what is known shows meanwhile, and only one worker
    /// waits for them.
    fn look_for_episodes(&self) {
        if self.home.asking.replace(true) {
            return;
        }
        let turn = self.home.turn.get();
        self.when(self.ask_behind(|engine| engine.continue_watching(HOME_ROW)), move |app, answer| {
            app.home.asking.set(false);
            if app.home.turn.get() != turn {
                app.look_for_episodes();
            } else if let Ok(continued) = answer {
                app.home.continued.set(continued);
            }
        });
    }

    // ---------------------------------------------------------- navigation --

    /// How far a page, or a row of one, is scrolled.
    pub fn offset(&self, spot: Spot) -> Signal<f32> {
        self.offsets.borrow_mut().entry(spot).or_insert_with(|| self.runtime.signal(0.)).clone()
    }

    /// Opens `route`, from its top for the page of a title or a channel.
    pub fn go(&self, route: Route) {
        if self.route.get_untracked() == route {
            return;
        }
        match &route {
            Route::Title(item) => self.offset(Spot::Title(key(item))).set(0.),
            Route::Channel { .. } => self.offset(Spot::Channel).set(0.),
            _ => false,
        };
        self.visit(route);
    }

    /// Opens a part of the catalogue where it was left. From there, goes up to
    /// its categories.
    pub fn open_tab(&self, kind: Kind) {
        let now = self.route.get_untracked();
        let route = self.shelf(kind).tab.borrow().open(kind, &now);
        if route != now {
            self.visit(route);
        }
    }

    fn follow_tab(&self, before: &Route, route: &Route) {
        let kind = match route {
            Route::Browse(kind) | Route::Category { kind, .. } => *kind,
            Route::Title(item) | Route::Channel { item, .. } => item.kind,
            _ => return,
        };
        self.shelf(kind).tab.borrow_mut().follow(before, route);
    }

    fn visit(&self, route: Route) {
        let current = self.left();
        self.ahead.borrow_mut().clear();
        self.history.borrow_mut().push(current);
        self.show(route);
    }

    /// The screen to come back to: a channel's page on the one it plays now.
    pub fn left(&self) -> Route {
        let mut current = self.route.get_untracked();
        if let (Route::Channel { item, .. }, Some(now)) = (&mut current, self.channel.get_untracked()) {
            *item = now;
        }
        current
    }

    /// What plays stops with its page, unless it is in picture in picture. A
    /// channel starts with its page too.
    pub fn show(&self, route: Route) {
        self.keep_pip(&route);
        let before = self.route.get_untracked();
        if let (Route::Channel { item, category: Some((id, _)) }, Some(now)) = (&before, self.channel.get_untracked())
            && now.id != item.id
        {
            self.shelf(Kind::Live).reveal.replace(Some((id.clone(), now.id.clone())));
        }
        self.follow_tab(&before, &route);
        match &route {
            Route::Channel { item, .. } => self.watch_channel(item.clone()),
            _ => {
                self.channel.set(None);
                if !self.playback.pip.get_untracked() && self.playback.playing.with_untracked(Option::is_some) {
                    self.close_player();
                }
            }
        }
        self.route.set(route);
        self.keep_place();
    }

    pub fn place(&self) -> Place {
        Place { source: self.source.get_untracked(), screen: self.route.get_untracked().screen() }
    }

    /// Kept at once, and again at the end: Windows may stop without closing
    /// the app.
    fn keep_place(&self) {
        let place = self.place();
        self.attempt(move |engine| engine.update_settings(|settings| settings.place = place), |_, _| {});
    }

    pub fn watch_channel(&self, item: Rc<Item>) {
        // Already there when its page opens again from picture in picture.
        if self.channel.set(Some(item.clone())) && !self.plays(&item) {
            self.play_channel(&item);
            self.remember_channel(item);
        }
    }

    pub fn play_channel(&self, item: &Item) {
        self.play(item.source_id, &item.name, Target::Live { id: item.id.clone() });
    }

    /// Whether `item`, or an episode of it, is what plays.
    pub fn plays(&self, item: &Item) -> bool {
        self.playback.playing.with_untracked(|playing| playing.as_ref().is_some_and(|playing| playing.is_of(item)))
    }

    /// Plays a film, or an episode of a series, in the page of `item`.
    pub fn play_title(&self, item: &Rc<Item>, name: &str, target: Target) {
        let same = self.playback.playing.with_untracked(|playing| {
            playing.as_ref().is_some_and(|now| now.source_id == item.source_id && now.target == target)
        });
        if same && self.playback.pip.get_untracked() {
            return self.leave_pip();
        }
        if !self.plays(item) {
            self.end_pip();
        }
        self.go(Route::Title(item.clone()));
        self.play(item.source_id, name, target);
        self.title_asked.update(|asked| *asked += 1);
    }

    /// Kept among the recent ones, unless it is only passed by.
    fn remember_channel(&self, item: Rc<Item>) {
        let app = self.clone();
        self.tasks.spawn(async move {
            zgx::timer::sleep(CHANNEL_WATCHED).await;
            if app.plays(&item) {
                let (source, id) = (item.source_id, item.id.clone());
                app.attempt(move |engine| engine.channel_watched(source, &id), |app, _| app.refresh_home());
            }
        });
    }

    /// Whether something plays in the page shown.
    pub fn plays_in_page(&self) -> bool {
        self.playback.playing.with(Option::is_some) && !self.playback.fullscreen.get() && !self.playback.pip.get()
    }

    /// Whether the player is over the whole window.
    pub fn player_covers(&self) -> bool {
        self.playback.playing.with(Option::is_some) && self.playback.fullscreen.get()
    }

    /// The cross: a channel goes back to its page, a film or an episode stops,
    /// as does all that is in picture in picture.
    pub fn dismiss_player(&self) {
        let on_channel = self.channel.with_untracked(Option::is_some) && !self.playback.pip.get_untracked();
        if on_channel { self.leave_player() } else { self.close_player() }
    }

    /// Leaves the full screen, then the player, and the page of a channel.
    pub fn leave_player(&self) {
        if self.playback.fullscreen.get_untracked() {
            self.playback.set_fullscreen(false);
        } else if self.channel.with_untracked(Option::is_some) {
            self.back();
        } else {
            self.close_player();
        }
    }

    pub fn back(&self) {
        let previous = self.history.borrow_mut().pop();
        if let Some(previous) = previous {
            self.ahead.borrow_mut().push(self.left());
            self.show(previous);
        }
    }

    /// Back to the screen the last `back` left.
    pub fn forward(&self) {
        let next = self.ahead.borrow_mut().pop();
        if let Some(next) = next {
            self.history.borrow_mut().push(self.left());
            self.show(next);
        }
    }

    pub fn search_in(&self, kind: Option<Kind>) {
        if self.query_kind.set(kind) {
            self.search_offset.set(0.);
        }
        self.go(Route::Search);
    }

    pub fn fold_sidebar(&self, folded: bool) {
        self.sidebar_folded.set(folded);
        self.change_settings(move |settings| settings.sidebar_folded = folded);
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
        self.change_settings(move |settings| settings.sidebar_parts = parts);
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

    pub fn use_source(&self, id: Option<i64>) {
        self.history.borrow_mut().clear();
        self.ahead.borrow_mut().clear();
        for shelf in &self.shelves {
            shelf.category.set(None);
            shelf.categories_offset.set(0.);
        }
        self.offset(Spot::Source).set(0.);
        match self.route.get_untracked() {
            Route::Title(_) | Route::AddSource(_) => {
                self.show(if id.is_some() { Route::Source } else { Route::Home });
            }
            Route::Source if id.is_none() => {
                self.show(Route::Home);
            }
            Route::Category { kind, .. } => {
                self.show(Route::Browse(kind));
            }
            Route::Channel { .. } => self.show(Route::Browse(Kind::Live)),
            _ => {}
        }
        self.shelves.iter().for_each(|shelf| self.forget_tab(shelf));
        self.source.set(id);
        self.keep_place();
        self.reload();
    }

    fn forget_tab(&self, shelf: &Shelf) {
        shelf.tab.replace(Tab::new(shelf.kind));
        shelf.reveal.take();
    }

    pub fn refresh_sources(&self) {
        match self.engine.sources() {
            Ok(sources) => {
                self.sources.set(sources);
            }
            Err(error) => self.warn("Unable to read your playlists", say(error)),
        }
    }

    /// The account of a source as last known, `None` for an M3U file.
    pub fn account(&self, id: i64) -> Load<Option<Account>> {
        self.accounts.with(|accounts| accounts.get(&id).cloned()).unwrap_or(Load::Wait)
    }

    /// Asks the provider about an account, unless it just did. What is known
    /// stays in sight meanwhile.
    pub fn check_account(&self, id: i64) {
        if self.accounts_asked.borrow().get(&id).is_some_and(|asked| asked.elapsed() < ACCOUNT_FRESH) {
            return;
        }
        let asked = Instant::now();
        self.accounts_asked.borrow_mut().insert(id, asked);
        self.when(self.ask_behind(move |engine| engine.account(id)), move |app, answer| {
            // The account changed since: another answer is to come.
            if app.accounts_asked.borrow().get(&id) != Some(&asked) {
                return;
            }
            let answer = match answer {
                Ok(account) => Load::Ready(Rc::new(account)),
                Err(error) => {
                    app.accounts_asked.borrow_mut().remove(&id);
                    Load::Failed(error)
                }
            };
            app.accounts.update(|accounts| {
                accounts.insert(id, answer);
            });
        });
    }

    /// After a source was added, or its account changed.
    pub fn source_ready(&self, id: i64) {
        self.accounts.update(|accounts| {
            accounts.remove(&id);
        });
        self.accounts_asked.borrow_mut().remove(&id);
        self.check_account(id);
        self.refresh_sources();
        self.editing.set(None);
        if self.source.get_untracked() != Some(id) {
            self.use_source(Some(id));
        }
        // Even while it refreshes: that one started with the old account.
        self.queue_sync(id, true);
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
                app.set_up_if_needed();
            },
        );
    }

    pub fn sync(&self, id: i64) {
        match self.syncing.with_untracked(|now| now.as_ref().map(|(now, _)| *now)) {
            Some(now) if now == id => self.tell("This playlist is already refreshing."),
            now => {
                if now.is_some() {
                    self.tell("This playlist refreshes after the current one.");
                }
                self.queue_sync(id, true);
            }
        }
    }

    fn queue_sync(&self, id: i64, told: bool) {
        if !self.is_to_sync(id) {
            self.to_sync.borrow_mut().push_back((id, told));
        }
        self.next_sync();
    }

    fn is_to_sync(&self, id: i64) -> bool {
        self.to_sync.borrow().iter().any(|(waiting, _)| *waiting == id)
    }

    /// Refreshes the catalogue shown once it is old, for as long as the app is
    /// open.
    fn refresh_with_time(&self) {
        let app = Rc::downgrade(&self.0);
        self.tasks.spawn(async move {
            loop {
                zgx::timer::sleep(LOOK_AT_AGE).await;
                let Some(shared) = app.upgrade() else { return };
                App(shared).refresh_if_old();
            }
        });
    }

    /// Says nothing, and lets what plays have the whole connection.
    fn refresh_if_old(&self) {
        let busy = |app: &App| {
            app.setup.open.get_untracked()
                || app.syncing.with_untracked(Option::is_some)
                || app.playback.playing.with_untracked(Option::is_some)
        };
        let Some(id) = self.source.get_untracked().filter(|_| !busy(self)) else { return };
        self.attempt(
            move |engine| engine.needs_sync(id),
            move |app, old| {
                if old == Ok(true) && app.source.get_untracked() == Some(id) && !busy(app) {
                    app.queue_sync(id, false);
                }
            },
        );
    }

    fn has_source(&self, id: i64) -> bool {
        self.sources.with_untracked(|all| all.iter().any(|source| source.id == id))
    }

    /// Starts the next refresh, unless one is running: its end calls this.
    fn next_sync(&self) {
        if self.syncing.with_untracked(Option::is_some) {
            return;
        }
        let next = || self.to_sync.borrow_mut().pop_front();
        let Some((id, told)) = std::iter::from_fn(next).find(|(id, _)| self.has_source(*id)) else { return };
        self.syncing.set(Some((id, "Connecting to the provider".into())));
        let (sender, receiver) = bridge::channel();
        let job = self.ask_behind(move |engine| {
            engine.sync(id, |progress| {
                sender.send(match progress.step {
                    Step::Connecting => "Connecting to the provider",
                    Step::Part(Kind::Live) => "Downloading channels",
                    Step::Part(Kind::Movie) => "Downloading movies",
                    Step::Part(Kind::Series) => "Downloading series",
                    Step::File => "Downloading the playlist",
                    Step::Saving => "Saving the catalog",
                });
                ControlFlow::Continue(())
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
                    if told {
                        let count = report.live + report.movies + report.series;
                        app.tell(format!("Catalog refreshed: {} titles", crate::ui::thousands(count as u64)));
                    }
                    // The subscription may have been renewed.
                    app.check_account(id);
                    if app.source.get_untracked() == Some(id) {
                        app.shelves.iter().for_each(|shelf| app.renew_shelf(shelf));
                    }
                    app.refresh_lists();
                    app.changed();
                }
                // Deleted meanwhile, or about to be read again: nothing to say.
                Err(_) if !app.has_source(id) || app.is_to_sync(id) || !told => {}
                Err(error) => app.warn("Unable to refresh the catalog", error),
            }
            app.next_sync();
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
            shelf.search_offset.set(0.);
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

    /// Reads what a shelf shows again, which stays in sight and in place
    /// meanwhile.
    fn renew_shelf(&self, shelf: &Shelf) {
        let count = shelf.items.with_untracked(Vec::len) as u64;
        if count == 0 {
            return self.reload_shelf(shelf);
        }
        shelf.turn.set(shelf.turn.get() + 1);
        self.read_shelf(shelf, 0, count.max(PAGE));
    }

    /// The next page of a shelf, if there is one and it is not on its way.
    pub fn more(&self, shelf: &Shelf) {
        if !shelf.busy.get() && !shelf.complete.get() {
            self.read_shelf(shelf, shelf.items.with_untracked(Vec::len) as u64, PAGE);
        }
    }

    /// Whether all its titles are read.
    pub fn is_whole(&self, shelf: &Shelf) -> bool {
        shelf.complete.get()
    }

    /// Puts `limit` titles in the place of those from `offset` on.
    fn read_shelf(&self, shelf: &Shelf, offset: u64, limit: u64) {
        let Some(source_id) = self.source.get_untracked() else { return };
        shelf.busy.set(true);
        let (kind, category) = (shelf.kind, shelf.category.get_untracked());
        let job = self.run(move |engine| {
            let category = category.as_deref();
            engine.items(&ItemQuery { source_id, kind, category, sort: Sort::Provider, offset, limit })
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
                    shelf.complete.set((page.len() as u64) < limit);
                    shelf.items.update(|items| {
                        items.truncate(offset as usize);
                        items.extend(page.into_iter().map(Rc::new));
                    });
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

    /// The titles in a list.
    pub fn listed(&self, list: List) -> &Signal<HashSet<Key>> {
        match list {
            List::Favorites => &self.favorites,
            List::WatchLater => &self.watch_later,
        }
    }

    pub fn put_in_list(&self, item: &Item, list: List, on: bool) {
        let (source_id, kind, id) = key(item);
        let message = match on {
            true => format!("Added {} to {}", item.name, list.title()),
            false => format!("Removed {} from {}", item.name, list.title()),
        };
        self.act_undoable(
            move |engine| match list {
                List::Favorites => engine.set_favorite(source_id, kind, &id, on),
                List::WatchLater => engine.set_watch_later(source_id, kind, &id, on),
            },
            message,
            |app| {
                app.refresh_lists();
                app.changed();
            },
        );
    }

    /// Asks for the code that closes or opens the adult lock.
    pub fn toggle_adult_lock(&self) {
        if !self.settings.with_untracked(|settings| settings.adult_lock) {
            self.adult_code.set(Some(AdultCode::Choose));
            return;
        }
        self.act(Engine::adult_lock_has_code, |app, has_code| match has_code {
            true => {
                app.adult_code.set(Some(AdultCode::Enter));
            }
            // Put before there were codes.
            false => app.act(|engine| engine.unlock_adult(""), App::adult_lock_changed),
        });
    }

    pub fn adult_lock_changed(&self, settings: Settings) {
        self.settings.set(settings);
        // The category or the title left may be locked now.
        self.shelves.iter().for_each(|shelf| self.forget_tab(shelf));
        self.reload();
    }

    /// Whether a dialog is over the screens, which leaves them no key.
    pub fn in_dialog(&self) -> bool {
        self.editing.with_untracked(Option::is_some)
            || self.deleting.with_untracked(Option::is_some)
            || self.adult_code.with_untracked(Option::is_some)
    }

    pub fn change_settings(&self, change: impl FnOnce(&mut Settings) + Send + 'static) {
        self.act(
            move |engine| engine.update_settings(change),
            |app, settings| {
                app.settings.set(settings);
            },
        );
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

#[cfg(test)]
mod tests {
    use super::*;

    fn category(kind: Kind) -> Route {
        Route::Category { kind, id: "4".into(), name: "Drama".into() }
    }

    fn title(id: &str) -> Route {
        let (image, number, added, rating) = (None, None, None, None);
        let (id, name) = (id.to_owned(), id.to_owned());
        Route::Title(Rc::new(Item {
            source_id: 1,
            kind: Kind::Movie,
            id,
            name,
            image,
            number,
            added,
            rating,
            archive_days: 0,
        }))
    }

    #[test]
    fn a_tab_opens_where_it_was_left_then_goes_up() {
        let (browse, category, film) = (Route::Browse(Kind::Movie), category(Kind::Movie), title("heat"));
        let mut tab = Tab::new(Kind::Movie);
        assert_eq!(tab.open(Kind::Movie, &Route::Home), browse);
        tab.follow(&browse, &category);
        assert_eq!(tab.open(Kind::Movie, &Route::Settings), category);
        assert_eq!(tab.open(Kind::Movie, &category), browse);
        tab.follow(&category, &film);
        assert_eq!(tab.open(Kind::Movie, &Route::Settings), film);
        assert_eq!(tab.open(Kind::Movie, &film), category);
        tab.follow(&film, &category);
        assert_eq!(tab.open(Kind::Movie, &Route::Settings), category);
    }

    #[test]
    fn a_title_opened_elsewhere_leaves_the_tab_alone() {
        let (category, film) = (category(Kind::Movie), title("heat"));
        let mut tab = Tab::new(Kind::Movie);
        tab.follow(&Route::Home, &category);
        tab.follow(&Route::Favorites, &film);
        assert_eq!(tab.open(Kind::Movie, &film), category);
        assert_eq!(tab.open(Kind::Movie, &Route::Favorites), category);
    }

    #[test]
    fn a_channel_leads_back_to_its_category() {
        let Route::Title(item) = title("one") else { unreachable!() };
        let channel = Route::Channel { item: item.clone(), category: Some(("4".into(), "Drama".into())) };
        let mut tab = Tab::new(Kind::Live);
        tab.follow(&Route::Browse(Kind::Live), &channel);
        assert_eq!(tab.open(Kind::Live, &channel), category(Kind::Live));
        // Opened from the favourites, it is of no category.
        let alone = Route::Channel { item, category: None };
        tab.follow(&Route::Favorites, &alone);
        assert_eq!(tab.open(Kind::Live, &alone), category(Kind::Live));
    }
}
