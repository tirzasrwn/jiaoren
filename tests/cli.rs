//! End-to-end checks for the non-GUI command line: help, version, keys,
//! clean-cache and usage errors. The viewer itself needs a window, so it is not
//! exercised here.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn jr(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jr"))
        .args(args)
        .output()
        .expect("run the jr binary")
}

/// Run `jr` with both cache homes redirected, so a test can never touch the
/// real `$XDG_CACHE_HOME/jiaoren` or the state database.
fn jr_isolated(args: &[&str], cache: &Path, data: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_jr"))
        .args(args)
        .env("XDG_CACHE_HOME", cache)
        .env("XDG_DATA_HOME", data)
        .output()
        .expect("run the jr binary")
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("jiaoren-cli-{tag}-{}-{nanos}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn help_prints_usage_and_exits_zero() {
    let out = jr(&["--help"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Usage: jr"), "unexpected help: {text}");
}

#[test]
fn version_lists_mermaid_and_chromium() {
    let out = jr(&["--version"]);
    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains(&format!("jiaoren {}", env!("CARGO_PKG_VERSION"))));
    assert!(text.contains("mermaid "));
    assert!(text.contains("chromium "));
}

#[test]
fn keys_prints_the_shortcut_list() {
    let out = jr(&["--keys"]);
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("gg / G"));
}

#[test]
fn help_and_keys_stay_in_sync() {
    let help = String::from_utf8_lossy(&jr(&["--help"]).stdout).into_owned();
    let keys = String::from_utf8_lossy(&jr(&["--keys"]).stdout).into_owned();
    assert!(
        help.contains("--keys") && keys.lines().count() >= 20,
        "help must advertise --keys and --keys must list the shortcuts\nhelp: {help}"
    );
}

#[test]
fn missing_file_exits_with_status_two() {
    let out = jr(&["/nonexistent/definitely-not-a-document.md"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!out.stderr.is_empty());
}

#[test]
fn unknown_flag_exits_with_status_two() {
    let out = jr(&["--no-such-flag"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn no_arguments_exits_with_status_two() {
    let out = jr(&[]);
    assert_eq!(out.status.code(), Some(2));
    assert!(!out.stdout.is_empty() || !out.stderr.is_empty());
}

#[test]
fn all_without_clean_cache_exits_with_status_two() {
    let out = jr(&["--all"]);
    assert_eq!(out.status.code(), Some(2));
}

#[test]
fn directory_argument_exits_with_status_two() {
    let dir = temp_dir("dir-arg");
    let out = jr(&[dir.to_str().unwrap()]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("not a regular file"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dash_is_read_as_a_path() {
    let out = jr(&["-"]);
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("cannot read -"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn clean_cache_removes_cached_diagrams() {
    let cache = temp_dir("clean-cache");
    let data = temp_dir("clean-data");
    let root = cache.join("jiaoren");
    std::fs::create_dir_all(&root).unwrap();
    let svg = root.join("rendered.svg");
    std::fs::write(&svg, b"<svg></svg>").unwrap();

    let out = jr_isolated(&["--clean-cache"], &cache, &data);

    assert!(out.status.success());
    assert!(!svg.exists(), "cached diagram must be deleted");
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("removed"),
        "unexpected stdout: {}",
        String::from_utf8_lossy(&out.stdout)
    );
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&data);
}

#[test]
fn dash_dash_ends_options_for_a_dash_leading_path() {
    let out = jr(&["--", "-missing.md"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("cannot read -missing.md"),
        "unexpected stderr: {err}"
    );
    assert!(
        !err.contains("usage:"),
        "`--` must not be a usage error: {err}"
    );
}

#[test]
fn dash_dash_lets_a_file_named_like_a_flag_open() {
    let out = jr(&["--", "--help"]);
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(
        err.contains("cannot read --help"),
        "unexpected stderr: {err}"
    );
    assert!(
        !err.contains("Usage: jr"),
        "`--help` after `--` is a path: {err}"
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_flag_is_a_usage_error() {
    use std::os::unix::ffi::OsStringExt;
    let flag = std::ffi::OsString::from_vec(b"--bad-\xff".to_vec());
    let out = Command::new(env!("CARGO_BIN_EXE_jr"))
        .arg(flag)
        .output()
        .expect("run the jr binary");
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("usage:"),
        "unexpected stderr: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[cfg(unix)]
#[test]
fn non_utf8_path_exits_with_status_two_instead_of_panicking() {
    use std::os::unix::ffi::OsStringExt;
    let path = std::ffi::OsString::from_vec(b"missing-\xff.md".to_vec());
    let out = Command::new(env!("CARGO_BIN_EXE_jr"))
        .arg(path)
        .output()
        .expect("run the jr binary");
    assert_eq!(out.status.code(), Some(2));
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.is_empty(), "a path error must be reported");
    assert!(!err.contains("panicked"), "unexpected panic: {err}");
}

#[cfg(unix)]
#[test]
fn version_reports_the_browser_that_would_run() {
    use std::os::unix::fs::PermissionsExt;
    let home = temp_dir("version-browser");
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let chrome = bin.join("chromium");
    std::fs::write(&chrome, "#!/bin/sh\nexit 0\n").unwrap();
    std::fs::set_permissions(&chrome, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cache = temp_dir("version-browser-cache");
    let data = temp_dir("version-browser-data");

    let out = Command::new(env!("CARGO_BIN_EXE_jr"))
        .arg("--version")
        .env("PATH", &bin)
        .env_remove("JIAOREN_CHROMIUM")
        .env("XDG_CACHE_HOME", &cache)
        .env("XDG_DATA_HOME", &data)
        .env("HOME", &home)
        .output()
        .expect("run the jr binary");

    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("system:"),
        "browser source not reported: {text}"
    );
    assert!(
        text.contains(chrome.to_str().unwrap()),
        "resolved browser path missing: {text}"
    );
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&cache);
    let _ = std::fs::remove_dir_all(&data);
}

#[cfg(unix)]
#[test]
fn version_does_not_claim_an_unusable_override() {
    let home = temp_dir("version-bad-override");
    let cache = temp_dir("version-bad-override-cache");
    let out = Command::new(env!("CARGO_BIN_EXE_jr"))
        .arg("--version")
        .env("PATH", "")
        .env("JIAOREN_CHROMIUM", "/nonexistent/chrome")
        .env("XDG_CACHE_HOME", &cache)
        .env("HOME", &home)
        .output()
        .expect("run the jr binary");

    assert!(out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(
        text.contains("not found"),
        "unusable override was echoed: {text}"
    );
    assert!(
        !text.contains("override:"),
        "unusable override was echoed: {text}"
    );
    let _ = std::fs::remove_dir_all(&home);
    let _ = std::fs::remove_dir_all(&cache);
}
