//! Where the application was left, to open there again.
use crate::Kind;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// The source that was chosen.
    pub source: Option<i64>,
    pub screen: Screen,
}

/// Titles and categories by their ids: they are looked up again, as they may
/// be gone or locked by then.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Screen {
    #[default]
    Home,
    Source,
    Browse(Kind),
    Category {
        kind: Kind,
        id: String,
    },
    /// A film or a series, maybe from another source than the one chosen.
    Title {
        source_id: i64,
        kind: Kind,
        id: String,
    },
    Search,
    Favorites,
    WatchLater,
    Settings,
}

/// A place another version wrote and this one does not know is the home page:
/// the other settings are not lost with it.
pub(crate) fn known<'de, D: Deserializer<'de>>(from: D) -> Result<Place, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).unwrap_or_default())
}
