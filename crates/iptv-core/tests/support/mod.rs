//! Un faux fournisseur : un petit serveur HTTP local dont chaque test choisit
//! les réponses.
#![allow(dead_code)]
use iptv_core::{Engine, http::HttpOptions, vault::MemoryVault};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    ops::ControlFlow,
    sync::{Arc, Mutex},
    time::Duration,
};

pub const USER: &str = "alice";
pub const PASSWORD: &str = "s3cret-pass";

#[derive(Clone)]
pub enum Reply {
    Json(Value),
    Raw(u16, String),
    /// Accepts the request and never answers.
    Silence,
    /// Announces more than it sends.
    Cut,
    Redirect(String),
}

type Handler = dyn Fn(&str, &HashMap<String, String>) -> Reply + Send + Sync;

pub struct Provider {
    pub address: String,
    replies: Arc<Mutex<HashMap<String, Reply>>>,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Provider {
    /// Answers `player_api.php` by its action, and other paths by their name.
    pub fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let replies: Arc<Mutex<HashMap<String, Reply>>> = Arc::default();
        let requests: Arc<Mutex<Vec<String>>> = Arc::default();
        let handler: Arc<Handler> = Arc::new({
            let (replies, requests) = (replies.clone(), requests.clone());
            move |path, query| {
                let key = if path == "/player_api.php" {
                    if query.get("username").map(String::as_str) != Some(USER)
                        || query.get("password").map(String::as_str) != Some(PASSWORD)
                    {
                        return Reply::Json(json!({"user_info": {"auth": 0}}));
                    }
                    query.get("action").cloned().unwrap_or_else(|| "login".into())
                } else {
                    path.to_owned()
                };
                requests.lock().unwrap().push(key.clone());
                replies.lock().unwrap().get(&key).cloned().unwrap_or(Reply::Raw(404, String::new()))
            }
        });
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let handler = handler.clone();
                std::thread::spawn(move || serve(stream, &*handler));
            }
        });
        let provider = Self { address, replies, requests };
        provider.fill();
        provider
    }

    /// A small catalogue with the oddities of real panels.
    fn fill(&self) {
        self.json(
            "login",
            json!({"user_info": {
                "auth": 1, "status": "Active", "exp_date": "1893456000", "active_cons": "0", "max_connections": "2",
                "allowed_output_formats": ["m3u8", "ts"]
            }}),
        );
        self.json("get_live_categories", json!([
            {"category_id": "1", "category_name": "FR | Généralistes"}, {"category_id": "2", "category_name": "Sport"}
        ]));
        self.json("get_live_streams", json!([
            {"num": 1, "stream_id": 101, "name": "Chaîne Une", "stream_icon": "http://img.example/1.png", "category_id": "1",
             "tv_archive": 1, "tv_archive_duration": "7"},
            {"num": "2", "stream_id": "102", "name": "Sport Plus", "stream_icon": "", "category_id": "2"},
            {"num": 3, "stream_id": 103, "name": "", "category_id": "2"},
            null
        ]));
        self.json(
            "get_vod_categories",
            json!([
                {"category_id": "10", "category_name": "Action"}, {"category_id": "11", "category_name": "Films X"}
            ]),
        );
        self.json("get_vod_streams", json!([
            {"stream_id": 201, "name": "Spider-Man: No Way Home", "rating": "8.1", "added": "1700000000", "category_id": "10",
             "container_extension": "mkv"},
            {"stream_id": 202, "name": "The Amazing Spider-Man", "rating": 6.9, "added": "1600000000", "category_ids": [10]},
            {"stream_id": 203, "name": "Spider-Man", "rating": "", "added": 1500000000, "category_id": "10"},
            {"stream_id": 204, "name": "Spider Nights", "category_ids": ["10", "11"], "category_id": "10"}
        ]));
        self.json("get_series_categories", json!([{"category_id": "20", "category_name": "Drames"}]));
        self.json("get_series", json!([
            {"series_id": 301, "name": "Le Bureau", "cover": "http://img.example/bureau.jpg", "category_id": "20", "last_modified": "1700000001"}
        ]));
        self.json(
            "get_vod_info",
            json!({
                "info": {"name": "Spider-Man", "plot": "Un film.", "duration_secs": 7200},
                "movie_data": {"stream_id": 203, "container_extension": "avi"}
            }),
        );
        self.json("get_series_info", series_info(3));
    }

    pub fn set(&self, key: &str, reply: Reply) {
        self.replies.lock().unwrap().insert(key.into(), reply);
    }

    pub fn json(&self, key: &str, value: Value) {
        self.set(key, Reply::Json(value));
    }

    /// The requests since the last call.
    pub fn requests(&self) -> Vec<String> {
        std::mem::take(&mut self.requests.lock().unwrap())
    }
}

/// Two seasons: `count` episodes in the first, one in the second.
pub fn series_info(count: i64) -> Value {
    let episode = |id: i64, number: i64, season: i64| {
        json!({"id": id.to_string(), "episode_num": number, "season": season, "title": format!("Ep {id}"),
               "container_extension": "mkv", "info": {"duration_secs": 1000}})
    };
    let first: Vec<Value> = (1..=count).map(|n| episode(400 + n, n, 1)).collect();
    json!({"info": {"name": "Le Bureau", "cover": "http://img.example/b.jpg"}, "seasons": [],
           "episodes": {"1": first, "2": [episode(501, 1, 2)]}})
}

fn serve(stream: TcpStream, handler: &Handler) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut stream = stream;
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut header = String::new();
    while reader.read_line(&mut header).is_ok_and(|read| read > 2) {
        header.clear();
    }
    // A try in https, or a connection closed at once, asks for nothing.
    let Some(target) = line.strip_prefix("GET ").and_then(|rest| rest.split(' ').next()) else {
        return;
    };
    let url = url::Url::parse(&format!("http://h{target}")).unwrap();
    let query = url.query_pairs().map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
    let (status, body, extra) = match handler(url.path(), &query) {
        Reply::Json(value) => (200, value.to_string(), String::new()),
        Reply::Raw(status, body) => (status, body, String::new()),
        Reply::Redirect(to) => (302, String::new(), format!("location: {to}\r\n")),
        Reply::Silence => {
            std::thread::sleep(Duration::from_secs(30));
            return;
        }
        Reply::Cut => {
            let _ = stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 5000\r\nconnection: close\r\n\r\n[{\"stream_id\":");
            return;
        }
    };
    let head = format!("HTTP/1.1 {status} X\r\ncontent-length: {}\r\n{extra}connection: close\r\n\r\n", body.len());
    let _ = stream.write_all(head.as_bytes()).and_then(|()| stream.write_all(body.as_bytes()));
}

pub fn options() -> HttpOptions {
    HttpOptions {
        // Shorter than an answer's: Windows insists on a refused port, and the
        // two limits must not end together.
        connect_timeout: Duration::from_millis(500),
        answer_timeout: Duration::from_secs(1),
        listing_timeout: Duration::from_secs(20),
        pauses: vec![Duration::from_millis(50); 2],
        ..Default::default()
    }
}

pub struct Bench {
    pub provider: Provider,
    pub engine: Engine,
    pub vault: Arc<MemoryVault>,
    pub folder: tempfile::TempDir,
}

pub fn bench() -> Bench {
    let folder = tempfile::tempdir().unwrap();
    let vault = Arc::new(MemoryVault::default());
    let engine = Engine::open(folder.path().join("iptv.db"), vault.clone(), options()).unwrap();
    Bench { provider: Provider::start(), engine, vault, folder }
}

impl Bench {
    /// The provider's account, added and synchronised.
    pub fn source(&self) -> i64 {
        let source = self.engine.add_xtream("Maison", &self.provider.address, USER, PASSWORD).unwrap();
        self.engine.sync(source.id, |_| ControlFlow::Continue(())).unwrap();
        self.provider.requests();
        source.id
    }

    /// Everything the database left on the disk, journal included.
    pub fn files(&self) -> Vec<u8> {
        let files = std::fs::read_dir(self.folder.path()).unwrap();
        files.flat_map(|file| std::fs::read(file.unwrap().path()).unwrap()).collect()
    }
}
