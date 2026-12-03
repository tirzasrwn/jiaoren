//! Persisted view preferences: zoom and theme plus each document's reading
//! position.
//!
//! State lives in the SQLite store. The legacy `state.toml` is parsed once for
//! migration and then removed; nothing writes TOML any more.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::mermaid::Theme;
use crate::store::{self, State};

/// Zoom range the app itself enforces; a hand-edited file cannot escape it.
const MIN_ZOOM: f32 = 0.5;
const MAX_ZOOM: f32 = 3.0;

/// Cap on the legacy `state.toml` read: one zoom line, one theme line and at
/// most a few dozen positions. The read happens before the window exists, so an
/// unbounded file must not be trusted (IO-01).
const MAX_LEGACY_BYTES: u64 = 1024 * 1024;

/// How long a burst of preference changes may gather before one disk write.
/// Zoom and theme keys autorepeat and each write opens SQLite and rewrites every
/// saved position, so the write is deferred and coalesced instead.
pub const SAVE_DELAY: Duration = Duration::from_millis(500);

/// Coalesces a burst of preference changes into one disk write: the first
/// change arms the deadline and later ones fold into it. The caller writes once
/// [`take_due`](Self::take_due) reports the window elapsed, or on exit via
/// [`flush`](Self::flush).
#[derive(Default)]
pub struct SaveDebounce {
    armed: Option<Instant>,
}

impl SaveDebounce {
    /// Note a change at `now`; later marks keep the first deadline.
    pub fn mark(&mut self, now: Instant) {
        self.armed.get_or_insert(now);
    }

    /// True once the change window has elapsed. Consumes the mark, so one burst
    /// produces exactly one write.
    pub fn take_due(&mut self, now: Instant) -> bool {
        let due = self.remaining(now).is_some_and(|wait| wait.is_zero());
        if due {
            self.armed = None;
        }
        due
    }

    /// Time left before a write is due, when one is pending.
    pub fn remaining(&self, now: Instant) -> Option<Duration> {
        let armed = self.armed?;
        Some(SAVE_DELAY.saturating_sub(now.saturating_duration_since(armed)))
    }

    /// Exit path: take a pending change so it is written once.
    pub fn flush(&mut self) -> bool {
        self.armed.take().is_some()
    }
}

/// What a document opens with.
#[derive(Debug, Clone, PartialEq)]
pub struct Prefs {
    pub zoom: f32,
    /// `a` fit the reading column to the window width and keeps tracking
    /// resizes.
    pub fit: bool,
    /// `None` when the file has no usable theme line.
    pub theme: Option<Theme>,
    /// Reading positions per document, most recent first. Bounded by the app,
    /// which trims it to [`MAX_POSITIONS`](crate::app::MAX_POSITIONS).
    pub positions: Vec<(PathBuf, f32)>,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            zoom: 1.0,
            fit: false,
            theme: None,
            positions: Vec::new(),
        }
    }
}

impl Prefs {
    /// Saved vertical offset for `path`, when this document was seen before.
    pub fn resume_scroll(&self, path: &Path) -> Option<f32> {
        self.positions
            .iter()
            .find(|(saved, _)| saved == path)
            .map(|(_, scroll)| *scroll)
    }
}

impl From<State> for Prefs {
    fn from(state: State) -> Self {
        Self {
            zoom: clamp_zoom(state.zoom),
            fit: state.fit,
            theme: state.theme.as_deref().and_then(theme_from_token),
            // A corrupt or hostile row must not reach the UI as an infinite or
            // negative offset; the legacy file parser already rejects those
            // (IO-08).
            positions: state
                .positions
                .into_iter()
                .filter(|(_, scroll)| scroll.is_finite() && *scroll >= 0.0)
                .collect(),
        }
    }
}

impl From<&Prefs> for State {
    fn from(prefs: &Prefs) -> Self {
        Self {
            zoom: clamp_zoom(prefs.zoom),
            fit: prefs.fit,
            theme: prefs.theme.map(|theme| theme.as_str().to_owned()),
            positions: prefs.positions.clone(),
        }
    }
}

fn clamp_zoom(zoom: f32) -> f32 {
    if zoom.is_finite() {
        zoom.clamp(MIN_ZOOM, MAX_ZOOM)
    } else {
        1.0
    }
}

fn theme_from_token(token: &str) -> Option<Theme> {
    match token {
        "light" => Some(Theme::Light),
        "dark" => Some(Theme::Dark),
        _ => None,
    }
}

/// `$XDG_CONFIG_HOME/jiaoren/state.toml`, else `$HOME/.config/...`. Only read
/// during migration; `None` when neither variable is set.
fn legacy_path() -> Option<PathBuf> {
    let base = if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        PathBuf::from(xdg)
    } else {
        PathBuf::from(std::env::var_os("HOME")?).join(".config")
    };
    Some(base.join("jiaoren").join("state.toml"))
}

/// The saved preferences, or defaults when there is no database and no legacy
/// file.
pub fn load() -> Prefs {
    if let Some(state) = store::load_state() {
        return Prefs::from(state);
    }
    let Some(path) = legacy_path() else {
        return Prefs::default();
    };
    // Reject non-regular files before opening, like the document read: a FIFO
    // would block until a writer appears and a device can stream without end,
    // and `load` runs before the window exists (IO-01).
    let Ok(meta) = std::fs::symlink_metadata(&path) else {
        return Prefs::default();
    };
    if !meta.is_file() || meta.len() > MAX_LEGACY_BYTES {
        return Prefs::default();
    }
    let Ok(file) = std::fs::File::open(&path) else {
        return Prefs::default();
    };
    let mut text = String::new();
    // The cap applies to the read itself, so a file that grows after `stat`
    // still cannot allocate without bound.
    if file
        .take(MAX_LEGACY_BYTES + 1)
        .read_to_string(&mut text)
        .is_err()
        || text.len() as u64 > MAX_LEGACY_BYTES
    {
        return Prefs::default();
    }
    let prefs = parse(&text);
    if store::save_state(&State::from(&prefs)) {
        let _ = std::fs::remove_file(&path);
    }
    prefs
}

/// Persist `zoom`, the fit mode, `theme` and every remembered document position.
/// Best effort: an unwritable database must never break the viewer.
pub fn save(zoom: f32, fit: bool, theme: Theme, positions: &[(PathBuf, f32)]) {
    // Build the owned state directly: going through `Prefs` would copy the
    // position list twice for no benefit.
    store::save_state(&State {
        zoom: clamp_zoom(zoom),
        fit,
        theme: Some(theme.as_str().to_owned()),
        positions: positions.to_vec(),
    });
}

fn parse(text: &str) -> Prefs {
    let mut prefs = Prefs::default();
    // Legacy one-document keys, folded into `positions` after the loop.
    let mut legacy: Option<(PathBuf, f32)> = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "zoom" => {
                if let Ok(zoom) = value.parse::<f32>() {
                    if zoom.is_finite() {
                        prefs.zoom = zoom.clamp(MIN_ZOOM, MAX_ZOOM);
                    }
                }
            }
            "theme" => {
                if let Some(theme) = theme_from_token(value) {
                    prefs.theme = Some(theme);
                }
            }
            "pos" => {
                // `pos = <scroll> <path>`; the path may contain spaces.
                let Some((scroll, path)) = value.split_once(' ') else {
                    continue;
                };
                let path = path.trim();
                if path.is_empty() {
                    continue;
                }
                if let Ok(scroll) = scroll.parse::<f32>() {
                    if scroll.is_finite() && scroll >= 0.0 {
                        prefs.positions.push((PathBuf::from(path), scroll));
                    }
                }
            }
            "last_path" => {
                if !value.is_empty() {
                    legacy = Some((PathBuf::from(value), legacy.map_or(0.0, |l| l.1)));
                }
            }
            "last_scroll" => {
                if let Some((_, scroll)) = legacy.as_mut() {
                    if let Ok(value) = value.parse::<f32>() {
                        if value.is_finite() && value >= 0.0 {
                            *scroll = value;
                        }
                    }
                }
            }
            _ => {}
        }
    }
    if let Some(entry) = legacy {
        if !prefs.positions.iter().any(|(path, _)| path == &entry.0) {
            // `positions` is most-recent-first and the legacy single-document
            // keys describe the document that was open last.
            prefs.positions.insert(0, entry);
        }
    }
    prefs
}

#[cfg(test)]
mod tests {
    use super::{parse, Prefs, MAX_ZOOM, MIN_ZOOM};
    use crate::mermaid::Theme;
    use crate::store::State;
    use std::path::PathBuf;

    #[test]
    fn legacy_toml_parses_into_store_state() {
        let text = "zoom = 1.5\ntheme = dark\npos = 123.5 /tmp/notes.md\n\
                    last_path = /tmp/old.md\nlast_scroll = 42\n";
        let prefs = parse(text);
        let state = State::from(&prefs);
        assert_eq!(state.zoom, 1.5);
        assert_eq!(state.theme.as_deref(), Some("dark"));
        assert_eq!(state.positions, prefs.positions);
        assert_eq!(state.positions.len(), 2);
    }

    #[test]
    fn state_conversion_preserves_theme_zoom_and_positions() {
        for theme in [None, Some(Theme::Light), Some(Theme::Dark)] {
            let prefs = Prefs {
                zoom: 1.25,
                fit: true,
                theme,
                positions: vec![
                    (PathBuf::from("/a.md"), 10.0),
                    (PathBuf::from("/b.md"), 20.0),
                ],
            };
            let state = State::from(&prefs);
            assert_eq!(state.zoom, 1.25);
            assert_eq!(state.theme.as_deref(), theme.map(Theme::as_str));
            assert_eq!(Prefs::from(state), prefs);
        }
    }

    #[test]
    fn state_conversion_clamps_an_out_of_range_zoom() {
        let prefs = Prefs::from(State {
            zoom: MAX_ZOOM * 10.0,
            fit: false,
            theme: None,
            positions: Vec::new(),
        });
        assert_eq!(prefs.zoom, MAX_ZOOM);
    }

    #[test]
    fn state_conversion_drops_an_unknown_theme() {
        let prefs = Prefs::from(State {
            zoom: 1.0,
            fit: false,
            theme: Some("sepia".into()),
            positions: Vec::new(),
        });
        assert_eq!(prefs.theme, None);
    }

    #[test]
    fn state_conversion_replaces_a_non_finite_zoom_with_one() {
        let prefs = Prefs::from(State {
            zoom: f32::NAN,
            fit: false,
            theme: None,
            positions: Vec::new(),
        });
        assert_eq!(prefs.zoom, 1.0);
    }

    #[test]
    fn legacy_toml_parses_zoom_and_theme() {
        let prefs = parse("zoom = 1.25\ntheme = dark\n");
        assert_eq!(prefs.zoom, 1.25);
        assert_eq!(prefs.theme, Some(Theme::Dark));
        assert_eq!(
            parse("zoom = 0.8\ntheme = light\n").theme,
            Some(Theme::Light)
        );
    }

    #[test]
    fn legacy_toml_parses_every_document_position() {
        let positions = vec![
            (std::path::PathBuf::from("/tmp/notes.md"), 123.5),
            (std::path::PathBuf::from("/tmp/with space.md"), 9.0),
        ];
        let prefs = parse(
            "zoom = 1\ntheme = dark\npos = 123.5 /tmp/notes.md\npos = 9 /tmp/with space.md\n",
        );
        assert_eq!(prefs.positions, positions);
        assert_eq!(
            prefs.resume_scroll(std::path::Path::new("/tmp/notes.md")),
            Some(123.5)
        );
        assert_eq!(
            prefs.resume_scroll(std::path::Path::new("/tmp/with space.md")),
            Some(9.0)
        );
        assert_eq!(
            prefs.resume_scroll(std::path::Path::new("/tmp/other.md")),
            None
        );
    }

    #[test]
    fn old_single_document_lines_still_load() {
        let prefs =
            parse("zoom = 1.5\ntheme = dark\nlast_path = /tmp/notes.md\nlast_scroll = 42\n");
        assert_eq!(prefs.zoom, 1.5);
        assert_eq!(
            prefs.resume_scroll(std::path::Path::new("/tmp/notes.md")),
            Some(42.0)
        );
    }

    #[test]
    fn legacy_single_document_keys_become_the_most_recent_position() {
        let prefs = parse("pos = 5 /tmp/older.md\nlast_path = /tmp/newest.md\nlast_scroll = 9\n");
        assert_eq!(
            prefs.positions.first(),
            Some(&(PathBuf::from("/tmp/newest.md"), 9.0))
        );
    }

    #[test]
    fn malformed_position_lines_are_ignored() {
        let prefs = parse("pos = NaN /tmp/a.md\npos = -3 /tmp/b.md\npos = 12\npos = \n");
        assert!(prefs.positions.is_empty());
        let prefs = parse("pos = 7 /tmp/notes.md\n");
        assert_eq!(
            prefs.resume_scroll(std::path::Path::new("/tmp/notes.md")),
            Some(7.0)
        );
    }

    #[test]
    fn missing_or_broken_lines_fall_back_to_defaults() {
        assert_eq!(parse(""), Prefs::default());
        assert_eq!(parse("zoom = banana\ntheme = sepia\n"), Prefs::default());
        assert_eq!(parse("garbage\n= =\n"), Prefs::default());
    }

    #[test]
    fn zoom_is_clamped_and_non_finite_rejected() {
        assert_eq!(
            parse(&format!("zoom = {}\n", MAX_ZOOM * 10.0)).zoom,
            MAX_ZOOM
        );
        assert_eq!(
            parse(&format!("zoom = {}\n", MIN_ZOOM / 10.0)).zoom,
            MIN_ZOOM
        );
        assert_eq!(parse("zoom = NaN\nzoom = inf\n").zoom, 1.0);
    }

    #[test]
    fn repeated_changes_coalesce_into_one_save() {
        use super::{SaveDebounce, SAVE_DELAY};
        use std::time::{Duration, Instant};

        let start = Instant::now();
        let mut save = SaveDebounce::default();
        let mut writes = 0;
        // Ten key presses 20 ms apart: none writes, all fold into one deadline.
        for i in 0..10 {
            let now = start + Duration::from_millis(i * 20);
            save.mark(now);
            if save.take_due(now + Duration::from_millis(20)) {
                writes += 1;
            }
        }
        assert_eq!(writes, 0, "no write inside the debounce window");
        assert!(
            save.take_due(start + SAVE_DELAY),
            "one write once it elapses"
        );
        writes += 1;
        assert!(!save.take_due(start + SAVE_DELAY + Duration::from_secs(1)));
        assert_eq!(writes, 1, "the burst produced exactly one save");
    }

    #[test]
    fn flush_writes_at_most_once_on_exit() {
        use super::SaveDebounce;

        let mut save = SaveDebounce::default();
        assert!(!save.flush(), "nothing pending, nothing to write");
        save.mark(std::time::Instant::now());
        assert!(save.flush(), "pending change is written on exit");
        assert!(!save.flush(), "a second exit flush writes nothing");
    }

    /// IO-01: `load` runs before the window, so the legacy file must be a
    /// regular file read under a cap — a FIFO would hang the program and a
    /// device would allocate without bound.
    #[test]
    fn legacy_file_must_be_a_regular_sized_read() {
        use std::io::Write;
        use std::os::unix::ffi::OsStrExt;
        use std::time::{Duration, SystemTime, UNIX_EPOCH};

        struct EnvVar(&'static str, Option<std::ffi::OsString>);
        impl EnvVar {
            fn set(name: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
                let saved = std::env::var_os(name);
                std::env::set_var(name, value);
                Self(name, saved)
            }
        }
        impl Drop for EnvVar {
            fn drop(&mut self) {
                match &self.1 {
                    Some(value) => std::env::set_var(self.0, value),
                    None => std::env::remove_var(self.0),
                }
            }
        }

        let _guard = crate::testenv::ENV_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let base = std::env::temp_dir().join(format!(
            "jiaoren-prefs-legacy-{}-{nanos}",
            std::process::id()
        ));
        let config = base.join("config");
        let data = base.join("data");
        std::fs::create_dir_all(config.join("jiaoren")).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let _config_home = EnvVar::set("XDG_CONFIG_HOME", &config);
        let _data_home = EnvVar::set("XDG_DATA_HOME", &data);

        let legacy = config.join("jiaoren/state.toml");
        let c_path = std::ffi::CString::new(legacy.as_os_str().as_bytes()).unwrap();
        // SAFETY: `c_path` is a NUL-terminated path we own and the mode is a
        // plain permission mask; no other precondition applies.
        assert_eq!(unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) }, 0);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(super::load());
        });
        match rx.recv_timeout(Duration::from_secs(1)) {
            Ok(prefs) => assert_eq!(prefs, Prefs::default()),
            Err(_) => panic!("load() blocked on a FIFO at the legacy prefs path"),
        }

        std::fs::remove_file(&legacy).unwrap();
        let mut big = std::fs::File::create(&legacy).unwrap();
        let line = b"pos = 1 /tmp/x.md\n";
        for _ in 0..(2 * 1024 * 1024 / line.len() + 1) {
            big.write_all(line).unwrap();
        }
        drop(big);
        assert_eq!(
            super::load(),
            Prefs::default(),
            "an oversized legacy file must be ignored instead of parsed"
        );

        let _ = std::fs::remove_dir_all(&base);
    }
}
