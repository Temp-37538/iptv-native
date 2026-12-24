//! The Xtream Codes API. Panels disagree on types (numbers as strings, empty
//! arrays for empty objects, missing fields), so nothing here trusts a shape.
use crate::{
    Error, Result,
    catalog::{Catalog, Listing, Row, safe_image, valid_item_id},
    http::{Body, Http, web_address},
    loading::{Meter, Progress, Step},
    model::{Account, Details, Episode, Kind, Movie, Programme, Season, SecretUrl, Series, Target},
};
use base64::Engine as _;
use serde::de::{DeserializeSeed, MapAccess, SeqAccess, Visitor};
use serde_json::Value;
use std::{collections::BTreeMap, fmt};
use url::Url;

#[derive(Clone)]
pub struct Xtream {
    http: Http,
    server: Url,
    username: String,
    password: String,
}

/// What the account check says, with the live formats the account may use.
pub struct Login {
    pub account: Account,
    pub live_formats: Vec<String>,
}

/// Accepts what people paste: no scheme, a trailing slash, the address of the
/// panel's own scripts. Without a scheme, it is taken to be secure.
pub fn normalize_server(input: &str) -> Result<Url> {
    let input = input.trim();
    let mut url = if input.contains("://") { web_address(input)? } else { web_address(&format!("https://{input}"))? };
    url.set_query(None);
    url.set_fragment(None);
    let _ = url.set_username("");
    let _ = url.set_password(None);
    let mut path = url.path().trim_end_matches('/').to_owned();
    for script in ["/player_api.php", "/get.php", "/xmltv.php"] {
        if let Some(folder) = path.strip_suffix(script) {
            path = folder.trim_end_matches('/').to_owned();
        }
    }
    url.set_path(&path);
    Ok(url)
}

impl Xtream {
    pub fn new(http: Http, server: &str, username: &str, password: &str) -> Result<Self> {
        let (username, password) = (username.trim(), password.trim());
        if username.is_empty() || password.is_empty() {
            return Err(Error::MissingCredentials);
        }
        Ok(Self { http, server: normalize_server(server)?, username: username.into(), password: password.into() })
    }

    pub fn server(&self) -> &Url {
        &self.server
    }

    fn api(&self, action: Option<&str>, parameters: &[(&str, &str)]) -> Url {
        let mut url = self.server.clone();
        url.set_path(&format!("{}/player_api.php", self.server.path().trim_end_matches('/')));
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("username", &self.username).append_pair("password", &self.password);
            if let Some(action) = action {
                query.append_pair("action", action);
            }
            query.extend_pairs(parameters);
        }
        url
    }

    pub fn login(&self) -> Result<Login> {
        let answer: Value = self.http.json(&self.api(None, &[]))?;
        let user = &answer["user_info"];
        if !user.is_object() {
            return Err(Error::InvalidResponse);
        }
        // Absent on some panels, which then answer without a user instead.
        if integer(&user["auth"]) == Some(0) {
            return Err(Error::Rejected);
        }
        Ok(Login {
            account: Account {
                status: text(&user["status"]),
                expires_at: integer(&user["exp_date"]).filter(|at| *at > 0),
                active_connections: integer(&user["active_cons"]),
                max_connections: integer(&user["max_connections"]),
            },
            live_formats: list(&user["allowed_output_formats"]),
        })
    }

    /// The whole catalogue, one part after the other.
    pub fn catalog(&self, meter: &mut Meter) -> Result<Catalog> {
        let mut catalog = Catalog::default();
        for kind in Kind::ALL {
            let step = Step::Part(kind);
            meter.tell(Progress::of(step, &catalog))?;
            let (categories, items) = match kind {
                Kind::Live => ("get_live_categories", "get_live_streams"),
                Kind::Movie => ("get_vod_categories", "get_vod_streams"),
                Kind::Series => ("get_series_categories", "get_series"),
            };
            let mut listing = |action, catalog: &Catalog| {
                let address = self.api(Some(action), &[]);
                self.http.insist(meter, Progress::of(step, catalog), || self.http.get_ok(&address, true))
            };
            let body = listing(categories, &catalog)?;
            each(body, &mut |category| {
                catalog
                    .listing_mut(kind)
                    .add_category(&text(&category["category_id"]), &text(&category["category_name"]));
                Ok(())
            })?;
            let body = listing(items, &catalog)?;
            each(body, &mut |item| {
                add_item(catalog.listing_mut(kind), kind, &item, &[&self.password]);
                meter.tick(|| Progress::of(step, &catalog))
            })?;
        }
        Ok(catalog)
    }

    pub fn movie(&self, id: &str) -> Result<Movie> {
        let answer: Value = self.http.json(&self.api(Some("get_vod_info"), &[("vod_id", id)]))?;
        parse_movie(&answer, id, &[&self.password]).ok_or(Error::NotFound)
    }

    pub fn series(&self, id: &str) -> Result<Series> {
        let answer: Value = self.http.json(&self.api(Some("get_series_info"), &[("series_id", id)]))?;
        parse_series(&answer, id, &[&self.password]).ok_or(Error::NotFound)
    }

    /// The next `limit` programmes of a channel, the current one first.
    pub fn guide(&self, id: &str, limit: usize) -> Result<Vec<Programme>> {
        let limit = limit.to_string();
        let answer: Value =
            self.http.json(&self.api(Some("get_short_epg"), &[("stream_id", id), ("limit", &limit)]))?;
        Ok(parse_guide(&answer))
    }

    /// `extension` is the container of a film or an episode; `live_formats`
    /// what the account may use for channels.
    pub fn address(&self, target: &Target, extension: Option<&str>, live_formats: &[String]) -> Result<SecretUrl> {
        let file = |id: &str| format!("{id}.{}", extension.filter(|e| valid_extension(e)).unwrap_or("mp4"));
        let (folder, middle, name) = match target {
            Target::Live { id } => {
                // mpv plays both; MPEG-TS starts faster than HLS.
                let format = live_formats.iter().map(String::as_str).filter(|format| matches!(*format, "ts" | "m3u8"));
                let format = format.max_by_key(|format| *format == "ts").unwrap_or("ts");
                ("live", vec![], format!("{id}.{format}"))
            }
            Target::CatchUp { id, start, minutes } => {
                ("timeshift", vec![minutes.to_string(), catch_up_start(*start)], format!("{id}.ts"))
            }
            Target::Movie { id } => ("movie", vec![], file(id)),
            Target::Episode { id, .. } => ("series", vec![], file(id)),
        };
        let mut url = self.server.clone();
        url.path_segments_mut()
            .map_err(|_| Error::InvalidAddress)?
            .pop_if_empty()
            .extend([folder, &self.username, &self.password])
            .extend(middle)
            .push(&name);
        Ok(SecretUrl::new(url.into()))
    }
}

/// Reads a listing one item at a time: the largest do not fit twice in memory.
/// An error of `visit` ends it there.
fn each(body: Body, visit: &mut dyn FnMut(Value) -> Result<()>) -> Result<()> {
    let mut failed = None;
    let read = body.parse(|reader| {
        let mut json = serde_json::Deserializer::from_reader(reader);
        let refused = Each { visit, failed: &mut failed }.deserialize(&mut json)?;
        json.end()?;
        Ok(refused)
    });
    match failed {
        Some(error) => Err(error),
        None if read? => Err(Error::Rejected),
        None => Ok(()),
    }
}

/// Visits every object of an array, or of an object used as one. True when
/// the answer is an account check instead: how panels refuse a listing.
struct Each<'a> {
    visit: &'a mut dyn FnMut(Value) -> Result<()>,
    /// The error of `visit`, which `serde` has no room for.
    failed: &'a mut Option<Error>,
}

impl Each<'_> {
    fn visit<E: serde::de::Error>(&mut self, item: Value) -> Result<(), E> {
        if !item.is_object() {
            return Ok(());
        }
        (self.visit)(item).map_err(|error| {
            *self.failed = Some(error);
            E::custom("stopped")
        })
    }
}

impl<'de> DeserializeSeed<'de> for Each<'_> {
    type Value = bool;
    fn deserialize<D: serde::Deserializer<'de>>(self, deserializer: D) -> Result<bool, D::Error> {
        deserializer.deserialize_any(self)
    }
}

impl<'de> Visitor<'de> for Each<'_> {
    type Value = bool;
    fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("a list")
    }
    fn visit_seq<A: SeqAccess<'de>>(mut self, mut items: A) -> Result<bool, A::Error> {
        while let Some(item) = items.next_element::<Value>()? {
            self.visit(item)?;
        }
        Ok(false)
    }
    fn visit_map<A: MapAccess<'de>>(mut self, mut items: A) -> Result<bool, A::Error> {
        let mut refused = false;
        while let Some((key, item)) = items.next_entry::<String, Value>()? {
            if key == "user_info" {
                refused = true;
            } else {
                self.visit(item)?;
            }
        }
        Ok(refused)
    }
    // A part the account does not have.
    fn visit_unit<E>(self) -> Result<bool, E> {
        Ok(false)
    }
    fn visit_bool<E: serde::de::Error>(self, value: bool) -> Result<bool, E> {
        if value { Err(E::custom("not a list")) } else { Ok(false) }
    }
}

fn add_item(listing: &mut Listing, kind: Kind, item: &Value, secrets: &[&str]) {
    let (id, image, added) = match kind {
        Kind::Live => ("stream_id", ["stream_icon", "cover"], "added"),
        Kind::Movie => ("stream_id", ["stream_icon", "cover"], "added"),
        Kind::Series => ("series_id", ["cover", "stream_icon"], "last_modified"),
    };
    let live = kind == Kind::Live;
    listing.add(Row {
        id: text(&item[id]),
        name: first_text(item, &["name", "title"]),
        categories: categories(item),
        image: safe_image(&first_text(item, &image), secrets),
        number: integer(&item["num"]).filter(|_| live),
        added: integer(&item[added]).filter(|at| *at > 0),
        rating: rating(&item["rating"]).filter(|_| !live),
        archive_days: if live && integer(&item["tv_archive"]) == Some(1) {
            integer(&item["tv_archive_duration"]).unwrap_or(0).max(0)
        } else {
            0
        },
        extension: Some(text(&item["container_extension"]).to_lowercase()).filter(|e| valid_extension(e)),
        ..Default::default()
    });
}

pub(crate) fn valid_extension(extension: &str) -> bool {
    (2..=5).contains(&extension.len()) && extension.bytes().all(|b| b.is_ascii_alphanumeric())
}

/// `2026-11-08:12-00`, in UTC as the lists give it.
fn catch_up_start(at: i64) -> String {
    let (days, seconds) = (at.div_euclid(86_400), at.rem_euclid(86_400));
    let (year, month, day) = crate::time::civil(days);
    format!("{year:04}-{month:02}-{day:02}:{:02}-{:02}", seconds / 3600, seconds % 3600 / 60)
}

// ----------------------------------------------------------------- values --

pub(crate) fn text(value: &Value) -> String {
    match value {
        Value::String(text) => text.trim().to_owned(),
        Value::Number(number) => number.to_string(),
        _ => String::new(),
    }
}

fn first_text(value: &Value, keys: &[&str]) -> String {
    keys.iter().map(|key| text(&value[*key])).find(|text| !text.is_empty()).unwrap_or_default()
}

fn number(value: &Value) -> Option<f64> {
    match value {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().replace(',', ".").parse().ok(),
        Value::Bool(value) => Some(f64::from(u8::from(*value))),
        _ => None,
    }
    .filter(|number: &f64| number.is_finite())
}

fn integer(value: &Value) -> Option<i64> {
    number(value).map(|number| number as i64)
}

fn rating(value: &Value) -> Option<f64> {
    number(value).filter(|rating| *rating > 0. && *rating <= 10.)
}

/// An array, or one text separated by commas.
fn list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(values) => values.iter().map(text).filter(|text| !text.is_empty()).collect(),
        Value::String(text) => {
            text.split(',').map(str::trim).filter(|part| !part.is_empty()).map(str::to_owned).collect()
        }
        Value::Number(_) => vec![text(value)],
        _ => Vec::new(),
    }
}

fn first_list(value: &Value, keys: &[&str]) -> Vec<String> {
    keys.iter().map(|key| list(&value[*key])).find(|list| !list.is_empty()).unwrap_or_default()
}

/// `category_ids` when it says something, `category_id` otherwise.
fn categories(item: &Value) -> Vec<String> {
    let mut ids: Vec<String> = Vec::new();
    for id in first_list(item, &["category_ids", "category_id"]) {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// Seconds, from a number of seconds or `1:02:05`.
fn duration(info: &Value) -> i64 {
    if let Some(seconds) = integer(&info["duration_secs"]).filter(|seconds| *seconds > 0) {
        return seconds;
    }
    let written = text(&info["duration"]);
    let parts: Option<Vec<i64>> = written.split(':').map(|part| part.trim().parse().ok()).collect();
    match parts.as_deref() {
        Some([hours, minutes, seconds]) if *hours >= 0 && *minutes >= 0 && *seconds >= 0 => {
            hours.saturating_mul(3600).saturating_add(minutes.saturating_mul(60)).saturating_add(*seconds)
        }
        _ => 0,
    }
}

fn date(value: &Value, keys: &[&str]) -> String {
    let date = first_text(value, keys);
    if date.starts_with("0000") { String::new() } else { date }
}

fn details(info: &Value, secrets: &[&str]) -> Details {
    let image = |keys: &[&str]| safe_image(&first_text(info, keys), secrets);
    Details {
        name: first_text(info, &["name", "title", "o_name"]),
        plot: first_text(info, &["plot", "description"]),
        genres: list(&info["genre"]),
        cast: first_list(info, &["cast", "actors"]),
        directors: list(&info["director"]),
        release_date: date(info, &["release_date", "releaseDate", "releasedate"]),
        rating: rating(&info["rating"]),
        poster: image(&["movie_image", "cover", "poster", "cover_big"]),
        backdrop: list(&info["backdrop_path"])
            .iter()
            .find_map(|address| safe_image(address, secrets))
            .or_else(|| image(&["cover_big"])),
        youtube_id: Some(first_text(info, &["youtube_trailer", "youtube_id"])).filter(|id| !id.is_empty()),
    }
}

/// Whatever the page says, if it says anything: some panels leave out one half.
fn parse_movie(answer: &Value, id: &str, secrets: &[&str]) -> Option<Movie> {
    let (info, data) = (&answer["info"], &answer["movie_data"]);
    let says = |part: &Value| part.as_object().is_some_and(|part| !part.is_empty());
    if !says(info) && !says(data) {
        return None;
    }
    let mut details = details(info, secrets);
    if details.name.is_empty() {
        details.name = first_text(data, &["name", "title"]);
    }
    let extension = text(&data["container_extension"]).to_lowercase();
    Some(Movie {
        id: id.to_owned(),
        details,
        duration: duration(info),
        extension: if valid_extension(&extension) { extension } else { "mp4".into() },
    })
}

fn parse_episode(episode: &Value, secrets: &[&str]) -> Option<Episode> {
    let id = text(&episode["id"]);
    if !valid_item_id(&id) {
        return None;
    }
    let info = &episode["info"];
    let number = integer(&episode["episode_num"]).unwrap_or(0);
    let title = text(&episode["title"]);
    let extension = text(&episode["container_extension"]).to_lowercase();
    Some(Episode {
        id,
        number,
        title: if title.is_empty() { format!("Episode {number}") } else { title },
        plot: first_text(info, &["plot", "overview"]),
        image: safe_image(&first_text(info, &["movie_image", "cover_big"]), secrets),
        duration: duration(info),
        release_date: date(info, &["release_date", "releasedate", "releaseDate", "air_date"]),
        extension: if valid_extension(&extension) { extension } else { "mp4".into() },
    })
}

fn parse_series(answer: &Value, id: &str, secrets: &[&str]) -> Option<Series> {
    let details = details(&answer["info"], secrets);
    // An object of lists by season, or a list of lists.
    let lists: Vec<(Option<i64>, &Value)> = match &answer["episodes"] {
        Value::Object(seasons) => seasons.iter().map(|(key, list)| (key.trim().parse().ok(), list)).collect(),
        Value::Array(lists) => lists.iter().map(|list| (None, list)).collect(),
        _ => Vec::new(),
    };
    let mut by_season: BTreeMap<i64, Vec<Episode>> = BTreeMap::new();
    let mut seen = std::collections::HashSet::new();
    for (key, list) in lists {
        // A flat list of episodes is a list of one-episode lists.
        let episodes = list.as_array().map_or_else(|| std::slice::from_ref(list), Vec::as_slice);
        for value in episodes {
            let season = integer(&value["season"]).or(key).unwrap_or(1);
            if let Some(episode) = parse_episode(value, secrets).filter(|episode| seen.insert(episode.id.clone())) {
                by_season.entry(season).or_default().push(episode);
            }
        }
    }
    if details.name.is_empty() && by_season.is_empty() {
        return None;
    }
    let described = answer["seasons"].as_array().map_or(&[][..], Vec::as_slice);
    let mut seasons: Vec<Season> = by_season
        .into_iter()
        .map(|(number, mut episodes)| {
            episodes.sort_by_key(|episode| episode.number);
            let about = described.iter().find(|season| integer(&season["season_number"]) == Some(number));
            let about = about.unwrap_or(&Value::Null);
            let name = text(&about["name"]);
            Season {
                number,
                name: if name.is_empty() { season_name(number) } else { name },
                overview: text(&about["overview"]),
                cover: safe_image(&first_text(about, &["cover_big", "cover"]), secrets),
                episodes,
            }
        })
        .collect();
    seasons.sort_by_key(|season| (season.number == 0, season.number));
    Some(Series { id: id.to_owned(), details, seasons })
}

pub(crate) fn season_name(number: i64) -> String {
    if number == 0 { "Specials".into() } else { format!("Season {number}") }
}

fn parse_guide(answer: &Value) -> Vec<Programme> {
    let decode = |value: &Value| {
        let encoded = text(value);
        base64::engine::general_purpose::STANDARD
            .decode(&encoded)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .unwrap_or(encoded)
    };
    let programmes = answer["epg_listings"].as_array().map_or(&[][..], Vec::as_slice);
    programmes
        .iter()
        .filter_map(|programme| {
            let (start, end) = (integer(&programme["start_timestamp"])?, integer(&programme["stop_timestamp"])?);
            let title = decode(&programme["title"]);
            (end > start && !title.trim().is_empty()).then(|| Programme {
                title: title.trim().to_owned(),
                description: decode(&programme["description"]).trim().to_owned(),
                start,
                end,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::HttpOptions;
    use serde_json::json;

    fn client(server: &str) -> Xtream {
        Xtream::new(Http::new(HttpOptions::default()), server, "us er", "p/w?d").unwrap()
    }

    #[test]
    fn server_addresses_are_accepted_as_people_paste_them() {
        for (given, expected) in [
            ("host.example:8080", "https://host.example:8080/"),
            (" https://host.example/ ", "https://host.example/"),
            ("http://host.example/panel/", "http://host.example/panel"),
            ("http://host.example:8080/get.php?username=a&password=b", "http://host.example:8080/"),
            ("http://a:b@host.example/x/player_api.php#top", "http://host.example/x"),
        ] {
            assert_eq!(normalize_server(given).unwrap().as_str(), expected);
        }
        assert!(normalize_server("ftp://host").is_err());
        assert!(normalize_server("").is_err());
    }

    #[test]
    fn addresses_encode_the_credentials_and_keep_the_folder() {
        let client = client("http://host.example:8080/panel");
        let address = |target, extension, formats: &[&str]| {
            let formats: Vec<String> = formats.iter().map(|f| f.to_string()).collect();
            client.address(&target, extension, &formats).unwrap().reveal().to_owned()
        };
        let base = "http://host.example:8080/panel";
        let live = || Target::Live { id: "7".into() };
        assert_eq!(address(live(), None, &[]), format!("{base}/live/us%20er/p%2Fw%3Fd/7.ts"));
        assert_eq!(address(live(), None, &["m3u8", "ts", "rtmp"]), format!("{base}/live/us%20er/p%2Fw%3Fd/7.ts"));
        assert_eq!(address(live(), None, &["m3u8"]), format!("{base}/live/us%20er/p%2Fw%3Fd/7.m3u8"));
        assert_eq!(address(live(), None, &["rtmp"]), format!("{base}/live/us%20er/p%2Fw%3Fd/7.ts"));
        assert_eq!(
            address(Target::Movie { id: "9".into() }, Some("mkv"), &[]),
            format!("{base}/movie/us%20er/p%2Fw%3Fd/9.mkv")
        );
        assert_eq!(
            address(Target::Episode { series_id: "1".into(), id: "9".into() }, Some("../x"), &[]),
            format!("{base}/series/us%20er/p%2Fw%3Fd/9.mp4")
        );
        assert_eq!(
            address(Target::CatchUp { id: "7".into(), start: 1_794_139_200, minutes: 90 }, None, &[]),
            format!("{base}/timeshift/us%20er/p%2Fw%3Fd/90/2026-11-08:12-00/7.ts")
        );
        let api = client.api(Some("get_series"), &[]);
        assert!(
            api.as_str().starts_with("http://host.example:8080/panel/player_api.php?username=us+er&password=p%2Fw%3Fd")
        );
    }

    #[test]
    fn printing_an_address_hides_it() {
        let address = client("host").address(&Target::Movie { id: "1".into() }, None, &[]).unwrap();
        assert!(!format!("{address:?}").contains("us"), "{address:?}");
    }

    #[test]
    fn a_film_with_missing_or_odd_fields_is_read() {
        let movie = parse_movie(
            &json!({"info": {"name": "Bare", "duration": "01:02:05", "rating": "7,5", "backdrop_path": "http://i.example/b.jpg"},
                    "movie_data": {"stream_id": 7, "container_extension": "MKV"}}),
            "7",
            &[],
        )
        .unwrap();
        assert_eq!((movie.id.as_str(), movie.extension.as_str(), movie.duration), ("7", "mkv", 3725));
        assert_eq!(movie.details.rating, Some(7.5));
        assert_eq!(movie.details.backdrop.as_deref(), Some("http://i.example/b.jpg"));

        let movie =
            parse_movie(&json!({"info": [], "movie_data": {"stream_id": "8", "name": "From data"}}), "8", &[]).unwrap();
        assert_eq!((movie.details.name.as_str(), movie.extension.as_str()), ("From data", "mp4"));
        let movie = parse_movie(&json!({"info": {"plot": "A plot."}, "movie_data": []}), "9", &[]).unwrap();
        assert_eq!((movie.id.as_str(), movie.details.plot.as_str()), ("9", "A plot."));
        assert_eq!(parse_movie(&json!({"info": [], "movie_data": []}), "9", &[]), None);
    }

    #[test]
    fn a_series_keeps_every_episode_whatever_the_season_list_says() {
        let series = parse_series(
            &json!({
                "info": {"name": "Show", "cover": "http://i.example/c.jpg"},
                "seasons": [{"season_number": 1, "name": "One"}, {"season_number": 5, "name": "Empty"}],
                "episodes": {
                    "2": [{"id": "21", "episode_num": "1", "season": "2"}],
                    "1": [{"id": 12, "episode_num": 2, "title": "B"}, null, {"id": 11, "episode_num": 1, "info": []}],
                    "0": [{"id": "1", "episode_num": 1}],
                    "3": []
                }
            }),
            "9",
            &[],
        )
        .unwrap();
        let seasons: Vec<_> = series.seasons.iter().map(|s| (s.number, s.name.as_str(), s.episodes.len())).collect();
        assert_eq!(seasons, [(1, "One", 2), (2, "Season 2", 1), (0, "Specials", 1)]);
        let order: Vec<_> = series.episodes().map(|(_, episode)| episode.id.as_str()).collect();
        assert_eq!(order, ["11", "12", "21", "1"]);
        assert_eq!(series.seasons[0].episodes[0].title, "Episode 1");
    }

    #[test]
    fn a_series_whose_episodes_are_a_plain_list_is_read() {
        let nested = json!({"info": {"name": "S"}, "episodes": [[{"id": 1, "season": 1, "episode_num": 1}], [{"id": 2, "season": 2, "episode_num": 1}]]});
        assert_eq!(parse_series(&nested, "9", &[]).unwrap().seasons.len(), 2);
        let empty = json!({"info": {"name": "S"}, "episodes": []});
        assert!(parse_series(&empty, "9", &[]).unwrap().seasons.is_empty());
        assert_eq!(parse_series(&json!({"info": {"name": null}, "episodes": []}), "9", &[]), None);
    }

    #[test]
    fn the_guide_is_decoded() {
        let guide = parse_guide(&json!({"epg_listings": [
            {"title": "Sm91cm5hbA==", "description": "w4l0w6k=", "start_timestamp": "100", "stop_timestamp": 200},
            {"title": "Plain title", "description": "", "start_timestamp": 200, "stop_timestamp": 300},
            {"title": "QQ==", "start_timestamp": 5, "stop_timestamp": 5}
        ]}));
        assert_eq!(guide.len(), 2);
        assert_eq!((guide[0].title.as_str(), guide[0].description.as_str()), ("Journal", "Été"));
        assert_eq!(guide[1].title, "Plain title");
    }

    #[test]
    fn list_items_take_their_category_from_either_field() {
        let mut listing = Listing::default();
        for item in [
            json!({"stream_id": 1, "name": "A", "category_id": "4"}),
            json!({"stream_id": 2, "name": "B", "category_ids": [1, 2, 1], "category_id": "1"}),
            json!({"stream_id": 3, "name": "C", "category_ids": [], "category_id": 5}),
            json!({"stream_id": 4, "name": "D"}),
        ] {
            add_item(&mut listing, Kind::Movie, &item, &[]);
        }
        let ids: Vec<_> = listing.rows.iter().map(|row| row.categories.join("+")).collect();
        assert_eq!(ids, ["4", "1+2", "5"]);
        assert_eq!(listing.skipped, 1);
    }
}
