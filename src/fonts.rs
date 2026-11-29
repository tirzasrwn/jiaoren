//! Locate, cache and install the `FiraCode` Nerd Font faces used by the window.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::store::{self, CacheKind};

/// Font family name as reported by `fc-list`; reused by the mermaid `fontFamily`
/// setting so diagrams and the window chrome agree.
pub const FAMILY: &str = "FiraCode Nerd Font";

/// Pinned nerd-fonts release; also the cache subdirectory. Bumping it selects a
/// new cache dir and lets startup prune the old faces.
pub const FONT_VERSION: &str = "3.4.0";

/// SHA-256 of `FiraCodeNerdFont-Regular.ttf` at [`FONT_VERSION`].
const REGULAR_SHA256: &str = "29b619655612cb273e034737408b9508a04beb63c1ddbdfaa9a6846c409c7a2e";

/// SHA-256 of `FiraCodeNerdFont-Bold.ttf` at [`FONT_VERSION`].
const BOLD_SHA256: &str = "594a51c86afb58c1160df286e45dc551eeeba4d5f0e6edb1c304fc43ab8a0a09";

/// Hard cap for one font download (the pinned faces are about 2.5 MB each).
const MAX_FONT_BYTES: u64 = 16 * 1024 * 1024;

/// Where the pinned `FiraCode` faces live in the `nerd-fonts` repository.
fn font_base() -> String {
    format!("https://raw.githubusercontent.com/ryanoasis/nerd-fonts/v{FONT_VERSION}/patched-fonts/FiraCode")
}

/// Shortest file that can carry a font header; anything smaller is a proxy
/// error page or a truncated transfer.
const MIN_FACE_BYTES: u64 = 10_000;

/// Explicit font directory; skips the download entirely.
pub const OVERRIDE_ENV: &str = "JIAOREN_FONT_DIR";

const REGULAR: &str = "FiraCodeNerdFont-Regular";
const BOLD: &str = "FiraCodeNerdFont-Bold";

/// Family holding only the Bold face, so `**strong**` runs can ask for a real
/// bold weight. egui has no per-run weight flag: a face listed as a *fallback*
/// is only used for missing glyphs, so bold text needs its own family.
pub const BOLD_FAMILY: &str = "FiraCode Bold";

/// System fallbacks for scripts `FiraCode` lacks (CJK, Arabic, Hebrew); missing
/// files just keep the egui defaults. These are Regular faces only, matching
/// the CJK/Arabic precedent: bold runs reuse them, so Hebrew bold is not a
/// separate weight.
///
/// Colour/bitmap emoji fonts (CBDT/CBLC, sbix) cannot go here: epaint draws
/// vector outlines (`glyf`/CFF) only, never bitmap glyph tables. Emoji ZWJ and flag sequences therefore stay split into
/// their components; making them one glyph needs a raster-image fallback path
/// in the renderer, not another font file.
const FALLBACK_FILES: &[&str] = &[
    "NotoSansCJK-Regular.ttc",
    "NotoSansArabic-Regular.ttf",
    "NotoNaskhArabic-Regular.ttf",
    "NotoSansHebrew-Regular.ttf",
];
const FALLBACK_DIRS: &[&str] = &[
    "/usr/share/fonts/opentype/noto",
    "/usr/share/fonts/truetype/noto",
    "/usr/share/fonts/truetype",
];

/// A background cache/download notification; the app polls it once per frame.
pub enum FontMsg {
    /// Downloaded percentage, 0..=100.
    Progress(u8),
    /// Final definitions to install, or why the download failed.
    Done(Result<egui::FontDefinitions, String>),
}

/// The font id for bold text at `size`.
pub fn bold_font(size: f32) -> egui::FontId {
    egui::FontId::new(size, egui::FontFamily::Name(BOLD_FAMILY.into()))
}

/// Whether `font` asks for the bold family.
#[cfg(test)]
pub fn is_bold(font: &egui::FontId) -> bool {
    matches!(&font.family, egui::FontFamily::Name(name) if &**name == BOLD_FAMILY)
}

/// Cache directory for the pinned font version.
pub fn cache_dir(cache_root: &Path) -> PathBuf {
    cache_root.join("fonts").join(FONT_VERSION)
}

/// Definitions from the managed cache, when the Regular face is present.
pub fn cached(cache_root: &Path) -> Option<egui::FontDefinitions> {
    load_from_dir(&cache_dir(cache_root))
}

/// Definitions from the override directory, then the system font dirs.
pub fn fallback() -> Option<egui::FontDefinitions> {
    override_dir()
        .and_then(|dir| load_from_dir(&dir))
        .or_else(system)
}

fn system() -> Option<egui::FontDefinitions> {
    candidate_dirs()
        .into_iter()
        .find_map(|dir| load_from_dir(&dir))
}

/// Whether [`OVERRIDE_ENV`] names a usable directory.
pub fn has_override() -> bool {
    override_dir().is_some()
}

/// Definitions in the documented load order: override, managed cache, system.
pub fn preferred(cache_root: &Path) -> Option<egui::FontDefinitions> {
    override_dir()
        .and_then(|dir| load_from_dir(&dir))
        .or_else(|| cached(cache_root))
        .or_else(system)
}

/// One-line source and version for `jr --version`.
pub fn version_line(cache_root: &Path) -> String {
    let cached = cache_dir(cache_root).join(face(REGULAR)).is_file();
    let system = candidate_dirs()
        .iter()
        .any(|dir| dir.join(face(REGULAR)).is_file());
    version_line_with(Some(cached), system, override_dir().as_deref())
}

/// Whether startup must download: no override and no usable cached face.
pub fn download_needed(cache_root: &Path) -> bool {
    !has_override() && cached(cache_root).is_none()
}

/// Delete cached font versions other than [`FONT_VERSION`]. Best-effort.
pub fn prune(cache_root: &Path) {
    let root = cache_root.join("fonts");
    let Ok(entries) = std::fs::read_dir(&root) else {
        return;
    };
    for entry in entries.flatten() {
        if entry.file_name() != FONT_VERSION {
            let path = entry.path();
            if std::fs::remove_dir_all(&path).is_ok() {
                store::forget_artifact(&path);
            }
        }
    }
}

/// Ensure the pinned faces are cached, downloading them once if needed.
pub fn download_cached(
    cache_root: &Path,
    progress: &mut impl FnMut(u8),
) -> Result<egui::FontDefinitions, String> {
    if let Some(defs) = override_dir().and_then(|dir| load_from_dir(&dir)) {
        return Ok(defs);
    }
    if let Some(defs) = cached(cache_root) {
        return Ok(defs);
    }
    let dir = cache_dir(cache_root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
    progress(0);
    let base = font_base();
    let regular_url = format!("{base}/Regular/{REGULAR}.ttf");
    {
        // Regular and Bold are roughly the same size: map each meter onto half
        // the bar so the second transfer never sits at a stalled 100%.
        let mut pct = |p: u8| progress(p.min(50));
        download_face(&regular_url, &dir, &face(REGULAR), REGULAR_SHA256, &mut pct)?;
    }
    // Bold is optional: without it bold runs fall back to Regular.
    let bold_url = format!("{base}/Bold/{BOLD}.ttf");
    {
        let mut pct = |p: u8| progress(50 + p.min(50));
        let _ = download_face(&bold_url, &dir, &face(BOLD), BOLD_SHA256, &mut pct);
    }
    progress(100);
    let regular =
        std::fs::read(dir.join(face(REGULAR))).map_err(|e| format!("read cached regular: {e}"))?;
    let bold = std::fs::read(dir.join(face(BOLD))).ok();
    Ok(defs_from_faces(regular, bold))
}

fn face(name: &str) -> String {
    format!("{name}.ttf")
}

fn override_dir() -> Option<PathBuf> {
    std::env::var_os(OVERRIDE_ENV)
        .map(PathBuf::from)
        .filter(|dir| dir.join(face(REGULAR)).is_file())
}

fn version_line_with(cached: Option<bool>, system: bool, override_dir: Option<&Path>) -> String {
    if let Some(dir) = override_dir {
        return format!("{FONT_VERSION} (override: {})", dir.display());
    }
    if cached == Some(true) {
        return format!("{FONT_VERSION} (cache)");
    }
    if system {
        return format!("{FONT_VERSION} (system; may differ)");
    }
    "none (egui default)".to_string()
}

fn is_font(bytes: &[u8]) -> bool {
    let Some(magic) = bytes.get(..4) else {
        return false;
    };
    [&[0u8, 1, 0, 0][..], b"OTTO", b"true", b"ttcf"].contains(&magic)
}

/// Whether `bytes` is long enough and shaped like a font file.
fn is_face(bytes: &[u8]) -> bool {
    bytes.len() as u64 >= MIN_FACE_BYTES && is_font(bytes)
}

/// Atomically install the downloaded file `tmp` as `dest` once it looks like a
/// font. The transfer already sits in `dir`, so the rename is the only copy
/// needed; a rejected file is deleted so it cannot be read later.
fn install_face(dir: &Path, tmp: &Path, dest: &Path) -> Result<(), String> {
    let reject = |msg: String| {
        let _ = std::fs::remove_file(tmp);
        Err(msg)
    };
    let len = match std::fs::metadata(tmp) {
        Ok(meta) => meta.len(),
        Err(e) => return reject(format!("stat {}: {e}", tmp.display())),
    };
    if len < MIN_FACE_BYTES {
        return reject(format!("{}: not a font ({len} bytes)", dest.display()));
    }
    let mut header = [0u8; 4];
    if let Err(e) = std::fs::File::open(tmp).and_then(|mut file| file.read_exact(&mut header)) {
        return reject(format!("read {}: {e}", tmp.display()));
    }
    if !is_font(&header) {
        return reject(format!("{}: not a font", dest.display()));
    }
    if let Err(e) = std::fs::rename(tmp, dest) {
        return reject(format!("rename {}: {e}", dest.display()));
    }
    store::record_artifact(CacheKind::Font, FONT_VERSION, "", dir);
    Ok(())
}

/// Download one face with `curl`, verify its pinned hash, then install it.
fn download_face(
    url: &str,
    dir: &Path,
    name: &str,
    expected_sha256: &str,
    progress: &mut impl FnMut(u8),
) -> Result<(), String> {
    let dest = dir.join(name);
    let tmp = dir.join(format!("{name}.dl-{}", std::process::id()));
    if let Err(e) = crate::download::curl(url, &tmp, 120, MAX_FONT_BYTES, progress) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    crate::download::verify_sha256(&tmp, expected_sha256, name)?;
    install_face(dir, &tmp, &dest)
}

/// Read the Noto fallback faces found under `dirs` into `defs`, returning their
/// family names in load order. Missing or unreadable files are skipped.
fn add_fallbacks(defs: &mut egui::FontDefinitions, dirs: &[&str]) -> Vec<String> {
    let mut fallbacks = Vec::new();
    for file in FALLBACK_FILES {
        let Some(path) = dirs
            .iter()
            .map(|dir| Path::new(dir).join(file))
            .find(|path| path.is_file())
        else {
            continue;
        };
        let Ok(bytes) = std::fs::read(&path) else {
            continue;
        };
        let name = file.trim_end_matches(".ttc").trim_end_matches(".ttf");
        defs.font_data
            .insert(name.to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
        fallbacks.push(name.to_owned());
    }
    fallbacks
}

/// Build [`egui::FontDefinitions`] from already-read face bytes.
fn defs_from_faces(regular: Vec<u8>, bold: Option<Vec<u8>>) -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    defs.font_data.insert(
        REGULAR.to_owned(),
        Arc::new(egui::FontData::from_owned(regular)),
    );
    // List the Bold face as its own family so bold runs get a real bold
    // weight rather than the Regular face plus a darker colour.
    let faces = [REGULAR.to_owned()];
    // Registered even without the Bold file, so `bold_font` always resolves;
    // it then falls back to Regular.
    let mut bold_family = Vec::new();
    if let Some(b) = bold {
        defs.font_data
            .insert(BOLD.to_owned(), Arc::new(egui::FontData::from_owned(b)));
        bold_family.push(BOLD.to_owned());
    }
    // Script fallbacks (CJK, Arabic, Hebrew) sit after FiraCode so missing
    // glyphs resolve instead of rendering tofu; absent files keep egui's
    // defaults.
    let fallbacks = add_fallbacks(&mut defs, FALLBACK_DIRS);
    bold_family.push(REGULAR.to_owned());
    bold_family.extend(fallbacks.iter().cloned());
    bold_family.extend(
        defs.families[&egui::FontFamily::Proportional]
            .iter()
            .cloned(),
    );
    defs.families
        .insert(egui::FontFamily::Name(BOLD_FAMILY.into()), bold_family);

    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        let list = defs.families.entry(family).or_default();
        let defaults = std::mem::take(list);
        list.extend(faces.iter().cloned());
        list.extend(fallbacks.iter().cloned());
        list.extend(defaults);
    }
    defs
}

/// Build [`egui::FontDefinitions`] from the Regular (and, if present, Bold)
/// faces in `dir`. `FiraCode` becomes the primary for both `Proportional` and
/// `Monospace`; the built-in egui fonts stay as fallbacks. `None` when the
/// Regular face is missing or unreadable.
pub fn load_from_dir(dir: &Path) -> Option<egui::FontDefinitions> {
    let regular = read_face(&dir.join(face(REGULAR)))?;
    let bold = read_face(&dir.join(face(BOLD)));
    Some(defs_from_faces(regular, bold))
}

/// Read a face, rejecting short or non-font bytes: epaint panics on garbage,
/// and a corrupt cached file must fall through to the next source instead.
fn read_face(path: &Path) -> Option<Vec<u8>> {
    let bytes = std::fs::read(path).ok()?;
    is_face(&bytes).then_some(bytes)
}

/// Definitions that always bind the bold family, for the first run before a
/// `FiraCode` face exists: the bold family lists egui's default proportional
/// fonts, so a `**strong**` run renders instead of panicking. Script fallbacks
/// are added too, so CJK/Arabic/Hebrew stay readable while the font download
/// runs (or after it failed) on a system that has them.
pub fn placeholder_defs() -> egui::FontDefinitions {
    placeholder_defs_from(FALLBACK_DIRS)
}

fn placeholder_defs_from(dirs: &[&str]) -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    let fallbacks = add_fallbacks(&mut defs, dirs);
    let mut bold = defs.families[&egui::FontFamily::Proportional].clone();
    for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
        defs.families
            .entry(family)
            .or_default()
            .extend(fallbacks.iter().cloned());
    }
    bold.extend(fallbacks);
    defs.families
        .insert(egui::FontFamily::Name(BOLD_FAMILY.into()), bold);
    defs
}

/// Search order for a locally installed copy: `~/.fonts`,
/// `$XDG_DATA_HOME/fonts`, `~/.local/share/fonts`, `/usr/share/fonts/truetype`,
/// each followed by its immediate subdirectories — font installers such as
/// `getnf` drop the faces into a `FiraCode/` folder below them.
fn candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    let home = std::env::var_os("HOME");
    if let Some(h) = &home {
        dirs.push(PathBuf::from(h).join(".fonts"));
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        dirs.push(PathBuf::from(xdg).join("fonts"));
    }
    if let Some(h) = &home {
        dirs.push(PathBuf::from(h).join(".local/share/fonts"));
    }
    dirs.push(PathBuf::from("/usr/share/fonts/truetype"));
    let mut out = dirs.clone();
    for dir in &dirs {
        let mut subdirs: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir())
            .collect();
        subdirs.sort();
        out.extend(subdirs);
    }
    out
}

#[cfg(test)]
mod tests {
    mod fonts {
        use super::super::*;

        /// An environment variable override, restored on drop.
        struct EnvVar(&'static str, Option<std::ffi::OsString>);

        impl EnvVar {
            fn set(name: &'static str, value: impl AsRef<std::ffi::OsStr>) -> Self {
                let saved = std::env::var_os(name);
                std::env::set_var(name, value);
                Self(name, saved)
            }

            fn unset(name: &'static str) -> Self {
                let saved = std::env::var_os(name);
                std::env::remove_var(name);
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

        fn temp_dir(tag: &str) -> PathBuf {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let dir = std::env::temp_dir().join(format!(
                "jiaoren-fonts-{tag}-{}-{nanos}",
                std::process::id()
            ));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            dir
        }

        /// Bytes that satisfy [`is_face`] without being a real font: the font
        /// loader only wraps the bytes, it never parses them.
        fn fake_face() -> Vec<u8> {
            let mut bytes = vec![0u8, 1, 0, 0];
            bytes.resize(10_000, 0);
            bytes
        }

        /// A throwaway home directory with the named faces under `.fonts`.
        fn fake_home(tag: &str, faces: &[&str]) -> PathBuf {
            let home = temp_dir(tag);
            let fonts = home.join(".fonts");
            std::fs::create_dir_all(&fonts).unwrap();
            for name in faces {
                std::fs::write(fonts.join(face(name)), fake_face()).unwrap();
            }
            home
        }

        #[test]
        fn system_finds_the_regular_face_under_home_fonts() {
            let _guard = crate::testenv::ENV_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let home = fake_home("home", &[REGULAR]);
            let _home = EnvVar::set("HOME", &home);
            let _xdg = EnvVar::unset("XDG_DATA_HOME");
            let _override = EnvVar::unset(OVERRIDE_ENV);
            let defs = fallback().expect("synthetic face under $HOME/.fonts");
            assert_eq!(defs.families[&egui::FontFamily::Proportional][0], REGULAR);
            let _ = std::fs::remove_dir_all(&home);
        }

        #[test]
        fn version_line_reports_the_managed_cache() {
            let _guard = crate::testenv::ENV_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let root = temp_dir("version-cache");
            let dir = cache_dir(&root);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(face(REGULAR)), fake_face()).unwrap();
            let _override = EnvVar::unset(OVERRIDE_ENV);
            assert_eq!(version_line(&root), format!("{FONT_VERSION} (cache)"));
            let _ = std::fs::remove_dir_all(&root);
        }

        #[test]
        #[ignore = "needs the Noto CJK/Arabic faces in /usr/share/fonts"]
        fn fallbacks_cover_cjk_and_arabic() {
            let defs = fallback().expect("font installed");
            let proportional = &defs.families[&egui::FontFamily::Proportional];
            assert!(
                proportional.iter().any(|name| name.contains("CJK")),
                "CJK fallback missing: {proportional:?}"
            );
            assert!(
                proportional.iter().any(|name| name.contains("Arabic")),
                "Arabic fallback missing: {proportional:?}"
            );
        }

        #[test]
        #[ignore = "needs the Noto Sans Hebrew face in /usr/share/fonts"]
        fn fallbacks_cover_hebrew() {
            let defs = fallback().expect("font installed");
            // Hebrew must sit after the Latin face, or egui would render Latin
            // through Noto Sans Hebrew; position also proves it is a fallback
            // rather than a primary.
            let families = [
                egui::FontFamily::Proportional,
                egui::FontFamily::Monospace,
                egui::FontFamily::Name(BOLD_FAMILY.into()),
            ];
            for family in families {
                let names = &defs.families[&family];
                let hebrew = names
                    .iter()
                    .position(|name| name.contains("Hebrew"))
                    .unwrap_or_else(|| {
                        panic!("Hebrew fallback missing from {family:?}: {names:?}")
                    });
                let latin = names
                    .iter()
                    .position(|name| name.starts_with("FiraCode"))
                    .unwrap_or_else(|| panic!("Latin face missing from {family:?}: {names:?}"));
                assert!(
                    hebrew > latin,
                    "Hebrew fallback must follow the Latin face in {family:?}: {names:?}"
                );
            }
        }

        #[test]
        fn missing_files_return_none_instead_of_panicking() {
            assert!(load_from_dir(std::path::Path::new("/nonexistent/fonts")).is_none());
        }

        #[test]
        fn placeholder_defs_register_system_fallbacks() {
            let dir = temp_dir("placeholder-fallback");
            std::fs::write(dir.join("NotoSansCJK-Regular.ttc"), fake_face()).unwrap();
            let defs = placeholder_defs_from(&[dir.to_str().unwrap()]);
            for family in [
                egui::FontFamily::Proportional,
                egui::FontFamily::Monospace,
                egui::FontFamily::Name(BOLD_FAMILY.into()),
            ] {
                let names = &defs.families[&family];
                assert!(
                    names.iter().any(|name| name == "NotoSansCJK-Regular"),
                    "{family:?} lacks the CJK fallback: {names:?}"
                );
            }
            assert!(defs.font_data.contains_key("NotoSansCJK-Regular"));
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn placeholder_defs_pass_the_fallback_dirs_to_the_builder() {
            // Compute the fallback list straight from FALLBACK_DIRS, so a call
            // site that passes an empty list cannot satisfy the assertion: the
            // host gate is "this machine ships a fallback face", not "the two
            // results happen to match" (review F-05).
            let mut probe = egui::FontDefinitions::default();
            let expected = add_fallbacks(&mut probe, FALLBACK_DIRS);
            if expected.is_empty() {
                return;
            }
            let defs = placeholder_defs();
            for name in &expected {
                assert!(
                    defs.font_data.contains_key(name),
                    "{name} missing: placeholder_defs() must build from FALLBACK_DIRS"
                );
            }
        }

        #[test]
        fn bold_face_has_its_own_family_after_regular() {
            let _guard = crate::testenv::ENV_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let home = fake_home("bold", &[REGULAR, BOLD]);
            let _home = EnvVar::set("HOME", &home);
            let _xdg = EnvVar::unset("XDG_DATA_HOME");
            let _override = EnvVar::unset(OVERRIDE_ENV);
            let defs = fallback().expect("synthetic faces under $HOME/.fonts");
            let bold = &defs.families[&egui::FontFamily::Name(BOLD_FAMILY.into())];
            assert_eq!((bold[0].as_str(), bold[1].as_str()), (BOLD, REGULAR));
            let _ = std::fs::remove_dir_all(&home);
        }

        #[test]
        fn bold_font_selects_the_bold_family() {
            assert!(is_bold(&bold_font(14.0)));
            assert!(!is_bold(&egui::FontId::proportional(14.0)));
            assert!(!is_bold(&egui::FontId::monospace(14.0)));
        }

        #[test]
        fn cache_path_is_versioned() {
            assert_eq!(
                cache_dir(Path::new("/tmp/c")),
                Path::new("/tmp/c/fonts").join(FONT_VERSION)
            );
        }

        #[test]
        fn install_face_rejects_a_short_file() {
            let dir = temp_dir("face-short");
            let tmp = dir.join("face.dl");
            std::fs::write(&tmp, b"<html>nope</html>").unwrap();
            let dest = dir.join("face.ttf");
            assert!(install_face(&dir, &tmp, &dest).is_err());
            assert!(!dest.exists());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn install_face_rejects_a_non_font_header() {
            let dir = temp_dir("face-bad-header");
            let tmp = dir.join("face.dl");
            std::fs::write(&tmp, vec![0xffu8; 10_000]).unwrap();
            let dest = dir.join("face.ttf");
            assert!(install_face(&dir, &tmp, &dest).is_err());
            assert!(!dest.exists());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn install_face_moves_a_valid_face_into_place() {
            let _guard = crate::testenv::ENV_LOCK
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let dir = temp_dir("face-ok");
            // `install_face` records the artifact, so the store must be pointed
            // at a throwaway database: a test run never writes the real index.
            let data = temp_dir("face-ok-data");
            let _data_home = EnvVar::set("XDG_DATA_HOME", &data);
            let tmp = dir.join("face.dl");
            let bytes = fake_face();
            std::fs::write(&tmp, &bytes).unwrap();
            let dest = dir.join("face.ttf");
            install_face(&dir, &tmp, &dest).unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), bytes);
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::remove_dir_all(&data);
        }

        #[test]
        fn version_line_names_cache_system_and_default() {
            assert_eq!(version_line_with(Some(true), false, None), "3.4.0 (cache)");
            assert_eq!(
                version_line_with(None, true, None),
                "3.4.0 (system; may differ)"
            );
            assert_eq!(version_line_with(None, false, None), "none (egui default)");
            assert_eq!(
                version_line_with(None, false, Some(Path::new("/x/fonts"))),
                "3.4.0 (override: /x/fonts)"
            );
        }

        #[test]
        fn load_from_dir_rejects_a_corrupt_face() {
            let dir = temp_dir("bad");
            std::fs::write(dir.join(face(REGULAR)), b"<html>proxy error</html>").unwrap();
            assert!(load_from_dir(&dir).is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn prune_keeps_only_the_pinned_version() {
            let root = temp_dir("prune");
            let keep = cache_dir(&root);
            let old = root.join("fonts").join("3.3.0");
            std::fs::create_dir_all(&keep).unwrap();
            std::fs::create_dir_all(&old).unwrap();
            prune(&root);
            assert!(keep.is_dir());
            assert!(!old.exists());
            let _ = std::fs::remove_dir_all(&root);
        }
    }
}
