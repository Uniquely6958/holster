use rusqlite::{params, Connection, OptionalExtension, Result};
use std::{path::Path, time::Duration};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub created_at: String,
    pub archive_status: String,
    pub archive_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tag {
    pub id: i64,
    pub name: String,
    pub parent_id: Option<i64>,
}

pub struct Database {
    connection: Connection,
}

impl Database {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let connection = Connection::open(path)?;
        Self::from_connection(connection)
    }

    pub fn in_memory() -> Result<Self> {
        Self::from_connection(Connection::open_in_memory()?)
    }

    fn from_connection(connection: Connection) -> Result<Self> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS links (
                 id INTEGER PRIMARY KEY,
                 url TEXT NOT NULL,
                 normalized_url TEXT NOT NULL UNIQUE,
                 title TEXT NOT NULL,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                 archive_status TEXT NOT NULL DEFAULT 'none'
                     CHECK (archive_status IN ('none', 'queued', 'running', 'ready', 'failed')),
                 archive_path TEXT
             );
             CREATE TABLE IF NOT EXISTS tags (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL CHECK (length(trim(name)) > 0),
                 parent_id INTEGER REFERENCES tags(id) ON DELETE RESTRICT
             );
             CREATE UNIQUE INDEX IF NOT EXISTS tags_unique_sibling
                 ON tags (ifnull(parent_id, 0), name COLLATE NOCASE);
             CREATE INDEX IF NOT EXISTS tags_parent_idx ON tags(parent_id);
             CREATE TABLE IF NOT EXISTS link_tags (
                 link_id INTEGER NOT NULL REFERENCES links(id) ON DELETE CASCADE,
                 tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                 PRIMARY KEY (link_id, tag_id)
             );
             CREATE INDEX IF NOT EXISTS link_tags_tag_idx ON link_tags(tag_id, link_id);
             CREATE VIRTUAL TABLE IF NOT EXISTS link_search USING fts5(title, content='links', content_rowid='id');
             CREATE TRIGGER IF NOT EXISTS links_search_insert AFTER INSERT ON links BEGIN
                 INSERT INTO link_search(rowid, title) VALUES (new.id, new.title);
             END;
             CREATE TRIGGER IF NOT EXISTS links_search_delete AFTER DELETE ON links BEGIN
                 INSERT INTO link_search(link_search, rowid, title) VALUES ('delete', old.id, old.title);
             END;
             CREATE TRIGGER IF NOT EXISTS links_search_update AFTER UPDATE OF title ON links BEGIN
                 INSERT INTO link_search(link_search, rowid, title) VALUES ('delete', old.id, old.title);
                 INSERT INTO link_search(rowid, title) VALUES (new.id, new.title);
             END;",
        )?;
        Ok(Self { connection })
    }

    pub fn add_link(&self, url: &str, title: Option<&str>) -> Result<i64> {
        let parsed = Url::parse(url).map_err(|error| {
            rusqlite::Error::ToSqlConversionFailure(Box::new(error))
        })?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(rusqlite::Error::InvalidParameterName(
                "only absolute HTTP(S) URLs are accepted".to_owned(),
            ));
        }
        let mut normalized = parsed;
        normalized.set_fragment(None);
        let normalized_url = normalized.to_string();
        let clean_title = title.unwrap_or("").trim();
        let display_title = if clean_title.is_empty() {
            url.to_owned()
        } else {
            clean_title.to_owned()
        };
        self.connection.execute(
            "INSERT INTO links (url, normalized_url, title) VALUES (?1, ?2, ?3)",
            params![url.trim(), normalized_url, display_title],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn update_title(&self, link_id: i64, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "title cannot be empty".to_owned(),
            ));
        }
        self.connection.execute(
            "UPDATE links SET title = ?1 WHERE id = ?2",
            params![title, link_id],
        )?;
        Ok(())
    }

    pub fn create_tag(&self, name: &str, parent_id: Option<i64>) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "tag name cannot be empty".to_owned(),
            ));
        }
        self.connection.execute(
            "INSERT INTO tags (name, parent_id) VALUES (?1, ?2)",
            params![name, parent_id],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn assign_tag(&self, link_id: i64, tag_id: i64) -> Result<()> {
        self.connection.execute(
            "INSERT OR IGNORE INTO link_tags (link_id, tag_id) VALUES (?1, ?2)",
            params![link_id, tag_id],
        )?;
        Ok(())
    }

    pub fn tags(&self) -> Result<Vec<Tag>> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, parent_id FROM tags ORDER BY ifnull(parent_id, 0), name COLLATE NOCASE",
        )?;
        let tag = statement
            .query_map([], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    parent_id: row.get(2)?,
                })
            })?
            .collect();
        tag
    }

    pub fn tags_for_link(&self, link_id: i64) -> Result<Vec<Tag>> {
        let mut statement = self.connection.prepare(
            "SELECT tags.id, tags.name, tags.parent_id
             FROM tags JOIN link_tags ON link_tags.tag_id = tags.id
             WHERE link_tags.link_id = ?1 ORDER BY tags.name COLLATE NOCASE",
        )?;
        let tag = statement
            .query_map([link_id], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    parent_id: row.get(2)?,
                })
            })?
            .collect();
        tag
    }

    pub fn get_link(&self, id: i64) -> Result<Option<Link>> {
        self.connection
            .query_row(
                "SELECT id, url, title, created_at, archive_status, archive_path FROM links WHERE id = ?1",
                [id],
                link_from_row,
            )
            .optional()
    }

    pub fn set_archive_status(
        &self,
        id: i64,
        status: &str,
        archive_path: Option<&str>,
    ) -> Result<()> {
        self.connection.execute(
            "UPDATE links SET archive_status = ?1, archive_path = ?2 WHERE id = ?3",
            params![status, archive_path, id],
        )?;
        Ok(())
    }

    pub fn search(&self, text: Option<&str>, tag_id: Option<i64>) -> Result<Vec<Link>> {
        let fts_query = text
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(fts_prefix_query);
        let mut statement = self.connection.prepare(
            "WITH RECURSIVE descendants(id) AS (
                 SELECT id FROM tags WHERE id = ?2
                 UNION ALL
                 SELECT tags.id FROM tags JOIN descendants ON tags.parent_id = descendants.id
             )
             SELECT links.id, links.url, links.title, links.created_at,
                    links.archive_status, links.archive_path
             FROM links
             WHERE (?1 IS NULL OR links.id IN (SELECT rowid FROM link_search WHERE link_search MATCH ?1))
               AND (?2 IS NULL OR links.id IN (
                   SELECT link_id FROM link_tags WHERE tag_id IN (SELECT id FROM descendants)
               ))
             ORDER BY links.created_at DESC, links.id DESC",
        )?;
        let links = statement
            .query_map(params![fts_query, tag_id], link_from_row)?
            .collect();
        links
    }
}

fn fts_prefix_query(input: &str) -> String {
    input
        .split_whitespace()
        .map(|term| format!("\"{}\"*", term.replace('"', "\"\"")))
        .collect::<Vec<_>>()
        .join(" AND ")
}

fn link_from_row(row: &rusqlite::Row<'_>) -> Result<Link> {
    Ok(Link {
        id: row.get(0)?,
        url: row.get(1)?,
        title: row.get(2)?,
        created_at: row.get(3)?,
        archive_status: row.get(4)?,
        archive_path: row.get(5)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_links_and_rejects_normalized_duplicates() {
        let db = Database::in_memory().unwrap();
        let id = db.add_link("https://example.com/page#section", None).unwrap();
        let link = db.get_link(id).unwrap().unwrap();
        assert_eq!(link.title, "https://example.com/page#section");
        assert_eq!(link.archive_status, "none");
        assert!(db.add_link("https://example.com/page", Some("duplicate")).is_err());
        assert!(db.add_link("file:///tmp/page.html", None).is_err());
    }

    #[test]
    fn link_and_tag_data_survive_database_reopen() {
        let directory = std::env::temp_dir().join(format!("holster-db-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("holster.sqlite3");
        let link_id;
        {
            let db = Database::open(&path).unwrap();
            link_id = db.add_link("https://example.com/persist", Some("Persisted title")).unwrap();
            let tag_id = db.create_tag("Saved", None).unwrap();
            db.assign_tag(link_id, tag_id).unwrap();
        }
        let db = Database::open(&path).unwrap();
        let found = db.search(Some("persisted"), None).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, link_id);
        assert_eq!(db.tags_for_link(link_id).unwrap()[0].name, "Saved");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn parent_tag_search_includes_descendants_and_combines_with_title() {
        let db = Database::in_memory().unwrap();
        let parent = db.create_tag("Engineering", None).unwrap();
        let child = db.create_tag("Rust", Some(parent)).unwrap();
        let other = db.create_tag("Cooking", None).unwrap();
        let rust_link = db.add_link("https://example.com/rust", Some("Rust database guide")).unwrap();
        let cooking_link = db.add_link("https://example.com/cooking", Some("Rust recipe notebook")).unwrap();
        db.assign_tag(rust_link, child).unwrap();
        db.assign_tag(cooking_link, other).unwrap();

        let by_parent = db.search(None, Some(parent)).unwrap();
        assert_eq!(by_parent.len(), 1);
        assert_eq!(by_parent[0].id, rust_link);
        let combined = db.search(Some("database"), Some(parent)).unwrap();
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].id, rust_link);
        assert!(db.search(Some("database"), Some(other)).unwrap().is_empty());
    }

    #[test]
    fn tags_reject_duplicate_siblings_but_allow_same_name_under_different_parents() {
        let db = Database::in_memory().unwrap();
        let left = db.create_tag("Work", None).unwrap();
        let right = db.create_tag("Personal", None).unwrap();
        db.create_tag("Reading", Some(left)).unwrap();
        db.create_tag("reading", Some(right)).unwrap();
        assert!(db.create_tag("work", None).is_err());
    }
}