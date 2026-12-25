//! SQLite-backed conversion history. Port of `transmute/history.py`
//! (same path, schema and semantics).

use rusqlite::{params, Connection};
use std::path::{Path, PathBuf};

pub const SUCCESS: &str = "success";
pub const FAILED: &str = "failed";

#[derive(Debug, Clone)]
pub struct HistoryError(pub String);
impl std::fmt::Display for HistoryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.0) }
}
impl std::error::Error for HistoryError {}
impl From<rusqlite::Error> for HistoryError {
    fn from(e: rusqlite::Error) -> Self { Self(e.to_string()) }
}
type Result<T> = std::result::Result<T, HistoryError>;

pub fn default_data_dir() -> PathBuf {
    if let Ok(d) = std::env::var("TRANSMUTE_DATA_DIR") {
        if !d.is_empty() { return expand_user(Path::new(&d)); }
    }
    let base = std::env::var("XDG_DATA_HOME").ok().filter(|s| !s.is_empty())
        .map(|s| expand_user(Path::new(&s)))
        .unwrap_or_else(|| crate::discover::home_dir().join(".local/share"));
    base.join("transmute")
}

pub fn default_database_path() -> PathBuf { default_data_dir().join("history.db") }

fn expand_user(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix("~/") { crate::discover::home_dir().join(rest) }
    else if s == "~" { crate::discover::home_dir() }
    else { p.to_path_buf() }
}

#[derive(Clone, Debug)]
pub struct HistoryEntry {
    pub id: i64,
    pub created_at: String,
    pub source_path: String,
    pub source_name: String,
    pub source_format: String,
    pub target_format: String,
    pub output_path: String,
    pub output_name: String,
    pub status: String,
    pub error: String,
    pub duration_ms: i64,
    pub output_size: i64,
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

impl HistoryEntry {
    pub fn timestamp_label(&self) -> String {
        // Parse the "YYYY-MM-DDTHH:MM:SS" prefix; fall back to the raw value.
        let s = &self.created_at;
        let digits = |a: std::ops::Range<usize>| -> Option<u32> { s.get(a)?.parse().ok() };
        if s.len() >= 19 && s.as_bytes().get(4) == Some(&b'-') {
            if let (Some(y), Some(mo), Some(d)) = (digits(0..4), digits(5..7), digits(8..10)) {
                if (1..=12).contains(&mo) {
                    return format!("{d:02} {} {y} · {}", MONTHS[(mo - 1) as usize], &s[11..19]);
                }
            }
        }
        s.clone()
    }
    pub fn output_folder(&self) -> PathBuf {
        let chosen = if !self.output_path.is_empty() { &self.output_path } else { &self.source_path };
        Path::new(chosen).parent().map(|p| p.to_path_buf()).unwrap_or_else(|| crate::discover::home_dir())
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct HistoryCounts {
    pub success: i64,
    pub failed: i64,
    pub total: i64,
}

pub struct HistoryStore {
    pub db_path: PathBuf,
}

pub struct RecordParams<'a> {
    pub source_path: &'a Path,
    pub source_format: &'a str,
    pub target_format: &'a str,
    pub output_path: Option<&'a Path>,
    pub status: &'a str,
    pub error: &'a str,
    pub duration_ms: i64,
    pub output_size: i64,
    pub created_at: Option<String>,
}

impl HistoryStore {
    pub fn open_default() -> Result<Self> { Self::open(None) }

    pub fn open(db_path: Option<&Path>) -> Result<Self> {
        let db_path = db_path.map(|p| expand_user(p)).unwrap_or_else(default_database_path);
        if let Some(parent) = db_path.parent() { std::fs::create_dir_all(parent).map_err(|e| HistoryError(e.to_string()))?; }
        let store = Self { db_path };
        let conn = store.connect()?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute(
            "CREATE TABLE IF NOT EXISTS history (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                created_at TEXT NOT NULL,
                source_path TEXT NOT NULL,
                source_name TEXT NOT NULL,
                source_format TEXT NOT NULL,
                target_format TEXT NOT NULL,
                output_path TEXT NOT NULL,
                output_name TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('success', 'failed')),
                error TEXT NOT NULL DEFAULT '',
                duration_ms INTEGER NOT NULL DEFAULT 0,
                output_size INTEGER NOT NULL DEFAULT 0
            )", [])?;
        conn.execute("CREATE INDEX IF NOT EXISTS idx_history_created ON history (id DESC)", [])?;
        Ok(store)
    }

    fn connect(&self) -> Result<Connection> {
        Ok(Connection::open(&self.db_path)?)
    }

    pub fn record(&self, p: &RecordParams) -> Result<i64> {
        if p.status != SUCCESS && p.status != FAILED {
            return Err(HistoryError(format!("Invalid history status: {:?}", p.status)));
        }
        let source_name = p.source_path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
        let (output_path, output_name) = match p.output_path {
            Some(o) => (o.to_string_lossy().to_string(), o.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default()),
            None => (String::new(), String::new()),
        };
        let conn = self.connect()?;
        // Local-time ISO8601 with offset, seconds precision (as Python's astimezone isoformat),
        // computed by SQLite itself so no timezone dependency is needed in Rust.
        let when: String = match &p.created_at {
            Some(w) => w.clone(),
            None => {
                let local: String = conn.query_row(
                    "SELECT strftime('%Y-%m-%dT%H:%M:%S','now','localtime')", [], |row| row.get(0))?;
                let offset_hours: f64 = conn.query_row(
                    "SELECT (julianday('now','localtime') - julianday('now')) * 24.0", [], |row| row.get(0))?;
                let total_minutes = (offset_hours * 60.0).round() as i64;
                let sign = if total_minutes < 0 { '-' } else { '+' };
                let a = total_minutes.abs();
                format!("{local}{sign}{:02}:{:02}", a / 60, a % 60)
            }
        };
        conn.execute(
            "INSERT INTO history (created_at, source_path, source_name, source_format, target_format, output_path, output_name, status, error, duration_ms, output_size) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
            params![when, p.source_path.to_string_lossy(), source_name, p.source_format, p.target_format, output_path, output_name, p.status, p.error, p.duration_ms, p.output_size],
        )?;
        Ok(conn.last_insert_rowid())
    }

    pub fn clear(&self) -> Result<()> {
        let conn = self.connect()?;
        conn.execute("DELETE FROM history", [])?;
        Ok(())
    }

    pub fn list_entries(&self, limit: i64, status: Option<&str>) -> Result<Vec<HistoryEntry>> {
        let conn = self.connect()?;
        let mut stmt = if status.is_some() {
            conn.prepare("SELECT id, created_at, source_path, source_name, source_format, target_format, output_path, output_name, status, error, duration_ms, output_size FROM history WHERE status = ? ORDER BY id DESC LIMIT ?")?
        } else {
            conn.prepare("SELECT id, created_at, source_path, source_name, source_format, target_format, output_path, output_name, status, error, duration_ms, output_size FROM history ORDER BY id DESC LIMIT ?")?
        };
        let map = |row: &rusqlite::Row| -> rusqlite::Result<HistoryEntry> {
            Ok(HistoryEntry {
                id: row.get(0)?, created_at: row.get(1)?, source_path: row.get(2)?,
                source_name: row.get(3)?, source_format: row.get(4)?, target_format: row.get(5)?,
                output_path: row.get(6)?, output_name: row.get(7)?, status: row.get(8)?,
                error: row.get(9)?, duration_ms: row.get(10)?, output_size: row.get(11)?,
            })
        };
        let rows: rusqlite::Result<Vec<HistoryEntry>> = if let Some(status) = status {
            stmt.query_map(params![status, limit], map)?.collect()
        } else {
            stmt.query_map(params![limit], map)?.collect()
        };
        Ok(rows?)
    }

    pub fn counts(&self) -> Result<HistoryCounts> {
        let conn = self.connect()?;
        let mut stmt = conn.prepare("SELECT status, COUNT(*) FROM history GROUP BY status")?;
        let mut counts = HistoryCounts::default();
        let mut rows = stmt.query([])?;
        while let Some(row) = rows.next()? {
            let status: String = row.get(0)?;
            let n: i64 = row.get(1)?;
            match status.as_str() {
                SUCCESS => counts.success = n,
                FAILED => counts.failed = n,
                _ => {}
            }
        }
        counts.total = counts.success + counts.failed;
        Ok(counts)
    }

    pub fn count(&self) -> Result<i64> { Ok(self.counts()?.total) }
}
