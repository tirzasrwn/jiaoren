# Review — `orch/rbp-merge` (rbp-parse + rbp-infra + rbp-app), base `7e03751`, head `ea34238`

Read-only review of the merged 64-finding `rust-best-practices` fix set.
Range: `git log --oneline 7e03751..HEAD` = 25 commits (3 branch merges + 22 fixes).
Stat: 22 files, +3582/−1815. No `Cargo.lock`, `CHANGELOG.md`, `docs/**`,
`examples/**`, `.github/**` change; no version bump.

Gate (run by me, `CARGO_TARGET_DIR=/tmp/opencode/audit073/review-rbp/target`):

```
$ cargo fmt --check                      # rc 0, no output
$ cargo clippy --all-targets --locked -- -D warnings
error: redundant clone
   --> src/app/mod.rs:132:51
    |
132 |             .map_err(|e| DownloadError::Chromium(e.to_string()))
    |                                                   ^^^^^^^^^^^^ help: remove this
    = note: requested on the command line with `-D clippy::redundant-clone`
error: could not compile `jiaoren` (bin "jr") due to 1 previous error
error: could not compile `jiaoren` (bin "jr" test) due to 1 previous error   # rc 101
$ cargo test
running 659 tests
test result: ok. 655 passed; 0 failed; 4 ignored; 0 measured; 0 filtered out
running 11 tests
test result: ok. 11 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out
```

The 4 ignored tests are the environment-dependent ones (`src/fonts.rs:484` CJK/Arabic
and `:499` Hebrew against `/usr/share/fonts`, `src/mermaid.rs:2328`/`:2337` need a real
headless Chromium). The task brief said 6 ignored: RB-I-12 de-ignored two, so 4 is the
new correct count, not a regression.

I verified in a throwaway copy (`/tmp/opencode/review-rbp-verify`, patched with the
one-line fix below) that `cargo clippy --all-targets --locked -- -D warnings` then
returns **rc 0**, and ran the unit suite 6 times: 655 passed / 4 ignored every time.

## Strengths

- **`prepare()` split is behaviour-preserving, verified against the old body.**
  `take_block`'s `or_else` chain (`src/doc.rs:786-804`) reproduces the old detector
  order exactly (footnote → raw HTML → quote-mermaid → quote-table → table → list →
  paragraph/setext → quote → ATX → plain line). Every extracted taker keeps its old
  index arithmetic (`j - start`, `start + 2 + k`, `position(...)` on the same slice,
  `has_content_after(last_content, end)` for setext vs `start + 1` for ATX), the same
  `refs`/`doc_dir` expansion order (`expand_table_cells` = the two old loops), and the
  same trailing-newline contract (`push_placeholder`, now the sole emitter). `OpenFence`
  is a 4-tuple with names, not a behaviour change. `short_id` keeps every canonical
  string byte-identical (`heading_id` still `"{level}\u{1f}{text}\u{1f}{occurrence}"`),
  so placeholder ids are unchanged.
- **The paint-path borrows are real.** `PlanFragment<'a>.text: &'a str`,
  `Frag<'a>.text: Cow<'a, str>`, `Frag.chars` cached once, and `byte_at` slicing in
  `paint_at`/`range_span` produce exactly the old measurements (prefix = chars
  `[0, start-frag_start)`, piece = `[start, end)`); `fragment_plan`'s cursor semantics
  (`advance`, `space`, `code`) are unchanged, so `offset`/`gap_before` line up with
  `search_text` exactly as before. `split_overwide` is the only owner.
- **`App::ui`/`App::new`/`TableUi::show`/both `draw_popup`s/`CodeUi::show` splits are
  code moves.** `jump_to_clicked_anchor` is the old anchor block; `handle_keys` is the
  old routing block verbatim (`Overlays` only renames four bools); `page_h` is still
  captured after routing and before layout; `draw_document` is the old
  `CentralPanel`/`ScrollArea` body byte-for-byte; `draw_overlays` is the old tail
  (popup exclusivity → statuses → keys help → TOC → cursor). `install_fonts`,
  `spawn_diagram_download`, `watch_document` are the old blocks; the `Renderer` fields
  are now moved into the `Arc` instead of cloned after both closures copied what they
  need. Table header and data rows share `paint_row` with `row_index == 0` carrying
  `COPY_INSET`; `Fills::for_row_hover` reproduces the old light/dark header rule.
- **The new state machines fix the bugs they were meant to.** `Gate` makes
  "Ready + failure reason" unrepresentable; both pools increment `active_workers` only
  on a successful `thread::Builder::spawn`, and a refusal is recorded as that job's
  failure (diagram failure map / `Raster::Failed` / image failure) so the exact
  wedge in RB-A-05 is gone. The stale-raster drop mirrors `ImageUi::key_is_current`.
- **Infra work is honest.** `StoreError` keeps the `io` cause and `report()` prints the
  first failure once; the public store API is now executed by 7 tests whose per-path
  assertions (`rows_for`) are sound against a shared process env; `install_face` renames
  the already-verified temp file (no 2.5 MB second copy) and deletes a rejected one;
  `mermaid_vars` is table-driven with a full 25-key→role test and byte-identical output;
  `prefs::save` builds `State` once and the legacy key now lands at index 0.
- **Lint hygiene:** zero `#[allow]` in `src/`+`tests/`, every new `#[expect]` carries a
  reason (`diagram.rs:867`, `code.rs:360`, `image.rs:748`, `table.rs:264/725/777`, …),
  all are fulfilled (`-D warnings` would flag an unfulfilled `expect`), and no
  `unwrap`/`expect` outside a test module (checked per file).
- **Scope discipline:** no CI config, no fixture, no lockfile or version bump; the diff
  is confined to the three workers' files plus `AGENTS.md`/`Cargo.toml`.

## Issues

### Critical (Must Fix)

**1. `src/app/mod.rs:132` — the merged tree fails the documented gate (`clippy::redundant_clone`).**

```rust
ensure_chromium_with(&cache_dir, &mut send)
    .map_err(|e| DownloadError::Chromium(e.to_string()))   // e is already a String
```

`ensure_chromium_with` returns `Result<PathBuf, String>` (`src/mermaid.rs:897`), so
`e.to_string()` clones and drops the original. This is the `src/app/mod.rs:897` site the
infra report listed (*"five `redundant_clone` sites … `src/app/mod.rs:897` (`e.to_string()`)"*)
and the app addendum claimed to have cleaned up; it survived the merge because the app
branch never had the lint enabled. Effect: `cargo clippy --all-targets --locked -- -D warnings`
→ rc 101 on `HEAD`, i.e. the only gate this repo has is red and the branch is not
mergeable as-is (the line 142 `MermaidJs(e.to_string())` is *not* redundant: `e` is a
`RenderError`).

Fix (one line, syntax = function item):

```rust
.map_err(DownloadError::Chromium)
```

Verified: with that one change a copy of this tree passes `fmt`, `clippy --locked -D warnings`
(rc 0) and the full suite, 6 runs in a row.

### Important (Should Fix)

**2. `src/store.rs:364`, `src/fonts.rs:394`, `src/mermaid.rs:1289`, `src/download.rs:437` — four per-module env locks guard overlapping variables in one test process.**

`cargo test` runs every `#[test]` in the bin target on parallel threads in *one* process.
The merge added tests that mutate `HOME`, `XDG_DATA_HOME` and `XDG_CACHE_HOME` and guards
them with a *private* `static ENV_LOCK` per module, so they do not exclude each other:

- `fonts::tests::system_finds_the_regular_face_under_home_fonts` /
  `bold_face_has_its_own_family_after_regular` unset `XDG_DATA_HOME` and set `HOME` for
  the whole body;
- `store::tests::public_*` set `XDG_DATA_HOME`; while a fonts test has it unset,
  `open()`'s `cfg!(test) && var_os("XDG_DATA_HOME").is_none()` returns `None`, so
  `save_state` returns `false` and `public_state_round_trips_through_xdg_data_home`
  fails (`assert!(save_state(&state))`);
- the reverse direction is worse: `fonts::install_face_moves_a_valid_face_into_place`
  calls `store::record_artifact` → `open()` → whatever `XDG_DATA_HOME` happens to be at
  that instant. If a store test currently holds its temp dir, a Font row lands in *that*
  database, which breaks `store::tests::index_rebuild_accepts_an_uppercase_svg_extension`
  — the one public-API test that asserts `artifact_count(&conn) == 1` rather than
  filtering by path, so the path filter does not protect it;
- `mermaid::tests::cache_without_home_or_xdg_uses_a_private_per_uid_base` unsets `HOME`,
  which can make a concurrent fonts test's `fallback()` miss `$HOME/.fonts` and fail its
  `expect`.

Why it matters: this is a gate-only repo, so an intermittent red gate is expensive; the
failure would look like a real regression and be non-reproducible. Six consecutive full
runs were green, so the window is small — but it is a real race, not a theoretical one.

Fix: one crate-wide lock for tests, e.g. `#[cfg(test)] pub(crate) mod test_env { pub
static ENV_LOCK: Mutex<()> = Mutex::new(()); }` (or a `#[cfg(test)]` helper in
`src/main.rs`), and have store/fonts/mermaid/download all take *that* guard. Alternative:
name the vars through one `EnvVar` helper that also holds the shared lock.

### Minor (Nice to Have)

**3. `src/app/diagram.rs:58-64` — the raster-cache doc comment is glued onto `type Failures`.**
The first two sentences ("Texture cache keyed theme → diagram id → `(bucket, density)`.
Lookups borrow both strings …") describe `RasterIndex`/`Rasters`, not the failure map that
follows. This is exactly the RB-P-03 / RB-A-12 class the merge set out to remove, newly
introduced. Move the two lines onto `RasterIndex` (`:66`) or the `Rasters` struct and keep
only the failure sentence on `Failures`.

**4. `src/app/diagram.rs:386` — the inline failure message is still cloned every frame, though the borrow now works.**
RB-A-11 named `diagram.rs:276` (`let msg = msg.clone();`) and the addendum says the inline
paths "paint from the borrow". The image side does (`image.rs:389`,
`self.draw_error(ui, &spec, msg)`), but here `draw_error` already takes `&self`
(`diagram.rs:822`), so `self.draw_error(ui, id, msg)` compiles without the clone. One
`String` per failing diagram per frame while the failure is on screen.

**5. `src/app/image.rs:358-363` and `src/app/diagram.rs:509-512` — a refused spawn still leaves a marker that keeps the app repainting forever.**
Only the `active_workers` half of RB-A-05 was fixed. The spawn-failure arm records the
failure but never removes the job marker: image leaves the key in `pending`, diagram
leaves the id in `inflight`. `ImageUi::poll` then takes
`if !self.pending.is_empty() { request_repaint_after(50ms) }` (`image.rs:301`) and
`DiagramUi::poll` takes `if !self.inflight.is_empty() { request_repaint_after(100ms) }`
(`diagram.rs:456`) on every frame, so after a thread-spawn refusal the viewer redraws at
10–20 fps until reload. Cheap fix: in the `Err` arm also
`self.pending.remove(&fail_key)` / `self.inflight.remove(&fail_id)`. (Trigger is still
resource exhaustion, hence Minor, not the High it came from.)

**6. `src/app/code.rs:562-570` — highlight measurement still allocates two `String`s per mark per frame.**
`prefix`/`slice` (`text.chars().take/skip().collect()`) are still how the selection and
highlight rects measure (`code.rs:291-313`), so RB-A-06's "each highlight allocates two
more purely to measure widths" half is not delivered (the per-row `String` and the
per-frame `code_lines()` `Vec` are gone). The same `byte_at` + `&text[a..b]` trick added
to `justify.rs:768` applies directly — `Row` already carries `byte`/`byte_len`.

**7. `src/app/image.rs:386` — `ImageKey` is cloned per image per frame.**
`self.image_key(id).cloned()` copies the id `String` (and the mtime) for every image on
every frame; the old `key_for` allocated the same way, so this is not a regression, but it
is the residual item behind the "per-frame allocations removed in image" claim. Borrowing
would need `load_state`/`evict_version` to take `&ImageKey` from a split borrow, or
`Arc<str>` ids.

**8. `src/app/diagram.rs:129-133` — `Rasters::prune` never evicts another display density.**
`slots.retain` keeps every entry whose `density_here != density`, so a window that moved
between monitors keeps both densities' textures until reload. Bounded and rare, but the
old code pruned by bucket alone, so this is a small behaviour change not mentioned in the
addendum; consider also pruning densities that have not been seen for a while.

**9. `src/mermaid.rs:420-421` — the drain grace is per pipe, so the worst case is 4 s, and a timed-out drain discards what was read.**
`recv_timeout(PIPE_DRAIN_GRACE)` twice in sequence, each returning
`unwrap_or_default()` (empty `Vec`) on timeout: a render whose child exited but whose pipe
is held can now take 2 s + 2 s, and it loses the partial output it did capture. A single
deadline (`let deadline = Instant::now() + PIPE_DRAIN_GRACE;` and `recv_timeout(deadline -
now)`) plus returning the partial buffer would keep both properties (bounded, no hang) and
be gentler. Low impact: the alternative was an unbounded join.

**10. `src/mermaid.rs:2285-2293` — the escaped-grandchild test skips silently when `setsid` is absent.**
`eprintln!("setsid unavailable; skipping"); return;` is a pass that asserts nothing — the
same pattern RB-P-17 was fixed for (`doc.rs` `mkfifo` now `expect`s and fails). `setsid`
comes with util-linux and is effectively always there on Linux; still, be consistent: gate
on `#[cfg(target_os = "linux")]` and `expect`, or `#[ignore = "needs setsid; run manually"]`.

**11. `src/app/toc.rs:187` — `end[stack.pop().unwrap_or(i)] = i` hides an invariant.**
The `while` condition guarantees the stack is non-empty, so the fallback can never run; if
it ever did, it would silently write `end[i]` instead of the intended node. Prefer
`let top = stack.pop().expect("…")` or a `let Some(top) = stack.pop() else { break; }`
the way the rest of this file avoids dead fallbacks.

**12. `src/store.rs:134-141` — the "tests never touch real state" guarantee is now conditional.**
`open()` computes `db_path()` (reading `XDG_DATA_HOME`, then `HOME`) and only *then*
checks `cfg!(test) && var_os("XDG_DATA_HOME").is_none()`. On a developer machine that
exports `XDG_DATA_HOME`, any unit test that reaches `store::record_artifact`
(`fonts::tests::install_face_moves_a_valid_face_into_place` does) writes rows into the
real database, and the row points at a temp dir that will be deleted — polluting the
index that `--clean-cache` accounting reports. This is the documented trade-off in the
addendum (the alternative was no coverage at all), so it is fed back as a note rather
than a blocker: consider also refusing when the path is not under `std::env::temp_dir()`,
or moving the `cfg!(test)` check in front of `db_path()` so the intent reads clearly.

## Declined to judge

- **Pixel-level visual parity** of the split draw paths (`paint_popup`, `paint_rows`,
  `paint_row`, `draw_document`) — no GUI/screenshot available in this environment; judged
  by comparing the moved code, which matched.
- **`cargo audit` and `cargo +1.95 check --locked`** — AGENTS.md scopes them to the
  pre-release checklist; no release was requested.
- **SemVer bump / `CHANGELOG.md`** — AGENTS.md ties those to an owner-requested release;
  this is a fix set on a branch, and the addendum says so.
- **The five curated pedantic lints still disabled** (`case_sensitive_file_extension_comparisons`,
  `doc_markdown`, `option_if_let_else`, `redundant_closure_for_method_calls`, `assert_is_empty`)
  — the infra report lists the sibling-owned occurrences and the plan scoped them out.
- **Full `clippy::pedantic`** — explicitly out of scope (§8 of the audit status).
- **Two `#[ignore]` `/usr/share/fonts` fallback tests** — `FALLBACK_DIRS` is a hard-coded
  absolute list, so making them hermetic needs a production change the audit did not order.
- **Two `#[ignore]` headless-Chromium mermaid tests** — real browser and network.
- **Items on the "deliberate, leave alone" list** (`String`/`bool` error types outside
  `store`, one SQLite connection per call, `Arc<Renderer>` + detached threads,
  `MERMAID_DOWNLOAD_LOCK` semantics itself, type state for popups, `parse_inline_at`'s
  length, per-word galley layout, `search.rs`'s `Vec` return) — the merge touched only
  the comments/edge cases, which I did check.
- **Measured per-frame syscall/allocation counts** on a real 50-diagram document — no
  Chromium or slow mount here; judged by the code paths and the new tests.
- **`cfg!(test)` behaviour for the `tests/cli.rs` subprocess** — verified safe instead:
  `main` reads the document before `App::new`, so no non-GUI test reaches the store.

## Recommendations

1. Apply the one-line `mod.rs:132` fix (Critical) and re-run the gate; that is the only
   thing standing between this branch and green (verified in a scratch copy).
2. Replace the four per-module `ENV_LOCK`s with one crate-wide test env lock before
   anyone relies on this gate again (Important).
3. While in `diagram.rs`, move the misattached `RasterIndex` doc comment and drop the
   redundant `msg.clone()`, and clear `pending`/`inflight` in the spawn-failure arms —
   four small deletions/clarifications that finish RB-A-11 and RB-A-05.
4. Optional follow-up: reuse `Row.byte` to drop `prefix`/`slice` in `code.rs` (RB-A-06's
   second half), and share one deadline for the two pipe drains.

## Assessment

**Ready to merge?** With fixes.

**Reasoning:** The two big refactors are behaviour-preserving on inspection and the suite
agrees (655 + 11 pass, 4 environment-dependent ignores); the new gate/state-machine work
fixes the liveness bug it was ordered for and the infra changes are accurate. But the
merged `HEAD` fails the repo's own documented gate: `cargo fmt --check` rc 0,
`cargo clippy --all-targets --locked -- -D warnings` rc 101
(`error: redundant clone --> src/app/mod.rs:132:51`, the leftover RB-I-01 site), `cargo test`
655 passed / 11 passed / 4 ignored. One line (`DownloadError::Chromium`) turns clippy green
(rc 0, re-verified); the test-env lock is the one structural fix I would not merge without.
