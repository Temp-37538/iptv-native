use serde::{Deserialize, Serialize};
use std::fmt;

/// The three parts of a catalogue. Category and item ids are only meaningful
/// inside one source and one kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Live,
    Movie,
    Series,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Live, Kind::Movie, Kind::Series];

    pub(crate) fn code(self) -> i64 {
        self as i64
    }

    pub(crate) fn from_code(code: i64) -> Option<Kind> {
        Kind::ALL.into_iter().find(|kind| kind.code() == code)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SourceType {
    Xtream,
    M3u,
}

/// A provider the user added. Its credentials are in the vault, never here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Source {
    pub id: i64,
    pub name: String,
    #[serde(rename = "type")]
    pub source_type: SourceType,
    /// Epoch seconds of the last complete synchronisation.
    pub synced_at: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Category {
    pub id: String,
    pub name: String,
    pub pinned: bool,
    /// Items listed in it.
    pub count: u64,
}

/// One line of the catalogue.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Item {
    pub source_id: i64,
    pub kind: Kind,
    pub id: String,
    pub name: String,
    /// Poster or logo.
    pub image: Option<String>,
    /// Channel number.
    pub number: Option<i64>,
    /// Epoch seconds: when a film was added, when a series last changed.
    pub added: Option<i64>,
    /// Out of 10.
    pub rating: Option<f64>,
    /// Days of catch-up a channel keeps, 0 for none.
    pub archive_days: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Details {
    pub name: String,
    pub plot: String,
    pub genres: Vec<String>,
    pub cast: Vec<String>,
    pub directors: Vec<String>,
    pub release_date: String,
    pub rating: Option<f64>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub youtube_id: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Movie {
    pub id: String,
    pub details: Details,
    /// Seconds, 0 when unknown.
    pub duration: i64,
    pub extension: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Episode {
    pub id: String,
    pub number: i64,
    pub title: String,
    pub plot: String,
    pub image: Option<String>,
    /// Seconds, 0 when unknown.
    pub duration: i64,
    pub release_date: String,
    pub extension: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Season {
    pub number: i64,
    pub name: String,
    pub overview: String,
    pub cover: Option<String>,
    /// In watching order.
    pub episodes: Vec<Episode>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Series {
    pub id: String,
    pub details: Details,
    /// In watching order: season 1 first, specials (season 0) last.
    pub seasons: Vec<Season>,
}

impl Series {
    /// Every episode in watching order, with its season.
    pub fn episodes(&self) -> impl Iterator<Item = (&Season, &Episode)> {
        self.seasons.iter().flat_map(|season| season.episodes.iter().map(move |episode| (season, episode)))
    }
}

/// A programme of a channel's guide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Programme {
    pub title: String,
    pub description: String,
    /// Epoch seconds.
    pub start: i64,
    pub end: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Account {
    /// The provider's word: "Active", "Banned", "Expired"...
    pub status: String,
    /// Epoch seconds.
    pub expires_at: Option<i64>,
    pub active_connections: Option<i64>,
    pub max_connections: Option<i64>,
}

/// What to play.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Live {
        id: String,
    },
    /// A past programme of a channel that keeps an archive.
    CatchUp {
        id: String,
        start: i64,
        minutes: i64,
    },
    Movie {
        id: String,
    },
    Episode {
        series_id: String,
        id: String,
    },
}

/// An address that holds the user's credentials. Printing it hides them:
/// `reveal` is for the player alone.
#[derive(Clone, PartialEq, Eq)]
pub struct SecretUrl(String);

impl SecretUrl {
    pub(crate) fn new(url: String) -> Self {
        Self(url)
    }

    pub fn reveal(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SecretUrl {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SecretUrl(***)")
    }
}
