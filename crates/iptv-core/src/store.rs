//! The local database. It holds no credential: an M3U file's addresses, which
//! often contain some, are stored encrypted (see `engine`).
use crate::{
    Error, Result,
    catalog::{Catalog, Listing, Row as CatalogRow},
    model::{Category, Item, Kind, Source, SourceType},
    progress::Resume,
};
use rusqlite::{Connection, ErrorCode, OptionalExtension, Row, Transaction, TransactionBehavior, named_params, params};
use std::{
    collections::{BTreeMap, HashMap},
    path::Path,
    time::Duration,
};

/// One entry a version. A released entry never changes: add another.
const MIGRATIONS: [&str; 2] = [
    "
CREATE TABLE sources (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    name TEXT NOT NULL,
    type INTEGER NOT NULL,
    -- Name of its credentials in the vault.
    secret TEXT NOT NULL UNIQUE,
    -- Goes up when its address or its account changes: a synchronisation
    -- started before is then thrown away.
    revision INTEGER NOT NULL DEFAULT 0,
    -- JSON list of the formats the account may use for channels.
    live_formats TEXT NOT NULL DEFAULT '[]',
    synced_at INTEGER
) STRICT;

CREATE TABLE categories (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    id TEXT NOT NULL,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    PRIMARY KEY (source_id, kind, id)
) STRICT, WITHOUT ROWID;

CREATE TABLE items (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    id TEXT NOT NULL,
    position INTEGER NOT NULL,
    name TEXT NOT NULL,
    -- The name folded for searching.
    search TEXT NOT NULL,
    image TEXT,
    number INTEGER,
    added INTEGER,
    rating REAL,
    archive_days INTEGER NOT NULL,
    extension TEXT,
    PRIMARY KEY (source_id, kind, id)
) STRICT, WITHOUT ROWID;
CREATE INDEX items_search ON items (source_id, kind, search);

CREATE TABLE item_categories (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    category_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    PRIMARY KEY (source_id, kind, category_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX item_categories_item ON item_categories (source_id, kind, item_id);

-- Addresses of an M3U file, encrypted. Channels, films and episodes.
CREATE TABLE addresses (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    item_id TEXT NOT NULL,
    address BLOB NOT NULL,
    PRIMARY KEY (source_id, item_id)
) STRICT, WITHOUT ROWID;

-- Pages of films and series already opened, as JSON.
CREATE TABLE details (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    item_id TEXT NOT NULL,
    json TEXT NOT NULL,
    fetched_at INTEGER NOT NULL,
    PRIMARY KEY (source_id, kind, item_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE category_choices (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    category_id TEXT NOT NULL,
    pinned INTEGER NOT NULL DEFAULT 0,
    hidden INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (source_id, kind, category_id)
) STRICT, WITHOUT ROWID;

-- Favourites (0) and watch later (1). The name and the picture are kept for
-- when the provider drops the title.
CREATE TABLE saved (
    list INTEGER NOT NULL,
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    kind INTEGER NOT NULL,
    item_id TEXT NOT NULL,
    name TEXT NOT NULL,
    image TEXT,
    saved_at INTEGER NOT NULL,
    PRIMARY KEY (list, source_id, kind, item_id)
) STRICT, WITHOUT ROWID;

-- A film has an empty series_id.
CREATE TABLE progress (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    series_id TEXT NOT NULL,
    item_id TEXT NOT NULL,
    name TEXT NOT NULL,
    label TEXT NOT NULL,
    image TEXT,
    position INTEGER NOT NULL,
    duration INTEGER NOT NULL,
    completed INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (source_id, series_id, item_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX progress_recent ON progress (updated_at);

CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    json TEXT NOT NULL
) STRICT;
",
    "
-- The channels watched, and when last. They stay when the provider drops one,
-- which may come back.
CREATE TABLE watched_channels (
    source_id INTEGER NOT NULL REFERENCES sources ON DELETE CASCADE,
    item_id TEXT NOT NULL,
    watched_at INTEGER NOT NULL,
    PRIMARY KEY (source_id, item_id)
) STRICT, WITHOUT ROWID;

CREATE INDEX items_added ON items (source_id, kind, added);
",
];

/// Memory SQLite may take while a catalogue is saved. With its own 2 MB, a page
/// is written many times over.
const CACHE_KB: i64 = 8 * 1024;

pub struct Store {
    pub db: Connection,
}

/// What the restrictions leave out, as JSON lists of category ids.
#[derive(Debug, Clone, Default)]
pub struct Veil {
    /// A title is out when all its categories are here.
    pub hidden: Vec<String>,
    /// A title is out when one of its categories is here.
    pub adult: Vec<String>,
    /// The adult lock is on: a title is out too when the provider names none of
    /// its categories, since nothing says what it is.
    pub locked: bool,
}

impl Veil {
    /// Whether anything is left out at all.
    pub fn restricts(&self) -> bool {
        self.locked || !self.hidden.is_empty()
    }

    pub fn blocks(&self, category: &str) -> bool {
        self.hidden.iter().chain(&self.adult).any(|blocked| blocked == category)
    }

    /// `i` is the items table. A title is shown when it has a category that is
    /// not hidden and none that is locked. Under the lock, one has a name as well.
    fn visible(&self) -> &'static str {
        if !self.restricts() {
            // Nothing is left out, and looking at every title's categories
            // takes most of the time. The parameters still have to appear.
            "(:hidden = :hidden AND :adult = :adult AND :locked = :locked)"
        } else {
            VISIBLE
        }
    }
}

/// `Store::passes` says the same of one title.
const VISIBLE: &str = "
    EXISTS (SELECT 1 FROM item_categories c
        WHERE c.source_id = i.source_id AND c.kind = i.kind AND c.item_id = i.id
          AND c.category_id NOT IN (SELECT value FROM json_each(:hidden)))
    AND NOT EXISTS (SELECT 1 FROM item_categories c
        WHERE c.source_id = i.source_id AND c.kind = i.kind AND c.item_id = i.id
          AND c.category_id IN (SELECT value FROM json_each(:adult)))
    AND (NOT :locked OR EXISTS (SELECT 1 FROM item_categories c
        JOIN categories k ON k.source_id = c.source_id AND k.kind = c.kind AND k.id = c.category_id
        WHERE c.source_id = i.source_id AND c.kind = i.kind AND c.item_id = i.id))";

const ITEM: &str = "i.source_id, i.kind, i.id, i.name, i.image, i.number, i.added, i.rating, i.archive_days";

fn read_item(row: &Row) -> rusqlite::Result<Item> {
    Ok(Item {
        source_id: row.get(0)?,
        kind: read_kind(row, 1)?,
        id: row.get(2)?,
        name: row.get(3)?,
        image: row.get(4)?,
        number: row.get(5)?,
        added: row.get(6)?,
        rating: row.get(7)?,
        archive_days: row.get(8)?,
    })
}

fn read_kind(row: &Row, column: usize) -> rusqlite::Result<Kind> {
    let code = row.get(column)?;
    Kind::from_code(code).ok_or(rusqlite::Error::IntegralValueOutOfRange(column, code))
}

fn json(ids: &[String]) -> String {
    serde_json::Value::from(ids).to_string()
}

#[derive(Debug, Clone)]
pub struct ProgressRow {
    pub source_id: i64,
    /// Empty for a film.
    pub series_id: String,
    pub item_id: String,
    pub name: String,
    pub label: String,
    pub image: Option<String>,
    pub resume: Resume,
}

const PROGRESS: &str = "source_id, series_id, item_id, name, label, image, position, duration, completed, updated_at";

fn read_progress(row: &Row) -> rusqlite::Result<ProgressRow> {
    Ok(ProgressRow {
        source_id: row.get(0)?,
        series_id: row.get(1)?,
        item_id: row.get(2)?,
        name: row.get(3)?,
        label: row.get(4)?,
        image: row.get(5)?,
        resume: Resume {
            position: row.get(6)?,
            duration: row.get(7)?,
            completed: row.get(8)?,
            updated_at: row.get(9)?,
        },
    })
}

pub struct SourceRow {
    pub source: Source,
    pub secret: String,
    pub revision: i64,
    pub live_formats: Vec<String>,
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        let mut db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(15))?;
        // Readers go on while a synchronisation writes.
        db.pragma_update(None, "journal_mode", "WAL")?;
        db.pragma_update(None, "synchronous", "NORMAL")?;
        db.pragma_update(None, "foreign_keys", true)?;
        migrate(&mut db)?;
        Ok(Self { db })
    }

    /// Another connection to a database already opened, which refuses to write.
    pub fn open_reader(path: &Path) -> Result<Self> {
        let db = Connection::open(path)?;
        db.busy_timeout(Duration::from_secs(15))?;
        db.pragma_update(None, "query_only", true)?;
        Ok(Self { db })
    }

    // ------------------------------------------------------------- sources --

    pub fn sources(&self) -> Result<Vec<SourceRow>> {
        let mut query = self.db.prepare_cached(
            "SELECT id, name, type, synced_at, secret, revision, live_formats FROM sources ORDER BY id",
        )?;
        let rows = query.query_map([], |row| {
            Ok(SourceRow {
                source: Source {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    source_type: if row.get::<_, i64>(2)? == 0 { SourceType::Xtream } else { SourceType::M3u },
                    synced_at: row.get(3)?,
                },
                secret: row.get(4)?,
                revision: row.get(5)?,
                live_formats: serde_json::from_str(&row.get::<_, String>(6)?).unwrap_or_default(),
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn source(&self, id: i64) -> Result<SourceRow> {
        self.sources()?.into_iter().find(|row| row.source.id == id).ok_or(Error::NotFound)
    }

    pub fn add_source(
        &self,
        name: &str,
        source_type: SourceType,
        secret: &str,
        live_formats: &[String],
    ) -> Result<i64> {
        self.db.execute(
            "INSERT INTO sources (name, type, secret, live_formats) VALUES (?1, ?2, ?3, ?4)",
            params![name, source_type as i64, secret, json(live_formats)],
        )?;
        Ok(self.db.last_insert_rowid())
    }

    pub fn rename_source(&self, id: i64, name: &str) -> Result<()> {
        self.db.execute("UPDATE sources SET name = ?2 WHERE id = ?1", params![id, name])?;
        Ok(())
    }

    /// Its address or account changed: what was synchronised is out of date.
    pub fn source_changed(&self, id: i64, source_type: SourceType, live_formats: &[String]) -> Result<()> {
        self.db.execute(
            "UPDATE sources SET type = ?2, live_formats = ?3, revision = revision + 1, synced_at = NULL WHERE id = ?1",
            params![id, source_type as i64, json(live_formats)],
        )?;
        self.db.execute("DELETE FROM details WHERE source_id = ?1", [id])?;
        Ok(())
    }

    pub fn set_live_formats(&self, id: i64, live_formats: &[String]) -> Result<()> {
        self.db.execute("UPDATE sources SET live_formats = ?2 WHERE id = ?1", params![id, json(live_formats)])?;
        Ok(())
    }

    pub fn remove_source(&self, id: i64) -> Result<()> {
        self.db.execute("DELETE FROM sources WHERE id = ?1", [id])?;
        Ok(())
    }

    // ----------------------------------------------------------- catalogue --

    /// Puts `catalog` in place of the current one, all or nothing. `seal`
    /// encrypts an address for the item it belongs to, `unseal` reads it back.
    ///
    /// Most of a catalogue is the same from one time to the next: only what
    /// differs is written, and it is looked for while others can still write.
    pub fn replace_catalog(
        &mut self,
        source_id: i64,
        revision: i64,
        now: i64,
        catalog: &Catalog,
        seal: impl Fn(&str, &str) -> Result<Vec<u8>>,
        unseal: impl Fn(&str, Vec<u8>) -> Result<String>,
    ) -> Result<()> {
        self.db.pragma_update(None, "cache_size", -CACHE_KB)?;
        let mut behavior = TransactionBehavior::Deferred;
        loop {
            let write = self.db.transaction_with_behavior(behavior)?;
            let changes = Changes::find(&write, source_id, catalog, &unseal)?;
            // The first write. SQLite refuses it when anything was written since
            // the comparison began: the next one is made with the others waiting.
            let current = "UPDATE sources SET synced_at = ?3 WHERE id = ?1 AND revision = ?2";
            match write.execute(current, [source_id, revision, now]) {
                Err(error)
                    if matches!(behavior, TransactionBehavior::Deferred)
                        && error.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) =>
                {
                    behavior = TransactionBehavior::Immediate;
                    continue;
                }
                Ok(0) => return Err(Error::SourceChanged),
                updated => updated?,
            };
            changes.write(&write, source_id, now, &seal)?;
            write.commit()?;
            return Ok(());
        }
    }

    pub fn has_items(&self, source_id: i64) -> Result<bool> {
        Ok(self.db.prepare_cached("SELECT 1 FROM items WHERE source_id = ?1")?.exists([source_id])?)
    }

    /// Id and name, in the provider's order.
    pub fn category_names(&self, source_id: i64, kind: Kind) -> Result<Vec<(String, String)>> {
        let mut query = self
            .db
            .prepare_cached("SELECT id, name FROM categories WHERE source_id = ?1 AND kind = ?2 ORDER BY position")?;
        let rows = query.query_map([source_id, kind.code()], |row| Ok((row.get(0)?, row.get(1)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The categories with the user's choices, pinned ones first, and whether
    /// each is hidden.
    pub fn categories(&self, source_id: i64, kind: Kind) -> Result<Vec<(Category, bool)>> {
        let mut query = self.db.prepare_cached(
            "SELECT c.id, c.name, coalesce(p.pinned, 0), coalesce(p.hidden, 0),
                (SELECT count(*) FROM item_categories l
                 WHERE l.source_id = c.source_id AND l.kind = c.kind AND l.category_id = c.id)
             FROM categories c
             LEFT JOIN category_choices p ON p.source_id = c.source_id AND p.kind = c.kind AND p.category_id = c.id
             WHERE c.source_id = ?1 AND c.kind = ?2
             ORDER BY coalesce(p.pinned, 0) DESC, c.position",
        )?;
        let rows = query.query_map([source_id, kind.code()], |row| {
            let count: i64 = row.get(4)?;
            Ok((Category { id: row.get(0)?, name: row.get(1)?, pinned: row.get(2)?, count: count as u64 }, row.get(3)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn choose_category(&self, source_id: i64, kind: Kind, id: &str, column: &'static str, on: bool) -> Result<()> {
        self.db.execute(
            &format!(
                "INSERT INTO category_choices (source_id, kind, category_id, {column}) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT DO UPDATE SET {column} = excluded.{column}"
            ),
            params![source_id, kind.code(), id, on],
        )?;
        Ok(())
    }

    pub fn hidden_categories(&self, source_id: i64, kind: Kind) -> Result<Vec<String>> {
        let mut query = self.db.prepare_cached(
            "SELECT category_id FROM category_choices WHERE source_id = ?1 AND kind = ?2 AND hidden = 1",
        )?;
        let rows = query.query_map([source_id, kind.code()], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// `order` is one of the engine's own clauses.
    #[allow(clippy::too_many_arguments)]
    pub fn items(
        &self,
        source_id: i64,
        kind: Kind,
        category: Option<&str>,
        order: &'static str,
        offset: u64,
        limit: u64,
        veil: &Veil,
    ) -> Result<Vec<Item>> {
        // The two forms let SQLite start from the category's own index.
        let from = if category.is_some() {
            "item_categories l JOIN items i ON i.source_id = l.source_id AND i.kind = l.kind AND i.id = l.item_id
             WHERE l.source_id = :source AND l.kind = :kind AND l.category_id = :category"
        } else {
            "items i WHERE i.source_id = :source AND i.kind = :kind AND :category IS NULL"
        };
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {ITEM} FROM {from} AND {} ORDER BY {order} LIMIT :limit OFFSET :offset",
            veil.visible()
        ))?;
        let rows = query.query_map(
            named_params! {
                ":source": source_id, ":kind": kind.code(), ":category": category,
                ":hidden": json(&veil.hidden), ":adult": json(&veil.adult), ":locked": veil.locked,
                ":limit": limit as i64, ":offset": offset as i64,
            },
            read_item,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The titles with a date, latest added first.
    pub fn latest(&self, source_id: i64, kind: Kind, limit: u64, veil: &Veil) -> Result<Vec<Item>> {
        // With restrictions SQLite would rather sort the whole kind.
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {ITEM} FROM items i INDEXED BY items_added
             WHERE i.source_id = :source AND i.kind = :kind AND i.added IS NOT NULL AND {}
             ORDER BY i.added DESC, i.position LIMIT :limit",
            veil.visible()
        ))?;
        let rows = query.query_map(
            named_params! {
                ":source": source_id, ":kind": kind.code(), ":limit": limit as i64,
                ":hidden": json(&veil.hidden), ":adult": json(&veil.adult), ":locked": veil.locked,
            },
            read_item,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Best matches first: the exact name, names starting with the query,
    /// names with a word starting like its first word, then the rest.
    pub fn search(
        &self,
        source_id: i64,
        kind: Kind,
        category: Option<&str>,
        tokens: &[String],
        limit: u64,
        veil: &Veil,
    ) -> Result<Vec<Item>> {
        // Without a real limit every match has to be checked anyway.
        if veil.restricts() && category.is_none() && limit <= 1000 {
            // Checking every match takes most of the time: rank them first, then
            // check from the best. When these are not enough, start over below.
            let asked = limit.saturating_mul(8);
            let ranked = self.search(source_id, kind, None, tokens, asked, &Veil::default())?;
            let all = (ranked.len() as u64) < asked;
            let mut found = Vec::new();
            for item in ranked {
                if found.len() as u64 == limit {
                    break;
                }
                if self.passes(source_id, kind, &item.id, veil)? {
                    found.push(item);
                }
            }
            if all || found.len() as u64 == limit {
                return Ok(found);
            }
        }
        let words: String = (0..tokens.len()).map(|at| format!(" AND instr(i.search, :word{at}) > 0")).collect();
        let visible = veil.visible();
        let sql = format!(
            "SELECT {ITEM} FROM items i WHERE i.source_id = :source AND i.kind = :kind {words} AND {visible}
                 AND (:category IS NULL OR EXISTS (
                     SELECT 1 FROM item_categories l WHERE l.source_id = i.source_id AND l.kind = i.kind
                         AND l.item_id = i.id AND l.category_id = :category))
             ORDER BY CASE
                 WHEN i.search = :all THEN 0
                 WHEN substr(i.search, 1, length(:all)) = :all THEN 1
                 WHEN substr(i.search, 1, length(:word0)) = :word0 OR instr(i.search, ' ' || :word0) > 0 THEN 2
                 ELSE 3 END, length(i.search), i.search
             LIMIT :limit"
        );
        let mut query = self.db.prepare_cached(&sql)?;
        let (all, hidden, adult) = (tokens.join(" "), json(&veil.hidden), json(&veil.adult));
        let names: Vec<String> = (0..tokens.len()).map(|at| format!(":word{at}")).collect();
        let (code, limit) = (kind.code(), limit as i64);
        let mut values: Vec<(&str, &dyn rusqlite::ToSql)> = vec![
            (":source", &source_id),
            (":kind", &code),
            (":category", &category),
            (":all", &all),
            (":hidden", &hidden),
            (":adult", &adult),
            (":locked", &veil.locked),
            (":limit", &limit),
        ];
        values.extend(names.iter().zip(tokens).map(|(name, token)| (name.as_str(), token as &dyn rusqlite::ToSql)));
        let rows = query.query_map(values.as_slice(), read_item)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn item(&self, source_id: i64, kind: Kind, id: &str) -> Result<Option<(Item, Option<String>)>> {
        let sql =
            format!("SELECT {ITEM}, i.extension FROM items i WHERE i.source_id = ?1 AND i.kind = ?2 AND i.id = ?3");
        let mut query = self.db.prepare_cached(&sql)?;
        Ok(query.query_row(params![source_id, kind.code(), id], |row| Ok((read_item(row)?, row.get(9)?))).optional()?)
    }

    /// Its categories, in the provider's order.
    pub fn categories_of(&self, source_id: i64, kind: Kind, id: &str) -> Result<Vec<String>> {
        let mut query = self.db.prepare_cached(
            "SELECT c.id FROM item_categories l
             JOIN categories c ON c.source_id = l.source_id AND c.kind = l.kind AND c.id = l.category_id
             WHERE l.source_id = ?1 AND l.kind = ?2 AND l.item_id = ?3 ORDER BY c.position",
        )?;
        let rows = query.query_map(params![source_id, kind.code(), id], |row| row.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn is_visible(&self, source_id: i64, kind: Kind, id: &str, veil: &Veil) -> Result<bool> {
        Ok(self.lists(source_id, kind, id)? && self.passes(source_id, kind, id, veil)?)
    }

    /// Whether the catalogue has this title.
    pub fn lists(&self, source_id: i64, kind: Kind, id: &str) -> Result<bool> {
        let mut query = self.db.prepare_cached("SELECT 1 FROM items WHERE source_id = ?1 AND kind = ?2 AND id = ?3")?;
        Ok(query.exists(params![source_id, kind.code(), id])?)
    }

    /// Whether the restrictions let a title of the catalogue through. `VISIBLE`
    /// for one title: a single small query, where SQLite would read the lists of
    /// the veil again for each.
    pub fn passes(&self, source_id: i64, kind: Kind, id: &str, veil: &Veil) -> Result<bool> {
        if !veil.restricts() {
            return Ok(true);
        }
        let mut query = self.db.prepare_cached(
            "SELECT c.category_id, EXISTS (SELECT 1 FROM categories k
                 WHERE k.source_id = c.source_id AND k.kind = c.kind AND k.id = c.category_id)
             FROM item_categories c WHERE c.source_id = ?1 AND c.kind = ?2 AND c.item_id = ?3",
        )?;
        let mut rows = query.query(params![source_id, kind.code(), id])?;
        let (mut shown, mut named) = (false, false);
        while let Some(row) = rows.next()? {
            let category: String = row.get(0)?;
            if veil.adult.contains(&category) {
                return Ok(false);
            }
            shown |= !veil.hidden.contains(&category);
            named |= row.get::<_, bool>(1)?;
        }
        Ok(shown && (named || !veil.locked))
    }

    pub fn address(&self, source_id: i64, item_id: &str) -> Result<Option<Vec<u8>>> {
        let mut query =
            self.db.prepare_cached("SELECT address FROM addresses WHERE source_id = ?1 AND item_id = ?2")?;
        Ok(query.query_row(params![source_id, item_id], |row| row.get(0)).optional()?)
    }

    /// A page's JSON and when it was fetched.
    pub fn details(&self, source_id: i64, kind: Kind, id: &str) -> Result<Option<(String, i64)>> {
        let mut query = self.db.prepare_cached(
            "SELECT json, fetched_at FROM details WHERE source_id = ?1 AND kind = ?2 AND item_id = ?3",
        )?;
        Ok(query.query_row(params![source_id, kind.code(), id], |row| Ok((row.get(0)?, row.get(1)?))).optional()?)
    }

    /// When a page was fetched, without reading it.
    pub fn details_at(&self, source_id: i64, kind: Kind, id: &str) -> Result<Option<i64>> {
        let mut query = self
            .db
            .prepare_cached("SELECT fetched_at FROM details WHERE source_id = ?1 AND kind = ?2 AND item_id = ?3")?;
        Ok(query.query_row(params![source_id, kind.code(), id], |row| row.get(0)).optional()?)
    }

    pub fn set_details(&self, source_id: i64, kind: Kind, id: &str, json: &str, now: i64) -> Result<()> {
        self.db.execute(
            "INSERT OR REPLACE INTO details VALUES (?1, ?2, ?3, ?4, ?5)",
            params![source_id, kind.code(), id, json, now],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------- user lists --

    pub fn save(&self, list: i64, item: &Item, now: i64) -> Result<()> {
        self.db.execute(
            "INSERT OR IGNORE INTO saved VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![list, item.source_id, item.kind.code(), item.id, item.name, item.image, now],
        )?;
        Ok(())
    }

    pub fn unsave(&self, list: i64, source_id: i64, kind: Kind, id: &str) -> Result<()> {
        self.db.execute(
            "DELETE FROM saved WHERE list = ?1 AND source_id = ?2 AND kind = ?3 AND item_id = ?4",
            params![list, source_id, kind.code(), id],
        )?;
        Ok(())
    }

    /// Latest first, whether the provider still has each, and when it was
    /// saved in epoch milliseconds.
    pub fn saved(&self, list: i64) -> Result<Vec<(Item, bool, i64)>> {
        let mut query = self.db.prepare_cached(
            "SELECT s.source_id, s.kind, s.item_id, coalesce(i.name, s.name), coalesce(i.image, s.image),
                    i.number, i.added, i.rating, coalesce(i.archive_days, 0), i.id IS NOT NULL,
                    s.saved_at
             FROM saved s LEFT JOIN items i ON i.source_id = s.source_id AND i.kind = s.kind AND i.id = s.item_id
             WHERE s.list = ?1 ORDER BY s.saved_at DESC, s.item_id",
        )?;
        let rows = query.query_map([list], |row| Ok((read_item(row)?, row.get(9)?, row.get(10)?)))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ------------------------------------------------------------ progress --

    pub fn save_progress(&mut self, rows: &[ProgressRow]) -> Result<()> {
        let write = self.db.transaction()?;
        {
            let mut save = write
                .prepare_cached("INSERT OR REPLACE INTO progress VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)")?;
            for row in rows {
                let Resume { position, duration, completed, updated_at } = row.resume;
                save.execute(params![
                    row.source_id,
                    row.series_id,
                    row.item_id,
                    row.name,
                    row.label,
                    row.image,
                    position,
                    duration,
                    completed,
                    updated_at
                ])?;
            }
        }
        write.commit()?;
        Ok(())
    }

    /// Every episode watched of a series, or a film's own entry with an empty
    /// `series_id` and its id.
    pub fn progress(&self, source_id: i64, series_id: &str, item_id: Option<&str>) -> Result<HashMap<String, Resume>> {
        let rows = self.progress_rows(source_id, series_id, item_id)?;
        Ok(rows.into_iter().map(|row| (row.item_id, row.resume)).collect())
    }

    /// The same, whole.
    pub fn progress_rows(&self, source_id: i64, series_id: &str, item_id: Option<&str>) -> Result<Vec<ProgressRow>> {
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {PROGRESS} FROM progress WHERE source_id = ?1 AND series_id = ?2 AND (?3 IS NULL OR item_id = ?3)"
        ))?;
        let rows = query.query_map(params![source_id, series_id, item_id], read_progress)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Unfinished films and the latest episode of each series, latest first.
    pub fn recent(&self) -> Result<Vec<ProgressRow>> {
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {PROGRESS} FROM (
                SELECT *, row_number() OVER (
                    PARTITION BY source_id, series_id, iif(series_id = '', item_id, '')
                    ORDER BY updated_at DESC, item_id DESC) AS place
                FROM progress)
             WHERE place = 1 AND (series_id <> '' OR completed = 0)
             ORDER BY updated_at DESC, item_id DESC"
        ))?;
        let rows = query.query_map([], read_progress)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn save_channel(&self, source_id: i64, id: &str, now: i64) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO watched_channels VALUES (?1, ?2, ?3)", params![source_id, id, now])?;
        Ok(())
    }

    /// The channels watched that the provider still has, latest first.
    pub fn watched_channels(&self) -> Result<Vec<Item>> {
        // CROSS keeps the order of the tables: these few first, not every channel.
        let mut query = self.db.prepare_cached(&format!(
            "SELECT {ITEM} FROM watched_channels w
             CROSS JOIN items i ON i.source_id = w.source_id AND i.kind = ?1 AND i.id = w.item_id
             ORDER BY w.watched_at DESC, i.id"
        ))?;
        let rows = query.query_map([Kind::Live.code()], read_item)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn forget_progress(&self, source_id: i64, series_id: &str, item_id: Option<&str>) -> Result<()> {
        self.db.execute(
            "DELETE FROM progress WHERE source_id = ?1 AND series_id = ?2 AND (?3 IS NULL OR item_id = ?3)",
            params![source_id, series_id, item_id],
        )?;
        Ok(())
    }

    // ------------------------------------------------------------ settings --

    pub fn settings(&self) -> Result<Option<String>> {
        Ok(self.db.query_row("SELECT json FROM settings WHERE id = 1", [], |row| row.get(0)).optional()?)
    }

    pub fn set_settings(&self, json: &str) -> Result<()> {
        self.db.execute("INSERT OR REPLACE INTO settings VALUES (1, ?1)", [json])?;
        Ok(())
    }
}

fn migrate(db: &mut Connection) -> Result<()> {
    let version = |db: &Connection| db.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0));
    let known = MIGRATIONS.len() as i64;
    if version(db)? == known {
        return Ok(());
    }
    // Another process may be doing the same: look again once alone.
    let write = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let from = version(&write)?;
    if from > known {
        return Err(Error::NewerDatabase);
    }
    for migration in &MIGRATIONS[from as usize..] {
        write.execute_batch(migration)?;
    }
    write.pragma_update(None, "user_version", known)?;
    write.commit()?;
    Ok(())
}

/// What differs between a new catalogue and the database.
struct Changes<'a> {
    listings: Vec<ListingChanges<'a>>,
    addresses_gone: Vec<String>,
    addresses: BTreeMap<&'a str, &'a str>,
    /// Id and JSON.
    shows: Vec<(&'a str, String)>,
}

struct ListingChanges<'a> {
    kind: Kind,
    /// All of them, when one differs: they are few.
    categories: Option<&'a [(String, String)]>,
    gone: Vec<String>,
    /// With its position, and whether an index has to follow.
    titles: Vec<(&'a CatalogRow, i64, bool)>,
    /// Category and title, as `links`.
    unlinked: Vec<(String, String)>,
    links: Vec<(&'a str, &'a str)>,
}

impl<'a> Changes<'a> {
    fn find(
        db: &Connection,
        source_id: i64,
        catalog: &'a Catalog,
        unseal: impl Fn(&str, Vec<u8>) -> Result<String>,
    ) -> Result<Self> {
        let listings = Kind::ALL
            .into_iter()
            .map(|kind| ListingChanges::find(db, source_id, kind, catalog.listing(kind)))
            .collect::<Result<_>>()?;

        let mut addresses: BTreeMap<&str, &str> = Kind::ALL
            .into_iter()
            .flat_map(|kind| &catalog.listing(kind).rows)
            .filter_map(|row| Some((row.id.as_str(), row.address.as_deref()?)))
            .chain(catalog.episode_addresses.iter().map(|(id, address)| (id.as_str(), address.as_str())))
            .collect();
        let mut addresses_gone = Vec::new();
        let mut query = db.prepare("SELECT item_id, address FROM addresses WHERE source_id = ?1")?;
        let mut rows = query.query([source_id])?;
        while let Some(row) = rows.next()? {
            let id: String = row.get(0)?;
            match addresses.get(id.as_str()) {
                None => addresses_gone.push(id),
                Some(new) => {
                    // One that cannot be read any more is written again.
                    if unseal(&id, row.get(1)?).is_ok_and(|old| old == *new) {
                        addresses.remove(id.as_str());
                    }
                }
            }
        }

        let mut shows = Vec::new();
        let mut same =
            db.prepare("SELECT 1 FROM details WHERE source_id = ?1 AND kind = ?2 AND item_id = ?3 AND json = ?4")?;
        for show in &catalog.shows {
            let json = serde_json::to_string(show).map_err(|_| Error::InvalidResponse)?;
            if !same.exists(params![source_id, Kind::Series.code(), show.id, json])? {
                shows.push((show.id.as_str(), json));
            }
        }
        Ok(Self { listings, addresses_gone, addresses, shows })
    }

    fn write(
        &self,
        write: &Transaction,
        source_id: i64,
        now: i64,
        seal: impl Fn(&str, &str) -> Result<Vec<u8>>,
    ) -> Result<()> {
        for listing in &self.listings {
            listing.write(write, source_id)?;
        }
        let mut remove = write.prepare("DELETE FROM addresses WHERE source_id = ?1 AND item_id = ?2")?;
        for id in &self.addresses_gone {
            remove.execute(params![source_id, id])?;
        }
        let mut address = write.prepare("INSERT OR REPLACE INTO addresses VALUES (?1, ?2, ?3)")?;
        for (id, value) in &self.addresses {
            address.execute(params![source_id, id, seal(id, value)?])?;
        }
        let mut details = write.prepare("INSERT OR REPLACE INTO details VALUES (?1, ?2, ?3, ?4, ?5)")?;
        for (id, json) in &self.shows {
            details.execute(params![source_id, Kind::Series.code(), id, json, now])?;
        }
        write.execute(
            "DELETE FROM details WHERE source_id = ?1 AND NOT EXISTS (SELECT 1 FROM items i
                WHERE i.source_id = details.source_id AND i.kind = details.kind AND i.id = details.item_id)",
            [source_id],
        )?;
        Ok(())
    }
}

impl<'a> ListingChanges<'a> {
    /// The database and the new listing are gone through side by side, both in
    /// the order of their keys.
    fn find(db: &Connection, source_id: i64, kind: Kind, listing: &'a Listing) -> Result<Self> {
        let of_kind = [source_id, kind.code()];
        let categories: Vec<(String, String)> = db
            .prepare("SELECT id, name FROM categories WHERE source_id = ?1 AND kind = ?2 ORDER BY position")?
            .query_map(of_kind, |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect::<rusqlite::Result<_>>()?;
        let categories = (categories != listing.categories).then_some(&listing.categories[..]);

        let mut by_id: Vec<usize> = (0..listing.rows.len()).collect();
        by_id.sort_unstable_by_key(|at| &listing.rows[*at].id);
        let id_of = |at: &usize| listing.rows[*at].id.as_str();
        let mut gone = Vec::new();
        let mut places = vec![None; listing.rows.len()];
        // Whether the title is the same, and what the indexes hold of it.
        let mut same = vec![(false, false); listing.rows.len()];
        let mut query = db.prepare(
            "SELECT id, position, name, search, image, number, added, rating, archive_days, extension
             FROM items WHERE source_id = ?1 AND kind = ?2 ORDER BY id",
        )?;
        let mut rows = query.query(of_kind)?;
        let mut new = by_id.iter().copied().peekable();
        while let Some(old) = rows.next()? {
            let text = |column| old.get_ref(column)?.as_str_or_null().map_err(rusqlite::Error::from);
            let id = text(0)?.unwrap_or_default();
            while new.next_if(|at| id_of(at) < id).is_some() {}
            let Some(at) = new.next_if(|at| id_of(at) == id) else {
                gone.push(id.to_owned());
                continue;
            };
            let row = &listing.rows[at];
            places[at] = Some(old.get(1)?);
            let indexed = text(3)? == Some(&row.search) && old.get::<_, Option<i64>>(6)? == row.added;
            let whole = indexed
                && text(2)? == Some(&row.name)
                && text(4)? == row.image.as_deref()
                && old.get::<_, Option<i64>>(5)? == row.number
                && old.get::<_, Option<f64>>(7)? == row.rating
                && old.get::<_, i64>(8)? == row.archive_days
                && text(9)? == row.extension.as_deref();
            same[at] = (whole, indexed);
        }
        let positions = positions(&places);
        let titles = by_id
            .iter()
            .filter(|at| !same[**at].0 || places[**at] != Some(positions[**at]))
            .map(|at| (&listing.rows[*at], positions[*at], !same[*at].1))
            .collect();

        let mut new: Vec<(&str, &str)> = listing
            .rows
            .iter()
            .flat_map(|row| row.categories.iter().map(|category| (category.as_str(), row.id.as_str())))
            .collect();
        new.sort_unstable();
        new.dedup();
        let mut new = new.into_iter().peekable();
        let (mut unlinked, mut links) = (Vec::new(), Vec::new());
        let mut query = db.prepare(
            "SELECT category_id, item_id FROM item_categories
             WHERE source_id = ?1 AND kind = ?2 ORDER BY category_id, item_id",
        )?;
        let mut rows = query.query(of_kind)?;
        while let Some(row) = rows.next()? {
            let text = |column| row.get_ref(column)?.as_str().map_err(rusqlite::Error::from);
            let old = (text(0)?, text(1)?);
            links.extend(std::iter::from_fn(|| new.next_if(|link| *link < old)));
            if new.next_if(|link| *link == old).is_none() {
                unlinked.push((old.0.to_owned(), old.1.to_owned()));
            }
        }
        links.extend(new);
        Ok(Self { kind, categories, gone, titles, unlinked, links })
    }

    fn write(&self, write: &Transaction, source_id: i64) -> Result<()> {
        let code = self.kind.code();
        if let Some(categories) = self.categories {
            write.execute("DELETE FROM categories WHERE source_id = ?1 AND kind = ?2", [source_id, code])?;
            let mut category = write.prepare_cached("INSERT INTO categories VALUES (?1, ?2, ?3, ?4, ?5)")?;
            for (position, (id, name)) in categories.iter().enumerate() {
                category.execute(params![source_id, code, id, position as i64, name])?;
            }
        }
        let mut remove = write.prepare_cached("DELETE FROM items WHERE source_id = ?1 AND kind = ?2 AND id = ?3")?;
        for id in &self.gone {
            remove.execute(params![source_id, code, id])?;
        }
        let mut put =
            write.prepare_cached("INSERT INTO items VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)")?;
        // Leaves the indexes alone.
        let mut update = write.prepare_cached(
            "UPDATE items SET position = ?4, name = ?5, image = ?6, number = ?7, rating = ?8, archive_days = ?9,
                extension = ?10 WHERE source_id = ?1 AND kind = ?2 AND id = ?3",
        )?;
        for (row, position, indexed) in &self.titles {
            let CatalogRow { id, name, search, image, number, added, rating, archive_days, extension, .. } = row;
            if *indexed {
                // Not OR REPLACE: it copies every page it touches to a journal first.
                remove.execute(params![source_id, code, id])?;
                put.execute(params![
                    source_id,
                    code,
                    id,
                    position,
                    name,
                    search,
                    image,
                    number,
                    added,
                    rating,
                    archive_days,
                    extension
                ])?;
            } else {
                update.execute(params![
                    source_id,
                    code,
                    id,
                    position,
                    name,
                    image,
                    number,
                    rating,
                    archive_days,
                    extension
                ])?;
            }
        }
        let mut unlink = write.prepare_cached(
            "DELETE FROM item_categories WHERE source_id = ?1 AND kind = ?2 AND category_id = ?3 AND item_id = ?4",
        )?;
        for (category, item) in &self.unlinked {
            unlink.execute(params![source_id, code, category, item])?;
        }
        let mut link = write.prepare_cached("INSERT INTO item_categories VALUES (?1, ?2, ?3, ?4)")?;
        for (category, item) in &self.links {
            link.execute(params![source_id, code, category, item])?;
        }
        Ok(())
    }
}

/// Where each title goes, given where it is: any numbers that go up. From the
/// end, since most new titles come first: the others then stay where they are.
fn positions(places: &[Option<i64>]) -> Vec<i64> {
    let after = places.iter().flatten().max().map_or(0, |last| last + 1);
    let mut next = after + places.len() as i64;
    let mut positions: Vec<i64> = places
        .iter()
        .rev()
        .map(|place| {
            next = place.filter(|place| *place < next).unwrap_or(next - 1);
            next
        })
        .collect();
    positions.reverse();
    positions
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_of_the_first_version_keeps_what_it_holds() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(MIGRATIONS[0]).unwrap();
        db.pragma_update(None, "user_version", 1).unwrap();
        db.execute_batch(
            "INSERT INTO sources (name, type, secret) VALUES ('TV', 0, 's');
             INSERT INTO saved VALUES (0, 1, 1, '7', 'Film', NULL, 5);",
        )
        .unwrap();
        migrate(&mut db).unwrap();
        let store = Store { db };
        assert_eq!(store.saved(0).unwrap().len(), 1);
        store.save_channel(1, "3", 9).unwrap();
        assert!(store.watched_channels().unwrap().is_empty());
        // Fails without the index it asks for.
        assert!(store.latest(1, Kind::Movie, 1, &Veil::default()).unwrap().is_empty());
    }

    #[test]
    fn a_reader_refuses_to_write_and_sees_what_was_written() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("a.db");
        let (writer, reader) = (Store::open(&path).unwrap(), Store::open_reader(&path).unwrap());
        assert!(reader.set_settings("no").is_err());
        writer.set_settings("yes").unwrap();
        assert_eq!(reader.settings().unwrap().as_deref(), Some("yes"));
    }

    const KEY: &str = "key ";

    fn seal(item: &str, address: &str) -> Result<Vec<u8>> {
        Ok(format!("{KEY}{item} {address}").into())
    }

    fn unseal(item: &str, sealed: Vec<u8>) -> Result<String> {
        let text = String::from_utf8(sealed).unwrap();
        text.strip_prefix(&format!("{KEY}{item} ")).map(str::to_owned).ok_or(Error::EmptyCatalog)
    }

    fn put(store: &mut Store, source: i64, catalog: &Catalog) -> Result<()> {
        store.replace_catalog(source, 0, 9, catalog, seal, unseal)
    }

    /// A store in a file, with two sources.
    fn store() -> (tempfile::TempDir, Store) {
        let folder = tempfile::tempdir().unwrap();
        let store = Store::open(&folder.path().join("db")).unwrap();
        for secret in ["a", "b"] {
            store.add_source("TV", SourceType::M3u, secret, &[]).unwrap();
        }
        (folder, store)
    }

    fn catalog(kind: Kind, ids: &[&str]) -> Catalog {
        let mut listing = Listing::default();
        for id in ids {
            listing.add(CatalogRow {
                id: id.to_string(),
                name: format!("Title {id}"),
                categories: vec!["1".into()],
                address: Some(format!("http://cdn.example/{id}")),
                ..Default::default()
            });
        }
        let mut catalog = Catalog::default();
        match kind {
            Kind::Live => catalog.live = listing,
            Kind::Movie => catalog.movies = listing,
            Kind::Series => catalog.series = listing,
        }
        catalog
    }

    fn positions_of(store: &Store, kind: Kind) -> Vec<(String, i64)> {
        let mut query = store.db.prepare("SELECT id, position FROM items WHERE kind = ?1 ORDER BY position").unwrap();
        query.query_map([kind.code()], |row| Ok((row.get(0)?, row.get(1)?))).unwrap().map(Result::unwrap).collect()
    }

    /// Everything the database holds of a source is what `catalog` says.
    fn assert_holds(store: &Store, source: i64, catalog: &Catalog) {
        for kind in Kind::ALL {
            let listing = catalog.listing(kind);
            assert_eq!(store.category_names(source, kind).unwrap(), listing.categories);
            let mut query = store
                .db
                .prepare(
                    "SELECT id, name, search, image, number, added, rating, archive_days, extension
                     FROM items WHERE source_id = ?1 AND kind = ?2 ORDER BY position",
                )
                .unwrap();
            let rows = query.query_map([source, kind.code()], |row| {
                Ok(CatalogRow {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    search: row.get(2)?,
                    image: row.get(3)?,
                    number: row.get(4)?,
                    added: row.get(5)?,
                    rating: row.get(6)?,
                    archive_days: row.get(7)?,
                    extension: row.get(8)?,
                    ..Default::default()
                })
            });
            let rows: Vec<_> = rows.unwrap().map(Result::unwrap).collect();
            let bare = |row: &CatalogRow| CatalogRow { categories: vec![], address: None, ..row.clone() };
            assert_eq!(rows, listing.rows.iter().map(bare).collect::<Vec<_>>());

            let mut query =
                store.db.prepare("SELECT item_id, category_id FROM item_categories WHERE source_id = ?1 AND kind = ?2");
            let links = query.as_mut().unwrap().query_map([source, kind.code()], |row| Ok((row.get(0)?, row.get(1)?)));
            let mut links: Vec<(String, String)> = links.unwrap().map(Result::unwrap).collect();
            links.sort();
            let of_row = |row: &CatalogRow| row.categories.iter().map(|id| (row.id.clone(), id.clone())).collect();
            let mut expected: Vec<(String, String)> = listing.rows.iter().flat_map::<Vec<_>, _>(of_row).collect();
            expected.sort();
            expected.dedup();
            assert_eq!(links, expected);
        }

        let mut addresses: HashMap<String, String> = catalog.episode_addresses.iter().cloned().collect();
        for row in Kind::ALL.into_iter().flat_map(|kind| &catalog.listing(kind).rows) {
            addresses.extend(row.address.clone().map(|address| (row.id.clone(), address)));
        }
        let count = "SELECT count(*) FROM addresses WHERE source_id = ?1";
        assert_eq!(store.db.query_row(count, [source], |row| row.get::<_, i64>(0)).unwrap(), addresses.len() as i64);
        for (id, address) in addresses {
            assert_eq!(unseal(&id, store.address(source, &id).unwrap().unwrap()).unwrap(), address);
        }
        // A page opened before stays as long as its title.
        let orphan = "SELECT 1 FROM details WHERE source_id = ?1 AND item_id NOT IN (SELECT id FROM items i
            WHERE i.source_id = details.source_id AND i.kind = details.kind)";
        assert!(!store.db.prepare(orphan).unwrap().exists([source]).unwrap());
        for show in &catalog.shows {
            let (json, _) = store.details(source, Kind::Series, &show.id).unwrap().unwrap();
            assert_eq!(json, serde_json::to_string(show).unwrap());
        }
        assert_eq!(store.source(source).unwrap().source.synced_at, Some(9));
    }

    /// Few different values, so that titles come back, move and change.
    fn random_catalog(random: &mut impl FnMut(u64) -> u64) -> Catalog {
        let mut catalog = Catalog::default();
        for kind in Kind::ALL {
            let mut listing = Listing::default();
            for _ in 0..random(4) {
                listing.add_category(&random(5).to_string(), ["News", "Films", "Kids"][random(3) as usize]);
            }
            for _ in 0..random(30) {
                let id = format!("{}{}", kind.code(), random(40));
                listing.add(CatalogRow {
                    name: format!("Title {id}{}", ["", "", "", " é"][random(4) as usize]),
                    categories: (0..1 + random(3)).map(|_| random(5).to_string()).collect(),
                    image: (random(4) == 0).then(|| "http://img.example/1.jpg".into()),
                    number: (random(4) == 0).then(|| random(3) as i64),
                    added: (random(4) == 0).then(|| random(3) as i64),
                    rating: (random(4) == 0).then(|| random(3) as f64 / 2.),
                    archive_days: i64::from(random(4) == 0),
                    extension: (random(4) == 0).then(|| "mkv".into()),
                    address: (random(2) == 0).then(|| format!("http://cdn.example/{id}/{}", random(3) / 2)),
                    id,
                    ..Default::default()
                });
            }
            match kind {
                Kind::Live => catalog.live = listing,
                Kind::Movie => catalog.movies = listing,
                Kind::Series => catalog.series = listing,
            }
        }
        for row in catalog.series.rows.iter().step_by(2) {
            let details = crate::model::Details { name: random(2).to_string(), ..Default::default() };
            catalog.shows.push(crate::model::Series { id: row.id.clone(), details, ..Default::default() });
            catalog.episode_addresses.push((format!("e{}", row.id), format!("http://cdn.example/{}", random(2))));
        }
        catalog
    }

    #[test]
    fn whatever_was_there_the_new_catalogue_takes_its_place() {
        let mut state = 7_u64;
        let mut random = move |below: u64| {
            state = state.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % below
        };
        let (_folder, mut store) = store();
        let mut current = [Catalog::default(), Catalog::default()];
        for source in [1, 2] {
            put(&mut store, source, &Catalog::default()).unwrap();
        }
        for _ in 0..400 {
            let at = random(2) as usize;
            current[at] = random_catalog(&mut random);
            put(&mut store, at as i64 + 1, &current[at]).unwrap();
            assert_holds(&store, 1, &current[0]);
            assert_holds(&store, 2, &current[1]);
        }
    }

    #[test]
    fn titles_that_did_not_change_are_not_written() {
        let (_folder, mut store) = store();
        put(&mut store, 1, &catalog(Kind::Movie, &["a", "b", "c", "d"])).unwrap();
        let written = store.db.total_changes();
        put(&mut store, 1, &catalog(Kind::Movie, &["a", "b", "c", "d"])).unwrap();
        assert_eq!(store.db.total_changes() - written, 1, "the date alone");

        let new = catalog(Kind::Movie, &["y", "z", "a", "c", "d"]);
        put(&mut store, 1, &new).unwrap();
        let expected = [("y", -2), ("z", -1), ("a", 0), ("c", 2), ("d", 3)];
        assert_eq!(positions_of(&store, Kind::Movie), expected.map(|(id, at)| (id.to_owned(), at)));
        assert_holds(&store, 1, &new);
    }

    #[test]
    fn a_write_during_the_comparison_is_seen() {
        let (folder, mut store) = store();
        put(&mut store, 1, &catalog(Kind::Live, &["a", "b"])).unwrap();
        // `unseal` is called in the middle of the comparison.
        let during = |store: &mut Store, sql: &str| {
            let other = Store::open(&folder.path().join("db")).unwrap();
            let sql = std::cell::Cell::new(Some(sql));
            let new = catalog(Kind::Live, &["b", "a"]);
            let result = store.replace_catalog(1, 0, 9, &new, seal, |item, sealed| {
                if let Some(sql) = sql.take() {
                    other.db.execute_batch(sql).unwrap();
                }
                unseal(item, sealed)
            });
            result.map(|()| assert_holds(store, 1, &new))
        };
        during(&mut store, "DELETE FROM items; UPDATE addresses SET address = x'00' WHERE item_id = 'a'").unwrap();
        assert!(matches!(
            during(&mut store, "UPDATE sources SET revision = 1 WHERE id = 1"),
            Err(Error::SourceChanged)
        ));
        store.db.execute("UPDATE sources SET revision = 0", []).unwrap();
        assert!(matches!(during(&mut store, "DELETE FROM sources WHERE id = 1"), Err(Error::SourceChanged)));
        assert!(!store.has_items(1).unwrap());
    }

    #[test]
    fn a_catalogue_saved_halfway_leaves_the_old_one() {
        let (_folder, mut store) = store();
        let old = catalog(Kind::Live, &["a", "b"]);
        put(&mut store, 1, &old).unwrap();
        let new = catalog(Kind::Movie, &["c"]);
        let failed = store.replace_catalog(1, 0, 10, &new, |_, _| Err(Error::EmptyCatalog), unseal);
        assert!(failed.is_err());
        assert_holds(&store, 1, &old);
    }
}
