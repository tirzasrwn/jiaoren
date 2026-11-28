//! Locate, cache and install the FiraCode Nerd Font faces used by the window.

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

/// Where the pinned FiraCode faces live in the nerd-fonts repository.
fn font_base() -> String {
    format!("https://raw.githubusercontent.com/ryanoasis/nerd-fonts/v{FONT_VERSION}/patched-fonts/FiraCode")
}

/// Explicit font directory; skips the download entirely.
pub const OVERRIDE_ENV: &str = "JIAOREN_FONT_DIR";

const REGULAR: &str = "FiraCodeNerdFont-Regular";
const BOLD: &str = "FiraCodeNerdFont-Bold";

/// Family holding only the Bold face, so `**strong**` runs can ask for a real
/// bold weight. egui has no per-run weight flag: a face listed as a *fallback*
/// is only used for missing glyphs, so bold text needs its own family.
pub const BOLD_FAMILY: &str = "FiraCode Bold";

/// System fallbacks for scripts FiraCode lacks (CJK, Arabic, Hebrew); missing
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

/// Validate `bytes` and atomically move them to `dest` via a temp file.
fn store_face(dir: &Path, dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if bytes.len() < 10_000 || !is_font(bytes) {
        return Err("not a font".to_string());
    }
    let name = dest
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("bad font file name")?;
    let tmp = dir.join(format!("{name}.tmp-{}", std::process::id()));
    if let Err(e) = std::fs::write(&tmp, bytes) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("write {}: {e}", tmp.display()));
    }
    if let Err(e) = std::fs::rename(&tmp, dest) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("rename {}: {e}", dest.display()));
    }
    store::record_artifact(CacheKind::Font, FONT_VERSION, "", dir);
    Ok(())
}

/// Download one face with `curl`, verify its pinned hash, then atomically
/// install it.
fn download_face(
    url: &str,
    dir: &Path,
    name: &str,
    expected_sha256: &str,
    progress: &mut impl FnMut(u8),
) -> Result<(), String> {
    let dest = dir.join(name);
    let tmp = dir.join(format!("{name}.dl-{}", std::process::id()));
    if let Err(e) = crate::download::curl(url, &tmp, 120, MAX_FONT_BYTES, &mut |pct| progress(pct))
    {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    crate::download::verify_sha256(&tmp, expected_sha256, name)?;
    let read = std::fs::read(&tmp);
    let _ = std::fs::remove_file(&tmp);
    let bytes = read.map_err(|e| format!("read download: {e}"))?;
    store_face(dir, &dest, &bytes)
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
    let mut fallbacks: Vec<String> = Vec::new();
    for file in FALLBACK_FILES {
        let Some(path) = FALLBACK_DIRS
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
/// faces in `dir`. FiraCode becomes the primary for both `Proportional` and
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
    (bytes.len() >= 10_000 && is_font(&bytes)).then_some(bytes)
}

/// Definitions that always bind the bold family, for the first run before a
/// FiraCode face exists: the bold family lists egui's default proportional
/// fonts, so a `**strong**` run renders instead of panicking.
pub fn placeholder_defs() -> egui::FontDefinitions {
    let mut defs = egui::FontDefinitions::default();
    let fallback = defs.families[&egui::FontFamily::Proportional].clone();
    defs.families
        .insert(egui::FontFamily::Name(BOLD_FAMILY.into()), fallback);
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

        #[test]
        #[ignore = "needs local FiraCode Nerd Font + Noto CJK/Arabic installed"]
        fn finds_the_regular_face_on_this_machine() {
            let defs = fallback().expect("FiraCode Nerd Font is installed under ~/.fonts");
            assert!(defs.font_data.keys().any(|k| k.contains("FiraCode")));
            assert_eq!(
                defs.families[&egui::FontFamily::Proportional]
                    .first()
                    .unwrap(),
                "FiraCodeNerdFont-Regular"
            );
            assert_eq!(
                defs.families[&egui::FontFamily::Monospace].first().unwrap(),
                "FiraCodeNerdFont-Regular"
            );
        }

        #[test]
        #[ignore = "needs local FiraCode Nerd Font + Noto CJK/Arabic installed"]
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
        #[ignore = "needs local FiraCode Nerd Font + Noto Sans Hebrew installed"]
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
        #[ignore = "needs local FiraCode Nerd Font + Noto CJK/Arabic installed"]
        fn bold_face_has_its_own_family_after_regular() {
            let defs = fallback().expect("font installed");
            let mono = &defs.families[&egui::FontFamily::Monospace];
            assert_eq!(mono[0], "FiraCodeNerdFont-Regular");
            let bold = &defs.families[&egui::FontFamily::Name(BOLD_FAMILY.into())];
            assert_eq!(bold[0], "FiraCodeNerdFont-Bold");
            assert_eq!(bold[1], "FiraCodeNerdFont-Regular");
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
        fn store_face_rejects_short_or_non_font_bytes() {
            let dir = std::env::temp_dir().join(format!("jiaoren-face-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let dest = dir.join("face.ttf");
            assert!(store_face(&dir, &dest, b"<html>nope</html>").is_err());
            assert!(!dest.exists());
            let mut good = vec![0u8, 1, 0, 0];
            good.resize(10_000, 0);
            store_face(&dir, &dest, &good).unwrap();
            assert_eq!(std::fs::read(&dest).unwrap(), good);
            let _ = std::fs::remove_dir_all(&dir);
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
            let dir = std::env::temp_dir().join(format!("jiaoren-bad-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(face(REGULAR)), b"<html>proxy error</html>").unwrap();
            assert!(load_from_dir(&dir).is_none());
            let _ = std::fs::remove_dir_all(&dir);
        }

        #[test]
        fn prune_keeps_only_the_pinned_version() {
            let root = std::env::temp_dir().join(format!("jiaoren-prune-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&root);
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
