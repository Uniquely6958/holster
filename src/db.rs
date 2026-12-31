use rusqlite::{params, Connection, OptionalExtension, Result};
use std::{path::Path, time::Duration};
use url::Url;

use crate::crypto;

#[cfg(not(test))]
const PASSWORD_ITERATIONS: u32 = 600_000;
#[cfg(test)]
const PASSWORD_ITERATIONS: u32 = 1_000;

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
             CREATE TABLE IF NOT EXISTS users (
                 id INTEGER PRIMARY KEY,
                 username TEXT NOT NULL UNIQUE COLLATE NOCASE,
                 password_hash TEXT NOT NULL,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
             );
             CREATE TABLE IF NOT EXISTS sessions (
                 token_hash TEXT PRIMARY KEY,
                 user_id INTEGER NOT NULL REFERENCES users(id) ON DELETE CASCADE,
                 expires_at INTEGER NOT NULL
             );
             CREATE INDEX IF NOT EXISTS sessions_user_idx ON sessions(user_id);
             CREATE TABLE IF NOT EXISTS links (
                 id INTEGER PRIMARY KEY,
                 owner_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
                 url TEXT NOT NULL,
                 normalized_url TEXT NOT NULL,
                 title TEXT NOT NULL,
                 created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                 archive_status TEXT NOT NULL DEFAULT 'none'
                     CHECK (archive_status IN ('none', 'queued', 'running', 'ready', 'failed')),
                 archive_path TEXT,
                 UNIQUE(owner_id, normalized_url)
             );
             CREATE TABLE IF NOT EXISTS tags (
                 id INTEGER PRIMARY KEY,
                 owner_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
                 name TEXT NOT NULL CHECK (length(trim(name)) > 0),
                 parent_id INTEGER REFERENCES tags(id) ON DELETE RESTRICT
             );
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
        ensure_column(
            &connection,
            "links",
            "owner_id",
            "INTEGER REFERENCES users(id) ON DELETE CASCADE",
        )?;
        ensure_column(
            &connection,
            "tags",
            "owner_id",
            "INTEGER REFERENCES users(id) ON DELETE CASCADE",
        )?;
        migrate_link_uniqueness(&connection)?;
        connection.execute_batch(
            "DROP INDEX IF EXISTS tags_unique_sibling;
             CREATE UNIQUE INDEX tags_unique_sibling
                 ON tags (owner_id, ifnull(parent_id, 0), name COLLATE NOCASE);
             CREATE INDEX IF NOT EXISTS links_owner_idx ON links(owner_id);",
        )?;
        Ok(Self { connection })
    }

    pub fn register_user(&self, username: &str, password: &str) -> Result<i64> {
        let username = normalize_username(username)?;
        validate_password(password)?;
        let salt = crypto::random_bytes::<16>()
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
        let password_hash = format!(
            "pbkdf2_sha256${}${}${}",
            PASSWORD_ITERATIONS,
            crypto::to_hex(&salt),
            crypto::to_hex(&crypto::pbkdf2_sha256(
                password.as_bytes(),
                &salt,
                PASSWORD_ITERATIONS
            ))
        );
        let transaction = self.connection.unchecked_transaction()?;
        let existing_users: i64 =
            transaction.query_row("SELECT count(*) FROM users", [], |row| row.get(0))?;
        transaction.execute(
            "INSERT INTO users (username, password_hash) VALUES (?1, ?2)",
            params![username, password_hash],
        )?;
        let user_id = transaction.last_insert_rowid();
        if existing_users == 0 {
            transaction.execute(
                "UPDATE links SET owner_id = ?1 WHERE owner_id IS NULL",
                [user_id],
            )?;
            transaction.execute(
                "UPDATE tags SET owner_id = ?1 WHERE owner_id IS NULL",
                [user_id],
            )?;
        }
        transaction.commit()?;
        Ok(user_id)
    }

    pub fn authenticate_user(&self, username: &str, password: &str) -> Result<Option<i64>> {
        if password.len() > 1024 {
            return Ok(None);
        }
        let username = username.trim().to_ascii_lowercase();
        let record = self
            .connection
            .query_row(
                "SELECT id, password_hash FROM users WHERE username = ?1 COLLATE NOCASE",
                [&username],
                |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
            )
            .optional()?;
        let Some((user_id, encoded)) = record else {
            std::hint::black_box(crypto::pbkdf2_sha256(
                password.as_bytes(),
                &[0; 16],
                PASSWORD_ITERATIONS,
            ));
            return Ok(None);
        };
        Ok(verify_password(password, &encoded).then_some(user_id))
    }

    pub fn create_session(&self, user_id: i64) -> Result<String> {
        let token = crypto::to_hex(
            &crypto::random_bytes::<32>()
                .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?,
        );
        let token_hash = crypto::to_hex(&crypto::sha256(token.as_bytes()));
        self.connection.execute(
            "INSERT INTO sessions (token_hash, user_id, expires_at)
             VALUES (?1, ?2, CAST(strftime('%s', 'now') AS INTEGER) + 2592000)",
            params![token_hash, user_id],
        )?;
        Ok(token)
    }

    pub fn user_for_session(&self, token: &str) -> Result<Option<i64>> {
        if crypto::from_hex::<32>(token).is_none() {
            return Ok(None);
        }
        let token_hash = crypto::to_hex(&crypto::sha256(token.as_bytes()));
        self.connection
            .query_row(
                "SELECT user_id FROM sessions
                 WHERE token_hash = ?1 AND expires_at > CAST(strftime('%s', 'now') AS INTEGER)",
                [token_hash],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn username(&self, user_id: i64) -> Result<Option<String>> {
        self.connection
            .query_row(
                "SELECT username FROM users WHERE id = ?1",
                [user_id],
                |row| row.get(0),
            )
            .optional()
    }

    pub fn revoke_session(&self, token: &str) -> Result<()> {
        let token_hash = crypto::to_hex(&crypto::sha256(token.as_bytes()));
        self.connection
            .execute("DELETE FROM sessions WHERE token_hash = ?1", [token_hash])?;
        Ok(())
    }

    pub fn add_link(&self, owner_id: i64, url: &str, title: Option<&str>) -> Result<i64> {
        let parsed = Url::parse(url)
            .map_err(|error| rusqlite::Error::ToSqlConversionFailure(Box::new(error)))?;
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
            "INSERT INTO links (owner_id, url, normalized_url, title) VALUES (?1, ?2, ?3, ?4)",
            params![owner_id, url.trim(), normalized_url, display_title],
        )?;
        Ok(self.connection.last_insert_rowid())
    }

    pub fn update_title(&self, owner_id: i64, link_id: i64, title: &str) -> Result<()> {
        let title = title.trim();
        if title.is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "title cannot be empty".to_owned(),
            ));
        }
        self.connection.execute(
            "UPDATE links SET title = ?1 WHERE id = ?2 AND owner_id = ?3",
            params![title, link_id, owner_id],
        )?;
        Ok(())
    }

    pub fn create_tag(&self, owner_id: i64, name: &str, parent_id: Option<i64>) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "tag name cannot be empty".to_owned(),
            ));
        }
        self.connection.execute(
            "INSERT INTO tags (owner_id, name, parent_id)
             SELECT ?1, ?2, ?3 WHERE ?3 IS NULL OR EXISTS (
                 SELECT 1 FROM tags WHERE id = ?3 AND owner_id = ?1
             )",
            params![owner_id, name, parent_id],
        )?;
        if self.connection.changes() == 0 {
            return Err(rusqlite::Error::InvalidParameterName(
                "tag parent not found".to_owned(),
            ));
        }
        Ok(self.connection.last_insert_rowid())
    }

    pub fn get_or_create_tag(
        &self,
        owner_id: i64,
        name: &str,
        parent_id: Option<i64>,
    ) -> Result<i64> {
        let name = name.trim();
        if name.is_empty() {
            return Err(rusqlite::Error::InvalidParameterName(
                "tag name cannot be empty".to_owned(),
            ));
        }
        let existing = self
            .connection
            .query_row(
                "SELECT id FROM tags
                 WHERE owner_id = ?1 AND name = ?2 COLLATE NOCASE AND parent_id IS ?3",
                params![owner_id, name, parent_id],
                |row| row.get(0),
            )
            .optional()?;
        match existing {
            Some(id) => Ok(id),
            None => self.create_tag(owner_id, name, parent_id),
        }
    }

    pub fn assign_tag(&self, owner_id: i64, link_id: i64, tag_id: i64) -> Result<()> {
        self.connection.execute(
            "INSERT OR IGNORE INTO link_tags (link_id, tag_id)
             SELECT links.id, tags.id FROM links JOIN tags
               ON tags.id = ?3 AND tags.owner_id = ?1
             WHERE links.id = ?2 AND links.owner_id = ?1",
            params![owner_id, link_id, tag_id],
        )?;
        Ok(())
    }

    pub fn tags(&self, owner_id: i64) -> Result<Vec<Tag>> {
        let mut statement = self.connection.prepare(
            "SELECT id, name, parent_id FROM tags WHERE owner_id = ?1
             ORDER BY ifnull(parent_id, 0), name COLLATE NOCASE",
        )?;
        let tag = statement
            .query_map([owner_id], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    parent_id: row.get(2)?,
                })
            })?
            .collect();
        tag
    }

    pub fn tags_for_link(&self, owner_id: i64, link_id: i64) -> Result<Vec<Tag>> {
        let mut statement = self.connection.prepare(
            "SELECT tags.id, tags.name, tags.parent_id
             FROM tags JOIN link_tags ON link_tags.tag_id = tags.id
             WHERE link_tags.link_id = ?1 AND tags.owner_id = ?2
             ORDER BY tags.name COLLATE NOCASE",
        )?;
        let tag = statement
            .query_map(params![link_id, owner_id], |row| {
                Ok(Tag {
                    id: row.get(0)?,
                    name: row.get(1)?,
                    parent_id: row.get(2)?,
                })
            })?
            .collect();
        tag
    }

    pub fn get_link(&self, owner_id: i64, id: i64) -> Result<Option<Link>> {
        self.connection
            .query_row(
                "SELECT id, url, title, created_at, archive_status, archive_path
                 FROM links WHERE id = ?1 AND owner_id = ?2",
                params![id, owner_id],
                link_from_row,
            )
            .optional()
    }

    pub fn get_link_for_archive(&self, id: i64) -> Result<Option<Link>> {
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

    pub fn search(
        &self,
        owner_id: i64,
        text: Option<&str>,
        tag_id: Option<i64>,
    ) -> Result<Vec<Link>> {
        let fts_query = text
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(fts_prefix_query);
        let mut statement = self.connection.prepare(
            "WITH RECURSIVE descendants(id) AS (
                 SELECT id FROM tags WHERE id = ?3 AND owner_id = ?1
                 UNION ALL
                 SELECT tags.id FROM tags JOIN descendants ON tags.parent_id = descendants.id
                 WHERE tags.owner_id = ?1
             )
             SELECT links.id, links.url, links.title, links.created_at,
                    links.archive_status, links.archive_path
             FROM links
             WHERE links.owner_id = ?1
               AND (?2 IS NULL OR links.id IN (SELECT rowid FROM link_search WHERE link_search MATCH ?2))
               AND (?3 IS NULL OR links.id IN (
                   SELECT link_id FROM link_tags WHERE tag_id IN (SELECT id FROM descendants)
                   AND EXISTS (SELECT 1 FROM tags WHERE tags.id = link_tags.tag_id AND tags.owner_id = ?1)
               ))
             ORDER BY links.created_at DESC, links.id DESC",
        )?;
        let links = statement
            .query_map(params![owner_id, fts_query, tag_id], link_from_row)?
            .collect();
        links
    }
}

fn ensure_column(
    connection: &Connection,
    table: &str,
    column: &str,
    declaration: &str,
) -> Result<()> {
    let mut statement = connection.prepare(&format!("PRAGMA table_info({table})"))?;
    let columns = statement.query_map([], |row| row.get::<_, String>(1))?;
    for existing in columns {
        if existing? == column {
            return Ok(());
        }
    }
    connection.execute_batch(&format!(
        "ALTER TABLE {table} ADD COLUMN {column} {declaration}"
    ))?;
    Ok(())
}

fn migrate_link_uniqueness(connection: &Connection) -> Result<()> {
    let schema: String = connection.query_row(
        "SELECT sql FROM sqlite_master WHERE type = 'table' AND name = 'links'",
        [],
        |row| row.get(0),
    )?;
    if !schema.contains("normalized_url TEXT NOT NULL UNIQUE") {
        return Ok(());
    }

    connection.execute_batch(
        "PRAGMA foreign_keys = OFF;
         BEGIN IMMEDIATE;
         DROP TRIGGER IF EXISTS links_search_insert;
         DROP TRIGGER IF EXISTS links_search_delete;
         DROP TRIGGER IF EXISTS links_search_update;
         CREATE TABLE links_new (
             id INTEGER PRIMARY KEY,
             owner_id INTEGER REFERENCES users(id) ON DELETE CASCADE,
             url TEXT NOT NULL,
             normalized_url TEXT NOT NULL,
             title TEXT NOT NULL,
             created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
             archive_status TEXT NOT NULL DEFAULT 'none'
                 CHECK (archive_status IN ('none', 'queued', 'running', 'ready', 'failed')),
             archive_path TEXT,
             UNIQUE(owner_id, normalized_url)
         );
         INSERT INTO links_new
             (id, owner_id, url, normalized_url, title, created_at, archive_status, archive_path)
         SELECT id, owner_id, url, normalized_url, title, created_at, archive_status, archive_path
         FROM links;
         DROP TABLE links;
         ALTER TABLE links_new RENAME TO links;
         CREATE INDEX links_owner_idx ON links(owner_id);
         CREATE TRIGGER links_search_insert AFTER INSERT ON links BEGIN
             INSERT INTO link_search(rowid, title) VALUES (new.id, new.title);
         END;
         CREATE TRIGGER links_search_delete AFTER DELETE ON links BEGIN
             INSERT INTO link_search(link_search, rowid, title) VALUES ('delete', old.id, old.title);
         END;
         CREATE TRIGGER links_search_update AFTER UPDATE OF title ON links BEGIN
             INSERT INTO link_search(link_search, rowid, title) VALUES ('delete', old.id, old.title);
             INSERT INTO link_search(rowid, title) VALUES (new.id, new.title);
         END;
         COMMIT;
         PRAGMA foreign_keys = ON;",
    )?;
    Ok(())
}

fn normalize_username(username: &str) -> Result<String> {
    let username = username.trim().to_ascii_lowercase();
    if !(3..=32).contains(&username.len())
        || !username
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
    {
        return Err(rusqlite::Error::InvalidParameterName(
            "username must be 3-32 letters, numbers, underscores, or hyphens".to_owned(),
        ));
    }
    Ok(username)
}

fn validate_password(password: &str) -> Result<()> {
    if !(12..=1024).contains(&password.len()) {
        return Err(rusqlite::Error::InvalidParameterName(
            "password must be between 12 and 1024 bytes".to_owned(),
        ));
    }
    Ok(())
}

fn verify_password(password: &str, encoded: &str) -> bool {
    let mut parts = encoded.split('$');
    let (Some("pbkdf2_sha256"), Some(iterations), Some(salt), Some(expected), None) = (
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
        parts.next(),
    ) else {
        return false;
    };
    let (Ok(iterations), Some(salt), Some(expected)) = (
        iterations.parse::<u32>(),
        crypto::from_hex::<16>(salt),
        crypto::from_hex::<32>(expected),
    ) else {
        return false;
    };
    if iterations < PASSWORD_ITERATIONS || iterations > 2_000_000 {
        return false;
    }
    crypto::constant_time_eq(
        &crypto::pbkdf2_sha256(password.as_bytes(), &salt, iterations),
        &expected,
    )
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
        insert_test_users(&db);
        let id = db
            .add_link(1, "https://example.com/page#section", None)
            .unwrap();
        let link = db.get_link(1, id).unwrap().unwrap();
        assert_eq!(link.title, "https://example.com/page#section");
        assert_eq!(link.archive_status, "none");
        assert!(db
            .add_link(1, "https://example.com/page", Some("duplicate"))
            .is_err());
        assert!(db.add_link(1, "file:///tmp/page.html", None).is_err());
    }

    #[test]
    fn link_and_tag_data_survive_database_reopen() {
        let directory =
            std::env::temp_dir().join(format!("holster-db-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&directory);
        std::fs::create_dir_all(&directory).unwrap();
        let path = directory.join("holster.sqlite3");
        let link_id;
        {
            let db = Database::open(&path).unwrap();
            insert_test_users(&db);
            link_id = db
                .add_link(1, "https://example.com/persist", Some("Persisted title"))
                .unwrap();
            let tag_id = db.create_tag(1, "Saved", None).unwrap();
            db.assign_tag(1, link_id, tag_id).unwrap();
        }
        let db = Database::open(&path).unwrap();
        db.connection
            .execute("UPDATE links SET owner_id = 1", [])
            .unwrap();
        db.connection
            .execute("UPDATE tags SET owner_id = 1", [])
            .unwrap();
        let found = db.search(1, Some("persisted"), None).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, link_id);
        assert_eq!(db.tags_for_link(1, link_id).unwrap()[0].name, "Saved");
        let _ = std::fs::remove_dir_all(directory);
    }

    #[test]
    fn parent_tag_search_includes_descendants_and_combines_with_title() {
        let db = Database::in_memory().unwrap();
        insert_test_users(&db);
        let parent = db.create_tag(1, "Engineering", None).unwrap();
        let child = db.create_tag(1, "Rust", Some(parent)).unwrap();
        let other = db.create_tag(1, "Cooking", None).unwrap();
        let rust_link = db
            .add_link(1, "https://example.com/rust", Some("Rust database guide"))
            .unwrap();
        let cooking_link = db
            .add_link(
                1,
                "https://example.com/cooking",
                Some("Rust recipe notebook"),
            )
            .unwrap();
        db.assign_tag(1, rust_link, child).unwrap();
        db.assign_tag(1, cooking_link, other).unwrap();

        let by_parent = db.search(1, None, Some(parent)).unwrap();
        assert_eq!(by_parent.len(), 1);
        assert_eq!(by_parent[0].id, rust_link);
        let combined = db.search(1, Some("database"), Some(parent)).unwrap();
        assert_eq!(combined.len(), 1);
        assert_eq!(combined[0].id, rust_link);
        assert!(db
            .search(1, Some("database"), Some(other))
            .unwrap()
            .is_empty());
    }

    #[test]
    fn tags_reject_duplicate_siblings_but_allow_same_name_under_different_parents() {
        let db = Database::in_memory().unwrap();
        insert_test_users(&db);
        let left = db.create_tag(1, "Work", None).unwrap();
        let right = db.create_tag(1, "Personal", None).unwrap();
        db.create_tag(1, "Reading", Some(left)).unwrap();
        db.create_tag(1, "reading", Some(right)).unwrap();
        assert!(db.create_tag(1, "work", None).is_err());
    }

    #[test]
    fn get_or_create_tag_reuses_only_matching_parent_tags() {
        let db = Database::in_memory().unwrap();
        insert_test_users(&db);
        let left = db.create_tag(1, "Work", None).unwrap();
        let right = db.create_tag(1, "Personal", None).unwrap();

        let first = db.get_or_create_tag(1, "Reading", Some(left)).unwrap();
        let repeated = db.get_or_create_tag(1, "reading", Some(left)).unwrap();
        let separate = db.get_or_create_tag(1, "Reading", Some(right)).unwrap();

        assert_eq!(first, repeated);
        assert_ne!(first, separate);
    }

    #[test]
    fn users_cannot_read_or_tag_each_others_links() {
        let db = Database::in_memory().unwrap();
        insert_test_users(&db);
        let alice_link = db
            .add_link(1, "https://example.com/alice", Some("Alice note"))
            .unwrap();
        let bob_link = db
            .add_link(2, "https://example.com/bob", Some("Bob note"))
            .unwrap();
        let alice_tag = db.create_tag(1, "Reading", None).unwrap();
        let bob_tag = db.create_tag(2, "Reading", None).unwrap();
        db.assign_tag(1, alice_link, bob_tag).unwrap();
        db.assign_tag(1, bob_link, alice_tag).unwrap();

        assert_eq!(db.search(1, None, None).unwrap().len(), 1);
        assert_eq!(db.search(2, None, None).unwrap().len(), 1);
        assert_eq!(db.get_link(2, alice_link).unwrap(), None);
        assert_eq!(db.tags(1).unwrap()[0].id, alice_tag);
        assert_eq!(db.tags_for_link(1, alice_link).unwrap(), Vec::<Tag>::new());
        assert!(db.create_tag(1, "Foreign child", Some(bob_tag)).is_err());
        assert!(db.add_link(2, "https://example.com/alice", None).is_ok());
    }

    #[test]
    fn registration_claims_legacy_data_and_sessions_are_revocable() {
        let db = Database::in_memory().unwrap();
        db.connection
            .execute(
                "INSERT INTO links (url, normalized_url, title) VALUES
             ('https://example.com/legacy', 'https://example.com/legacy', 'Legacy note')",
                [],
            )
            .unwrap();
        let user_id = db
            .register_user("Alice_1", "correct horse battery staple")
            .unwrap();
        assert_eq!(db.username(user_id).unwrap().as_deref(), Some("alice_1"));
        assert_eq!(db.search(user_id, Some("legacy"), None).unwrap().len(), 1);
        assert_eq!(
            db.authenticate_user("ALICE_1", "correct horse battery staple")
                .unwrap(),
            Some(user_id)
        );
        assert_eq!(
            db.authenticate_user("alice_1", "wrong password").unwrap(),
            None
        );
        assert!(db
            .register_user("invalid name", "correct horse battery staple")
            .is_err());

        let token = db.create_session(user_id).unwrap();
        assert_eq!(db.user_for_session(&token).unwrap(), Some(user_id));
        assert_eq!(db.user_for_session("not-a-token").unwrap(), None);
        db.revoke_session(&token).unwrap();
        assert_eq!(db.user_for_session(&token).unwrap(), None);
    }

    #[test]
    fn upgrades_legacy_schema_and_scopes_duplicate_urls_per_user() {
        let connection = Connection::open_in_memory().unwrap();
        connection
            .execute_batch(
                "PRAGMA foreign_keys = ON;
                 CREATE TABLE links (
                     id INTEGER PRIMARY KEY,
                     url TEXT NOT NULL,
                     normalized_url TEXT NOT NULL UNIQUE,
                     title TEXT NOT NULL,
                     created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
                     archive_status TEXT NOT NULL DEFAULT 'none',
                     archive_path TEXT
                 );
                 CREATE TABLE tags (
                     id INTEGER PRIMARY KEY,
                     name TEXT NOT NULL,
                     parent_id INTEGER REFERENCES tags(id)
                 );
                 CREATE UNIQUE INDEX tags_unique_sibling
                     ON tags (ifnull(parent_id, 0), name COLLATE NOCASE);
                 CREATE TABLE link_tags (
                     link_id INTEGER NOT NULL REFERENCES links(id) ON DELETE CASCADE,
                     tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
                     PRIMARY KEY (link_id, tag_id)
                 );
                 CREATE VIRTUAL TABLE link_search USING fts5(title, content='links', content_rowid='id');
                 CREATE TRIGGER links_search_insert AFTER INSERT ON links BEGIN
                     INSERT INTO link_search(rowid, title) VALUES (new.id, new.title);
                 END;
                 CREATE TRIGGER links_search_delete AFTER DELETE ON links BEGIN
                     INSERT INTO link_search(link_search, rowid, title) VALUES ('delete', old.id, old.title);
                 END;
                 CREATE TRIGGER links_search_update AFTER UPDATE OF title ON links BEGIN
                     INSERT INTO link_search(link_search, rowid, title) VALUES ('delete', old.id, old.title);
                     INSERT INTO link_search(rowid, title) VALUES (new.id, new.title);
                 END;
                 INSERT INTO links (url, normalized_url, title)
                     VALUES ('https://example.com/legacy', 'https://example.com/legacy', 'Old note');
                 INSERT INTO tags (name) VALUES ('Old tag');
                 INSERT INTO link_tags (link_id, tag_id) VALUES (1, 1);",
            )
            .unwrap();
        let db = Database::from_connection(connection).unwrap();
        let alice = db
            .register_user("alice", "correct horse battery staple")
            .unwrap();
        let bob = db
            .register_user("bob", "another correct horse battery staple")
            .unwrap();
        assert_eq!(db.search(alice, Some("old"), None).unwrap().len(), 1);
        assert!(db.search(bob, None, None).unwrap().is_empty());
        assert!(db
            .add_link(bob, "https://example.com/legacy", Some("Bob's copy"))
            .is_ok());
        let foreign_key_check: Option<String> = db
            .connection
            .query_row("PRAGMA foreign_key_check", [], |row| row.get(0))
            .optional()
            .unwrap();
        assert_eq!(foreign_key_check, None);
    }

    fn insert_test_users(db: &Database) {
        db.connection.execute(
            "INSERT INTO users (username, password_hash) VALUES ('alice', 'unused'), ('bob', 'unused')",
            [],
        ).unwrap();
    }
}
