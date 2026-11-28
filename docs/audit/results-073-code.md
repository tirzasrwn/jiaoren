# Code & repository audit — jiaoren 0.7.3

Auditor: worker `audit-code` (read-only). Tree: `~/.herdr/worktrees/mdview/audit-code`,
branch `orch/audit-code`, commit `a75bca5` (`release: 0.7.3 (audit 0.7.2 fixes)`).
Target dir outside the repo: `/tmp/opencode/audit073/audit-code/target`.
No repo file was modified; `git status --porcelain` is empty.

Scope: architecture, Rust quality, error handling, security-sensitive paths,
dependency/build health, docs-vs-code. Rendering conformance, hostile-input
rendering and performance are covered by sibling workers.

## Verdict

The gate is green and the code is unusually disciplined for its size: **no
`unwrap`/`expect`/`panic!` on any production path** in any non-test module
(verified per module by locating the `#[cfg(test)]` boundary), no
`unsafe` beyond three commented `libc` calls, no string-built SQL, no shell
invocation on untrusted strings, pinned SHA-256 for every download, a
network-blocked and sandboxed Chromium, and strict image-decode limits.

The findings that remain are **5 Medium** (a documented size-cap bypass on
special files, symlink-following in `--clean-cache`, ignored cache-directory
privacy checks, an unnormalised `#fragment` lookup, and a first-run
mermaid.js download race) and a set of Low items around cached errors,
process cleanup, a write-only cache index, and docs drift. **No Critical, no
High, no gate failure.**

## Gate health (run in this worktree, 2026-11-28/29)

| # | Command | Result | Evidence |
|---|---|---|---|
| G1 | `cargo fmt --check` | **PASS** (exit 0) | started `2026-11-28T16:56:28Z`, no output |
| G2 | `CARGO_TARGET_DIR=/tmp/opencode/audit073/audit-code/target cargo clippy --all-targets -- -D warnings` | **PASS** (exit 0) | `Finished dev profile [unoptimized + debuginfo] target(s) in 35.49s`; no warning lines |
| G3 | `CARGO_TARGET_DIR=... cargo test` | **PASS** (exit 0) | compile `1m 01s`; bin suite `551 passed; 0 failed; 6 ignored` in 0.20 s; `tests/cli.rs` `5 passed; 0 failed` in 0.00 s |
| G4 | `cargo metadata --locked` | **PASS** (exit 0) | lockfile is complete/current; `Cargo.lock` unmodified after G2/G3 |

Ignored tests are environment-dependent, not skipped defects:
`fonts::tests::*` (4, need FiraCode + Noto CJK/Arabic/Hebrew installed) and
`mermaid::tests::mermaid::renders_real_diagram[s]` (2, need headless Chromium).
`chrome-headless-shell`, `chromium`, `google-chrome`, `chrome` are all absent on
this machine, `curl` and `unzip` are present — so the Chromium render pipeline
is **not executed by the gate** here (see "Could not verify").

## Findings

Severity counts: Critical 0 · High 0 · Medium 5 · Low 15.

### Medium

| ID | Location | Scenario → failure | Evidence | Fix direction |
|---|---|---|---|---|
| **C-01** | `src/doc.rs:46-59`, `src/app/image.rs:913-922` | The 32 MiB document cap (and the 64 MiB image cap) only applies when `metadata()` succeeds **and** `is_file()`. For a FIFO/char device the check is skipped and `std::fs::read` reads to EOF. `jr notes.md` where `notes.md` is a FIFO fed by another process → unbounded memory; a FIFO with no writer blocks forever before any window exists. Same class for `![x](pipe.png)`. README promises "A document larger than 32 MiB is rejected". | Ran: FIFO + `yes` under XDG sandbox → `/usr/bin/time -v` reported **3 891 208 kB max RSS in 3 s** (killed by `timeout`, exit 124). FIFO without a writer: `jr pipe.md` hung (exit 124 at 2 s timeout). Regular 34 MB file: correctly rejected, exit 2. | Read through `Read::take(MAX_DOC_BYTES + 1)` and reject on overflow, and/or reject non-regular files. Same for `decode_source`. |
| **C-02** | `src/mermaid.rs:111-113`, `115-159`, `161-175` | `--clean-cache` iterates `cache_root()` with `read_dir` and recurses with `remove_dir_all`. If `~/.cache/jiaoren` (or `$XDG_CACHE_HOME/jiaoren`) is a **symlink**, `read_dir` follows it and every entry *inside the target* is deleted — the deletion leaves the cache dir. Entry symlinks are also followed by `path_size`, so the reported total counts files that were never removed. | Ran in an XDG sandbox: `~/.cache/jiaoren -> ~/precious` → `jr --clean-cache` printed `removed 2 cache entries` and deleted `precious/keep.txt` + `precious/sub/deep.txt`. Second sandbox with a symlink entry to `/etc`: printed `removed 3096 cache entries (695 MB)` while only the link was removed (`/etc/passwd` intact). | `symlink_metadata` the cache root and refuse if it is not a private real directory (`ensure_private_dir` on the *root*, error surfaced); use `entry.file_type()` (no follow) and skip symlinks in both `clean_cache_dir` and `path_size`. |
| **C-03** | `src/mermaid.rs:312-317`, `476-478`, `617-638` | The cache-directory privacy check is computed and thrown away (`ensure_private_dir(&cache_dir).ok()`), and it is never called by `clean_cache` or `install_chromium`. `find_chromium` then accepts *any* executable at `<cache>/chromium/<MANAGED_VERSION>/chrome-headless-shell-linux64/chrome-headless-shell` with no ownership or origin check, and `ensure_mermaid_js` trusts an existing `mermaid-*.min.js` without hashing it. If the cache root is attacker-controlled (shared/world-writable `XDG_CACHE_HOME`, or a `HOME` another local user can write), the victim's `jr` executes the planted binary as themselves. | Code trace plus a throwaway unit demo in a `/tmp` copy: a planted shell script at the managed path was returned by `find_chromium(cache_dir)`. Deletion demo in C-02 shows `XDG_CACHE_HOME` is honoured without an ownership check. | Fail closed when `ensure_private_dir(&cache_dir)` fails (show the error, do not render), and verify the cached `mermaid.js` hash on reuse (or record a marker file). |
| **C-04** | `src/justify.rs:1729-1736`, `src/app/mod.rs:1595-1603`, `src/app/heading.rs:62` | Headings are recorded under `doc::slug(text)` (lowercase, spaces→`-`), but the clicked fragment is passed through raw: `url.trim_start_matches('#')`. So `[Jump](#Getting-Started)` looks up `"Getting-Started"`, misses `"getting-started"`, and silently does nothing (no status line). Percent-encoded fragments (`#my%20heading`) also miss. Duplicate headings: `record_anchor` is first-wins (`or_insert`), so GitHub's `-1`/`-2` suffixes never resolve. README: "`#anchor` links jump to the heading"; CHANGELOG 0.7.3: "`#fragment` jumps resolve against the same slug". | Code trace; `slug()` is only applied on record, not on lookup (no test covers the click path; the existing test only checks that the anchors map is one-frame-lived). Runtime proof needs the GUI: open a doc with `[x](#Section-Two)`. | Apply the same normalisation on lookup: `slug(fragment)` (and percent-decode) before `anchor_block`, or store both forms. |
| **C-05** | `src/app/mod.rs:1117-1129`, `src/mermaid.rs:473-500`, `src/app/diagram.rs:340-357` | When the first-run download reports `Done(Err)` (e.g. Chromium installs but the mermaid.js fetch/verify fails), `poll_downloads` calls `set_ready(true)` unconditionally. Up to four diagram workers then call `render()` → `ensure_mermaid_js()` concurrently. All of them use the **same** temp path `<mermaid.js>.<pid>.tmp`, each `curl -o` truncates it, and each `verify_sha256` may delete the file another thread is writing. Result: spurious "sha256 mismatch" error boxes, duplicate 16 MB downloads, and a small chance that a verified-but-then-overwritten temp is renamed into place, leaving a corrupt `mermaid.min.js` that is never re-verified (see C-03). | Code path: `render()` only checks `svg.exists()`/`err.exists()` then `find_chromium` then `ensure_mermaid_js`; there is no lock and no single-flight. | Keep diagrams gated on `Ok` (or show the error and stop), and make `ensure_mermaid_js` single-flight with the existing `flock` pattern or a `OnceLock`/mutex. |

### Low

| ID | Location | Scenario → failure | Evidence | Fix direction |
|---|---|---|---|---|
| C-06 | `src/mermaid.rs:361-365`, `390-397` | A Chromium non-zero exit (OOM kill, transient crash) is written to `<id>-<theme>-<ver>.err` and that file is authoritative forever for this `RENDER_VERSION`/theme; later launches show the error without retrying. Timeouts are *not* cached (they return before `write_err`), so this is narrower than it looks. | Code trace. Runtime proof: point `JIAOREN_CHROMIUM` at a wrapper that exits 1, open one diagram, restore the real browser; the error persists until `--clean-cache`. | Cache only deterministic mermaid parse errors; retry on spawn/exit failures once, or key `.err` on a retry counter. |
| C-07 | `src/mermaid.rs:249-292` | On timeout the direct child is killed, but its process tree is not; if `child.kill()` fails the `?` returns without `wait()`, and the two reader threads are detached. Repeated hostile diagrams can accumulate `chrome-headless-shell` children. | Code trace. Runtime proof: render `/tmp` copy of `audit-02-hostile.md` diagrams and `pgrep -fa chrome-headless-shell` after each 20 s timeout. | Kill the process group (`killpg`/`setsid` at spawn), always `wait()` in a guard, join readers. |
| C-08 | `src/mermaid.rs:953-957` | `slice_svg` does `stdout[find("<svg")?..rfind("</svg>")?+6]` without checking `start <= end`; input containing `</svg>` before the first `<svg` panics. It runs inside `catch_worker`, so the user sees a diagram error box, not a crash — still a needless panic path. | Code trace; adversarial `--dump-dom` output is the only trigger (our own page cannot produce it today). | `if end < start { return None }`. |
| C-09 | `src/download.rs:79-104`, `171` | `curl --max-filesize` only rejects when the server declares the length; a chunked/streaming response is written to disk in full and checked by `reject_oversized` only after completion. TLS + pinned SHA limit the practical attacker, but disk exhaustion is possible before verification. | Code trace (`reject_oversized` runs after `child.wait()`). | Pipe `curl` output through a byte-counting writer that aborts at the cap (drop `-o`). |
| C-10 | `src/store.rs:52-60`, `166-250`, `263-288`; callers `mermaid.rs:126/420/497/815`, `fonts.rs:230`, `app/mod.rs:809` | The `cache_artifacts` table is written, cleared and rebuilt but **never read** to make a decision — the filesystem stays authoritative (see `rebuild_cache_index_at`'s "only when empty" rule). CHANGELOG 0.7.0 advertises "an index of cached SVG renders, mermaid.min.js, fonts and Chromium". It is pure write amplification and a stale-metadata trap (`record_artifact_at` stores a *directory's* `metadata().len()` as `bytes`). | Grep: no query returns rows outside `store.rs`; the only public readers are absent. | Either use the index (prune/evict/`--clean-cache --dry-run`) or drop the table and its writes. |
| C-11 | `src/app/mod.rs:1032-1073`, `964-973` | `navigate()` assigns `self.path = next` **before** `reload_from_disk(true)`. If the next file cannot be read (non-UTF-8, >32 MiB, permissions), `load()` only sets `self.error`, so the window keeps the previous document's text/prepared/TOC under the new path; the status line names the new file, and quitting saves the new path with the old scroll offset. | Code trace; folder with a normal `a.md` and a 40 MB `b.md` → `]`. | On load failure, keep the old path (or clear `prepared`/`source` and show an empty error view). |
| C-12 | `src/app/mod.rs:1117-1128`, `1997-2003` | Any download failure — including a failed **mermaid.js** fetch after Chromium installed fine — is stored in `self.chromium_error`, and the banner always says "chromium not found — mermaid diagrams will not render". Misattributes the cause and the fix. | Code trace. | Separate `chromium_error` from `mermaid_js_error`, or use the `DownloadMsg::Done` message text. |
| C-13 | `src/prefs.rs:115-122`, `src/store.rs:142-164` | Every `+`/`-`/`a`/`0`/`t` key press calls `prefs::save` → new SQLite connection (WAL pragma + `user_version` query) + `DELETE FROM positions` + up to 32 inserts. Held `+`/`-` repeats are dropped by the keymap, so this is per key press, not per frame — still disk writes on an input path that should be debounced. | Code trace (`save_prefs` at `mod.rs:1870-1887`). | Save on exit/idle (or debounce 500 ms); update `prefs` in memory immediately. |
| C-14 | `src/main.rs:66`, `README.md:110` vs `src/app/keys.rs:94-108` | Docs say Esc/Ctrl+C order is "copy the selection, else cancel the prompt"; the code checks **prompt first**: with the `/` prompt open and a drag selection active, Esc cancels the prompt instead of copying. (`y` still copies.) | Code + docs quoted verbatim. | Fix the two doc strings (prompt first), or reorder `cancel_action` if selection-first is intended. |
| C-15 | `README.md:117` vs `src/app/mod.rs:1054-1059` | README says `]`/`[` "land at the top of the next file"; the code restores the saved scroll for files seen before (`restore_scroll`, first visit = 0). README's later paragraph and CHANGELOG 0.6.0 already describe restore-on-revisit, so line 117 is the stale one. | Code trace (`positions.find(...).map_or(0.0, …)`). | Reword: "top on first visit, otherwise the saved position". |
| C-16 | repo state | Cargo.toml `0.7.3` == CHANGELOG top `0.7.3` ✓, but **no `v0.7.3` tag exists**; the newest release tag is `v0.5.4` (18 tags total, 12 of them internal `hro-base-*`). `git describe --tags --always` at HEAD returns `hro-base-audit-code`, which would be used as a version string by any packaging that relies on `git describe`. | `git tag --list --sort=-v:refname`, `git describe`. | Tag `v0.6.0`…`v0.7.3` at their release commits (or drop `git describe` from any future packaging). |
| C-17 | `docs/audit/README.md:65` | Claims "Mermaid renders inside the suspended-animation SVG". Nothing suspends SVG/CSS animation: `build_html` has no CSS, resvg does not execute SMIL/CSS animation, and the only animation switch is `egui`'s `animation_time = 0` (`app/mod.rs:756`). Stale wording from the browser-oriented suite. | Grep `animation`: only `app/mod.rs:756` and this line. | Reword to "static SVG (animations are not run)". |
| C-18 | `src/app/raster.rs:26-32`, `src/app/geometry.rs:402-427` | Comment says `MAX_TEXTURE_PIXELS` is "32 MiB at 4 bytes per pixel", but 32 000 000 px × 4 B ≈ 122 MiB (and the actual allocation is bg `ColorImage`). Also two independent cap sets: geometry caps each side at 8192 px / 16 Mpx, raster at 16384 px / 32 Mpx. Both hold today (geometry is tighter), but the duplicated constants will drift. | Comments vs arithmetic; constants quoted. | Fix the comment; have raster and geometry share the constants. |
| C-19 | dependencies / tooling | `cargo-deny`, `cargo-audit`, `cargo-outdated`, `cargo-udeps` are all absent, and AGENTS.md forbids CI, so nothing checks advisories or unbounded dependency drift. MSRV `rust-version = "1.95"` was not validated: only `rustc 1.100.0` is installed and `cargo-msrv` is absent. `Cargo.lock` is current (`cargo metadata --locked` OK). | `command -v` for all four tools; `rustc --version`. | Run `cargo audit` locally before a release (document it in AGENTS.md), and validate 1.95 once with `rustup toolchain install 1.95 && cargo +1.95 check --locked`. |
| C-20 | `README.md:115` | Opener list omits the last fallback the code actually tries, `x-www-browser` (`app/mod.rs:277`). Cosmetic. | Code vs doc. | Add it or drop the fallback. |

## Dependency & build notes

- Direct deps (`Cargo.toml`): eframe/egui/egui_extras 0.36, egui_commonmark 0.25,
  image 0.25, notify 8, blake3 1, resvg 0.45, rusqlite 0.43, thiserror 2,
  anyhow 1, libc 0.2. Every one is used; no unused or misdeclared crate found.
- `rusqlite` uses `default-features = false` + `bundled`, so the release build
  needs no system SQLite (adds the bundled C amalgamation; `cc` build step is
  the only native compile).
- `cargo tree -d` duplicates are all transitive from eframe/egui_extras, e.g.
  `bitflags 1.3.2` (png→tiny-skia→resvg) vs `2.13.2`, `calloop 0.13` vs `0.14`
  (winit vs smithay-clipboard), `smithay-client-toolkit 0.19` vs `0.20`. Not
  actionable from this crate; no direct dependency can be removed to fix them.
- `unsafe`: exactly three sites, each with a `SAFETY` comment —
  `geteuid` (`mermaid.rs:540`), `flock` on an owned fd (`mermaid.rs:674`),
  `kill(pid, 0)` existence probe (`mermaid.rs:687`). All sound.
- Release profile: `strip = "symbols"`, `lto = "thin"` — fine for a binary.
- No `.github/`, no CI config (AGENTS.md respected). `.gitignore` covers
  `/target`, `.superpowers/`, `docs/audit/evidence-*/`.
- Hand-rolled SHA-256 in `download.rs` is deliberate (avoids a dependency) and
  is pinned-tested against FIPS/NIST vectors; used only for fail-closed artifact
  verification, so a bug yields false rejections, not false acceptance.

## Docs vs code (claims traced)

| Claim | Verdict |
|---|---|
| `Cargo.toml` 0.7.3 == CHANGELOG top == tag | version == changelog ✓, **tag missing** (C-16) |
| 32 MiB document cap | enforced for regular files ✓, bypassed for FIFOs/devices (C-01) |
| `--clean-cache` keeps Chromium+fonts unless `--all` | ✓ (`clean_cache_dir` allows exact dir names; verified by unit tests and sandbox run) |
| `--clean-cache` confined to cache dir | ✗ symlinked root (C-02); inner symlinks are unlinked, not followed ✓ |
| state DB never removed by cache clean | ✓ (DB lives under `XDG_DATA_HOME`; sandbox `--clean-cache` left `data/` untouched) |
| 32 most recent positions kept | ✓ `store.rs:155` `take(32)`, `MAX_POSITIONS = 32` |
| `$XDG_DATA_HOME/jiaoren/jiaoren.db` else `~/.local/share/...` | ✓ `store.rs:71-80` |
| legacy `state.toml` imported once, then deleted | ✓ `prefs.rs:96-111` |
| cache root `<XDG_CACHE_HOME or ~/.cache>/jiaoren` | ✓ `mermaid.rs:504-516` |
| URLs opened: `$BROWSER`, `xdg-open`, `gio open`, `sensible-browser` | ✓, code also tries `x-www-browser` (C-20) |
| only `http(s)`/`mailto` links are usable | ✓ `justify.rs:1677-1680`, test at 1799-1812 |
| `PageUp`/`PageDown` = page scroll, repeat, inert in prompt | ✓ keymap + prompt branch; listed once in `KEYS_HELP` |
| `?` overlay closes on esc/q/?/ctrl+c/click | ✓ `mod.rs:1651-1665` |
| Esc/Ctrl+C copy→prompt→search→quit | ✗ order wrong in docs (C-14) |
| `]`/`[` land at top of next file | partial: first visit only (C-15) |
| CHANGELOG 0.7.3: anchors keep visible text | ✓ `slug` tests (`doc.rs:2131-2151`), but fragment lookup is raw (C-04) |
| CHANGELOG 0.7.3: `~~~three~~~` literal | ✓ `doc::tests::three_tildes_are_not_strikethrough` |
| CHANGELOG 0.7.3: bare `\r` ends a line | ✓ `normalize_newlines` + `bare_cr_breaks_the_line` |
| CHANGELOG 0.7.3: malformed delimiter stays literal | ✓ three delimiter tests |
| CHANGELOG 0.7.3: HTML comments stripped on all prose paths | ✓ `strip_html_comments`/`strip_prose_comments` at 8 sites + 4 tests |
| CHANGELOG 0.7.3: quoted sequence aliases kept | ✓ `strip_quoted_sequence_aliases` + 3 tests (visual proof is the GUI worker's) |
| CHANGELOG 0.7.3: Hebrew fallback | ✓ `FALLBACK_FILES` includes `NotoSansHebrew-Regular.ttf`; test is ignored-by-design here |
| `docs/audit/README.md` fixture numbers | ✓ 3.1 MiB / 19 948 lines, 9 P-sections, 409 headings, 2 002 table rows, 3 000 list items, 181 fences = 60 code + 121 mermaid, 100 `$$` blocks + 300 inline = 400 math, 18 distinct mermaid types incl. C4Context (flowchart appears 3×, plus one `%%{init:}` line) |
| `docs/audit/README.md` "suspended-animation SVG" | ✗ stale (C-17) |
| `results-072-after-fixes.md` | explicitly historical; each cited code line/test still exists (spot-checked `slug`, `theme` colours, `quoted_participant_alias…`, `malformed_delimiter…`, `bare_cr…`) |

## Dead / duplicated code, module boundaries

- `cache_artifacts` index is write-only (C-10). `store::rebuild_cache_index`
  deliberately no-ops when any row exists, so it can never repair a pruned
  index; the only consumers of cache size are `clean_cache`'s own directory walk.
- `prefs::resume_scroll` is used once (`App::new`); `navigate` re-implements the
  same lookup inline (`mod.rs:1054-1059`). Harmless, but the two can drift.
- Module boundaries are clean: pure logic (`keys`, `geometry`, `search`,
  `selection` arithmetic, `doc` parsing) is separated from egui I/O; workers
  only touch `Arc<Renderer>` + channels; only the UI thread creates textures
  (`diagram.rs:317-321`). `catch_worker` wraps every worker body so a panic
  becomes an error item, not a lost worker slot.
- State-machine note (verified, not a finding): watcher reload is debounced
  100 ms; `reload_from_disk` clears per-document caches and re-queues diagrams;
  in-flight workers report into a queue that is already cleared, which is safe;
  `inflight`/`active_workers` accounting is consistent.
- Test coverage per module (unit tests): `doc` 152, `geometry` 61, `justify` 44,
  `mermaid` 33, `keys` 32, `app` 27, `searchui` 25, `table` 21, `toc` 19,
  `search` 18, `image` 15, `code` 15, `main` 14, `selection` 12, `fonts` 11,
  `prefs` 9, `store` 8, `diagram` 7, `download` 6, `raster` 6,
  `placeholder` 6, `theme` 4, `jumplist` 4, `list` 1, `heading` 1;
  `tests/cli.rs` 5 integration tests.
- Gaps that matter: `app/paragraph.rs`, `app/quote.rs`, `app/widgets.rs` have
  **zero** unit tests; the CLI integration file has no test for
  `--clean-cache` (the one destructive command), none for `--keys` staying in
  sync with `KEYS_HELP`, and no test for opening a directory/FIFO.

## What I could not verify

- **Pinned artifact hashes** (`MERMAID_SHA256`, `CHROMIUM_SHA256`, both font
  hashes): no network here, so I could not confirm they match the upstream
  files. A wrong pin fails closed on first run.
- **Real Chromium rendering** (2 ignored tests): no `chrome-headless-shell`
  installed. Everything about the render page is code-read only; the GUI sibling
  workers exercise it.
- **Fonts/Hebrew/CJK** (4 ignored tests): machine lacks FiraCode + Noto faces.
- **Anchor jump and drag-copy end-to-end** (C-04): the lookup logic is
  conclusive from code, but the visual confirmation needs the GUI.
- **MSRV 1.95**: only rustc 1.100.0 is installed; `cargo-msrv` absent.
- **Advisories**: `cargo-audit`/`cargo-deny` absent and not installable under the
  read-only/no-install constraint, so dependency CVEs are unverified.
- Rendering conformance, hostile-input rendering and performance: out of scope
  (sibling workers).

## Extra evidence produced (outside the repo)

- Adversarial parser fuzz in a `/tmp/opencode/audit073/fuzzrepo` copy: 4 000
  seeded documents built from a 60-fragment nasty alphabet (`~`, fences,
  tables, BOM, NUL, bidi, `<!--`, CR/LF mixes) through `doc::prepare`, `slug`,
  `parse_inline`, `search_text` — **0 panics**.
- Sandbox CLI runs under isolated `XDG_CACHE_HOME`/`XDG_DATA_HOME`/`HOME`
  (see C-01, C-02): regular-file cap, directory, non-UTF-8, FIFO, symlinked
  cache root, symlink entry, `--clean-cache` with/without `--all` semantics.
- Throwaway unit demo in the `/tmp` copy: `find_chromium` returns a planted
  executable (C-03).
