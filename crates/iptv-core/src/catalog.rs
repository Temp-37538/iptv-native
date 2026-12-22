//! A provider's listing, checked and reduced to what the application keeps.
use crate::{
    model::{Kind, Series},
    text::{clip, normalize_search},
};
use std::collections::HashSet;
use url::Url;

pub const NAME_MAX: usize = 300;
const ID_MAX: usize = 64;
const CATEGORY_ID_MAX: usize = 128;
const IMAGE_MAX: usize = 2048;

/// A catalogue line on its way to the database. `address` is only set for M3U
/// files: an Xtream address is built when it is needed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Row {
    pub id: String,
    pub name: String,
    pub search: String,
    pub categories: Vec<String>,
    pub image: Option<String>,
    pub number: Option<i64>,
    pub added: Option<i64>,
    pub rating: Option<f64>,
    pub archive_days: i64,
    pub extension: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Default)]
pub struct Listing {
    /// Id and name, in the provider's order.
    pub categories: Vec<(String, String)>,
    pub rows: Vec<Row>,
    seen: HashSet<String>,
    /// Lines without a usable id, name or category, and duplicates.
    pub skipped: usize,
}

/// Everything one synchronisation brings back.
#[derive(Debug, Default)]
pub struct Catalog {
    pub live: Listing,
    pub movies: Listing,
    pub series: Listing,
    /// Series an M3U file describes in full. Xtream gives them one at a time.
    pub shows: Vec<Series>,
    /// Addresses of the episodes of `shows`, by episode id.
    pub episode_addresses: Vec<(String, String)>,
}

impl Catalog {
    pub fn listing(&self, kind: Kind) -> &Listing {
        match kind {
            Kind::Live => &self.live,
            Kind::Movie => &self.movies,
            Kind::Series => &self.series,
        }
    }

    pub fn listing_mut(&mut self, kind: Kind) -> &mut Listing {
        match kind {
            Kind::Live => &mut self.live,
            Kind::Movie => &mut self.movies,
            Kind::Series => &mut self.series,
        }
    }

    pub fn len(&self) -> usize {
        Kind::ALL.into_iter().map(|kind| self.listing(kind).rows.len()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

pub fn valid_item_id(id: &str) -> bool {
    (1..=ID_MAX).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn valid_category_id(id: &str) -> bool {
    (1..=CATEGORY_ID_MAX).contains(&id.len())
        && !id.chars().any(|c| c.is_whitespace() || c.is_control() || c == '/' || c == '\\')
}

/// A picture's address, unless it is not one or it repeats a credential.
pub fn safe_image(value: &str, secrets: &[&str]) -> Option<String> {
    let value = value.trim();
    if value.len() > IMAGE_MAX {
        return None;
    }
    let url = Url::parse(value).ok()?;
    let leaks = secrets.iter().any(|secret| secret.len() >= 4 && value.contains(secret))
        || !url.username().is_empty()
        || url.password().is_some();
    (matches!(url.scheme(), "http" | "https") && url.host_str().is_some() && !leaks).then(|| value.to_owned())
}

impl Listing {
    pub fn add_category(&mut self, id: &str, name: &str) {
        let (id, name) = (id.trim(), clip(name, NAME_MAX));
        if valid_category_id(id) && !name.is_empty() && !self.categories.iter().any(|(known, _)| known == id) {
            self.categories.push((id.to_owned(), name));
        }
    }

    /// Keeps `row` if it can be listed, found and opened.
    pub fn add(&mut self, mut row: Row) {
        row.name = clip(&row.name, NAME_MAX);
        row.search = normalize_search(&row.name);
        row.categories.retain(|id| valid_category_id(id));
        if !valid_item_id(&row.id)
            || row.search.is_empty()
            || row.categories.is_empty()
            || !self.seen.insert(row.id.clone())
        {
            self.skipped += 1;
            return;
        }
        self.rows.push(row);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(id: &str, name: &str, categories: &[&str]) -> Row {
        Row {
            id: id.into(),
            name: name.into(),
            categories: categories.iter().map(|id| id.to_string()).collect(),
            ..Default::default()
        }
    }

    #[test]
    fn unusable_and_duplicate_lines_are_skipped() {
        let mut listing = Listing::default();
        for row in [
            row("../x", "Invalid id", &["1"]),
            row("has space", "Invalid id", &["1"]),
            row(&"x".repeat(65), "Invalid id", &["1"]),
            row("empty", "  ", &["1"]),
            row("signs", "!?", &["1"]),
            row("no-category", "No category", &["bad/id", " "]),
            row("long", &"n".repeat(400), &["1"]),
            row("twice", "First", &["4"]),
            row("twice", "Second", &["5"]),
        ] {
            listing.add(row);
        }
        assert_eq!(listing.skipped, 7);
        assert_eq!(listing.rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(), ["long", "twice"]);
        assert_eq!(listing.rows[0].name.len(), NAME_MAX);
        assert_eq!(listing.rows[1].name, "First");
    }

    #[test]
    fn images_must_be_web_addresses_without_credentials() {
        let secrets = ["s3cret"];
        assert!(safe_image("https://images.example/poster.jpg", &secrets).is_some());
        for bad in [
            "",
            "javascript:alert(1)",
            "data:image/png;base64,abc",
            "file:///etc/passwd",
            "http://host/images/user/s3cret/1.png",
            "http://user:pw@host/1.png",
        ] {
            assert_eq!(safe_image(bad, &secrets), None, "{bad}");
        }
    }
}
