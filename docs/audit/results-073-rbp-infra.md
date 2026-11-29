# RBP audit — infrastructure and build config (jiaoren 0.7.3)

Scope: `src/store.rs`, `src/prefs.rs`, `src/download.rs`, `src/fonts.rs`,
`src/theme.rs`, `src/main.rs`, `tests/cli.rs`, `Cargo.toml`, `Cargo.lock`,
`rustfmt.toml`, `AGENTS.md`, plus their `#[cfg(test)]` modules.
Base commit `7e03751`. Read-only audit; no file in the repo was changed.

Evidence gathered: `cargo fmt --check` (clean), `cargo clippy --all-targets --
-D warnings` (clean, rc 0), and a diagnostic run with `-W clippy::pedantic -W
clippy::nursery` (1184 JSON messages crate-wide; 42 diagnostics inside the
seven audited files).

## 1. Verdict

These modules are in good shape: **chapter 4 (errors) is the strongest** — zero
`unwrap`/`expect` outside tests, `let … else` and `?` used consistently, every
error string names the path and the underlying `io::Error`, and the "best
effort, never panic" contract is written down and honoured. **Chapter 5 (tests)
is the weakest**: the only executable-level contract has 5 tests with no
`--clean-cache`, no-args, directory, or `--all`-alone case, four of the eleven
font tests are `#[ignore]`d so the local gate never runs the code that picks
which font the window uses, and several unit tests assert four behaviours at
once. The highest-leverage fix is not in the code at all — it is the local gate
(chapter 2): `AGENTS.md` omits `--locked` and the crate does not enable
`redundant_clone`, which is the skill's flagship lint and which still finds six
real clones in this tree today (none in these seven files).

## 2. Findings

| ID | severity | chapter | file:line | what | why it matters | fix direction | effort |
| --- | --- | --- | --- | --- | --- | --- | --- |
| RB-I-01 | Medium | ch2 §2.2, §2.3 | `AGENTS.md:5-6`, `Cargo.toml:35-37` | Local gate is `cargo clippy --all-targets -- -D warnings`; no `--locked`, and only `clippy::all` + `perf` are enabled, so `redundant_clone` and `needless_collect` (both `nursery`) never run. | `-W clippy::nursery` finds 6 `redundant_clone` in this tree right now (`src/app/heading.rs:42`, `src/app/image.rs:1285`, `src/app/mod.rs:897`, `src/app/mod.rs:914`, `src/justify.rs:808`) that the documented gate cannot see; none are in the audited files, so enabling it costs this scope nothing. A stale `Cargo.lock` also passes the gate even though AGENTS.md pins versions for release. | Add `redundant_clone = { level = "deny", priority = 9 }` and `needless_collect = { level = "deny", priority = 8 }` to `[lints.clippy]`; change the gate line to `cargo clippy --all-targets --locked -- -D warnings`. `--all-features` is a no-op here (no `[features]` table), so leave it out. | S |
| RB-I-02 | Low | ch2 §2.2, §2.4 | whole crate | Enabling `clippy::pedantic` as a group floods: ~350 diagnostics crate-wide. Inside these files the breakdown is 11 `missing_const_for_fn`, 10 `doc_markdown`, 9 `redundant_pub_crate`, 4 `cast_possible_truncation`, plus casts and `option_if_let_else`. | Whole-group enable would need dozens of `#[expect]`s, which is exactly the "silence it" failure mode §2.4 warns about. But a curated handful is cheap and catches real things. | Deny/enable only: `case_sensitive_file_extension_comparisons` (RB-I-03), `doc_markdown` (10 free doc fixes, all in `fonts.rs`), `option_if_let_else` (`main.rs:92`, `main.rs:146`), `redundant_closure_for_method_calls` (`main.rs:221`), `assert_is_empty` (`prefs.rs:332`, `tests/cli.rs:42`), `must_use_candidate` (`main.rs:89`), `missing_errors_doc` (`main.rs:109`). Skip `cast_*` and `missing_const_for_fn` for this binary. | S |
| RB-I-03 | Low | ch2 §2.3 | `src/store.rs:240` | `rebuild_cache_index_at` matches `name.ends_with(".svg")`, a case-sensitive extension test (`clippy::case_sensitive_file_extension_comparisons`). | A cached `diagram.SVG` never enters the index after a rebuild, so cache accounting (`bytes`) under-reports what `--clean-cache` will delete. Small, but it is a real divergence between the index and the directory. | `Path::new(&name).extension().is_some_and(|e| e.eq_ignore_ascii_case("svg"))`. | S |
| RB-I-04 | Medium | ch4 §4.3, §4.5 | `src/store.rs:83-97`, `src/store.rs:258` | `open_at` maps every `create_dir_all` failure to `rusqlite::Error::InvalidPath(path)`, discarding the `io::Error`, and `save_state` reduces everything to `bool`. | A read-only or full `$XDG_DATA_HOME` reports "invalid path" (wrong diagnosis, cause dropped) and, because every public wrapper is `let _ =`/`.ok()`, the user is never told that prefs and the cache index are permanently dead. The one diagnostic the program could print is unreachable. | Small `thiserror` enum in `store` (`CreateDir { path, source }`, `Sqlite(#[from] rusqlite::Error)`), keep the best-effort wrappers, return `Result<(), StoreError>` from the `_at` layer and print the first failure once (`eprintln!`) instead of dropping it. `thiserror` is already a dependency (`src/doc.rs:12`). | M |
| RB-I-05 | Low | ch4 §4.1, §4.3 | `src/download.rs:45-60`, `src/download.rs:64-75`, `src/download.rs:211-226` | `verify_sha256` and `reject_oversized` report "download deleted" / "deleted" while deleting with `let _ = std::fs::remove_file(path)`; `curl` drops the same failures silently. | On a read-only or full cache dir the message asserts a state that is false and the rejected artifact survives on disk (a stale `*.dl-<pid>` is never reaped by `fonts::prune`, which only walks version dirs). Message accuracy is the whole contract of these functions. | Fold the removal result into the message: only claim deletion when `remove_file` succeeded, otherwise append `could not delete {path}: {e}`. Same for the three `curl` error paths. | S |
| RB-I-06 | Low | ch3 §3.2, ch1 §1.1 | `src/fonts.rs:212-232`, `src/fonts.rs:236-255` | `download_face` reads the verified temp file into a `Vec` (~2.5 MB), then `store_face` writes those bytes to a *second* temp file and renames that. | Every font install copies each face twice and touches four extra paths, although the downloaded file is already in `dir` and already hash-verified. The extra copy buys nothing because the rename target is already atomic on the same filesystem. | Split `store_face` into `validate_face(&[u8]) -> Result<(), String>` and `install(tmp, dest)`; in `download_face` verify, validate the header, then `fs::rename(tmp, dest)` directly. Keeps the atomic install, removes the second copy. | M |
| RB-I-07 | Low | ch1 §1.1, ch3 §3.2 | `src/prefs.rs:158-165`, `src/prefs.rs:100-108` | `prefs::save` clones the position list twice per save: `positions.to_vec()` when building `Prefs`, then `State::from(&prefs)` clones `prefs.positions` again. | A zoom key-repeat burst saves twice-copied `Vec<(PathBuf, f32)>` for no benefit; one copy is inherent (State owns its data), two is not. | Build `State` directly in `save` (`clamp_zoom(zoom)`, `theme.as_str().to_owned()`, `positions.to_vec()`) and skip the `Prefs` intermediate. | S |
| RB-I-08 | Low | ch8 §8.4 (doc vs code), ch1 §1.3 | `src/download.rs:147-150`, `src/download.rs:200-217` | `curl`'s doc promises a callback "on each new whole percentage", but the channel is drained before `progress_handle.join()`; a percentage the reader thread sends while exiting is never read. | The final sample can be lost. `fonts::download_cached` hides this by calling `progress(100)` itself; the mermaid and chromium callers do not, so their bar can stop at 99%. Either the doc or the code is wrong — §8.4 says verify, do not trust. | Drain `pct_rx` once more after `progress_handle.join()` (join guarantees no further sends). | S |
| RB-I-09 | Medium | ch5 §5.1, §5.3 | `tests/cli.rs:1-49` | Five integration tests, all happy-path plus two usage errors. Missing: `--clean-cache` (prints count, exit 0), `--all` without `--clean-cache` (exit 2), no arguments (exit 2), a directory argument (exit 2), `--keys` versus the `Keys:` line in `HELP`, and `-` being accepted as a path (`main.rs:137`) with no documented meaning. | These are the only contracts a user or script can rely on; the parser has 14 unit tests but the *behaviour* (exit code, which stream, what text) is checked for two cases out of eight. | Add the six cases. `--clean-cache` is safe to test if the test sets **both** `XDG_CACHE_HOME` and `XDG_DATA_HOME` to a temp dir — `mermaid::cache_root()` honours `XDG_CACHE_HOME` (`src/mermaid.rs:704-709`) but `clean_cache` also calls `store::clear_artifacts`, which resolves the DB from `XDG_DATA_HOME`. A directory argument already fails with exit 2 through `read_doc`'s non-regular-file check (`src/doc.rs:54-59`), so it is a test-only change. | S |
| RB-I-10 | Low | ch5 §5.1 | `src/main.rs:237-248`, `src/main.rs:284-289`, `src/main.rs:251-257`, `src/store.rs:407-435`, `src/fonts.rs:474-487`, `src/prefs.rs:267-281` | Tests that assert several behaviours at once: `clean_cache_flag_parses_with_optional_all` (2 parses + 2 error paths), `keys_flag_returns_keys_and_takes_nothing_else` (parse + two content asserts, the second one near-tautological: any line starting with `q` passes), `version_text_names_mermaid_and_chromium` (4 asserts), `artifacts_upsert_forget_and_clear` (upsert, insert, forget, clear), `store_face_rejects_short_or_non_font_bytes` (reject + accept), `state_conversion_clamps_zoom_and_drops_unknown_theme` (clamp + unknown token + NaN). | §5.1: a failing multi-behaviour test does not tell you which behaviour broke, and a regression in one branch is masked by the others passing earlier. | Split each per behaviour; keep the shared `temp_db`/`temp_dir`/`a()` setup helpers. | S |
| RB-I-11 | Low | ch5 §5.1 | `src/main.rs:296-299` | `help_wins_over_missing_file` is byte-identical to `long_help_returns_help` (`src/main.rs:268-271`): same input `["--help"]`, same assertion. | It claims to test a precedence rule it does not arrange; the real case is already covered by `help_wins_over_other_args`. A green test that cannot fail is worse than no test. | Delete it, or give it the arrangement it names (e.g. `["--help", "/nonexistent/x.md"]` if that is a supported combination and `parse_args` precedence is meant to accept it). | S |
| RB-I-12 | Medium | ch5 §5.3 | `src/fonts.rs:375-527` (`#[ignore]` at 381, 398, 413, 449) | Four of eleven font tests are `#[ignore = "needs local FiraCode Nerd Font …"]`, and they are the only coverage of `fallback()`, `system()`, `candidate_dirs()`, the CJK/Arabic/Hebrew fallback ordering and the bold-family ordering. | The local gate — the only gate this repo has — never executes the code that decides which font the window renders with. A regression in `candidate_dirs()` or in fallback ordering ships green. | `candidate_dirs()` is env-driven (`HOME`, `XDG_DATA_HOME`); point both at a temp tree containing a synthetic face (the tests already fabricate a 10 KB `\0\1\0\0` face in `store_face_rejects_short_or_non_font_bytes`) and reuse the `Mutex`-guarded `EnvVar` pattern from `src/download.rs:420-439`. Keep the machine-dependent variants as extra, non-gating tests. | M |
| RB-I-13 | Low | ch8 §8.5, ch1 §1.6 | `src/theme.rs:170-183` | `mermaid_vars` is one `format!` with 24 positional placeholders and 24 positional `Rgb` arguments; only 3 of the 24 keys are asserted (`base`, `text`, `sequenceNumberColor`). | A transposed pair silently mis-colours a diagram role and no test can see it; the call is unreadable without counting arguments against the format string. | Build from `[(&str, Rgb); 24]` and `map(|(k, v)| format!("\"{k}\":\"{}\"", v.to_hex())).join(",")`; then a test can assert every key maps to the palette role it names. | M |
| RB-I-14 | Low | ch8 §8.7, §8.9 | `src/fonts.rs:1`, `:25`, `:41`, `:316`, `:333`; `src/store.rs:14-28` | Five `clippy::doc_markdown` sites in `fonts.rs` (`fc-list`, `mermaid`, `egui`, … missing backticks); `State.zoom`, `State.theme` and all four `CacheKind` variants have no `///` while sibling fields do. | Doc rot is cheap to fix and `doc_markdown` is precise here (10 hits, all real). Missing field docs on the type that encodes the persisted format make the schema harder to review. | Backticks at the five sites; one line each on `zoom`, `theme` and the four `CacheKind` variants. | S |
| RB-I-15 | Medium | ch5 §5.3, ch7 §7.5 (avoid) | `src/store.rs:70-109` | `db_path()` is `#[cfg(not(test))]` and `open()` is `#[cfg(test)] fn open() -> Option<Connection> { None }`, so `load_state`, `save_state`, `record_artifact`, `forget_artifact`, `clear_artifacts` and `rebuild_cache_index` are **never executed by any test** — only the `*_at` layer is. | The guarantee "public calls must never touch the developer's real state while `cargo test` runs" is enforced structurally instead of behaviourally, and it costs the public surface its entire coverage. `db_path()` already honours `XDG_DATA_HOME`, so the real path is testable the same way `JIAOREN_CURL` is. | Drop both `#[cfg]`s; in tests set `XDG_DATA_HOME` to a temp dir under the existing `Mutex`-guarded env pattern (`src/download.rs:420-439`) and point `HOME` away as the fallback. One test then covers `save_state` → `load_state` end to end through the public API. | M |
| RB-I-16 | Low | ch8 §8.4 | `src/prefs.rs:221-225` | Migration appends the legacy `last_path` entry with `positions.push(entry)`, but `Prefs.positions` documents "most recent first" and `app` treats index 0 as the current document (`src/app/mod.rs:1109-1111` truncates the tail). | After migration the most recently read document sits last, so on a legacy file with ≥ `MAX_POSITIONS` entries it is the first to be dropped by `truncate`, and any order-dependent UI ranks it last. The doc comment and the code disagree. | `positions.insert(0, entry)` (the duplicate check just above is order-independent and still correct). | S |

Counts: 16 findings — 0 critical, 0 high, 5 medium (RB-I-01, 04, 09, 12, 15), 11 low.

## 3. Deliberate, leave alone

- **`String` / `bool` errors in `store`, `prefs`, `download`, `fonts`** — the binary boundary formats them for `eprintln!` and tests assert on the text, which ch4 §4.6 explicitly endorses. The only gap worth closing is RB-I-04's dropped `io` cause; a full `thiserror` hierarchy across these four modules is not worth it for a binary.
- **One SQLite connection per call, no `Mutex`/`OnceLock` handle** — the write happens once per 500 ms debounce burst or once per finished Chromium render; the open + `PRAGMA journal_mode` cost is noise against a multi-second render, and per-call connections are the concurrency-safe choice for several `jr` instances on one WAL database (documented at `src/store.rs:3-5`). Revisit only if a profile says otherwise (ch3: do not guess).
- **Bundled SQLite (`rusqlite` feature `bundled`)** — a native binary must not depend on the host's libsqlite3; that is the correct trade-off and the reason the schema is applied in-process.
- **No CI** — by design per `AGENTS.md`; the local gate is the contract, which is why RB-I-01 and RB-I-12 matter more here than in a CI repo.
- **`rustfmt.toml` with only `edition` + `reorder_imports`** — `group_imports` and `imports_granularity` from ch1 §1.7 are nightly-only options; adding them would break `cargo fmt --check` on the stable toolchain the gate uses. Leave it.
- **`anyhow` in `main` only, `thiserror` in `doc`/`mermaid`** — exactly ch4 §4.3/§4.4; no dependency is unused. `Cargo.lock` is checked in and only `rusqlite`-bundled affects the build.
- **64 KB stack buffers in `download.rs:30` and `:179`** (`clippy::large_stack_arrays`) — 64 KB on an 8 MB main-thread / 2 MB worker stack is 3% at worst, they are reused across the whole transfer, and the alternative (a heap allocation per download) is not better.
- **`unsafe`** — there is none in any of the seven audited files (the crate's `libc` sites are all in `src/mermaid.rs`). Nothing to justify.
- **Type state (ch7)** — `SaveDebounce` is a single `Option<Instant>` with correct, tested semantics; `prefs` migration and `download` are linear functions. Encoding either as type states would add `PhantomData` for no prevented bug (§7.5 "avoid when trivial").
- **Static dispatch (ch6)** — `&mut impl FnMut(u8)` in `download::curl` and the `FontMsg` enum are the right shapes; no `dyn` for its own sake, no premature boxing.
- **`#[expect]` hygiene** — zero `#[allow]` in `src/` and `tests/`; the two `#[expect]`s (`src/theme.rs:27-30`, `src/app/mod.rs:799`) both carry a `reason`. This is already what ch2 §2.4 asks for.

## 4. Top 5 if you only do five

1. **RB-I-01** — add `--locked` to the gate and deny `redundant_clone` + `needless_collect`; six real clones are invisible today and it is a three-line change.
2. **RB-I-15** — drop the `#[cfg(not(test))]` / `#[cfg(test)] → None` pair in `store.rs` and test the public store API through `XDG_DATA_HOME`; six public functions currently have zero coverage.
3. **RB-I-09** — six missing CLI cases, including a `--clean-cache` test that sets both `XDG_CACHE_HOME` and `XDG_DATA_HOME`.
4. **RB-I-12** — de-`#[ignore]` the font-source selection path with a temp `HOME`/`XDG_DATA_HOME` and a synthetic face, so the only gate in this repo exercises it.
5. **RB-I-04** — keep the `io` cause in `store::open_at` and surface the first failure once; a dead preferences database is currently indistinguishable from "nothing saved yet".

## 5. Addendum — fix round (commit `66e6e2c`)

Branch `orch/rbp-infra`, commit `hro(rbp-infra): fix rust-best-practices
findings`. Nine files touched, all inside the agreed scope: `Cargo.toml`,
`AGENTS.md`, `src/store.rs`, `src/prefs.rs`, `src/download.rs`, `src/fonts.rs`,
`src/theme.rs`, `src/main.rs`, `tests/cli.rs`. No `Cargo.lock` change, no
version bump (no release requested).

### Per-ID outcome

| ID | outcome | what landed |
| --- | --- | --- |
| RB-I-01 | done, with a known-red worktree gate | `[lints.clippy]` now also denies `redundant_clone` and `needless_collect`; `AGENTS.md` gate line is `cargo clippy --all-targets --locked -- -D warnings`. The five `redundant_clone` hits are all in sibling-owned files (see leftovers), so this branch alone does not compile until those land. |
| RB-I-02 | done in code, 2 of 7 lints enabled | Enabled `missing_errors_doc` and `must_use_candidate` (zero remainder crate-wide). All seven curated lints were fixed in the audited files: `FiraCode`/`fc-list`/`nerd-fonts` backticks in `fonts.rs`, `map_or_else` + `let … else` + `starts_with('q')` in `main.rs`, `PoisonError::into_inner` in `download.rs` tests, case-insensitive `.svg` in `store.rs`. The other five lints stay off because they fire in files this worker must not edit (occurrences listed in leftovers). |
| RB-I-03 | done | `Path::extension().eq_ignore_ascii_case("svg")`; test `index_rebuild_accepts_an_uppercase_svg_extension`. |
| RB-I-04 | done | `StoreError` (`thiserror`) with `CreateDir { path, source }` and `Sqlite(#[from])`; `open_at` returns it instead of `rusqlite::Error::InvalidPath`, keeping the `io` cause. New `report()` prints the first failure once (`OnceLock`) and all six public wrappers use it instead of `let _ =`/`.ok()`. |
| RB-I-05 | done | `delete_note()` returns "download deleted" only when the unlink succeeded, else `could not delete {path}: {e}`; used by `verify_sha256` (mismatch and unreadable file), `reject_oversized` and both `curl` error paths. |
| RB-I-06 | done | `store_face` replaced by `install_face` (stat, 4-byte header read, rename); the 2.5 MB read + second temp write are gone. `read_face` shares `is_face`. |
| RB-I-07 | done | `prefs::save` builds `State` directly; one `positions.to_vec()` instead of two clones. |
| RB-I-08 | done | Channel drained again after `progress_handle.join()` on both the success and failure paths. |
| RB-I-09 | done | `tests/cli.rs` 5 → 11 tests: `clean_cache_removes_cached_diagrams` (with `XDG_CACHE_HOME` **and** `XDG_DATA_HOME` redirected), `all_without_clean_cache_exits_with_status_two`, `no_arguments_exits_with_status_two`, `directory_argument_exits_with_status_two`, `dash_is_read_as_a_path`, `help_and_keys_stay_in_sync`. |
| RB-I-10 | done | Split: main clean-cache (1 → 4), `version_text` (2 → 5), keys (1 → 4); store artifacts (1 → 4); fonts `store_face` (1 → 3 `install_face_*`); prefs zoom/theme/NaN (1 → 3). |
| RB-I-11 | done | Duplicate `help_wins_over_missing_file` deleted; `help_wins_over_other_args` keeps the real precedence case. |
| RB-I-12 | done for everything that can be hermetic | `system_finds_the_regular_face_under_home_fonts`, `bold_face_has_its_own_family_after_regular` and `version_line_reports_the_managed_cache` run under a temp `HOME`/`XDG_DATA_HOME` with synthetic 10 KB faces and an env lock; they are no longer `#[ignore]`d. Only the two `/usr/share/fonts` fallback checks stay ignored (see leftovers). |
| RB-I-13 | done | `mermaid_vars` builds from `[(&str, Rgb); 25]` + `join(",")`, output byte-identical (the existing contrast test still passes); new `mermaid_variables_map_every_key_to_its_palette_role` asserts all 25 key→role pairs. |
| RB-I-14 | done | Five `doc_markdown` fixes in `fonts.rs`; `State.zoom`, `State.theme` and all four `CacheKind` variants documented. |
| RB-I-15 | done, guard kept at runtime | `db_path()` and `open()` are no longer `#[cfg]`-gated; the "never touch the developer's state under `cargo test`" property is now an opt-in (`cfg!(test)` plus `XDG_DATA_HOME` unset → `None`) instead of a dead test stub, because removing it outright would let the existing fonts/mermaid unit tests write the real database. Seven new tests cover all six public functions; assertions filter rows by path so a concurrent test writing through the same process env cannot skew a count. |
| RB-I-16 | done | `positions.insert(0, entry)` for the legacy single-document keys; test `legacy_single_document_keys_become_the_most_recent_position`. |

### Tests added

- `src/store.rs`: `upserting_the_same_path_refreshes_its_row`,
  `recording_a_second_path_adds_a_row`, `forgetting_a_path_drops_only_that_row`,
  `clearing_a_kind_drops_only_that_kind`,
  `index_rebuild_accepts_an_uppercase_svg_extension`,
  `public_state_round_trips_through_xdg_data_home`,
  `public_save_state_is_a_no_op_without_xdg_data_home`,
  `public_load_state_is_none_without_xdg_data_home`,
  `public_record_artifact_indexes_a_file`,
  `public_forget_artifact_drops_the_row`,
  `public_clear_artifacts_drops_the_listed_kinds`,
  `public_rebuild_cache_index_mirrors_the_cache_root`.
- `src/download.rs`: `delete_note_reports_a_successful_removal`,
  `delete_note_names_a_failed_removal`,
  `curl_reports_the_last_percentage_after_the_body_ends` (fake curl closes
  stdout, sleeps 200 ms, then prints `100`, so the pre-fix code drops the
  sample deterministically).
- `src/fonts.rs`: `system_finds_the_regular_face_under_home_fonts`,
  `version_line_reports_the_managed_cache`, `install_face_rejects_a_short_file`,
  `install_face_rejects_a_non_font_header`,
  `install_face_moves_a_valid_face_into_place`; two ignored tests kept with
  sharpened reasons.
- `src/prefs.rs`: `legacy_single_document_keys_become_the_most_recent_position`,
  `state_conversion_clamps_an_out_of_range_zoom`,
  `state_conversion_drops_an_unknown_theme`,
  `state_conversion_replaces_a_non_finite_zoom_with_one`.
- `src/theme.rs`: `mermaid_variables_map_every_key_to_its_palette_role`.
- `src/main.rs`: four clean-cache tests, five `version_text` tests, four keys
  tests; duplicated test removed.
- `tests/cli.rs`: six new end-to-end cases (11 total).

Suite: 631 unit tests + 11 integration tests pass, 4 ignored (the two
`/usr/share/fonts` font fallback checks plus two pre-existing ignores elsewhere).

### Gate output

Worktree (this branch, before the sibling fixes land):

```
$ cargo fmt --check                     # rc 0
$ cargo clippy --all-targets --locked -- -D warnings
error: redundant clone  --> src/app/heading.rs:42:55
error: redundant clone  --> src/app/image.rs:1285:35
error: redundant clone  --> src/app/mod.rs:897:55
error: redundant clone  --> src/app/mod.rs:914:42
error: redundant clone  --> src/justify.rs:808:34
error: could not compile `jiaoren` (bin "jr" test) due to 5 previous errors   # rc 101
```

Proof that the configuration is green once those five lines move: a copy of the
working tree at `/tmp/opencode/audit073/verify` with **only** the five
mechanical one-liners applied (one line each, same files) gives

```
$ cargo fmt --check                                              # rc 0
$ cargo clippy --all-targets --locked -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.48s   # rc 0
$ cargo test
running 635 tests
test result: ok. 631 passed; 0 failed; 4 ignored
running 11 tests
test result: ok. 11 passed; 0 failed; 0 ignored                        # rc 0
```

and the branch itself passes its own suite with lints capped
(`RUSTFLAGS=--cap-lints=warn cargo test`): `642 passed, 4 ignored, 0 failed`,
with the only warnings being the same five `redundant_clone` hits.

### Leftovers

1. **Five `redundant_clone` sites, all sibling-owned**, keep the gate red on
   this branch until their commits land: `src/app/heading.rs:42`
   (`body.family.clone()`), `src/app/image.rs:1285` (`old.clone()` in a test),
   `src/app/mod.rs:897` (`e.to_string()`), `src/app/mod.rs:914`
   (`renderer.cache_dir.clone()`), `src/justify.rs:808`
   (`mono_style.family.clone()`). Each is a one-token removal and was verified
   in the scratch copy above. Nothing in the audited files triggers the lint.
2. **Five curated pedantic lints are still off** because enabling them fails in
   files this worker must not edit. Fix these and the lints can be added as-is:
   - `case_sensitive_file_extension_comparisons`: `src/mermaid.rs:205`,
     `:273`.
   - `doc_markdown`: `src/app/image.rs:31`, `src/doc.rs:690`, `:702`, `:1468`,
     `:1481`, `:1909`, `:2019`, `src/justify.rs:428`, `:877`, `:1106`,
     `src/mermaid.rs:310`.
   - `option_if_let_else`: `src/app/code.rs:221`, `src/app/diagram.rs:46`,
     `:458`, `:625`, `src/app/selection.rs:95`, `src/app/table.rs:318`,
     `src/app/mod.rs:454`, `:970`, `:1287`, `src/doc.rs:587`, `:2025`,
     `src/justify.rs:329`, `src/mermaid.rs:1140`.
   - `redundant_closure_for_method_calls`: `src/app/table.rs:798`, `:801`,
     `src/app/mod.rs:2972`, `src/mermaid.rs:676`, `:1260`.
   - `assert_is_empty`: `src/app/geometry.rs:604`, `src/app/searchui.rs:646`,
     `:678`, `src/app/toc.rs:481`, `:571`, `src/app/mod.rs:2377`, `:2381`,
     `:2450`, `:2492`, `:2493`, `src/search.rs:243`, `:303`, `:336`, `:391`,
     `:410`.
3. **Two `#[ignore]`d font tests remain** (`fallbacks_cover_cjk_and_arabic`,
   `fallbacks_cover_hebrew`): they assert against the Noto faces in
   `/usr/share/fonts`, and `FALLBACK_DIRS` is a hard-coded absolute list, so
   making them hermetic would need a production change (an env-driven fallback
   dir) that this audit did not justify.
4. **No SemVer bump or `CHANGELOG.md` entry**: AGENTS.md asks for one when the
   owner requests a release, and this round is a fix set on a branch.

## 6. Addendum — `rbp-merge` review follow-up (commit `3e8b139`)

Scope: minor issue 12 only. Issue 2 (one crate-wide test env lock) was left to
the lead at integration, as instructed; it spans `mermaid.rs` and the app tests.

**Before.** `open()` resolved `db_path()` first and only then checked
`cfg!(test) && XDG_DATA_HOME.is_none()`. On a machine that exports
`XDG_DATA_HOME`, the guard did not fire, so
`fonts::tests::install_face_moves_a_valid_face_into_place` (via
`store::record_artifact`) wrote a row pointing at a temp dir into the real
database — visible to `--clean-cache` accounting.

**After.**

- `src/store.rs`: new `db_permitted()` runs at the top of `open()`, before
  `db_path()` is called. A real run is always permitted; a `cargo test` run is
  permitted only when `XDG_DATA_HOME` is set *and* resolves inside
  `std::env::temp_dir()`. An exported, non-temp `XDG_DATA_HOME` is refused
  outright, so `HOME` is never consulted in a test that was not given a
  throwaway database.
- `src/fonts.rs`: that font test now takes the module `ENV_LOCK` and sets
  `XDG_DATA_HOME` to its own temp dir, so its `record_artifact` has somewhere
  safe to land. It was the only test in the crate that reached the store.
- New tests in `store::tests`: `open_is_none_without_a_test_data_home` (test
  mode, no `XDG_DATA_HOME` → `None`) and
  `open_refuses_a_data_home_outside_the_temp_dir` (`XDG_DATA_HOME` set to
  `CARGO_MANIFEST_DIR`, i.e. a real non-temp path → `None`).

**Gate** (`CARGO_TARGET_DIR=/tmp/opencode/audit073/rbp-infra/target`):

```
$ cargo fmt --check                                              # rc 0
$ cargo clippy --all-targets --locked -- -D warnings             # rc 101
error: redundant clone  --> src/app/heading.rs:42
error: redundant clone  --> src/app/image.rs:1285
error: redundant clone  --> src/app/mod.rs:897
error: redundant clone  --> src/app/mod.rs:914
error: redundant clone  --> src/justify.rs:808
$ cargo test
running 637 tests
test result: ok. 633 passed; 0 failed; 4 ignored
running 11 tests
test result: ok. 11 passed; 0 failed; 0 ignored                        # rc 0
```

The five clippy errors are exactly the known sibling-owned `redundant_clone`
sites (they landed on the other branches); **no new diagnostics appear in
`store.rs`, `fonts.rs` or any other file of this branch**.

**Extra proof of the leak being closed:** with a developer-style
`XDG_DATA_HOME=$HOME/.audit073-bogus-data` (a non-temp directory) exported for
the whole run, `cargo test` is green (633 + 11) and that directory stays empty —
`find` prints nothing, so no test reached it even though the variable was set.

**Not changed.** Issue 2's shared lock: the cross-module race is narrowed but not
removed — if a store test currently holds its temp `XDG_DATA_HOME`, the font test
can only write into that temp database (never the real one), so the leak class is
gone while the interleaving class stays with the lead's integration fix.
