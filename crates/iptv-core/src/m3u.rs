//! M3U files: one list where channels, films and episodes are told apart by
//! their attributes, their group, their address and their title.
use crate::{
    Error, Result,
    catalog::{Catalog, NAME_MAX, Row, safe_image},
    http::{Http, refused, web_address},
    loading::{Meter, Progress, Step},
    model::{Details, Episode, Kind, Season, Series},
    text::clip,
    xtream::{normalize_server, season_name, valid_extension},
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use url::Url;

const MAX_BYTES: u64 = 128 * 1024 * 1024;
const MAX_ENTRIES: usize = 400_000;
const MAX_LINE: usize = 100_000;
const MAX_ADDRESS: usize = 4096;
const DEFAULT_GROUP: &str = "Uncategorized";

const FILM_EXTENSIONS: [&str; 10] = ["mp4", "mkv", "avi", "mov", "m4v", "webm", "wmv", "flv", "mpg", "mpeg"];
/// "vod" is apart: it never names channels.
const FILM_WORDS: [&str; 5] = ["movie", "movies", "film", "films", "cinema"];
const SERIES_WORDS: [&str; 5] = ["series", "show", "shows", "episode", "episodes"];

/// The provider's own status for "use the Xtream API instead of this file".
const USE_XTREAM: u16 = 884;

/// The Xtream account inside a `get.php` address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub server: String,
    pub username: String,
    pub password: String,
}

pub enum Fetched {
    Catalog(Box<Catalog>),
    /// The provider asks for the Xtream API, and the address allows it.
    UseXtream(Account),
}

pub fn parse_address(input: &str) -> Result<Url> {
    let input = input.trim();
    if input.len() > MAX_ADDRESS || input.chars().any(char::is_whitespace) {
        return Err(Error::InvalidAddress);
    }
    web_address(input)
}

/// `http://host/folder/get.php?username=…&password=…` names an Xtream account.
pub fn account_in(address: &Url) -> Option<Account> {
    let path = address.path().trim_end_matches('/');
    if !path.get(path.len().checked_sub(8)?..)?.eq_ignore_ascii_case("/get.php") {
        return None;
    }
    let value = |name: &str| {
        let value = address.query_pairs().find(|(key, _)| key == name)?.1.trim().to_owned();
        (!value.is_empty() && value.len() <= 256 && !value.contains(['\r', '\n'])).then_some(value)
    };
    let mut folder = address.clone();
    folder.set_path(&path[..path.len() - 8]);
    let server = normalize_server(folder.as_str()).ok()?;
    Some(Account {
        server: server.as_str().trim_end_matches('/').to_owned(),
        username: value("username")?,
        password: value("password")?,
    })
}

/// Reads the file as it arrives.
pub fn fetch(http: &Http, address: &Url, meter: &mut Meter) -> Result<Fetched> {
    let body = http.get(address, true)?;
    match body.status {
        200..=299 => {
            let account = account_in(address);
            let mut reader = Reader::new(account.as_ref());
            body.lines(MAX_BYTES, |line| {
                reader.read(line)?;
                meter.tick(|| reader.progress())
            })?;
            Ok(Fetched::Catalog(Box::new(reader.finish()?)))
        }
        USE_XTREAM => account_in(address).map(Fetched::UseXtream).ok_or(Error::PlaylistRefused),
        status => Err(refused(status)),
    }
}

/// What the lines read so far say. The credentials the file's own address
/// holds are kept out of ids and pictures.
#[derive(Default)]
struct Reader<'a> {
    secrets: Vec<&'a str>,
    password: Vec<&'a str>,
    catalog: Catalog,
    ids: HashMap<String, usize>,
    shows: Vec<Show>,
    show_index: HashMap<String, usize>,
    category_ids: HashMap<(Kind, String), String>,
    group_line: Option<String>,
    pending: Option<Entry>,
    count: usize,
}

impl<'a> Reader<'a> {
    fn new(account: Option<&'a Account>) -> Self {
        Self {
            secrets: account.iter().flat_map(|a| [a.username.as_str(), a.password.as_str()]).collect(),
            password: account.iter().map(|a| a.password.as_str()).collect(),
            ..Default::default()
        }
    }

    fn progress(&self) -> Progress {
        // The series join the catalogue at the end, with all their episodes.
        Progress { series: self.shows.len(), ..Progress::of(Step::File, &self.catalog) }
    }

    /// One line, or several when the file ends them its own way.
    fn read(&mut self, text: &str) -> Result<()> {
        for line in text.trim_start_matches('\u{feff}').split(['\n', '\r']) {
            if line.len() > MAX_LINE {
                self.pending = None;
                continue;
            }
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            if let Some(group) = strip_prefix_ignore_case(line, "#EXTGRP:") {
                self.group_line = Some(group.trim().to_owned()).filter(|group| !group.is_empty());
                continue;
            }
            if line.starts_with('#') {
                if let Some(entry) = parse_extinf(line) {
                    self.pending = Some(entry);
                }
                continue;
            }
            let Some(entry) = self.pending.take() else { continue };
            let Ok(address) = web_address(line) else { continue };
            self.count += 1;
            if self.count > MAX_ENTRIES {
                return Err(Error::TooLarge);
            }

            let group = entry.attribute("group-title").or(self.group_line.as_deref()).unwrap_or(DEFAULT_GROUP);
            let group = collapse_spaces(group);
            let title =
                if entry.title.is_empty() { entry.attribute("tvg-name").unwrap_or("Untitled") } else { &entry.title };
            let class = classify(title, &group, &address, entry.attribute("tvg-type").or(entry.attribute("type")));
            let kind = class.kind();
            let category = self
                .category_ids
                .entry((kind, group.clone()))
                .or_insert_with(|| {
                    let id = category_id(kind, &group);
                    self.catalog.listing_mut(kind).add_category(&id, &group);
                    id
                })
                .clone();
            let image = entry.attribute("tvg-logo").and_then(|logo| safe_image(logo, &self.password));
            let id = {
                let base = item_id(&address, &self.secrets);
                let seen = self.ids.entry(base.clone()).or_default();
                *seen += 1;
                // A base id is "i" and hex digits: the suffix cannot make another one.
                if *seen == 1 { base } else { format!("{base}x{seen}") }
            };

            match class {
                Class::Live | Class::Movie => {
                    let live = kind == Kind::Live;
                    self.catalog.listing_mut(kind).add(Row {
                        id,
                        name: title.to_owned(),
                        categories: vec![category],
                        image,
                        number: entry
                            .attribute("tvg-chno")
                            .and_then(|n| n.parse().ok())
                            .filter(|n| live && (1..=1_000_000).contains(n)),
                        extension: (!live).then(|| extension(&address)),
                        address: Some(address.into()),
                        ..Default::default()
                    });
                }
                Class::Episode { show, season, number, title } => {
                    let name = clip(&show, NAME_MAX);
                    let show_id = show_id(&name);
                    let index = *self.show_index.entry(show_id.clone()).or_insert_with(|| {
                        self.shows.push(Show { id: show_id, name, ..Default::default() });
                        self.shows.len() - 1
                    });
                    let show = &mut self.shows[index];
                    if show.poster.is_none() {
                        show.poster.clone_from(&image);
                    }
                    if !show.categories.contains(&category) {
                        show.categories.push(category);
                    }
                    let season = season.unwrap_or(1);
                    let episodes = match show.seasons.iter_mut().find(|(number, _)| *number == season) {
                        Some((_, episodes)) => episodes,
                        None => {
                            show.seasons.push((season, Vec::new()));
                            &mut show.seasons.last_mut().expect("just added").1
                        }
                    };
                    let number = number.unwrap_or(episodes.len() as i64 + 1);
                    let title = clip(&title, NAME_MAX);
                    episodes.push(Episode {
                        id: id.clone(),
                        number,
                        title: if title.is_empty() { format!("Episode {number}") } else { title },
                        image,
                        extension: extension(&address),
                        ..Default::default()
                    });
                    self.catalog.episode_addresses.push((id, address.into()));
                }
            }
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Catalog> {
        if self.count == 0 {
            return Err(Error::InvalidPlaylist);
        }
        for show in self.shows {
            self.catalog.series.add(Row {
                id: show.id.clone(),
                name: show.name.clone(),
                categories: show.categories.clone(),
                image: show.poster.clone(),
                ..Default::default()
            });
            self.catalog.shows.push(show.finish());
        }
        Ok(self.catalog)
    }
}

#[derive(Default)]
struct Show {
    id: String,
    name: String,
    poster: Option<String>,
    categories: Vec<String>,
    seasons: Vec<(i64, Vec<Episode>)>,
}

impl Show {
    fn finish(self) -> Series {
        let mut seasons: Vec<Season> = self
            .seasons
            .into_iter()
            .map(|(number, mut episodes)| {
                episodes.sort_by(|a, b| (a.number, &a.title).cmp(&(b.number, &b.title)));
                Season { number, name: season_name(number), overview: String::new(), cover: None, episodes }
            })
            .collect();
        seasons.sort_by_key(|season| (season.number == 0, season.number));
        Series { id: self.id, details: Details { name: self.name, poster: self.poster, ..Default::default() }, seasons }
    }
}

// --------------------------------------------------------------------- ids --

fn hash(text: &str, length: usize) -> String {
    let digest = Sha256::digest(text.as_bytes());
    let mut out: String = digest.iter().map(|byte| format!("{byte:02x}")).collect();
    out.truncate(length);
    out
}

/// The same group gives three categories when it holds three kinds.
fn category_id(kind: Kind, group: &str) -> String {
    let (letter, word) = match kind {
        Kind::Live => ('l', "live"),
        Kind::Movie => ('m', "movie"),
        Kind::Series => ('s', "series"),
    };
    format!("m3u{letter}{}", hash(&format!("{word}\n{}", group.to_lowercase()), 20))
}

fn show_id(name: &str) -> String {
    format!("s{}", hash(&format!("show\n{}", collapse_spaces(name).to_lowercase()), 24))
}

/// Stable for as long as the provider keeps the address, whatever the order of
/// its parameters, and through a change of password: favourites and progress
/// hang on it.
fn item_id(address: &Url, secrets: &[&str]) -> String {
    let segments: Vec<&str> = address.path().split('/').filter(|part| !secrets.contains(part)).collect();
    let mut query: Vec<(String, String)> = address
        .query_pairs()
        .filter(|(_, value)| !secrets.contains(&value.as_ref()))
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect();
    query.sort();
    let origin = address.origin().ascii_serialization();
    format!("i{}", hash(&format!("{origin}{}\n{query:?}", segments.join("/")), 24))
}

// ----------------------------------------------------------- the file format --

struct Entry {
    attributes: Vec<(String, String)>,
    title: String,
}

impl Entry {
    fn attribute(&self, name: &str) -> Option<&str> {
        self.attributes
            .iter()
            .rev()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
            .filter(|v| !v.is_empty())
    }
}

fn strip_prefix_ignore_case<'a>(line: &'a str, prefix: &str) -> Option<&'a str> {
    let start = line.get(..prefix.len())?;
    start.eq_ignore_ascii_case(prefix).then(|| &line[prefix.len()..])
}

/// `#EXTINF:-1 key="value" key2=value,Title`
fn parse_extinf(line: &str) -> Option<Entry> {
    let rest = strip_prefix_ignore_case(line, "#EXTINF:")?;
    let rest = rest[rest.find(|c: char| c.is_whitespace() || c == ',').unwrap_or(rest.len())..].trim();
    let mut quote = None;
    let mut split = None;
    for (at, letter) in rest.char_indices() {
        match (quote, letter) {
            (Some(open), _) if letter == open => quote = None,
            (Some(_), _) => {}
            (None, '"' | '\'') => quote = Some(letter),
            (None, ',') => {
                split = Some(at);
                break;
            }
            _ => {}
        }
    }
    // A quote never closed hides the comma: the title is what follows the last.
    let split = split.or_else(|| rest.rfind(','));
    let (attributes, title) = split.map_or((rest, ""), |at| (&rest[..at], rest[at + 1..].trim()));
    Some(Entry { attributes: parse_attributes(attributes), title: title.to_owned() })
}

fn parse_attributes(mut text: &str) -> Vec<(String, String)> {
    let mut attributes = Vec::new();
    while let Some(equals) = text.find('=') {
        let before = text[..equals].trim_end();
        let start = before.rfind(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'));
        let key = &before[start.map_or(0, |at| at + before[at..].chars().next().map_or(1, char::len_utf8))..];
        let after = text[equals + 1..].trim_start();
        let (value, rest) = match after.chars().next() {
            Some(quote @ ('"' | '\'')) => {
                let inner = &after[1..];
                match inner.find(quote) {
                    Some(end) => (&inner[..end], &inner[end + 1..]),
                    None => (inner, ""),
                }
            }
            _ => {
                after.split_at(after.find(|c: char| c.is_whitespace() || c == '"' || c == '\'').unwrap_or(after.len()))
            }
        };
        if !key.is_empty() && value.len() <= MAX_ADDRESS {
            attributes.push((key.to_ascii_lowercase(), value.trim().to_owned()));
        }
        text = rest;
    }
    attributes
}

fn collapse_spaces(text: &str) -> String {
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if text.is_empty() { DEFAULT_GROUP.to_owned() } else { text }
}

fn extension(address: &Url) -> String {
    let name = address.path().rsplit('/').next().unwrap_or_default();
    match name.rsplit_once('.') {
        Some((_, extension)) if valid_extension(extension) => extension.to_ascii_lowercase(),
        _ => "mp4".into(),
    }
}

// ----------------------------------------------------------- classification --

#[derive(Debug, PartialEq)]
enum Class {
    Live,
    Movie,
    Episode { show: String, season: Option<i64>, number: Option<i64>, title: String },
}

impl Class {
    fn kind(&self) -> Kind {
        match self {
            Class::Live => Kind::Live,
            Class::Movie => Kind::Movie,
            Class::Episode { .. } => Kind::Series,
        }
    }
}

fn classify(title: &str, group: &str, address: &Url, said: Option<&str>) -> Class {
    let said = match said.unwrap_or_default().trim().to_ascii_lowercase().as_str() {
        "movie" | "vod" | "film" => Some(Kind::Movie),
        "series" | "show" | "episode" => Some(Kind::Series),
        "live" | "channel" | "tv" => Some(Kind::Live),
        _ => None,
    };
    let path = address.path().to_lowercase();
    // The words of a group also name channels, "FR | CINEMA": they only count
    // for an address that is not one of a channel.
    let channel = said == Some(Kind::Live) || is_live_path(&path);
    let films = has_word(group, &["vod"]) || (!channel && has_word(group, &FILM_WORDS));
    let series = !channel && has_word(group, &SERIES_WORDS);
    let alone = || Class::Episode { show: title.to_owned(), season: None, number: None, title: String::new() };

    if let Some(episode) = parse_episode(title) {
        return episode;
    }
    if said == Some(Kind::Series) || path.contains("/series/") {
        return alone();
    }
    if said == Some(Kind::Live) {
        return Class::Live;
    }
    if said == Some(Kind::Movie)
        || path.contains("/movie/")
        || path.contains("/vod/")
        || (films && !series)
        || FILM_EXTENSIONS.iter().any(|known| path.ends_with(&format!(".{known}")))
    {
        return Class::Movie;
    }
    if series && !films { alone() } else { Class::Live }
}

/// `/live/…`, a stream without an end, or `/user/password/123`, which is how
/// Xtream panels write their channels, and theirs alone.
fn is_live_path(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or_default();
    path.contains("/live/")
        || path.ends_with(".ts")
        || path.ends_with(".m3u8")
        || (!name.is_empty() && name.bytes().all(|byte| byte.is_ascii_digit()))
}

fn has_word(text: &str, words: &[&str]) -> bool {
    text.to_lowercase().split(|c: char| !c.is_ascii_lowercase()).any(|word| words.contains(&word))
}

/// Season, episode, and the length of the code.
type EpisodeCode = Option<(i64, i64, usize)>;

/// `Show S01E02 - Title`, `Show 1x02 Title`.
fn parse_episode(title: &str) -> Option<Class> {
    let bytes = title.as_bytes();
    let starts = |at: usize| at == 0 || matches!(bytes[at - 1], b' ' | b'\t' | b'.' | b'_' | b'(' | b'|' | b'-');
    let find = |read: fn(&[u8]) -> EpisodeCode| {
        (0..bytes.len()).filter(|at| starts(*at)).find_map(|at| read(&bytes[at..]).map(|found| (at, found)))
    };
    let (at, (season, number, length)) = find(season_and_episode).or_else(|| find(season_x_episode))?;
    let show = trim_name(&title[..at]);
    if show.is_empty() {
        return None;
    }
    Some(Class::Episode {
        show,
        season: Some(season),
        number: Some(number),
        title: trim_name(title[at + length..].trim_start_matches(')')),
    })
}

/// Reads `least` to `most` digits, not followed by another one.
fn digits(text: &[u8], least: usize, most: usize) -> Option<(i64, &[u8])> {
    let length = text.iter().take_while(|byte| byte.is_ascii_digit()).count();
    let value = std::str::from_utf8(&text[..length]).ok()?.parse().ok()?;
    (least..=most).contains(&length).then_some((value, &text[length..]))
}

fn ends_word(rest: &[u8]) -> bool {
    !rest.first().is_some_and(|byte| byte.is_ascii_alphanumeric() || *byte == b'_')
}

fn season_and_episode(text: &[u8]) -> EpisodeCode {
    let rest = text.strip_prefix(b"S").or_else(|| text.strip_prefix(b"s"))?;
    let (season, rest) = digits(rest, 1, 3)?;
    let skip = rest.iter().take_while(|byte| matches!(byte, b' ' | b'\t' | b'.' | b'_' | b'-')).count();
    let rest = &rest[skip..];
    let rest = rest.strip_prefix(b"E").or_else(|| rest.strip_prefix(b"e"))?;
    let (episode, rest) = digits(rest, 1, 4)?;
    ends_word(rest).then_some((season, episode, text.len() - rest.len()))
}

fn season_x_episode(text: &[u8]) -> EpisodeCode {
    let (season, rest) = digits(text, 1, 2)?;
    let rest = rest.strip_prefix(b"x").or_else(|| rest.strip_prefix(b"X"))?;
    let (episode, rest) = digits(rest, 2, 4)?;
    ends_word(rest).then_some((season, episode, text.len() - rest.len()))
}

fn trim_name(text: &str) -> String {
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '.' | '_' | ':' | '|' | '-' | '('));
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"#EXTM3U
#EXTINF:-1 tvg-id="news.1" tvg-logo="https://cdn.example/news.png" group-title="News",World News
http://cdn.example/live/news.ts
#EXTINF:-1 group-title="News",Local News
https://user:secret@cdn.example/live/local.m3u8
#EXTINF:-1 group-title="Action Movies",Die Hard
http://cdn.example/vod/die-hard.mkv
#EXTINF:-1 tvg-type="movie" group-title="Action Movies",Heat
http://cdn.example/files/heat
#EXTINF:-1 group-title="Drama",The Office S01E01 - Pilot
http://cdn.example/series/office-s01e01.mp4
#EXTINF:-1 group-title="Drama",The Office S02E01
http://cdn.example/series/office-s02e01.mp4
#EXTINF:-1 group-title="Drama",The Office S01E02
http://cdn.example/series/office-s01e02.mp4
#EXTINF:-1 group-title="Kids",Cartoon 1x02
http://cdn.example/series/cartoon.mp4
#EXTINF:-1 group-title="Broken",Skip me
file:///etc/passwd
not a url
"#;

    fn parse(text: &str, source: &Url) -> Result<Catalog> {
        let account = account_in(source);
        let mut reader = Reader::new(account.as_ref());
        text.split_inclusive('\n').try_for_each(|line| reader.read(line))?;
        reader.finish()
    }

    fn source() -> Url {
        Url::parse("http://list.example/get.php?username=alice&password=s3cret").unwrap()
    }

    #[test]
    fn channels_films_and_series_are_told_apart() {
        let catalog = parse(SAMPLE, &source()).unwrap();
        let names = |kind| catalog.listing(kind).rows.iter().map(|row| row.name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(Kind::Live), ["World News", "Local News"]);
        assert_eq!(names(Kind::Movie), ["Die Hard", "Heat"]);
        assert_eq!(names(Kind::Series), ["The Office", "Cartoon"]);
        assert_eq!(catalog.live.categories.len(), 1);
        assert_eq!(catalog.live.rows[0].image.as_deref(), Some("https://cdn.example/news.png"));
        assert_eq!(catalog.movies.rows[0].extension.as_deref(), Some("mkv"));

        let office = &catalog.shows[0];
        let order: Vec<_> = office.episodes().map(|(s, e)| (s.number, e.number, e.title.as_str())).collect();
        assert_eq!(order, [(1, 1, "Pilot"), (1, 2, "Episode 2"), (2, 1, "Episode 1")]);
        assert_eq!(catalog.shows[1].seasons[0].episodes[0].number, 2);
        assert_eq!(catalog.episode_addresses.len(), 4);
        assert!(catalog.live.rows.iter().all(|row| row.address.as_deref().unwrap().starts_with("http")));
    }

    #[test]
    fn a_file_without_entries_is_refused() {
        for text in ["", "<html>", "#EXTM3U\n", "#EXTM3U\n#EXTINF:-1,A\nfile:///x"] {
            assert!(matches!(parse(text, &source()), Err(Error::InvalidPlaylist)), "{text}");
        }
    }

    #[test]
    fn category_ids_depend_on_the_kind_and_not_on_the_case() {
        assert_eq!(category_id(Kind::Live, "News"), category_id(Kind::Live, "news"));
        assert_ne!(category_id(Kind::Live, "News"), category_id(Kind::Movie, "News"));
        assert_eq!(category_id(Kind::Live, "News").len(), 24);
    }

    #[test]
    fn a_repeated_address_gives_unique_ids() {
        let text = "#EXTINF:-1 group-title=\"News\",== SPORTS ==\nhttp://cdn.example/dummy.ts\n".repeat(1500);
        let catalog = parse(&text, &source()).unwrap();
        assert_eq!(catalog.live.rows.len(), 1500);
        assert_eq!(catalog.live.rows[1].id, format!("{}x2", catalog.live.rows[0].id));
    }

    #[test]
    fn ids_survive_a_new_password_and_never_show_the_old_one() {
        let id = |address: &str, secrets: &[&str]| item_id(&Url::parse(address).unwrap(), secrets);
        assert_eq!(
            id("http://h/live/alice/old/5.ts", &["alice", "old"]),
            id("http://h/live/alice/new/5.ts", &["alice", "new"])
        );
        assert_eq!(id("http://h/a.mp4?b=2&a=1", &[]), id("http://u:p@h/a.mp4?a=1&b=2", &[]));
        assert_ne!(id("http://h/a.mp4?token=1", &[]), id("http://h/a.mp4?token=2", &[]));
    }

    #[test]
    fn the_account_is_read_from_get_php_only() {
        let account = |address: &str| account_in(&Url::parse(address).unwrap());
        let found = account("https://h.example:8443/app/GET.php?password=p&username=u&type=m3u_plus").unwrap();
        assert_eq!(
            found,
            Account { server: "https://h.example:8443/app".into(), username: "u".into(), password: "p".into() }
        );
        assert_eq!(
            account("http://o:s@h.example:80/get.php/?username=u&password=p").unwrap().server,
            "http://h.example"
        );
        for other in [
            "http://h/get.php?username=u",
            "http://h/get.php?password=p",
            "http://h/list.m3u?username=u&password=p",
            "http://h/get.php/extra?username=u&password=p",
            "http://h/",
        ] {
            assert_eq!(account(other), None, "{other}");
        }
    }

    #[test]
    fn attributes_are_read_with_every_kind_of_quote() {
        let entry = parse_extinf(
            r#"#extinf:-1 tvg-name="L'Équipe, HD" Group-Title='A "B"' tvg-chno=12 x="",Title, with comma"#,
        )
        .unwrap();
        assert_eq!(entry.title, "Title, with comma");
        assert_eq!(entry.attribute("tvg-name"), Some("L'Équipe, HD"));
        assert_eq!(entry.attribute("group-title"), Some("A \"B\""));
        assert_eq!(entry.attribute("tvg-chno"), Some("12"));
        assert_eq!(entry.attribute("x"), None);
        assert_eq!(parse_extinf("#EXTINF:0,Simple").unwrap().title, "Simple");
        assert_eq!(parse_extinf(r#"#EXTINF:0 a="open,Title"#).unwrap().title, "Title");
        assert!(parse_extinf("#EXTM3U").is_none());
        // Multi-byte text next to the separators must not split a letter.
        assert_eq!(parse_extinf("#EXTINF:-1 é=1 ü-key=2,Ü").unwrap().title, "Ü");
    }

    #[test]
    fn episode_codes_are_found_in_titles() {
        let read = |title: &str| match parse_episode(title) {
            Some(Class::Episode { show, season, number, title }) => {
                Some((show, season.unwrap(), number.unwrap(), title))
            }
            _ => None,
        };
        let is = |show: &str, season, number, title: &str| Some((show.to_owned(), season, number, title.to_owned()));
        assert_eq!(read("The Office S01E01 - Pilot"), is("The Office", 1, 1, "Pilot"));
        assert_eq!(read("Lost.s2.e10.1080p"), is("Lost", 2, 10, "1080p"));
        assert_eq!(read("Élite (S03 E04)"), is("Élite", 3, 4, ""));
        assert_eq!(read("Cartoon 1x02 Moon"), is("Cartoon", 1, 2, "Moon"));
        for none in ["S01E01", "Movie 1920x1080", "Ocean's 11", "Areas51E2", "Show S2024E1", "Show S01E01b", ""] {
            assert_eq!(read(none), None, "{none}");
        }
    }

    #[test]
    fn an_episode_code_wins_over_a_film_extension() {
        let address = Url::parse("http://cdn.example/a.mp4").unwrap();
        assert_eq!(classify("Show S01E03", "Movies", &address, None).kind(), Kind::Series);
        assert_eq!(classify("Heat", "X", &address, None), Class::Movie);
        let plain = Url::parse("http://cdn.example/a").unwrap();
        assert_eq!(classify("A", "TV Shows", &plain, None).kind(), Kind::Series);
        assert_eq!(classify("A", "TV Shows", &plain, Some("live")), Class::Live);
        assert_eq!(classify("A", "Showtime", &plain, None), Class::Live);
    }

    #[test]
    fn a_channel_in_a_group_named_after_films_stays_a_channel() {
        let class = |path: &str, group: &str, said| {
            classify("Ciné+", group, &Url::parse(&format!("http://h.example{path}")).unwrap(), said)
        };
        for path in ["/live/u/p/7.ts", "/u/p/7", "/u/p/7.ts", "/hls/cine/index.m3u8"] {
            for group in ["FR | CINEMA", "Movies", "FR | FILMS & SERIES", "TV Shows"] {
                assert_eq!(class(path, group, None), Class::Live, "{path} {group}");
            }
        }
        assert_eq!(class("/watch", "FR | CINEMA", Some("live")), Class::Live);
        for (path, group) in [("/movie/u/p/7", "FR | CINEMA"), ("/a/heat.mkv", "FR | CINEMA"), ("/watch", "Films")] {
            assert_eq!(class(path, group, None), Class::Movie, "{path}");
        }
        assert_eq!(class("/hls/heat.m3u8", "VOD | Action", None), Class::Movie);
    }
}
