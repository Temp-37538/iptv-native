use crate::{
    Error, Result,
    catalog::Catalog,
    categories,
    http::{Http, HttpOptions},
    loading::{Meter, Progress, Step},
    m3u,
    model::{Account, Category, Details, Item, Kind, Movie, Programme, SecretUrl, Series, Source, SourceType, Target},
    playback::{Subscription, TrackChoice, subscription},
    progress::{Continue, NextKind, Resume, episode_label, is_completed, next_episode},
    store::{ProgressRow, SourceRow, Store, Veil},
    text::{clip, search_tokens},
    time::now_ms,
    vault::Vault,
    xtream::Xtream,
};
use base64::{Engine as _, engine::general_purpose::STANDARD as BASE64};
use ring::{
    aead::{Aad, CHACHA20_POLY1305, LessSafeKey, NONCE_LEN, Nonce, UnboundKey},
    rand::{SecureRandom, SystemRandom},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{HashMap, HashSet, hash_map::Entry},
    ops::ControlFlow,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};
use url::Url;

/// A catalogue older than this is worth refreshing.
const FRESH_SECONDS: i64 = 6 * 3600;
/// A film's or a series' page: new episodes must show up the same day.
const DETAILS_SECONDS: i64 = 6 * 3600;
/// How long after a page was asked for again it may be once more: a provider in
/// trouble is not asked at each opening.
const RENEWED_AFTER: Duration = Duration::from_secs(60);
/// How long the M3U file read to check an address serves the `sync` that
/// follows.
const DOWNLOADED_FOR: Duration = Duration::from_secs(60);

const FAVORITES: i64 = 0;
const WATCH_LATER: i64 = 1;

/// The name in the vault of the code that opens the adult lock.
const ADULT_CODE: &str = "adult-code";

/// Everything the application does, behind one shareable value. Calls block:
/// those that contact the provider belong on a thread of their own.
pub struct Engine {
    path: PathBuf,
    /// For what only reads: it never waits for a write.
    reader: Mutex<Store>,
    /// Every write but a new catalogue, which has a connection of its own. No
    /// call holds it along with `reader`.
    writer: Mutex<Store>,
    vault: Arc<dyn Vault>,
    http: Http,
    syncing: Mutex<HashSet<i64>>,
    downloaded: Mutex<Option<Downloaded>>,
    /// The pages asked for again lately, and when.
    renewed: Mutex<HashMap<(i64, Kind, String), Instant>>,
}

/// The M3U file read when its address was checked, for the first `sync`.
struct Downloaded {
    address: String,
    at: Instant,
    catalog: Box<Catalog>,
}

/// A source's credentials, as the vault keeps them.
#[derive(Serialize, Deserialize)]
struct Secret {
    /// Encrypts the addresses of an M3U file in the database.
    key: String,
    access: Access,
}

/// How a source is reached, as it was typed. Not to be shown or logged: it
/// has no `Debug`.
#[derive(Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Access {
    Xtream { server: String, username: String, password: String },
    M3u { url: String },
}

impl Access {
    fn source_type(&self) -> SourceType {
        match self {
            Access::Xtream { .. } => SourceType::Xtream,
            Access::M3u { .. } => SourceType::M3u,
        }
    }

    /// The host it is on, which names a source that was given no name.
    pub fn host(&self) -> String {
        let (Access::Xtream { server: address, .. } | Access::M3u { url: address }) = self;
        Url::parse(address).ok().and_then(|url| url.host_str().map(str::to_owned)).unwrap_or_else(|| "Source".into())
    }

    fn password(self) -> Option<String> {
        match self {
            Access::Xtream { password, .. } => Some(password),
            Access::M3u { .. } => None,
        }
    }

    /// The same account at the same place, whatever the password.
    fn is_same(&self, other: &Access) -> bool {
        match (self, other) {
            (Access::Xtream { server, username, .. }, Access::Xtream { server: s, username: u, .. }) => {
                let place = |server: &str| server.split_once("://").map(|(_, place)| place.to_owned());
                place(server) == place(s) && username == u
            }
            (Access::M3u { url }, Access::M3u { url: other }) => url == other,
            _ => false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sort {
    /// The provider's order.
    #[default]
    Provider,
    Name,
    /// Latest added first.
    Recent,
    Rating,
}

#[derive(Debug, Clone)]
pub struct ItemQuery<'a> {
    pub source_id: i64,
    pub kind: Kind,
    /// `None` for the whole kind.
    pub category: Option<&'a str>,
    pub sort: Sort,
    pub offset: u64,
    pub limit: u64,
}

/// An entry of the favourites or of "watch later".
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub item: Item,
    /// False when the provider no longer lists it.
    pub available: bool,
    /// Epoch seconds.
    pub saved_at: i64,
}

/// What a change to the user's lists or progress replaced, for
/// [`Engine::restore`] to put back.
#[derive(Debug, Clone)]
pub struct Before(Replaced);

#[derive(Debug, Clone)]
enum Replaced {
    /// An entry of a list and when it was saved, `None` when it was not there.
    Saved { list: i64, source_id: i64, kind: Kind, id: String, entry: Option<(Item, i64)> },
    /// What was known of these films or episodes.
    Progress { source_id: i64, series_id: String, ids: Vec<String>, rows: Vec<ProgressRow> },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct SyncReport {
    pub live: usize,
    pub movies: usize,
    pub series: usize,
    /// Lines the provider sent without a usable name, id or category.
    pub skipped: usize,
}

/// The colours of the application.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// 0 to 100, linear in amplitude (see `playback::mpv_volume`).
    pub volume: f64,
    /// Play the next episode when one ends.
    pub auto_next: bool,
    /// Leaves out every category and title for adults.
    pub adult_lock: bool,
    /// `None`: the title's own choice.
    pub audio: Option<TrackChoice>,
    /// `None`: subtitles off.
    pub subtitle: Option<TrackChoice>,
    /// The sidebar is folded to its icons.
    pub sidebar_folded: bool,
    /// The parts whose links are unfolded in the sidebar.
    pub sidebar_parts: Vec<Kind>,
    pub theme: Theme,
    /// The screen shown last.
    #[serde(deserialize_with = "crate::place::known")]
    pub place: crate::Place,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            volume: 100.,
            auto_next: true,
            adult_lock: false,
            audio: None,
            subtitle: None,
            sidebar_folded: false,
            sidebar_parts: Vec::new(),
            theme: Theme::default(),
            place: crate::Place::default(),
        }
    }
}

/// Whether a page fetched at `at` is still good.
fn is_recent(at: i64) -> bool {
    (0..DETAILS_SECONDS).contains(&(now_ms() / 1000 - at))
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    // Every write is a transaction: a panic elsewhere left nothing half done.
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Engine {
    /// Opens the database at `path`, making it if needed.
    pub fn open(path: impl AsRef<Path>, vault: Arc<dyn Vault>, http: HttpOptions) -> Result<Self> {
        let path = path.as_ref().to_owned();
        Ok(Self {
            // First: it makes or upgrades the database.
            writer: Mutex::new(Store::open(&path)?),
            reader: Mutex::new(Store::open_reader(&path)?),
            path,
            vault,
            http: Http::new(http),
            syncing: Mutex::default(),
            downloaded: Mutex::default(),
            renewed: Mutex::default(),
        })
    }

    fn store(&self) -> MutexGuard<'_, Store> {
        lock(&self.reader)
    }

    /// Also for what reads before it writes, to do both without letting go.
    fn writer(&self) -> MutexGuard<'_, Store> {
        lock(&self.writer)
    }

    // ------------------------------------------------------------- sources --

    pub fn sources(&self) -> Result<Vec<Source>> {
        Ok(self.store().sources()?.into_iter().map(|row| row.source).collect())
    }

    /// Checks the account, then keeps it. The catalogue comes with `sync`.
    pub fn add_xtream(&self, name: &str, server: &str, username: &str, password: &str) -> Result<Source> {
        let (access, formats) = self.check_xtream(server, username, password)?;
        self.add(name, access, &formats)
    }

    /// Reads the file to check it, and keeps it for the `sync` that follows. A
    /// provider that wants the Xtream API
    /// instead (HTTP 884) gives an Xtream source. `progress` as for `sync`.
    pub fn add_m3u(
        &self,
        name: &str,
        address: &str,
        mut progress: impl FnMut(Progress) -> ControlFlow<()>,
    ) -> Result<Source> {
        let (access, formats, downloaded) = self.check_m3u(address, &mut Meter::new(&mut progress))?;
        let source = self.add(name, access, &formats)?;
        *lock(&self.downloaded) = downloaded;
        Ok(source)
    }

    /// New address or account for a source; favourites and progress stay. A
    /// blank password keeps the current one.
    pub fn change_xtream(&self, id: i64, server: &str, username: &str, password: &str) -> Result<()> {
        let kept = match password.trim().is_empty() {
            true => self.access(id)?.password(),
            false => None,
        };
        let (access, formats) = self.check_xtream(server, username, kept.as_deref().unwrap_or(password))?;
        self.change(id, access, &formats)
    }

    pub fn change_m3u(&self, id: i64, address: &str) -> Result<()> {
        let mut progress = |_| ControlFlow::Continue(());
        let (access, formats, downloaded) = self.check_m3u(address, &mut Meter::new(&mut progress))?;
        self.change(id, access, &formats)?;
        *lock(&self.downloaded) = downloaded;
        Ok(())
    }

    pub fn rename_source(&self, id: i64, name: &str) -> Result<()> {
        let name = clip(name, 100);
        if name.is_empty() { Ok(()) } else { self.writer().rename_source(id, &name) }
    }

    /// Forgets the source with its catalogue, favourites and progress.
    pub fn remove_source(&self, id: i64) -> Result<()> {
        let row = self.store().source(id)?;
        self.vault.remove(&row.secret)?;
        self.writer().remove_source(id)
    }

    /// The subscription, asked of the provider. `None` for an M3U file.
    pub fn account(&self, id: i64) -> Result<Option<Account>> {
        let row = self.store().source(id)?;
        let Access::Xtream { server, username, password } = self.secret(&row)?.access else {
            return Ok(None);
        };
        let login = self.xtream(&server, &username, &password)?.login()?;
        self.writer().set_live_formats(id, &login.live_formats)?;
        Ok(Some(login.account))
    }

    /// What was typed to add a source, for a form to offer it again.
    pub fn access(&self, id: i64) -> Result<Access> {
        let row = self.store().source(id)?;
        Ok(self.secret(&row)?.access)
    }

    fn xtream(&self, server: &str, username: &str, password: &str) -> Result<Xtream> {
        Xtream::new(self.http.clone(), server, username, password)
    }

    fn check_xtream(&self, server: &str, username: &str, password: &str) -> Result<(Access, Vec<String>)> {
        let client = self.xtream(server, username, password)?;
        let login = match client.login() {
            Err(error) if !server.contains("://") => return Err(self.why_not_secure(client.server(), error)),
            login => login?,
        };
        // Only the provider's own word: a date in the past may be a mistake.
        if let Some(error) = ended(&Account { expires_at: None, ..login.account.clone() }) {
            return Err(error);
        }
        let access = Access::Xtream {
            server: client.server().as_str().trim_end_matches('/').to_owned(),
            username: username.trim().to_owned(),
            password: password.trim().to_owned(),
        };
        Ok((access, login.live_formats))
    }

    /// `error` is what came of `server` over https, which was not typed. When
    /// it answers over http, that is for the user to choose: nothing of the
    /// account is sent to find out.
    fn why_not_secure(&self, server: &Url, error: Error) -> Error {
        if matches!(error, Error::Rejected) {
            return error;
        }
        let plain = format!("http{}", server.as_str().trim_start_matches("https"));
        match Url::parse(&plain).map(|plain| self.http.get(&plain, false)) {
            Ok(Ok(_)) => Error::NotSecure,
            _ => error,
        }
    }

    fn check_m3u(&self, address: &str, meter: &mut Meter) -> Result<(Access, Vec<String>, Option<Downloaded>)> {
        let url = m3u::parse_address(address)?;
        match m3u::fetch(&self.http, &url, meter)? {
            m3u::Fetched::Catalog(catalog) => {
                let address = String::from(url);
                let downloaded = Downloaded { address: address.clone(), at: Instant::now(), catalog };
                Ok((Access::M3u { url: address }, Vec::new(), Some(downloaded)))
            }
            m3u::Fetched::UseXtream(account) => {
                let (access, formats) = self.check_xtream(&account.server, &account.username, &account.password)?;
                Ok((access, formats, None))
            }
        }
    }

    /// The file read just now at this address, once.
    fn take_downloaded(&self, address: &str) -> Option<Box<Catalog>> {
        let downloaded = lock(&self.downloaded).take()?;
        let usable = downloaded.address == address && downloaded.at.elapsed() < DOWNLOADED_FOR;
        usable.then_some(downloaded.catalog)
    }

    fn refuse_duplicate(&self, access: &Access, except: Option<i64>) -> Result<()> {
        let sources = self.store().sources()?;
        for row in sources {
            // A source whose secret is gone cannot be compared: not a duplicate.
            if Some(row.source.id) != except && self.secret(&row).is_ok_and(|secret| secret.access.is_same(access)) {
                return Err(Error::AlreadyAdded);
            }
        }
        Ok(())
    }

    fn add(&self, name: &str, access: Access, formats: &[String]) -> Result<Source> {
        self.refuse_duplicate(&access, None)?;
        let name = Some(clip(name, 100)).filter(|name| !name.is_empty()).unwrap_or_else(|| access.host());
        let secret_name = format!("source-{}", hex(&random::<16>()?));
        let source_type = access.source_type();
        self.write_secret(&secret_name, &Secret { key: BASE64.encode(random::<32>()?), access })?;
        let added = self.writer().add_source(&name, source_type, &secret_name, formats);
        match added {
            Ok(id) => Ok(Source { id, name, source_type, synced_at: None }),
            Err(error) => {
                let _ = self.vault.remove(&secret_name);
                Err(error)
            }
        }
    }

    fn change(&self, id: i64, access: Access, formats: &[String]) -> Result<()> {
        self.refuse_duplicate(&access, Some(id))?;
        let row = self.store().source(id)?;
        let source_type = access.source_type();
        // The key stays: the current catalogue remains playable until the next sync.
        let key = match self.secret(&row) {
            Ok(secret) => secret.key,
            Err(_) => BASE64.encode(random::<32>()?),
        };
        self.write_secret(&row.secret, &Secret { key, access })?;
        self.writer().source_changed(id, source_type, formats)
    }

    fn secret(&self, row: &SourceRow) -> Result<Secret> {
        let missing = || Error::Vault("the credentials of this playlist are gone, enter them again".into());
        let bytes = self.vault.get(&row.secret)?.ok_or_else(missing)?;
        serde_json::from_slice(&bytes).map_err(|_| missing())
    }

    fn write_secret(&self, name: &str, secret: &Secret) -> Result<()> {
        let bytes = serde_json::to_vec(secret).map_err(|_| Error::Vault("unreadable credentials".into()))?;
        self.vault.set(name, &bytes)
    }

    // ------------------------------------------------------- synchronising --

    /// Whether the catalogue is missing or old enough to be refreshed.
    pub fn needs_sync(&self, id: i64) -> Result<bool> {
        let synced_at = self.store().source(id)?.source.synced_at;
        Ok(synced_at.is_none_or(|at| !(0..FRESH_SECONDS).contains(&(now_ms() / 1000 - at))))
    }

    /// Whether a catalogue was ever put in place, however old.
    pub fn has_catalog(&self, id: i64) -> Result<bool> {
        self.store().has_items(id)
    }

    /// Downloads the whole catalogue and puts it in place of the current one,
    /// which stays usable meanwhile and if anything fails. `progress` is told
    /// each step as it starts, and how many titles were read many times a
    /// second; it stops everything by answering `Break`.
    pub fn sync(&self, id: i64, mut progress: impl FnMut(Progress) -> ControlFlow<()>) -> Result<SyncReport> {
        if !lock(&self.syncing).insert(id) {
            return Err(Error::Busy);
        }
        struct Done<'a>(&'a Engine, i64);
        impl Drop for Done<'_> {
            fn drop(&mut self) {
                lock(&self.0.syncing).remove(&self.1);
            }
        }
        let _done = Done(self, id);
        let mut meter = Meter::new(&mut progress);
        meter.tell(Progress::default())?;

        let row = self.store().source(id)?;
        let secret = self.secret(&row)?;
        // Why there may be nothing to read.
        let mut reason = None;
        let catalog = match &secret.access {
            Access::Xtream { server, username, password } => {
                let client = self.xtream(server, username, password)?;
                // Panels answer a wrong password with empty lists: ask first.
                let login = self.http.insist(&mut meter, Progress::default(), || client.login())?;
                self.writer().set_live_formats(id, &login.live_formats)?;
                reason = ended(&login.account);
                Box::new(client.catalog(&mut meter).map_err(|error| match error {
                    Error::Rejected | Error::NothingThere | Error::Http(_) | Error::InvalidResponse => {
                        reason.take().unwrap_or(error)
                    }
                    error => error,
                })?)
            }
            Access::M3u { url } => match self.take_downloaded(url) {
                Some(catalog) => catalog,
                None => match m3u::fetch(&self.http, &m3u::parse_address(url)?, &mut meter)? {
                    m3u::Fetched::Catalog(catalog) => catalog,
                    m3u::Fetched::UseXtream(_) => return Err(Error::PlaylistRefused),
                },
            },
        };
        if catalog.is_empty() {
            return Err(reason.unwrap_or(Error::EmptyCatalog));
        }
        meter.tell(Progress::of(Step::Saving, &catalog))?;
        let key = cipher(&secret.key)?;
        // A connection of its own: the application goes on reading meanwhile.
        Store::open(&self.path)?.replace_catalog(
            id,
            row.revision,
            now_ms() / 1000,
            &catalog,
            |item, address| seal(&key, item, address),
            |item, sealed| unseal(&key, item, sealed),
        )?;
        Ok(SyncReport {
            live: catalog.live.rows.len(),
            movies: catalog.movies.rows.len(),
            series: catalog.series.rows.len(),
            skipped: Kind::ALL.into_iter().map(|kind| catalog.listing(kind).skipped).sum(),
        })
    }

    // ------------------------------------------------------------ browsing --

    fn veil(&self, store: &Store, source_id: i64, kind: Kind) -> Result<Veil> {
        let hidden = store.hidden_categories(source_id, kind)?;
        let locked = read_settings(store)?.adult_lock;
        let adult = if locked {
            let names = store.category_names(source_id, kind)?;
            names.into_iter().filter(|(_, name)| categories::is_adult(name)).map(|(id, _)| id).collect()
        } else {
            Vec::new()
        };
        Ok(Veil { hidden, adult, locked })
    }

    /// The categories to show: pinned first, then the provider's order.
    pub fn categories(&self, source_id: i64, kind: Kind) -> Result<Vec<Category>> {
        self.split_categories(source_id, kind, false)
    }

    /// Those the user hid, to bring them back.
    pub fn hidden_categories(&self, source_id: i64, kind: Kind) -> Result<Vec<Category>> {
        self.split_categories(source_id, kind, true)
    }

    fn split_categories(&self, source_id: i64, kind: Kind, hidden: bool) -> Result<Vec<Category>> {
        let store = self.store();
        let adult = self.veil(&store, source_id, kind)?.adult;
        let all = store.categories(source_id, kind)?;
        Ok(all
            .into_iter()
            .filter(|(c, h)| *h == hidden && !adult.contains(&c.id))
            .map(|(category, _)| category)
            .collect())
    }

    pub fn pin_category(&self, source_id: i64, kind: Kind, id: &str, on: bool) -> Result<()> {
        self.writer().choose_category(source_id, kind, id, "pinned", on)
    }

    pub fn hide_category(&self, source_id: i64, kind: Kind, id: &str, on: bool) -> Result<()> {
        self.writer().choose_category(source_id, kind, id, "hidden", on)
    }

    pub fn items(&self, query: &ItemQuery) -> Result<Vec<Item>> {
        let store = self.store();
        let veil = self.veil(&store, query.source_id, query.kind)?;
        if query.category.is_some_and(|id| veil.blocks(id)) {
            return Err(Error::Blocked);
        }
        let order = match query.sort {
            Sort::Provider => "i.position",
            Sort::Name => "i.search, i.position",
            Sort::Recent => "i.added DESC NULLS LAST, i.position",
            Sort::Rating => "i.rating DESC NULLS LAST, i.position",
        };
        store.items(query.source_id, query.kind, query.category, order, query.offset, query.limit, &veil)
    }

    /// The channels to go through from this one: those of `category`, else of
    /// the first of its own that is shown. Itself among them.
    pub fn channels_beside(&self, source_id: i64, id: &str, category: Option<&str>) -> Result<Vec<Item>> {
        let store = self.store();
        let veil = self.veil(&store, source_id, Kind::Live)?;
        let mut open = store.categories_of(source_id, Kind::Live, id)?;
        open.retain(|category| !veil.blocks(category));
        let wanted = open.iter().find(|open| Some(open.as_str()) == category).or(open.first());
        let Some(wanted) = wanted else { return Ok(Vec::new()) };
        store.items(source_id, Kind::Live, Some(wanted), "i.position", 0, i64::MAX as u64, &veil)
    }

    /// The best matches of each kind, in `kinds`' order, `limit` for each. A
    /// query under two letters finds nothing.
    pub fn search(&self, source_id: i64, query: &str, kinds: &[Kind], limit: u64) -> Result<Vec<Item>> {
        let Some(tokens) = search_tokens(query) else {
            return Ok(Vec::new());
        };
        let store = self.store();
        let mut found = Vec::new();
        for kind in kinds {
            let veil = self.veil(&store, source_id, *kind)?;
            found.extend(store.search(source_id, *kind, None, &tokens, limit, &veil)?);
        }
        Ok(found)
    }

    /// The best matches inside one category.
    pub fn search_category(
        &self,
        source_id: i64,
        kind: Kind,
        category: &str,
        query: &str,
        limit: u64,
    ) -> Result<Vec<Item>> {
        let Some(tokens) = search_tokens(query) else {
            return Ok(Vec::new());
        };
        let store = self.store();
        let veil = self.veil(&store, source_id, kind)?;
        if veil.blocks(category) {
            return Err(Error::Blocked);
        }
        store.search(source_id, kind, Some(category), &tokens, limit, &veil)
    }

    /// Refuses a title that the restrictions leave out.
    fn check_open(&self, store: &Store, source_id: i64, kind: Kind, id: &str) -> Result<()> {
        if is_open(store, source_id, kind, id, &self.veil(store, source_id, kind)?)? {
            Ok(())
        } else {
            Err(Error::Blocked)
        }
    }

    /// The same for the titles of a list: what is left out of each part of each
    /// source is only worked out once.
    fn open_ones<'a>(&'a self, store: &'a Store) -> impl FnMut(i64, Kind, &str) -> Result<bool> + 'a {
        let mut veils = HashMap::new();
        move |source_id, kind, id| {
            let veil = match veils.entry((source_id, kind)) {
                Entry::Occupied(known) => known.into_mut(),
                Entry::Vacant(place) => place.insert(self.veil(store, source_id, kind)?),
            };
            is_open(store, source_id, kind, id, veil)
        }
    }

    /// A title of the catalogue, `None` when it is gone or left out by the
    /// restrictions.
    pub fn item(&self, source_id: i64, kind: Kind, id: &str) -> Result<Option<Item>> {
        let store = self.store();
        let veil = self.veil(&store, source_id, kind)?;
        if !store.is_visible(source_id, kind, id, &veil)? {
            return Ok(None);
        }
        Ok(store.item(source_id, kind, id)?.map(|(item, _)| item))
    }

    /// The same for a category, by its name.
    pub fn category_name(&self, source_id: i64, kind: Kind, id: &str) -> Result<Option<String>> {
        let store = self.store();
        if self.veil(&store, source_id, kind)?.blocks(id) {
            return Ok(None);
        }
        Ok(store.category_names(source_id, kind)?.into_iter().find(|(known, _)| known == id).map(|(_, name)| name))
    }

    /// Whether `movie_kept` or `series_kept` answers without asking the
    /// provider. A channel has no page to ask for.
    pub fn has_page(&self, source_id: i64, kind: Kind, id: &str) -> Result<bool> {
        let store = self.store();
        Ok(store.source(source_id)?.source.source_type == SourceType::M3u
            || match kind {
                Kind::Live => true,
                Kind::Movie => kept::<Movie>(&store, source_id, kind, id)?.is_some(),
                Kind::Series => kept::<Series>(&store, source_id, kind, id)?.is_some(),
            })
    }

    /// Asks the provider again for a page kept for too long. Whether it
    /// changed: a failure changes nothing, nor does a page being asked for or
    /// that just was.
    pub fn renew_page(&self, source_id: i64, kind: Kind, id: &str) -> Result<bool> {
        self.check_open(&self.store(), source_id, kind, id)?;
        let row = self.store().source(source_id)?;
        match kind {
            Kind::Live => Ok(false),
            Kind::Movie => self.renew(&row, kind, id, |client| client.movie(id)),
            Kind::Series => self.renew(&row, kind, id, |client| client.series(id)),
        }
    }

    fn renew<T: Serialize + DeserializeOwned + PartialEq>(
        &self,
        row: &SourceRow,
        kind: Kind,
        id: &str,
        fetch: impl FnOnce(&Xtream) -> Result<T>,
    ) -> Result<bool> {
        let old = match kept::<T>(&self.store(), row.source.id, kind, id)? {
            Some((page, at)) if row.source.source_type != SourceType::M3u && !is_recent(at) => page,
            _ => return Ok(false),
        };
        {
            let mut renewed = lock(&self.renewed);
            renewed.retain(|_, at| at.elapsed() < RENEWED_AFTER);
            match renewed.entry((row.source.id, kind, id.to_owned())) {
                Entry::Occupied(_) => return Ok(false),
                Entry::Vacant(place) => place.insert(Instant::now()),
            };
        }
        Ok(self.page(row, kind, id, false, fetch)?.0 != old)
    }

    pub fn movie(&self, source_id: i64, id: &str) -> Result<Movie> {
        self.movie_page(source_id, id, false)
    }

    /// The same, but a page once read is not asked for again, whatever its age:
    /// see `renew_page`.
    pub fn movie_kept(&self, source_id: i64, id: &str) -> Result<Movie> {
        self.movie_page(source_id, id, true)
    }

    fn movie_page(&self, source_id: i64, id: &str, any_age: bool) -> Result<Movie> {
        self.check_open(&self.store(), source_id, Kind::Movie, id)?;
        let row = self.store().source(source_id)?;
        let error = if row.source.source_type == SourceType::M3u {
            Error::NotFound
        } else {
            match self.page(&row, Kind::Movie, id, any_age, |client| client.movie(id)) {
                Ok((movie, _)) => return Ok(movie),
                Err(error @ (Error::Database(_) | Error::Vault(_))) => return Err(error),
                Err(error) => error,
            }
        };
        // Without a page of its own, what the catalogue says is enough to play it.
        let (item, extension) = self.store().item(source_id, Kind::Movie, id)?.ok_or(error)?;
        Ok(Movie {
            id: item.id,
            details: Details { name: item.name, poster: item.image, ..Default::default() },
            duration: 0,
            extension: extension.unwrap_or_else(|| "mp4".into()),
        })
    }

    pub fn series(&self, source_id: i64, id: &str) -> Result<Series> {
        Ok(self.series_page(source_id, id, false)?.0)
    }

    /// As `movie_kept`. An episode added since the page was read is missing.
    pub fn series_kept(&self, source_id: i64, id: &str) -> Result<Series> {
        Ok(self.series_page(source_id, id, true)?.0)
    }

    /// As `page` answers.
    fn series_page(&self, source_id: i64, id: &str, any_age: bool) -> Result<(Series, Option<Error>)> {
        self.check_open(&self.store(), source_id, Kind::Series, id)?;
        let row = self.store().source(source_id)?;
        self.page(&row, Kind::Series, id, any_age, |client| client.series(id))
    }

    /// A page from the database while it is recent, or at `any_age`, from the
    /// provider otherwise. When the provider fails, the old one again, with the error.
    fn page<T: Serialize + DeserializeOwned>(
        &self,
        row: &SourceRow,
        kind: Kind,
        id: &str,
        any_age: bool,
        fetch: impl FnOnce(&Xtream) -> Result<T>,
    ) -> Result<(T, Option<Error>)> {
        let source_id = row.source.id;
        let kept = kept::<T>(&self.store(), source_id, kind, id)?;
        let is_m3u = row.source.source_type == SourceType::M3u;
        let kept = match kept {
            Some((page, at)) if is_m3u || any_age || is_recent(at) => return Ok((page, None)),
            other => other.map(|(page, _)| page),
        };
        let Access::Xtream { server, username, password } = self.secret(row)?.access else {
            return Err(Error::NotFound);
        };
        match fetch(&self.xtream(&server, &username, &password)?) {
            Ok(page) => {
                if let Ok(json) = serde_json::to_string(&page) {
                    self.writer().set_details(source_id, kind, id, &json, now_ms() / 1000)?;
                }
                Ok((page, None))
            }
            Err(error) => match kept {
                Some(page) => Ok((page, Some(error))),
                None => Err(error),
            },
        }
    }

    /// A channel's current programme and the next ones. Empty for an M3U file.
    pub fn guide(&self, source_id: i64, channel_id: &str, limit: usize) -> Result<Vec<Programme>> {
        self.check_open(&self.store(), source_id, Kind::Live, channel_id)?;
        let row = self.store().source(source_id)?;
        match self.secret(&row)?.access {
            Access::Xtream { server, username, password } => {
                self.xtream(&server, &username, &password)?.guide(channel_id, limit)
            }
            Access::M3u { .. } => Ok(Vec::new()),
        }
    }

    /// The bytes of a poster or a logo. Kept nowhere: that is the caller's.
    /// `answered` is called once the host answers, whatever it says.
    pub fn image(&self, address: &str, answered: impl FnOnce()) -> Result<Vec<u8>> {
        self.http.image(address, answered)
    }

    /// The address to give the player.
    pub fn address(&self, source_id: i64, target: &Target) -> Result<SecretUrl> {
        self.address_in(source_id, target, None)
    }

    /// The address to give another player. A channel's is HLS, which a browser
    /// hands over, where raw MPEG-TS would download without end.
    pub fn link(&self, source_id: i64, target: &Target) -> Result<SecretUrl> {
        self.address_in(source_id, target, Some("m3u8"))
    }

    /// `live_format`, when given, wins over those the account announces.
    fn address_in(&self, source_id: i64, target: &Target, live_format: Option<&str>) -> Result<SecretUrl> {
        let (kind, listed, played) = match target {
            Target::Live { id } | Target::CatchUp { id, .. } => (Kind::Live, id, id),
            Target::Movie { id } => (Kind::Movie, id, id),
            Target::Episode { series_id, id } => (Kind::Series, series_id, id),
        };
        self.check_open(&self.store(), source_id, kind, listed)?;
        let row = self.store().source(source_id)?;
        let secret = self.secret(&row)?;
        match &secret.access {
            Access::M3u { .. } => {
                if matches!(target, Target::CatchUp { .. }) {
                    return Err(Error::NotFound);
                }
                let sealed = self.store().address(source_id, played)?.ok_or(Error::NotFound)?;
                Ok(SecretUrl::new(unseal(&cipher(&secret.key)?, played, sealed)?))
            }
            Access::Xtream { server, username, password } => {
                let extension = match target {
                    Target::Live { .. } | Target::CatchUp { .. } => None,
                    Target::Movie { id } => {
                        let listed = self.store().item(source_id, kind, id)?.and_then(|(_, extension)| extension);
                        Some(match listed {
                            Some(extension) => extension,
                            None => self.movie_kept(source_id, id)?.extension,
                        })
                    }
                    Target::Episode { series_id, id } => {
                        let extension = |series: Series| {
                            series.episodes().find(|(_, e)| e.id == *id).map(|(_, e)| e.extension.clone())
                        };
                        let known = extension(self.series_kept(source_id, series_id)?);
                        // Added since the page was read, maybe.
                        Some(match known {
                            Some(known) => known,
                            None => extension(self.series(source_id, series_id)?).ok_or(Error::NotFound)?,
                        })
                    }
                };
                let live_formats = live_format.map_or(row.live_formats, |format| vec![format.to_owned()]);
                self.xtream(server, username, password)?.address(target, extension.as_deref(), &live_formats)
            }
        }
    }

    // --------------------------------------------- favourites, watch later --

    pub fn set_favorite(&self, source_id: i64, kind: Kind, id: &str, on: bool) -> Result<Before> {
        self.set_saved(FAVORITES, source_id, kind, id, on)
    }

    pub fn favorites(&self) -> Result<Vec<Listed>> {
        self.saved(FAVORITES)
    }

    /// The latest favourites that the provider still has.
    pub fn favorites_available(&self, limit: usize) -> Result<Vec<Item>> {
        let store = self.store();
        let mut is_open = self.open_ones(&store);
        let mut kept = Vec::new();
        for (item, available, _) in store.saved(FAVORITES)? {
            if kept.len() == limit {
                break;
            }
            if available && is_open(item.source_id, item.kind, &item.id)? {
                kept.push(item);
            }
        }
        Ok(kept)
    }

    pub fn set_watch_later(&self, source_id: i64, kind: Kind, id: &str, on: bool) -> Result<Before> {
        self.set_saved(WATCH_LATER, source_id, kind, id, on)
    }

    pub fn watch_later(&self) -> Result<Vec<Listed>> {
        self.saved(WATCH_LATER)
    }

    fn set_saved(&self, list: i64, source_id: i64, kind: Kind, id: &str, on: bool) -> Result<Before> {
        let store = self.writer();
        let entry = store.saved(list)?.into_iter().find_map(|(item, _, saved_at)| {
            let same = (item.source_id, item.kind, item.id.as_str()) == (source_id, kind, id);
            same.then_some((item, saved_at))
        });
        if on {
            let (item, _) = store.item(source_id, kind, id)?.ok_or(Error::NotFound)?;
            store.save(list, &item, now_ms())?;
        } else {
            store.unsave(list, source_id, kind, id)?;
        }
        Ok(Before(Replaced::Saved { list, source_id, kind, id: id.to_owned(), entry }))
    }

    /// Takes back a change to a list or to what was watched.
    pub fn restore(&self, before: Before) -> Result<()> {
        let mut store = self.writer();
        match before.0 {
            Replaced::Saved { list, source_id, kind, id, entry } => {
                store.unsave(list, source_id, kind, &id)?;
                entry.map_or(Ok(()), |(item, saved_at)| store.save(list, &item, saved_at))
            }
            Replaced::Progress { source_id, series_id, ids, rows } => {
                for id in &ids {
                    store.forget_progress(source_id, &series_id, Some(id))?;
                }
                store.save_progress(&rows)
            }
        }
    }

    fn saved(&self, list: i64) -> Result<Vec<Listed>> {
        let store = self.store();
        let mut is_open = self.open_ones(&store);
        let mut kept = Vec::new();
        for (item, available, saved_at) in store.saved(list)? {
            if is_open(item.source_id, item.kind, &item.id)? {
                kept.push(Listed { item, available, saved_at: saved_at / 1000 });
            }
        }
        Ok(kept)
    }

    // ------------------------------------------------------------ progress --

    /// Where a film or an episode was left.
    pub fn resume(&self, source_id: i64, target: &Target) -> Result<Option<Resume>> {
        let (series, id) = match target {
            Target::Movie { id } => ("", id),
            Target::Episode { series_id, id } => (series_id.as_str(), id),
            _ => return Ok(None),
        };
        Ok(self.store().progress(source_id, series, Some(id))?.remove(id))
    }

    /// Every episode started or watched of a series, by id.
    pub fn series_progress(&self, source_id: i64, series_id: &str) -> Result<HashMap<String, Resume>> {
        self.store().progress(source_id, series_id, None)
    }

    /// The episode to offer when a series is opened.
    pub fn next_episode(&self, source_id: i64, series: &Series) -> Result<Option<(String, NextKind)>> {
        let progress = self.series_progress(source_id, &series.id)?;
        Ok(next_episode(series, &progress).map(|(id, kind)| (id.to_owned(), kind)))
    }

    /// Saves a position, in seconds. See `progress::Pace` for when. A channel
    /// has none: nothing happens.
    pub fn save_progress(&self, source_id: i64, target: &Target, position: f64, duration: f64) -> Result<()> {
        if !position.is_finite() || !duration.is_finite() || position < 0. || duration < 0. {
            return Ok(());
        }
        let duration = duration as i64;
        let position = if duration > 0 { (position as i64).min(duration) } else { position as i64 };
        let mut store = self.writer();
        let row = match target {
            Target::Live { .. } | Target::CatchUp { .. } => return Ok(()),
            Target::Movie { id } => {
                let item = store.item(source_id, Kind::Movie, id)?.ok_or(Error::NotFound)?.0;
                ProgressRow {
                    source_id,
                    series_id: String::new(),
                    item_id: item.id,
                    name: item.name,
                    label: String::new(),
                    image: item.image,
                    resume: resume_at(position, duration),
                }
            }
            Target::Episode { series_id, id } => {
                let series = kept_series(&store, source_id, series_id)?.ok_or(Error::NotFound)?;
                let label = label_of(&series, id).ok_or(Error::NotFound)?;
                let (name, image) = name_and_image(&store, source_id, &series)?;
                ProgressRow {
                    source_id,
                    series_id: series_id.clone(),
                    item_id: id.clone(),
                    name,
                    label,
                    image,
                    resume: resume_at(position, duration),
                }
            }
        };
        store.save_progress(&[row])
    }

    /// Marks episodes watched or not. Those that are not in the series are
    /// ignored.
    pub fn mark_episodes(&self, source_id: i64, series_id: &str, ids: &[&str], watched: bool) -> Result<Before> {
        let mut store = self.writer();
        let series = kept_series(&store, source_id, series_id)?.ok_or(Error::NotFound)?;
        let known = store.progress_rows(source_id, series_id, None)?;
        let (name, image) = name_and_image(&store, source_id, &series)?;
        let chosen: Vec<_> = series.episodes().filter(|(_, episode)| ids.contains(&episode.id.as_str())).collect();
        let (now, count) = (now_ms(), chosen.len() as i64);
        let rows: Vec<ProgressRow> = chosen
            .into_iter()
            .enumerate()
            .map(|(at, (season, episode))| {
                let duration = known.iter().find(|row| row.item_id == episode.id).map_or(0, |row| row.resume.duration);
                let duration = if duration > 0 { duration } else { episode.duration };
                // The latest decides what is offered next: the last one when
                // marking watched, the first when starting again.
                let age = if watched { count - 1 - at as i64 } else { at as i64 };
                ProgressRow {
                    source_id,
                    series_id: series_id.to_owned(),
                    item_id: episode.id.clone(),
                    name: name.clone(),
                    label: episode_label(season.number, episode.number),
                    image: image.clone(),
                    resume: Resume {
                        position: if watched { duration } else { 0 },
                        duration,
                        completed: watched,
                        updated_at: now - age,
                    },
                }
            })
            .collect();
        store.save_progress(&rows)?;
        let ids: Vec<String> = rows.into_iter().map(|row| row.item_id).collect();
        let rows = known.into_iter().filter(|row| ids.contains(&row.item_id)).collect();
        Ok(Before(Replaced::Progress { source_id, series_id: series_id.to_owned(), ids, rows }))
    }

    /// Unfinished films, and each series at the episode to watch, latest
    /// first. After a finished episode this is the next one, which may need
    /// the provider: call it off the interface's thread.
    pub fn continue_watching(&self, limit: usize) -> Result<Vec<Continue>> {
        self.started(limit, true)
    }

    /// The same from the database alone, for an answer that waits for no
    /// provider. An episode added since the series was last read is missing.
    pub fn continue_watching_kept(&self, limit: usize) -> Result<Vec<Continue>> {
        self.started(limit, false)
    }

    fn started(&self, limit: usize, ask_providers: bool) -> Result<Vec<Continue>> {
        // The database is not held while a provider is asked.
        let recent = {
            let store = self.store();
            let mut is_open = self.open_ones(&store);
            let mut open = Vec::new();
            let mut unfinished = 0;
            for row in store.recent()? {
                // A finished episode may have none after it. These always count.
                if unfinished == limit {
                    break;
                }
                let (kind, id) = title_of(&row);
                if is_open(row.source_id, kind, id)? {
                    unfinished += usize::from(!row.resume.completed);
                    open.push(row);
                }
            }
            open
        };
        let mut unreachable = HashSet::new();
        let mut entries = Vec::new();
        for row in recent {
            if entries.len() == limit {
                break;
            }
            let (kind, id) = title_of(&row);
            let id = id.to_owned();
            let entry = |episode, position, duration| Continue {
                source_id: row.source_id,
                kind,
                id: id.clone(),
                name: row.name.clone(),
                image: row.image.clone(),
                episode,
                position,
                duration,
            };
            if kind == Kind::Movie {
                entries.push(entry(None, row.resume.position, row.resume.duration));
                continue;
            }
            if !row.resume.completed {
                let episode = Some((row.item_id.clone(), row.label.clone()));
                entries.push(entry(episode, row.resume.position, row.resume.duration));
                continue;
            }
            // One provider that does not answer must not be waited for twice.
            let series = if !ask_providers || unreachable.contains(&row.source_id) {
                kept_series(&self.store(), row.source_id, &id)?
            } else {
                let (series, error) = match self.series_page(row.source_id, &id, false) {
                    Ok((series, error)) => (Some(series), error),
                    Err(Error::Database(error)) => return Err(error.into()),
                    Err(error) => (None, Some(error)),
                };
                if matches!(error, Some(Error::Unreachable | Error::Timeout)) {
                    unreachable.insert(row.source_id);
                }
                series
            };
            let Some(series) = series else { continue };
            let progress = self.series_progress(row.source_id, &id)?;
            let Some((next, NextKind::Next | NextKind::Resume)) = next_episode(&series, &progress) else { continue };
            let Some(label) = label_of(&series, next) else { continue };
            let known = progress.get(next);
            let listed = series.episodes().find(|(_, episode)| episode.id == next).map_or(0, |(_, e)| e.duration);
            entries.push(entry(
                Some((next.to_owned(), label)),
                known.map_or(0, |entry| entry.position),
                known.map(|entry| entry.duration).filter(|duration| *duration > 0).unwrap_or(listed),
            ));
        }
        Ok(entries)
    }

    /// Remembers that a channel was watched just now.
    pub fn channel_watched(&self, source_id: i64, id: &str) -> Result<()> {
        self.writer().save_channel(source_id, id, now_ms())
    }

    /// The channels last watched, from every source, latest first.
    pub fn recent_channels(&self, limit: usize) -> Result<Vec<Item>> {
        let store = self.store();
        let mut is_open = self.open_ones(&store);
        let mut open = Vec::new();
        for item in store.watched_channels()? {
            if open.len() == limit {
                break;
            }
            if is_open(item.source_id, Kind::Live, &item.id)? {
                open.push(item);
            }
        }
        Ok(open)
    }

    /// What the providers added last, from every source, latest first. Those
    /// that give no date have nothing here.
    pub fn recently_added(&self, kind: Kind, limit: usize) -> Result<Vec<Item>> {
        let mut all = Vec::new();
        for source in self.sources()? {
            let store = self.store();
            all.extend(store.latest(source.id, kind, limit as u64, &self.veil(&store, source.id, kind)?)?);
        }
        all.sort_by_key(|item| std::cmp::Reverse(item.added));
        all.truncate(limit);
        Ok(all)
    }

    /// Takes a title off "continue watching": a film loses its position, a
    /// series the progress of all its episodes.
    pub fn forget_progress(&self, source_id: i64, kind: Kind, id: &str) -> Result<Before> {
        let (series_id, item_id) = match kind {
            Kind::Series => (id, None),
            Kind::Movie => ("", Some(id)),
            // A channel has no progress, and no film an empty id.
            Kind::Live => ("", Some("")),
        };
        let store = self.writer();
        let rows = store.progress_rows(source_id, series_id, item_id)?;
        store.forget_progress(source_id, series_id, item_id)?;
        let ids = rows.iter().map(|row| row.item_id.clone()).collect();
        Ok(Before(Replaced::Progress { source_id, series_id: series_id.to_owned(), ids, rows }))
    }

    // ------------------------------------------------------------ settings --

    pub fn settings(&self) -> Result<Settings> {
        read_settings(&self.store())
    }

    /// The adult lock stays as it is: `lock_adult` and `unlock_adult` change it.
    pub fn update_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        self.change_settings(|settings| {
            let locked = settings.adult_lock;
            change(settings);
            settings.adult_lock = locked;
        })
    }

    /// Leaves out what is for adults, until `code`, of 4 digits, is given.
    pub fn lock_adult(&self, code: &str) -> Result<Settings> {
        let code = code.trim();
        if code.len() != 4 || !code.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(Error::InvalidCode);
        }
        self.vault.set(ADULT_CODE, code.as_bytes())?;
        self.change_settings(|settings| settings.adult_lock = true)
    }

    /// Whether the lock asks for a code. One put before there were codes does
    /// not.
    pub fn adult_lock_has_code(&self) -> Result<bool> {
        Ok(self.vault.get(ADULT_CODE)?.is_some())
    }

    /// `answer` is the code or, when it is forgotten, what only the owner of the
    /// account knows: the password of one of the sources, or the whole address
    /// of an M3U file.
    pub fn unlock_adult(&self, answer: &str) -> Result<Settings> {
        let answer = answer.trim();
        if let Some(code) = self.vault.get(ADULT_CODE)?
            && code != answer.as_bytes()
            && !self.is_account_secret(answer)?
        {
            return Err(Error::WrongCode);
        }
        let settings = self.change_settings(|settings| settings.adult_lock = false)?;
        // The next lock has its own.
        self.vault.remove(ADULT_CODE)?;
        Ok(settings)
    }

    fn is_account_secret(&self, answer: &str) -> Result<bool> {
        let sources = self.store().sources()?;
        Ok(sources.iter().filter_map(|row| self.secret(row).ok()).any(|secret| match secret.access {
            Access::Xtream { password, .. } => password == answer,
            Access::M3u { url } => {
                let account = Url::parse(&url).ok().and_then(|url| m3u::account_in(&url));
                url == answer || account.is_some_and(|account| account.password == answer)
            }
        }))
    }

    fn change_settings(&self, change: impl FnOnce(&mut Settings)) -> Result<Settings> {
        let store = self.writer();
        let mut settings = read_settings(&store)?;
        change(&mut settings);
        settings.volume = if settings.volume.is_finite() { settings.volume.clamp(0., 100.) } else { 100. };
        if let Ok(json) = serde_json::to_string(&settings) {
            store.set_settings(&json)?;
        }
        Ok(settings)
    }
}

/// The film, or the series of the episode.
fn title_of(row: &ProgressRow) -> (Kind, &str) {
    if row.series_id.is_empty() { (Kind::Movie, &row.item_id) } else { (Kind::Series, &row.series_id) }
}

/// Whether the restrictions let a title through. One that is not in the
/// catalogue is out under the adult lock: nothing says it is not for adults.
fn is_open(store: &Store, source_id: i64, kind: Kind, id: &str, veil: &Veil) -> Result<bool> {
    if !veil.restricts() {
        return Ok(true);
    }
    if store.lists(source_id, kind, id)? { store.passes(source_id, kind, id, veil) } else { Ok(!veil.locked) }
}

fn read_settings(store: &Store) -> Result<Settings> {
    Ok(store.settings()?.and_then(|json| serde_json::from_str(&json).ok()).unwrap_or_default())
}

/// Why the provider gives this account nothing, if it is the account's fault.
fn ended(account: &Account) -> Option<Error> {
    match subscription(account, now_ms() / 1000) {
        Subscription::Expired => Some(Error::Expired),
        Subscription::Blocked => Some(Error::AccountBlocked),
        Subscription::Active | Subscription::EndsIn(_) => None,
    }
}

fn resume_at(position: i64, duration: i64) -> Resume {
    Resume { position, duration, completed: is_completed(position, duration), updated_at: now_ms() }
}

/// A page already in the database, however old, and when it was fetched.
fn kept<T: DeserializeOwned>(store: &Store, source_id: i64, kind: Kind, id: &str) -> Result<Option<(T, i64)>> {
    let row = store.details(source_id, kind, id)?;
    Ok(row.and_then(|(json, at)| Some((serde_json::from_str(&json).ok()?, at))))
}

fn kept_series(store: &Store, source_id: i64, id: &str) -> Result<Option<Series>> {
    Ok(kept(store, source_id, Kind::Series, id)?.map(|(series, _)| series))
}

fn label_of(series: &Series, episode_id: &str) -> Option<String> {
    let (season, episode) = series.episodes().find(|(_, episode)| episode.id == episode_id)?;
    Some(episode_label(season.number, episode.number))
}

/// As the catalogue lists it, which is what the user knows it by.
fn name_and_image(store: &Store, source_id: i64, series: &Series) -> Result<(String, Option<String>)> {
    Ok(match store.item(source_id, Kind::Series, &series.id)? {
        Some((item, _)) => (item.name, item.image.or_else(|| series.details.poster.clone())),
        None => (series.details.name.clone(), series.details.poster.clone()),
    })
}

// ------------------------------------------------------------- encryption --

fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).map_err(|_| Error::Vault("no randomness available".into()))?;
    Ok(bytes)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn cipher(key: &str) -> Result<LessSafeKey> {
    let bad = || Error::Vault("unreadable key".into());
    let key = BASE64.decode(key).map_err(|_| bad())?;
    Ok(LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &key).map_err(|_| bad())?))
}

/// A random nonce, then the encrypted address, tied to its item.
fn seal(key: &LessSafeKey, item_id: &str, address: &str) -> Result<Vec<u8>> {
    let nonce = random::<NONCE_LEN>()?;
    let mut data = address.as_bytes().to_vec();
    key.seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(item_id), &mut data)
        .map_err(|_| Error::Vault("unable to encrypt".into()))?;
    Ok([&nonce[..], &data].concat())
}

fn unseal(key: &LessSafeKey, item_id: &str, mut sealed: Vec<u8>) -> Result<String> {
    // The key changed or the row was altered: a new synchronisation fixes both.
    let bad = || Error::Vault("unreadable address, refresh the catalog".into());
    if sealed.len() < NONCE_LEN {
        return Err(bad());
    }
    let mut data = sealed.split_off(NONCE_LEN);
    let nonce = Nonce::try_assume_unique_for_key(&sealed).map_err(|_| bad())?;
    let plain = key.open_in_place(nonce, Aad::from(item_id), &mut data).map_err(|_| bad())?;
    String::from_utf8(plain.to_vec()).map_err(|_| bad())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_only_opens_with_its_key_and_its_item() {
        let key = |byte| cipher(&BASE64.encode([byte; 32])).unwrap();
        let sealed = seal(&key(1), "a", "http://h/user/pass/1.ts").unwrap();
        assert!(!sealed.windows(4).any(|part| part == b"pass"));
        assert_ne!(sealed, seal(&key(1), "a", "http://h/user/pass/1.ts").unwrap());
        assert_eq!(unseal(&key(1), "a", sealed.clone()).unwrap(), "http://h/user/pass/1.ts");
        assert!(unseal(&key(1), "b", sealed.clone()).is_err());
        assert!(unseal(&key(2), "a", sealed).is_err());
        assert!(unseal(&key(1), "a", vec![1, 2]).is_err());
    }
}
