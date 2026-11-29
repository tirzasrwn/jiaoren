//! SQLite store for persisted view state and the cache index.
//!
//! Every public call is best effort: a missing, locked or broken database
//! yields defaults, `false` or a no-op, never a panic. The first failure is
//! reported once on stderr, so a dead database does not look like "nothing
//! saved yet". Each call opens its own connection so concurrent `jr` instances
//! cannot corrupt shared state.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use rusqlite::{params, Connection, OptionalExtension};

/// Why the database could not be opened or written.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// The state directory could not be created.
    #[error("create {path}: {source}")]
    CreateDir {
        /// The directory that was needed.
        path: PathBuf,
        /// The filesystem error that stopped it.
        source: std::io::Error,
    },
    /// Any SQLite failure, with SQLite's own message.
    #[error(transparent)]
    Sqlite(#[from] rusqlite::Error),
}

/// The whole persisted view state.
#[derive(Debug, Clone, PartialEq)]
pub struct State {
    /// Zoom factor, already clamped by [`crate::prefs`].
    pub zoom: f32,
    /// `light` or `dark`; `None` when nothing was saved.
    pub theme: Option<String>,
    /// Reading positions per document, most recent first.
    pub positions: Vec<(PathBuf, f32)>,
}

/// A kind of cache artifact mirrored in the index.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheKind {
    /// A rendered diagram, keyed by content hash.
    Svg,
    /// The pinned `mermaid.min.js`.
    MermaidJs,
    /// A pinned font version directory.
    Font,
    /// A managed Chromium version directory.
    Chromium,
}

impl CacheKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Svg => "svg",
            Self::MermaidJs => "mermaid",
            Self::Font => "font",
            Self::Chromium => "chromium",
        }
    }
}

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS prefs (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    zoom REAL NOT NULL,
    theme TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS positions (
    path TEXT PRIMARY KEY,
    scroll REAL NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS cache_artifacts (
    kind TEXT NOT NULL,
    version TEXT NOT NULL,
    theme TEXT NOT NULL,
    path TEXT NOT NULL,
    bytes INTEGER NOT NULL,
    created_at INTEGER NOT NULL,
    PRIMARY KEY (path)
);
CREATE TABLE IF NOT EXISTS meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);
INSERT OR IGNORE INTO meta (key, value) VALUES ('schema_version', '1');
";

/// `$XDG_DATA_HOME/jiaoren/jiaoren.db`, else
/// `$HOME/.local/share/jiaoren/jiaoren.db`, else `None`.
fn db_path() -> Option<PathBuf> {
    let base = if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        PathBuf::from(xdg)
    } else {
        PathBuf::from(std::env::var_os("HOME")?)
            .join(".local")
            .join("share")
    };
    Some(base.join("jiaoren").join("jiaoren.db"))
}

/// Open (and create) the database, applying the schema on first use.
fn open_at(path: &Path) -> Result<Connection, StoreError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|source| StoreError::CreateDir {
            path: parent.to_path_buf(),
            source,
        })?;
    }
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.busy_timeout(Duration::from_millis(2000))?;
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if version < 1 {
        conn.execute_batch(SCHEMA)?;
        conn.pragma_update(None, "user_version", 1)?;
    }
    Ok(conn)
}

/// Print the first database failure once; later ones stay quiet so a long
/// session with a broken store cannot flood the terminal.
fn report(error: &dyn std::fmt::Display) {
    static ONCE: OnceLock<()> = OnceLock::new();
    if ONCE.set(()).is_ok() {
        eprintln!("jiaoren: state database unavailable: {error}");
    }
}

/// Whether this process may touch the database at all.
///
/// A `cargo test` run may only use a directory that a test pointed
/// `XDG_DATA_HOME` at, and only under the system temp dir: an exported
/// `XDG_DATA_HOME` on a developer machine must never let test rows into the
/// real database. Real runs are always permitted.
fn db_permitted() -> bool {
    if !cfg!(test) {
        return true;
    }
    std::env::var_os("XDG_DATA_HOME")
        .is_some_and(|dir| Path::new(&dir).starts_with(std::env::temp_dir()))
}

fn open() -> Option<Connection> {
    // Refuse before resolving a path: nothing below may look at `HOME` when the
    // test run was not given a throwaway database.
    if !db_permitted() {
        return None;
    }
    let path = db_path()?;
    match open_at(&path) {
        Ok(conn) => Some(conn),
        Err(err) => {
            report(&err);
            None
        }
    }
}

fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

fn load_state_at(conn: &Connection) -> rusqlite::Result<Option<State>> {
    let prefs = conn
        .query_row("SELECT zoom, theme FROM prefs WHERE id = 1", [], |row| {
            Ok((row.get::<_, f64>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?;
    let Some((zoom, theme)) = prefs else {
        return Ok(None);
    };
    let mut stmt = conn.prepare("SELECT path, scroll FROM positions ORDER BY updated_at DESC")?;
    let positions = stmt
        .query_map([], |row| {
            Ok((
                PathBuf::from(row.get::<_, String>(0)?),
                row.get::<_, f64>(1)? as f32,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(Some(State {
        zoom: zoom as f32,
        theme: (!theme.is_empty()).then_some(theme),
        positions,
    }))
}

fn save_state_at(conn: &Connection, state: &State) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    tx.execute(
        "INSERT INTO prefs (id, zoom, theme) VALUES (1, ?1, ?2)
         ON CONFLICT(id) DO UPDATE SET zoom = excluded.zoom, theme = excluded.theme",
        params![state.zoom as f64, state.theme.as_deref().unwrap_or("")],
    )?;
    tx.execute("DELETE FROM positions", [])?;
    let now = now_secs();
    {
        let mut stmt = tx.prepare(
            "INSERT OR REPLACE INTO positions (path, scroll, updated_at) VALUES (?1, ?2, ?3)",
        )?;
        for (i, (path, scroll)) in state.positions.iter().take(32).enumerate() {
            stmt.execute(params![
                path.to_string_lossy(),
                *scroll as f64,
                now - i as i64
            ])?;
        }
    }
    tx.commit()
}

fn record_artifact_at(
    conn: &Connection,
    kind: CacheKind,
    version: &str,
    theme: &str,
    path: &Path,
) -> rusqlite::Result<()> {
    let bytes = std::fs::metadata(path).map_or(0, |m| m.len() as i64);
    conn.execute(
        "INSERT INTO cache_artifacts (kind, version, theme, path, bytes, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(path) DO UPDATE SET kind = excluded.kind, version = excluded.version,
             theme = excluded.theme, bytes = excluded.bytes",
        params![
            kind.as_str(),
            version,
            theme,
            path.to_string_lossy(),
            bytes,
            now_secs()
        ],
    )?;
    Ok(())
}

fn forget_artifact_at(conn: &Connection, path: &Path) -> rusqlite::Result<()> {
    conn.execute(
        "DELETE FROM cache_artifacts WHERE path = ?1",
        [path.to_string_lossy()],
    )?;
    Ok(())
}

fn clear_artifacts_at(conn: &Connection, kinds: &[CacheKind]) -> rusqlite::Result<()> {
    let tx = conn.unchecked_transaction()?;
    for kind in kinds {
        tx.execute(
            "DELETE FROM cache_artifacts WHERE kind = ?1",
            [kind.as_str()],
        )?;
    }
    tx.commit()
}

fn rebuild_cache_index_at(conn: &Connection, cache_root: &Path) -> rusqlite::Result<()> {
    // The index is only rebuilt when there is none: normal writes and prunes
    // keep it current, so a startup must not rewrite rows every launch.
    let existing: i64 =
        conn.query_row("SELECT count(*) FROM cache_artifacts", [], |row| row.get(0))?;
    if existing > 0 {
        return Ok(());
    }
    let Ok(entries) = std::fs::read_dir(cache_root) else {
        return Ok(());
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            let kind = match name.as_str() {
                "fonts" => CacheKind::Font,
                "chromium" => CacheKind::Chromium,
                _ => continue,
            };
            let Ok(versions) = std::fs::read_dir(&path) else {
                continue;
            };
            for version in versions.flatten() {
                let dir = version.path();
                if dir.is_dir() {
                    let version = version.file_name().to_string_lossy().into_owned();
                    record_artifact_at(conn, kind, &version, "", &dir)?;
                }
            }
        } else if Path::new(&name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("svg"))
        {
            record_artifact_at(conn, CacheKind::Svg, "", "", &path)?;
        } else if let Some(version) = name
            .strip_prefix("mermaid-")
            .and_then(|n| n.strip_suffix(".min.js"))
        {
            record_artifact_at(conn, CacheKind::MermaidJs, version, "", &path)?;
        }
    }
    Ok(())
}

/// The saved state, or `None` when the database is missing or unreadable.
pub fn load_state() -> Option<State> {
    let conn = open()?;
    match load_state_at(&conn) {
        Ok(state) => state,
        Err(err) => {
            report(&err);
            None
        }
    }
}

/// Persist the state in one transaction. `false` on any failure.
pub fn save_state(state: &State) -> bool {
    let Some(conn) = open() else {
        return false;
    };
    match save_state_at(&conn, state) {
        Ok(()) => true,
        Err(err) => {
            report(&err);
            false
        }
    }
}

/// Add or refresh one cache artifact row. Best effort.
pub fn record_artifact(kind: CacheKind, version: &str, theme: &str, path: &Path) {
    if let Some(conn) = open() {
        if let Err(err) = record_artifact_at(&conn, kind, version, theme, path) {
            report(&err);
        }
    }
}

/// Drop one artifact row by path. Best effort.
pub fn forget_artifact(path: &Path) {
    if let Some(conn) = open() {
        if let Err(err) = forget_artifact_at(&conn, path) {
            report(&err);
        }
    }
}

/// Drop every artifact row of the listed kinds. Best effort.
pub fn clear_artifacts(kinds: &[CacheKind]) {
    if let Some(conn) = open() {
        if let Err(err) = clear_artifacts_at(&conn, kinds) {
            report(&err);
        }
    }
}

/// Mirror the files under `cache_root` into the index. Best effort.
pub fn rebuild_cache_index(cache_root: &Path) {
    if let Some(conn) = open() {
        if let Err(err) = rebuild_cache_index_at(&conn, cache_root) {
            report(&err);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    /// `XDG_DATA_HOME` override, restored on drop.
    struct DataHome(Option<std::ffi::OsString>);

    impl DataHome {
        fn set(dir: &Path) -> Self {
            let saved = std::env::var_os("XDG_DATA_HOME");
            std::env::set_var("XDG_DATA_HOME", dir);
            Self(saved)
        }

        fn unset() -> Self {
            let saved = std::env::var_os("XDG_DATA_HOME");
            std::env::remove_var("XDG_DATA_HOME");
            Self(saved)
        }
    }

    impl Drop for DataHome {
        fn drop(&mut self) {
            match &self.0 {
                Some(value) => std::env::set_var("XDG_DATA_HOME", value),
                None => std::env::remove_var("XDG_DATA_HOME"),
            }
        }
    }

    struct TempDir(PathBuf);

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn temp_dir(tag: &str) -> TempDir {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!(
            "jiaoren-store-{tag}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn temp_db() -> (TempDir, Connection) {
        let dir = temp_dir("db");
        let conn = open_at(&dir.0.join("jiaoren.db")).unwrap();
        (dir, conn)
    }

    fn user_version(conn: &Connection) -> i64 {
        conn.query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap()
    }

    fn table_exists(conn: &Connection, table: &str) -> bool {
        conn.query_row(
            "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
            [table],
            |row| row.get::<_, i64>(0),
        )
        .unwrap()
            > 0
    }

    fn artifact_count(conn: &Connection) -> i64 {
        conn.query_row("SELECT count(*) FROM cache_artifacts", [], |row| row.get(0))
            .unwrap()
    }

    #[test]
    fn schema_is_version_one() {
        let (_dir, conn) = temp_db();
        assert_eq!(user_version(&conn), 1);
        assert!(table_exists(&conn, "prefs"));
        assert!(table_exists(&conn, "positions"));
        assert!(table_exists(&conn, "cache_artifacts"));
        assert!(table_exists(&conn, "meta"));
    }

    #[test]
    fn state_round_trips_and_keeps_mru_order() {
        let (_dir, conn) = temp_db();
        let state = State {
            zoom: 1.25,
            theme: Some("dark".into()),
            positions: vec![
                (PathBuf::from("/a.md"), 10.0),
                (PathBuf::from("/b.md"), 20.0),
            ],
        };
        save_state_at(&conn, &state).unwrap();
        assert_eq!(load_state_at(&conn).unwrap(), Some(state));
    }

    #[test]
    fn state_round_trips_without_a_theme() {
        let (_dir, conn) = temp_db();
        let state = State {
            zoom: 0.8,
            theme: None,
            positions: Vec::new(),
        };
        save_state_at(&conn, &state).unwrap();
        assert_eq!(load_state_at(&conn).unwrap(), Some(state));
    }

    #[test]
    fn positions_are_capped_at_32_on_save() {
        let (_dir, conn) = temp_db();
        let positions: Vec<(PathBuf, f32)> = (0..40)
            .map(|i| (PathBuf::from(format!("/p{i}.md")), i as f32))
            .collect();
        let state = State {
            zoom: 1.0,
            theme: Some("light".into()),
            positions,
        };
        save_state_at(&conn, &state).unwrap();
        let loaded = load_state_at(&conn).unwrap().unwrap();
        assert_eq!(loaded.positions.len(), 32);
        assert_eq!(loaded.positions[0], (PathBuf::from("/p0.md"), 0.0));
        assert_eq!(loaded.positions[31], (PathBuf::from("/p31.md"), 31.0));
    }

    #[test]
    fn corrupt_database_degrades_to_none() {
        let dir = temp_dir("corrupt");
        let path = dir.0.join("bad.db");
        std::fs::write(&path, b"this is not a sqlite database").unwrap();
        assert!(open_at(&path).is_err());
    }

    #[test]
    fn upserting_the_same_path_refreshes_its_row() {
        let (dir, conn) = temp_db();
        let svg = dir.0.join("diagram.svg");
        std::fs::write(&svg, b"<svg></svg>").unwrap();
        record_artifact_at(&conn, CacheKind::Svg, "v1", "dark", &svg).unwrap();
        record_artifact_at(&conn, CacheKind::Svg, "v2", "dark", &svg).unwrap();
        let (version, bytes): (String, i64) = conn
            .query_row(
                "SELECT version, bytes FROM cache_artifacts WHERE path = ?1",
                [svg.to_string_lossy().as_ref()],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .unwrap();
        assert_eq!((version.as_str(), bytes), ("v2", 11));
    }

    #[test]
    fn recording_a_second_path_adds_a_row() {
        let (dir, conn) = temp_db();
        let svg = dir.0.join("diagram.svg");
        std::fs::write(&svg, b"<svg></svg>").unwrap();
        let js = dir.0.join("mermaid-12.3.0.min.js");
        std::fs::write(&js, b"js").unwrap();
        record_artifact_at(&conn, CacheKind::Svg, "v", "dark", &svg).unwrap();
        record_artifact_at(&conn, CacheKind::MermaidJs, "12.3.0", "", &js).unwrap();
        assert_eq!(artifact_count(&conn), 2);
    }

    #[test]
    fn forgetting_a_path_drops_only_that_row() {
        let (dir, conn) = temp_db();
        let svg = dir.0.join("diagram.svg");
        std::fs::write(&svg, b"<svg></svg>").unwrap();
        let js = dir.0.join("mermaid-12.3.0.min.js");
        std::fs::write(&js, b"js").unwrap();
        record_artifact_at(&conn, CacheKind::Svg, "v", "dark", &svg).unwrap();
        record_artifact_at(&conn, CacheKind::MermaidJs, "12.3.0", "", &js).unwrap();
        forget_artifact_at(&conn, &svg).unwrap();
        let kinds: Vec<String> = conn
            .prepare("SELECT kind FROM cache_artifacts")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kinds, ["mermaid"]);
    }

    #[test]
    fn clearing_a_kind_drops_only_that_kind() {
        let (dir, conn) = temp_db();
        let svg = dir.0.join("diagram.svg");
        std::fs::write(&svg, b"<svg></svg>").unwrap();
        let js = dir.0.join("mermaid-12.3.0.min.js");
        std::fs::write(&js, b"js").unwrap();
        record_artifact_at(&conn, CacheKind::Svg, "v", "dark", &svg).unwrap();
        record_artifact_at(&conn, CacheKind::MermaidJs, "12.3.0", "", &js).unwrap();
        clear_artifacts_at(&conn, &[CacheKind::MermaidJs]).unwrap();
        let kinds: Vec<String> = conn
            .prepare("SELECT kind FROM cache_artifacts")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kinds, ["svg"]);
    }

    #[test]
    fn index_rebuild_leaves_an_existing_index_alone() {
        let (dir, conn) = temp_db();
        let root = dir.0.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        let svg = root.join("kept.svg");
        std::fs::write(&svg, b"svg").unwrap();
        record_artifact_at(&conn, CacheKind::Svg, "v", "", &svg).unwrap();
        std::fs::write(root.join("other.svg"), b"svg").unwrap();
        rebuild_cache_index_at(&conn, &root).unwrap();
        assert_eq!(artifact_count(&conn), 1);
    }

    #[test]
    fn index_rebuild_scans_svg_js_font_and_chromium() {
        let (dir, conn) = temp_db();
        let root = dir.0.join("cache");
        std::fs::create_dir_all(root.join("fonts/3.4.0")).unwrap();
        std::fs::create_dir_all(root.join("chromium/123")).unwrap();
        std::fs::create_dir_all(root.join("nested")).unwrap();
        std::fs::write(root.join("rendered.svg"), b"svg").unwrap();
        std::fs::write(root.join("mermaid-12.3.0.min.js"), b"js").unwrap();
        std::fs::write(root.join("fonts/3.4.0/face.ttf"), b"font").unwrap();
        std::fs::write(root.join("chromium/123/chrome"), b"bin").unwrap();
        std::fs::write(root.join("notes.txt"), b"ignore").unwrap();
        std::fs::write(root.join("nested/nested.svg"), b"ignore").unwrap();

        rebuild_cache_index_at(&conn, &root).unwrap();

        assert_eq!(artifact_count(&conn), 4);
        let kinds: Vec<String> = conn
            .prepare("SELECT kind FROM cache_artifacts ORDER BY kind")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        assert_eq!(kinds, ["chromium", "font", "mermaid", "svg"]);
    }

    #[test]
    fn index_rebuild_accepts_an_uppercase_svg_extension() {
        let (dir, conn) = temp_db();
        let root = dir.0.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("RENDERED.SVG"), b"svg").unwrap();

        rebuild_cache_index_at(&conn, &root).unwrap();

        assert_eq!(artifact_count(&conn), 1);
    }

    /// The database the public API resolves when `XDG_DATA_HOME` is `dir`.
    fn data_home_db(dir: &Path) -> Connection {
        open_at(&dir.join("jiaoren").join("jiaoren.db")).unwrap()
    }

    /// Rows in the index for one path, so a concurrent test writing through the
    /// same process environment cannot upset the count.
    fn rows_for(conn: &Connection, path: &Path) -> i64 {
        conn.query_row(
            "SELECT count(*) FROM cache_artifacts WHERE path = ?1",
            [path.to_string_lossy()],
            |row| row.get(0),
        )
        .unwrap()
    }

    #[test]
    fn public_state_round_trips_through_xdg_data_home() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("public-state");
        let _home = DataHome::set(&dir.0);
        let state = State {
            zoom: 1.5,
            theme: Some("dark".into()),
            positions: vec![(PathBuf::from("/a.md"), 3.0)],
        };
        assert!(save_state(&state));
        assert_eq!(load_state(), Some(state));
    }

    #[test]
    fn public_save_state_is_a_no_op_without_xdg_data_home() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _unset = DataHome::unset();
        let state = State {
            zoom: 1.0,
            theme: None,
            positions: Vec::new(),
        };
        assert!(!save_state(&state));
    }

    #[test]
    fn open_is_none_without_a_test_data_home() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _unset = DataHome::unset();
        assert!(open().is_none());
    }

    #[test]
    fn open_refuses_a_data_home_outside_the_temp_dir() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _home = DataHome::set(Path::new(env!("CARGO_MANIFEST_DIR")));
        assert!(open().is_none());
    }

    #[test]
    fn public_load_state_is_none_without_xdg_data_home() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _unset = DataHome::unset();
        assert_eq!(load_state(), None);
    }

    #[test]
    fn public_record_artifact_indexes_a_file() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("public-record");
        let _home = DataHome::set(&dir.0);
        let svg = dir.0.join("a.svg");
        std::fs::write(&svg, b"svg").unwrap();
        record_artifact(CacheKind::Svg, "v", "", &svg);
        assert_eq!(rows_for(&data_home_db(&dir.0), &svg), 1);
    }

    #[test]
    fn public_forget_artifact_drops_the_row() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("public-forget");
        let _home = DataHome::set(&dir.0);
        let svg = dir.0.join("a.svg");
        std::fs::write(&svg, b"svg").unwrap();
        record_artifact(CacheKind::Svg, "v", "", &svg);
        forget_artifact(&svg);
        assert_eq!(rows_for(&data_home_db(&dir.0), &svg), 0);
    }

    #[test]
    fn public_clear_artifacts_drops_the_listed_kinds() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("public-clear");
        let _home = DataHome::set(&dir.0);
        let svg = dir.0.join("a.svg");
        std::fs::write(&svg, b"svg").unwrap();
        let js = dir.0.join("mermaid-12.3.0.min.js");
        std::fs::write(&js, b"js").unwrap();
        record_artifact(CacheKind::Svg, "v", "", &svg);
        record_artifact(CacheKind::MermaidJs, "12.3.0", "", &js);
        clear_artifacts(&[CacheKind::Svg]);
        assert_eq!(rows_for(&data_home_db(&dir.0), &svg), 0);
    }

    #[test]
    fn public_rebuild_cache_index_mirrors_the_cache_root() {
        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let dir = temp_dir("public-rebuild");
        let _home = DataHome::set(&dir.0);
        let root = dir.0.join("cache");
        std::fs::create_dir_all(&root).unwrap();
        let svg = root.join("a.svg");
        std::fs::write(&svg, b"svg").unwrap();
        rebuild_cache_index(&root);
        assert_eq!(rows_for(&data_home_db(&dir.0), &svg), 1);
    }
}
