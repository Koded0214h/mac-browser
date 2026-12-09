//! Persistent browser storage: history, bookmarks, preferences, session.
//!
//! Backed by a single SQLite database. Engine-independent, so it can be
//! tested without Servo.

mod migrations;
mod preferences;

use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use url::Url;

pub use preferences::{Preferences, StartupBehavior, Theme};

#[derive(Debug, thiserror::Error)]
pub enum StorageError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, StorageError>;

#[derive(Clone, Debug, PartialEq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: Option<String>,
    pub visit_count: i64,
    /// Unix milliseconds.
    pub last_visit: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub created: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SessionTab {
    pub url: String,
    pub title: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Session {
    pub tabs: Vec<SessionTab>,
    pub active_index: usize,
}

pub struct Storage {
    conn: Connection,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Only URLs that are worth remembering in history/session.
fn is_persistable(url: &str) -> bool {
    match Url::parse(url) {
        Ok(u) => matches!(u.scheme(), "http" | "https" | "file"),
        Err(_) => false,
    }
}

impl Storage {
    /// Open (or create) the database at `path`, creating parent directories
    /// and applying migrations.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        // Browsing data is private: restrict the file to the current user.
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", "ON")?;
        let mut storage = Self { conn };
        migrations::apply(&mut storage.conn)?;
        Ok(storage)
    }

    /// Default on-disk location: `~/Library/Application Support/Browser/browser.db`.
    pub fn default_path() -> Option<std::path::PathBuf> {
        let home = std::env::var_os("HOME")?;
        Some(
            Path::new(&home)
                .join("Library/Application Support/Browser")
                .join("browser.db"),
        )
    }

    // ---- History ---------------------------------------------------------

    /// Record a visit. Ignores non-web URLs (about:, data:, etc).
    pub fn record_visit(&self, url: &str, title: Option<&str>) -> Result<()> {
        if !is_persistable(url) {
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO history (url, title, visit_count, last_visit) VALUES (?1, ?2, 1, ?3)
             ON CONFLICT(url) DO UPDATE SET
                visit_count = visit_count + 1,
                last_visit = excluded.last_visit,
                title = COALESCE(excluded.title, history.title)",
            params![url, title, now_ms()],
        )?;
        Ok(())
    }

    /// Update the title of an already-visited URL (titles arrive after load).
    pub fn update_title(&self, url: &str, title: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE history SET title = ?2 WHERE url = ?1",
            params![url, title],
        )?;
        Ok(())
    }

    pub fn recent_history(&self, limit: usize) -> Result<Vec<HistoryEntry>> {
        let mut stmt = self.conn.prepare(
            "SELECT url, title, visit_count, last_visit FROM history
             ORDER BY last_visit DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], row_to_history)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Substring search over URL and title, most-visited first. Used for
    /// address-bar suggestions.
    pub fn search_history(&self, query: &str, limit: usize) -> Result<Vec<HistoryEntry>> {
        let pattern = format!("%{}%", escape_like(query));
        let mut stmt = self.conn.prepare(
            "SELECT url, title, visit_count, last_visit FROM history
             WHERE url LIKE ?1 ESCAPE '\\' OR title LIKE ?1 ESCAPE '\\'
             ORDER BY visit_count DESC, last_visit DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![pattern, limit as i64], row_to_history)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn clear_history(&self) -> Result<()> {
        self.conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    // ---- Bookmarks -------------------------------------------------------

    /// Add a bookmark, or update its title if the URL is already bookmarked.
    pub fn add_bookmark(&self, url: &str, title: &str) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO bookmarks (url, title, created) VALUES (?1, ?2, ?3)
             ON CONFLICT(url) DO UPDATE SET title = excluded.title",
            params![url, title, now_ms()],
        )?;
        Ok(self.conn.query_row(
            "SELECT id FROM bookmarks WHERE url = ?1",
            [url],
            |r| r.get(0),
        )?)
    }

    pub fn remove_bookmark(&self, url: &str) -> Result<bool> {
        Ok(self.conn.execute("DELETE FROM bookmarks WHERE url = ?1", [url])? > 0)
    }

    pub fn is_bookmarked(&self, url: &str) -> Result<bool> {
        Ok(self
            .conn
            .query_row("SELECT 1 FROM bookmarks WHERE url = ?1", [url], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub fn bookmarks(&self) -> Result<Vec<Bookmark>> {
        let mut stmt = self
            .conn
            .prepare("SELECT id, url, title, created FROM bookmarks ORDER BY created DESC, id DESC")?;
        let rows = stmt.query_map([], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                url: r.get(1)?,
                title: r.get(2)?,
                created: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---- Key/value (preferences, session) ---------------------------------

    fn get_json<T: for<'de> Deserialize<'de>>(&self, key: &str) -> Result<Option<T>> {
        let raw: Option<String> = self
            .conn
            .query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0))
            .optional()?;
        match raw {
            Some(s) => Ok(Some(serde_json::from_str(&s)?)),
            None => Ok(None),
        }
    }

    fn set_json<T: Serialize>(&self, key: &str, value: &T) -> Result<()> {
        self.conn.execute(
            "INSERT INTO kv (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, serde_json::to_string(value)?],
        )?;
        Ok(())
    }

    /// Load preferences. Missing or unreadable data falls back to defaults,
    /// so a corrupt row never prevents the browser from starting.
    pub fn preferences(&self) -> Preferences {
        self.get_json("preferences").ok().flatten().unwrap_or_default()
    }

    pub fn save_preferences(&self, prefs: &Preferences) -> Result<()> {
        self.set_json("preferences", prefs)
    }

    pub fn save_session(&self, session: &Session) -> Result<()> {
        self.set_json("session", session)
    }

    /// Load the last session, dropping tabs with invalid or non-web URLs and
    /// clamping the active index.
    pub fn load_session(&self) -> Session {
        let mut session: Session = self.get_json("session").ok().flatten().unwrap_or_default();
        session.tabs.retain(|t| is_persistable(&t.url));
        if session.active_index >= session.tabs.len() {
            session.active_index = session.tabs.len().saturating_sub(1);
        }
        session
    }
}

fn row_to_history(r: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryEntry> {
    Ok(HistoryEntry {
        url: r.get(0)?,
        title: r.get(1)?,
        visit_count: r.get(2)?,
        last_visit: r.get(3)?,
    })
}

fn escape_like(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn history_counts_visits_and_keeps_titles() {
        let s = Storage::open_in_memory().unwrap();
        s.record_visit("https://a.com/", Some("A")).unwrap();
        s.record_visit("https://a.com/", None).unwrap();
        s.record_visit("https://b.com/", None).unwrap();
        s.update_title("https://b.com/", "B").unwrap();

        let all = s.recent_history(10).unwrap();
        assert_eq!(all.len(), 2);
        let a = all.iter().find(|e| e.url == "https://a.com/").unwrap();
        assert_eq!(a.visit_count, 2);
        assert_eq!(a.title.as_deref(), Some("A"));
        let b = all.iter().find(|e| e.url == "https://b.com/").unwrap();
        assert_eq!(b.title.as_deref(), Some("B"));
    }

    #[test]
    fn history_ignores_internal_urls() {
        let s = Storage::open_in_memory().unwrap();
        s.record_visit("about:blank", None).unwrap();
        s.record_visit("data:text/html,hi", None).unwrap();
        s.record_visit("not a url", None).unwrap();
        assert!(s.recent_history(10).unwrap().is_empty());
    }

    #[test]
    fn history_search_escapes_wildcards() {
        let s = Storage::open_in_memory().unwrap();
        s.record_visit("https://servo.org/", Some("Servo")).unwrap();
        s.record_visit("https://example.com/100%25", Some("percent")).unwrap();
        assert_eq!(s.search_history("servo", 10).unwrap().len(), 1);
        assert_eq!(s.search_history("SERVO", 10).unwrap().len(), 1);
        assert_eq!(s.search_history("%", 10).unwrap().len(), 1);
        assert_eq!(s.search_history("_", 10).unwrap().len(), 0);
        s.clear_history().unwrap();
        assert!(s.recent_history(10).unwrap().is_empty());
    }

    #[test]
    fn bookmarks_roundtrip() {
        let s = Storage::open_in_memory().unwrap();
        let id = s.add_bookmark("https://a.com/", "A").unwrap();
        assert_eq!(s.add_bookmark("https://a.com/", "A2").unwrap(), id);
        assert!(s.is_bookmarked("https://a.com/").unwrap());
        let list = s.bookmarks().unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "A2");
        assert!(s.remove_bookmark("https://a.com/").unwrap());
        assert!(!s.remove_bookmark("https://a.com/").unwrap());
        assert!(!s.is_bookmarked("https://a.com/").unwrap());
    }

    #[test]
    fn preferences_default_and_roundtrip() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.preferences(), Preferences::default());
        let mut p = Preferences::default();
        p.homepage = "https://example.com/".into();
        p.theme = Theme::Dark;
        p.discard_after_minutes = 5;
        s.save_preferences(&p).unwrap();
        assert_eq!(s.preferences(), p);
    }

    #[test]
    fn corrupt_preferences_fall_back_to_default() {
        let s = Storage::open_in_memory().unwrap();
        s.conn
            .execute("INSERT INTO kv (key, value) VALUES ('preferences', '{not json')", [])
            .unwrap();
        assert_eq!(s.preferences(), Preferences::default());
    }

    #[test]
    fn session_restore_filters_invalid_urls() {
        let s = Storage::open_in_memory().unwrap();
        assert_eq!(s.load_session(), Session::default());
        s.save_session(&Session {
            tabs: vec![
                SessionTab { url: "https://a.com/".into(), title: Some("A".into()) },
                SessionTab { url: "garbage".into(), title: None },
                SessionTab { url: "about:blank".into(), title: None },
            ],
            active_index: 2,
        })
        .unwrap();
        let session = s.load_session();
        assert_eq!(session.tabs.len(), 1);
        assert_eq!(session.tabs[0].url, "https://a.com/");
        assert_eq!(session.active_index, 0);
    }

    #[test]
    fn reopening_a_file_keeps_data_and_schema() {
        let dir = std::env::temp_dir().join(format!("browser-storage-test-{}", std::process::id()));
        let path = dir.join("nested/browser.db");
        {
            let s = Storage::open(&path).unwrap();
            s.record_visit("https://a.com/", Some("A")).unwrap();
        }
        let s = Storage::open(&path).unwrap();
        assert_eq!(s.recent_history(10).unwrap().len(), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        drop(s);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
