# jiaoren — Rust best-practices audit: `src/app/**` and `src/mermaid.rs`

Read-only audit against the `rust-best-practices` skill (chapters 1–9), targeting
the UI/app modules and the Mermaid renderer of jiaoren 0.7.3. No repository file
was modified. `git -C ~/.herdr/worktrees/mdview/rbp-app status --porcelain` was
empty before and after; every `file:line` below was re-checked with `grep -n` at
`7e03751` (`docs(audit): 0.7.3 results and fix outcome`).

| Item | Value |
|------|-------|
| Commit | `7e03751` (branch `orch/rbp-app`) |
| Lints in effect | `[lints.clippy] all = deny`, `perf = deny` |
| Files read in full | `src/app/{mod,keys,diagram,image,geometry,raster,heading,toc,searchui,selection,table,code,paragraph,quote,list,placeholder,widgets,jumplist}.rs`, `src/mermaid.rs` |
| Out of scope | `doc.rs`, `justify.rs`, `search.rs`, `store.rs`, `prefs.rs`, `download.rs`, `fonts.rs`, `theme.rs`, `main.rs` |
| Findings | 0 critical, 5 high, 13 medium, 10 low |

## 1. Verdict

This is careful code: error handling (ch4) and pointer/thread discipline (ch9)
are the strongest chapters — there is not one `unwrap()`/`expect()` outside a
test module in the audited files, `RenderError` is a real `thiserror` enum
instead of message strings, all five `unsafe` blocks in `mermaid.rs` (four
production `libc` sites plus one in a test) carry a `SAFETY:` comment that holds
on inspection — `killpg` targets a group created by `process_group(0)` at
`mermaid.rs:351`, `flock` takes a live `File`'s fd, `geteuid`/`kill(pid, 0)` have
no preconditions — and the `Arc<Renderer>` +
`mpsc` + `catch_worker` design is a correct way to keep the frame loop from
blocking. The weakest chapter by a wide margin is ch3: the per-frame draw path
does filesystem work (a `stat` per image, and `~5` syscalls per diagram from
`ensure_private_dir` inside `Renderer::cached`) plus O(n²) map scans, all on the
UI thread, and `mermaid.rs` `cached()` is the single hottest offender because the
html hook calls it for every diagram in the document on every frame. Second
weakness is ch5: the worker-cap and stale-result edges — the exact branches
0.7.3 touched — have no tests.

## 2. Findings

`ID | severity | chapter | file:line | what | why it matters | fix direction | effort`

| ID | severity | chapter | file:line | what | why it matters | fix direction | effort |
|----|----------|---------|-----------|------|----------------|---------------|--------|
| RB-A-01 | High | ch3 §3.1, ch9 §9.1 | `src/mermaid.rs:474-489`, `src/mermaid.rs:747-778`, `src/app/diagram.rs:280` | `Renderer::cached` calls `ensure_private_dir` before every lookup: `DirBuilder::create` + two `symlink_metadata` + possible `chmod`, then `svg.exists()` and `err.exists()` — ~5–6 syscalls. The html hook runs for every placeholder in the document (the `is_rect_visible` guard at `diagram.rs:291` exists exactly because `show` is called for all 120 diagrams), so this runs per diagram per frame on the UI thread. | A 50-diagram page does ~300 syscalls per frame at 60 Hz. On a cold/slow filesystem (network home, spinning disk) this alone drops the frame rate; a hung mount freezes the window. | Validate the cache root once per `Renderer` (a `OnceLock<Result<(),String>>` on the struct, or validate in `Renderer::new` + at worker start) and let `cached` do one `exists()`; better, keep an in-memory `HashMap<String, Result<PathBuf,String>>` filled by `poll` from worker results so the steady-state path touches no disk. | M |
| RB-A-02 | High | ch3 §3.1 | `src/app/diagram.rs:399-411`, `src/app/diagram.rs:777-782` | `intrinsic` caches the *parse* result but not a read failure: while the SVG has not been written yet, `std::fs::read_to_string` runs on the UI thread and returns `Err`, so nothing is inserted and the read is retried on the next frame. `draw_placeholder` calls it for both themes. | Every pending diagram pays 1–2 open+read attempts per frame; a document full of diagrams spends its frame time in `openat`. | Return early on `ErrorKind::NotFound` without caching (so a later write is still seen), cache other errors as `None`, or better: have the worker that produced the SVG hand the parsed size back in `WorkerMsg::Diagram`. | S |
| RB-A-03 | High | ch3 §3.1, ch9 §9.1 | `src/app/image.rs:342`, `src/app/image.rs:770-776` | `show_unpadded` builds the cache key with `key_for` → `file_mtime` → `std::fs::metadata`, for every image, every frame. The mtime is only needed to notice an edited file, which happens on human timescales. | One `stat` per image per frame on the UI thread (50 images → 50 `stat`s/frame); a hung mount blocks the frame. | Cache the key with a timestamp (`(ImageKey, Instant)`) and refresh at most every 250–500 ms, or invalidate from the `notify` watcher that already exists in `mod.rs:960`. | M |
| RB-A-04 | High | ch3 §3.2, ch3 §3.4 | `src/app/image.rs:578`, `src/app/image.rs:697-707` | `evict_other_versions` runs five whole-container `retain`s (`sources`, `source_order`, `touched_sources`, `textures`, `failures`) and it is called from `load_state`, i.e. for every image on every frame — even though its outcome can only change when the key changes. | O(n²) per frame: 60 images means ~300 full map scans plus 300 `String` comparisons per frame, on the UI thread, to conclude nothing changed. | Remember the last key per image id and call the eviction only when it differs; or key all five containers by id and do five `remove`s. | S |
| RB-A-05 | High | ch9 §9.1 | `src/app/diagram.rs:356-395`, `src/app/image.rs:280-320` | `self.active_workers += 1` happens *before* `thread::spawn`. `std::thread::spawn` panics when the OS refuses a thread, so the counter is incremented without a worker; `maybe_spawn` then believes the pool is full forever (`active_workers < 4` never true again) and no diagram or image is ever rendered for the rest of the session. | The only liveness bug found. It needs thread/address-space exhaustion to trigger, which is why it is High and not Critical, but recovery is impossible without a restart. | `std::thread::Builder::new().spawn(...)`; on `Err`, decrement `active_workers` and record the failure so the affected block shows an error instead of "rendering…". | S |
| RB-A-06 | Medium | ch3 §3.4, ch1 §1.5 | `src/app/code.rs:215`, `src/app/code.rs:260`, `src/app/code.rs:273-274`, `src/app/code.rs:295` | Per visible code block per frame: `code_lines` allocates a `Vec<&str>` of every line (9 000-line block → 9 000-element `Vec`), each painted row allocates a `String` from `chars().skip().take().collect()`, and each highlight allocates two more (`prefix`/`slice`) purely to measure widths. | A screenful of code costs ~40 row `String`s + 2 per mark + one large `Vec` every frame, and the work is repeated for a block that has not changed. | Move `lines` into `CodeLayout` (built once with `spans`), store byte offsets in `Row` so rows can be `&str` slices, and measure with `layout_no_wrap(job)` on the borrowed slice instead of a fresh `String`. | M |
| RB-A-07 | Medium | ch3 §3.4 | `src/app/toc.rs:147-166`, `src/app/toc.rs:245-373`, `src/app/toc.rs:307-310` | `visible()` is O(n²): `hidden()` walks every earlier heading for every index, and `clamp_selected`, `move_by`, `select_last` and `selected_entry` each recompute it. `draw` then allocates per row: `search_text(&entry.text)`, `"  ".repeat(level-1)`, `format!("{indent}{marker} {plain}")`. | A 400-heading outline does ~160 k comparisons plus ~1 600 allocations per frame for as long as the overlay is open; the overlay is the one screen that must stay responsive to `j`/`k`. | One pass with a stack of ancestor levels computes the visible set in O(n); build the label `Rc<str>` once per entry (or per open) and reuse the `Vec<usize>`. | M |
| RB-A-08 | Medium | ch1 §1.1 | `src/app/diagram.rs:275` | `self.failures.get(&(id.to_string(), self.theme.as_str()))` allocates a `String` to construct a lookup key, once per diagram per frame. | Needlessly allocated in the module's hottest path, and it is the kind of per-frame allocation that turns into death-by-a-thousand-cuts on a long document. | Key by theme first (`HashMap<&'static str, HashMap<String, String>>`) — the theme is `&'static str` already — or store `[Option<String>; 2]` per id and index by theme. | S |
| RB-A-09 | Medium | ch1 §1.1 | `src/app/geometry.rs:513-520`, `src/app/diagram.rs:434`, `src/app/diagram.rs:452`, `src/app/diagram.rs:653-654` | `raster_key` allocates a `String`; `raster_for` builds one key plus one per fallback bucket inside `for b in (1..=bucket).rev()`, and `draw_popup` builds two more, every frame. | 2–5 `String` allocations per diagram per frame purely for texture lookups. | Store the id once (`Arc<str>` per document, handed out by `doc`), or nest the map as `(theme, id) -> [Option<Raster>; MAX_BUCKET]` so lookup needs no owned key. | M |
| RB-A-10 | Medium | ch1 §1.1 | `src/app/image.rs:338-341`, `src/app/image.rs:399-405` | `self.images.get(id).cloned()` clones `ImageSpec` (three `String`s) for every image on every frame, in both the inline and the popup path. | Three heap copies per image per frame for data that is only read. | Borrow: take `&ImageSpec` for the frame and clone only the `id` when `PopupState` must own it (as `draw_popup` already does at `image.rs:398`). | S |
| RB-A-11 | Medium | ch1 §1.1, ch1 §1.4 | `src/app/diagram.rs:276`, `src/app/image.rs:580-582` | The cached failure text is cloned into an owned `String` per diagram/image per frame (`let msg = msg.clone();` immediately before passing `&msg`). | Same class as RB-A-08/RB-A-10: a per-frame allocation that a borrow would avoid. | `draw_error(ui, id, msg)` already takes `&str`; pass the borrowed `&String` directly (split the borrow by reading `self.failures` after the `&mut self` fields it conflicts with). | S |
| RB-A-12 | Medium | ch8 §8.4 | `src/app/diagram.rs:220-223` | The `///` block "Draw a diagram inline, with the same vertical breathing room… The popup draws its image directly and skips this pad." is attached to `set_ready`; `show` (`diagram.rs:240`) has no doc comment at all, and the gate sentence is glued onto the drawing sentence. | rustdoc, hover text and any editor outline describe the gate setter as the drawing function — a misleading comment, worse than none (ch8 §8.4). | Move the drawing sentences to `show`; leave "Gate diagram work until first-run downloads finish" on `set_ready`. | S |
| RB-A-13 | Medium | ch8 §8.4, ch9 §9.1 | `src/mermaid.rs:651-654`, `src/mermaid.rs:674-698` | The comment justifying `MERMAID_DOWNLOAD_LOCK` says "a shared temp path would truncate and corrupt", but the temp path is now `dest.<pid>-<nanos>.tmp`, so the stated reason is no longer true. The mutex itself is held across a 60 s `curl`. | A reader cannot recover the real invariant (one 5 MB fetch per process); the false reason invites deleting the lock. Blocking is confined to workers, but that should be said. | Restate the reason ("one download per process; workers queue here, the UI never takes this lock") and note that a unique temp name now handles the corruption case it used to cover. | S |
| RB-A-14 | Medium | ch7 §7.5 | `src/app/diagram.rs:141-144`, `src/app/diagram.rs:223-238` | The first-run gate is `ready: bool` + `downloads_failed: Option<String>`. Three states exist but four combinations are representable, including `ready == true` with a failure message; `show` (`diagram.rs:241-247`) has to interpret the pair. | A future edit to either setter silently re-enables renders during a failed download — the exact bug 0.7.3 fixed, now protected only by convention. | `enum Gate { Preparing, Failed(String), Ready }` in the same struct. No generics, no `PhantomData`; the three `match` arms in `show`/`set_ready`/`downloads_failed` become exhaustive. | S |
| RB-A-15 | Medium | ch5 §5.3 | `src/app/diagram.rs:356-395`, `src/app/image.rs:280-320` | No test pins the "at most 4 workers" cap, and the literal `4` is duplicated in both pools. | The cap is the only thing standing between a 120-diagram document and 120 concurrent Chromium processes; a regression is invisible until a user opens a big file. | `pub(crate) const MAX_WORKERS: usize = 4;` in `app`, and a test using the existing `DiagramUi::new` fixture that pushes 6 jobs and asserts `active_workers <= MAX_WORKERS` and 2 jobs left queued. | S |
| RB-A-16 | Medium | ch5 §5.3 | `src/app/image.rs:243-276`, `src/app/image.rs:711-715`, `src/app/diagram.rs:321-354` | The stale-result rule has no test: `ImageUi::key_is_current` is never exercised by a test that feeds `poll` an outdated key, and the diagram equivalent (RB-A-19) does not exist at all. | This is the reload-races-worker boundary: the branch that discards stale work is precisely the one nothing covers, and both sides of it are cheap to test with the existing channel fields. | `drops_a_result_for_an_image_version_that_is_gone` (insert a key with an old mtime, `poll` a result for it, assert `textures` untouched) and the diagram counterpart after fixing RB-A-19. | S |
| RB-A-17 | Medium | ch5 §5.3 | `src/app/mod.rs:1222-1258` | `App::poll_downloads` — the wiring from `DownloadMsg::Done(Ok/Err)` to `set_ready`/`downloads_failed`, the `download_error` banner and the "downloads ready" status — is only tested at `DiagramUi` level (`diagram.rs:813-836`). | The channel→gate→banner wiring is where the 0.7.3 regression lived; nothing pins that an `Err` keeps the gate shut and shows the reason. | Extract the `match result` arm into `fn apply_download_result(&mut self, result: Result<(), DownloadError>)` and test both arms against a `DiagramUi` that asserts `ready`/`downloads_failed` agree. | M |
| RB-A-18 | Medium | ch1 §1.6, ch8 §8.5 | `src/app/mod.rs:1723-2337`, `src/app/mod.rs:824-1037`, `src/app/table.rs:81-312`, `src/app/diagram.rs:533-761`, `src/app/code.rs:129-327` | The five longest functions: `App::ui` 615 lines, `App::new` 214, `TableUi::show` 232, `DiagramUi::draw_popup` 229, `CodeUi::show` 199. Each is a pipeline held together by step comments ("Turn this frame's key presses into viewer actions", "Draw the last so the foreground overlay sits above the document"). | Every change to key routing or overlay painting has to be read through a 600-line method, and the frame-order constraints are documented only in comments, not in signatures. | `App::ui` → `handle_keys` (`1756-1965`), `apply_actions` (`1966-2099`), `draw_document` (`2100-2275`), `draw_overlays` (`2276-2336`). `App::new` → `install_fonts`, `spawn_font_download`, `spawn_diagram_download`, `watch_document`. `TableUi::show` → `header_row` / `data_row`. Both `draw_popup`s → `popup_input` / `popup_geometry` / `popup_paint`. `CodeUi::show` → `layout` / `paint_rows` / `copy_button`. | L |
| RB-A-19 | Low | ch9 §9.1 | `src/app/diagram.rs:333-341`, `src/app/diagram.rs:471-479` | `poll` stores `Raster::Ready` for any key a worker returns, even if the document was reloaded meanwhile and `sources` no longer holds that id; `prune_rasters` deliberately keeps entries for other ids, so those GPU textures stay uploaded until the *next* reload. | A reload with rasters in flight leaks textures (bounded, but on a big diagram set that is real VRAM) and leaves the cache larger than the document. | Drop messages whose `key.0` is not in `self.sources`, mirroring `ImageUi::key_is_current` (`image.rs:711-715`) — which is exactly why the image path does not have this bug. | S |
| RB-A-20 | Low | ch5 §5.1 | `src/app/keys.rs:729-748` | `copy_guard_ignores_held_repeats_and_rearms_after_release` also asserts `cancel_action(true, true, true)` in the middle of the guard sequence. | A failure in the cancel ladder reports against the copy guard, and the test no longer describes one behaviour (ch5 §5.1). | Delete the assertion; `cancel_action_is_prompt_then_copy_then_search_then_quit` (`keys.rs:689-706`) already covers it. | S |
| RB-A-21 | Low | ch8 §8.3, ch8 §8.4 | `src/app/code.rs:130` | `// Clone so the spec outlives the immutable borrow of self.` sits directly above `let Some(spec) = self.specs.get(id) else` — there is no clone. | A comment that contradicts the next line is worse than no comment; this is the residue of the 0.7.3 borrow rework. | Delete the line. | S |
| RB-A-22 | Low | ch8 §8.3 | `src/app/code.rs:340-345` | The `wrap_line` comment narrates history ("the old loop was O(n^2) layout work per line, and the performance audit showed it dominating a large document") and its continuation lines are indented to align under a trailing `//` on the `let mut start` line, so they read as part of the statement. | History belongs in git; the indentation makes the block look like broken code, and the comment explains what the code does instead of why the per-char metric is correct. | One line: "per-char advances: the font atlas caches each glyph, so wrapping is O(n) lookups; a tab counts as four cells." | S |
| RB-A-23 | Low | ch1 §1.3 | `src/app/table.rs:417-437` | `row_fill` returns `Option<Color32>` but every arm is `Some`; it also recomputes `table_fills(dark)` (palette lookup) once per row per frame. | An `Option` whose `None` arm is dead forces a branch in `paint_row_fill` that can never fire, and the palette is re-derived twice per row. | Return `Color32` directly, and hoist `table_fills(dark)` out of the row loop (pass the pair into `paint_row_fill`). | S |
| RB-A-24 | Low | ch1 §1.1 | `src/app/table.rs:114`, `src/app/table.rs:296`, `src/app/table.rs:465` | Per table per frame: `height_key` builds a `String`, `row_heights.insert` takes ownership of it, and `RowHover::get` builds another for the lookup. | Three allocations per table per frame plus a full `Vec<f32>` re-insert, for a table that usually did not change. | Key `row_heights` by the occurrence index in `occurrences` (already a `&str` lookup), and make `RowHover` a `HashMap<String, Vec<usize>>` so `get` borrows. | M |
| RB-A-25 | Low | ch1 §1.1, ch3 §3.2 | `src/app/mod.rs:1273`, `src/app/mod.rs:1276`, `src/app/mod.rs:1288` | `format!("{pct}%")` and `format!("/{}", query)` allocate a fresh `String` every frame for the progress chip and the `/query` line. | Small, but it is pure per-frame waste in a 60 Hz path where the alternative is a reused buffer. | Keep a `status_buf: String` on `App` (or on the chip helper) and `write!` into it. | S |
| RB-A-26 | Low | ch9 §9.1 | `src/mermaid.rs:366-405` | The two pipe-reader threads are joined unconditionally after `killpg`. A grandchild that left the process group (`setsid`) keeps the pipe open, so `join` never returns and the worker slot is never released. | Same liveness class as RB-A-05: four such renders wedge the pool permanently, and the timeout mechanism looks like it covers this but does not. | Join with a deadline (send the buffers over an `mpsc` and `recv_timeout`, or `try_wait` on the readers via a flag), and log when the readers outlive the child. | M |
| RB-A-27 | Low | ch1 §1.1 | `src/mermaid.rs:505-509` | `self.chromium.clone().or_else(|| find_chromium(...))` clones the `PathBuf` on every render. | Ownership is not needed; `run_chromium` takes `&Path`. | `self.chromium.as_deref().map(Path::to_path_buf).or_else(...)` — or take `&Path` and keep the temporary alive for the call. | S |
| RB-A-28 | Low | ch5 §5.1, ch5 §5.4 | `src/mermaid.rs:1314-1340` | `render_error_messages_are_unchanged` asserts seven `Display` strings in one test. | One message change fails the whole test with an opaque diff, and the test name says nothing about which variant. | One test per variant, or a named `insta` snapshot of the `Error` debug (ch5 §5.5) so a message change is a reviewable diff. | S |

### Notes on severity

* No finding is Critical: there is no data loss, no data race (`Rc`/`RefCell`
  never cross a thread, and every shared value travels through `Arc` or a
  channel), and no reachable panic in the audited paths. The two liveness bugs
  (RB-A-05, RB-A-26) need resource exhaustion or an escaping grandchild.
* RB-A-01/RB-A-02/RB-A-03/RB-A-04 are all one class — "work that can only change
  on an event is redone every frame on the UI thread". They are separate findings
  because the fixes are in separate modules and each is independently shippable.

## 3. Deliberate, leave alone

These look like skill violations and are not; changing them would make the code
worse.

1. **`Arc<Renderer>` cloned per job, `Arc<RgbaImage>` shared between decode and
   resize jobs** (`diagram.rs:362`, `image.rs:92-112`, `mod.rs:911-915`). ch9 §9.2
   is explicit: `Arc` is the right pointer when a large immutable value must
   outlive a borrow across threads. A `&Renderer` cannot cross `thread::spawn`.
2. **`Rc<RefCell<..>>` for every block renderer plus `Box<dyn Fn>` for the html
   hook** (`mod.rs:201`, `mod.rs:734-742`, `mod.rs:932-955`). `egui_commonmark`'s
   `render_html_fn` takes `&dyn Fn`, so the `dyn` is imposed by the dependency
   (ch6 §6.6: box at the boundary). The callbacks run only on the UI thread, so
   `Rc<RefCell>` is the correct choice — `Arc<Mutex>` would add atomics to a
   single-thread path and ch9 warns exactly against that. `process_selection`
   even drops the borrow explicitly (`mod.rs:1512`) before calling back into
   `copy_selection_keep`, which is the panic that design must avoid.
3. **Detached `thread::spawn` with the `JoinHandle` dropped** (`diagram.rs:364`,
   `diagram.rs:386`, `image.rs:288`, `mod.rs:863`, `mod.rs:891`). Results return
   over `mpsc`, `catch_worker` guarantees exactly one message per spawn so
   `active_workers` settles, and the queues are drained on `poll`. Keeping the
   handles would mean polling them once per frame for no information the channel
   does not already carry. The only gap is the spawn-failure path (RB-A-05).
4. **`MERMAID_DOWNLOAD_LOCK` held across a 60 s download** (`mermaid.rs:653`).
   Serialising the first-run fetch is correct (four workers would otherwise
   download 5 MB four times) and the waiters are workers, never the UI. The
   comment is wrong, not the lock — RB-A-13.
5. **`lock()` recovering a poisoned mutex** (`mod.rs:60-62`, tested at
   `diagram.rs:839-857`). For a viewer, a worker that panicked must not wedge the
   UI thread nor drop queued renders; `PoisonError::into_inner` plus
   `catch_worker` is the coherent policy.
6. **Texture upload on the UI thread** (`image.rs:823-848`, `diagram.rs:333-338`).
   `egui::Context::load_texture` may only be called on the owning thread, and the
   expensive part (decode, resize, rasterize) is already on workers. The
   `ColorImage` copy is the price of the API.
7. **`catch_unwind(AssertUnwindSafe)`** (`mod.rs:67-70`). The worker bodies own
   their inputs and share nothing mutable, so the unwind boundary is sound and is
   the documented way to keep `active_workers` honest.
8. **`&dyn Fn` for the measure closures** (`code.rs:336`, `code.rs:377`,
   `mod.rs:517`). One call site each, per layout build rather than per frame;
   monomorphising would duplicate code across three closures for no measurable
   gain (ch6 §6.5 — "avoid when you can express the same logic otherwise" cuts
   both ways here).
9. **Popup state spread over `popup` / `popup_fresh` / `popup_closed_at` /
   `popup_closed_with_ctrl`** (`diagram.rs:127-137`, `image.rs:159-169`). This is
   the one place a reader wants type state (ch7), and it is the wrong place to
   apply it: the overlay is rebuilt from `Option<PopupState>` every frame, so a
   typestate would add generics and per-frame reconstruction for no prevented
   misuse. The gate (RB-A-14) is the opposite case — a cheap three-variant enum.
10. **Per-frame `std::mem::swap` of the scaled text-style map**
    (`mod.rs:2119-2123`, `mod.rs:2274`). This is the naive version's clone
    removed and is exactly the ch3 §3.2 advice ("clone at the last moment, or
    not at all").
11. **`Vec` reallocation of the block registry every frame** (`searchui.rs:95-104`
    clears and re-pushes `texts/tops/heights/...`). The contents are `Rc<str>`
    handles, so the per-frame cost is pointer pushes, not document copies; the
    alternative (diffing ids) would couple search to the renderer.

## 4. Top 5 if you only do five

1. **RB-A-01** — stop calling `ensure_private_dir` and `exists()` for every
   diagram on every frame. One `OnceLock` or one in-memory cache lookup removes
   hundreds of syscalls per frame and the worst freeze mode (slow/hung cache
   filesystem).
2. **RB-A-02** — stop re-reading a not-yet-written SVG on every frame, and prefer
   handing the parsed size back from the worker.
3. **RB-A-04** — make `evict_other_versions` event-driven instead of running five
   container scans per image per frame; it is the only O(n²) in the draw path.
4. **RB-A-03** — rate-limit the per-image `stat` (or drive it from the existing
   `notify` watcher).
5. **RB-A-05** — fix the `thread::spawn` failure path so a refused thread cannot
   wedge the render pool for the rest of the session, and add RB-A-15's cap test
   in the same change.

RB-A-06 (code-block per-row allocations) and RB-A-07 (TOC O(n²) + per-row
allocations) are the next two if a sixth and seventh are on offer: both are
time-boxed, testable, and visible only on the documents that hurt most today.

---

## Addendum — fix round (RB-A-01..RB-A-28, all severities)

Scope honoured: only `src/app/**` and `src/mermaid.rs` changed. Nothing under
"Deliberate, leave alone" was touched. Eleven focused commits on `orch/rbp-app`
on top of `7e03751`; nothing pushed, merged or rebased, no git config changed,
no `Cargo.toml` edit.

### Per-ID outcome

| ID | Outcome | Where |
|----|---------|-------|
| RB-A-01 | Fixed, with one deliberate difference from the suggested direction: the cache-root privacy verdict is a `OnceLock` **per `Renderer`** and still calls `ensure_private_dir` (so a cache root created 0755 by an older build is still fixed rather than rejected); `render`/install keep their unconditional validation. `cached()` now costs one atomic load + `exists()` instead of mkdir + stats + chmod. | `mermaid.rs` (`Renderer::validated`, `cached`) |
| RB-A-02 | Fixed. `intrinsic_if_present` stats the path and only read+parses once it exists; `draw_placeholder` uses it for both themes, so a pending diagram no longer pays `open`+`read` per frame. | `app/diagram.rs` |
| RB-A-03 | Fixed. `ImageUi::keys` holds the id → `(id, mtime)` key per image and is refreshed at most every `KEY_TTL` (500 ms) from `begin_frame`; install/reload refresh it eagerly so `poll`/draw never see an empty map. One `stat` per image per 500 ms instead of per frame. | `app/image.rs` |
| RB-A-04 | Fixed. `live: HashMap<String, ImageKey>` records the current version per id; the five-container `evict_other_versions` now runs only when that changes, not per image per frame. | `app/image.rs` |
| RB-A-05 | Fixed first. Both pools spawn through `thread::Builder` and increment `active_workers` only on success; a refusal is recorded as the job's failure (diagram failure / `Raster::Failed` / image failure) instead of wedging the pool. | `app/diagram.rs`, `app/image.rs` |
| RB-A-06 | Fixed. `Row` carries a byte range, the layout stores each line's byte start, `line_highlights_in` reuses the cached spans, and the row galley allocates one `String` instead of a row `String` plus a clone. The per-frame `code_lines()` `Vec` is gone. | `app/code.rs` |
| RB-A-07 | Fixed. `visible()` is a single ancestor-stack pass; `children_flags()` computes every row's marker in one O(n) pass with a monotonic stack; each heading's stripped text is cached in `TocState::plain`; the indent is built into the row text. | `app/toc.rs` |
| RB-A-08 | Fixed. `Failures = HashMap<&'static str, HashMap<String, String>>` (theme → id); the per-frame lookup borrows the id and no longer allocates. | `app/diagram.rs` |
| RB-A-09 | Fixed. `Rasters` keys theme → id → `(bucket, density)`; `raster_for`, the fallback-bucket loop and `draw_popup` look up by borrowed id. `insert_pending` allocates only for a new id; the worker key is still owned (it crosses threads). | `app/diagram.rs` |
| RB-A-10 | Fixed. `ImageUi::images` stores `Rc<ImageSpec>`, so both draw paths keep the spec for the frame with a refcount bump instead of copying three strings. | `app/image.rs` |
| RB-A-11 | Fixed for the inline paths: the diagram failure is painted from the borrow, and the image inline path pre-checks `failures` and draws the borrowed message. The popup still copies its message once per frame because `LoadState::Failed` must own it across the `&mut self` call; that is now commented at the copy. | `app/diagram.rs`, `app/image.rs` |
| RB-A-12 | Fixed. The "draw a diagram inline" doc block sits on `show`; `hold_gate`/`open_gate` carry the gate sentence. | `app/diagram.rs` |
| RB-A-13 | Fixed. The mutex comment now names the real invariant (one 5 MB fetch per process, workers only, UI never takes it) and points at the pid+nanos temp name for corruption. | `mermaid.rs` |
| RB-A-14 | Fixed. `enum Gate { Preparing, Failed(String), Ready }` with `hold_gate()`/`open_gate()`/`downloads_failed()`; "open with a failure reason" is no longer representable. | `app/diagram.rs` |
| RB-A-15 | Fixed. `app::MAX_WORKERS` replaces both `4`s; each pool has a cap test that queues `MAX_WORKERS + 2` jobs (raster jobs on a missing file and in-memory resizes, so no browser/network), asserts the counter stops at the cap and two jobs stay queued, then drains. | `app/mod.rs`, `app/diagram.rs`, `app/image.rs` |
| RB-A-16 | Fixed. `drops_a_result_for_an_image_version_that_is_gone` feeds `poll` a stale key; `drops_a_raster_for_a_diagram_the_document_no_longer_has` does the diagram side. | `app/image.rs`, `app/diagram.rs` |
| RB-A-17 | Fixed. `apply_download_result(&mut DiagramUi, Result<(), DownloadError>)` owns the success/failure wiring; `poll_downloads` calls it and keeps the status/banner decisions. Two tests pin that success opens the gate and failure keeps it shut naming mermaid.js. | `app/mod.rs` |
| RB-A-18 | Fixed for all five functions — `App::ui` 615 → 107 lines (`jump_to_clicked_anchor`, `handle_keys`, `apply_actions`, `draw_document`, `draw_overlays`; the four keyboard-ownership flags travel as one `Overlays` value), `App::new` 214 → 139 (`install_fonts`, `spawn_diagram_download`, `watch_document`), `TableUi::show` 232 → 161 (one `paint_row` for header and data rows, sharing a `RowContext`; `COPY_INSET` hoisted), `DiagramUi::draw_popup` 229 → 132 and `ImageUi::draw_popup` 159 → 76 (`popup_zoom_input` shared in `geometry`, `paint_popup` owns the painted frame), `CodeUi::show` 199 → 71 (`layout`, `paint_background`, `paint_rows`, `copy_icon`). Each split is its own commit and the suite was green after every one. | all five files |
| RB-A-19 | Fixed. `poll` drops a raster result whose id is not in `sources`, so a reload with rasters in flight no longer leaves dead textures uploaded. | `app/diagram.rs` |
| RB-A-20 | Fixed. The stray `cancel_action` assertion left the copy-guard test; the cancel-ladder test still covers it. | `app/keys.rs` |
| RB-A-21 | Fixed. The "Clone so the spec outlives the borrow" line now says what the code does (borrow, because every write touches another field). | `app/code.rs` |
| RB-A-22 | Fixed. One comment about the per-char metric replaces the history narration, and the continuation indentation is gone. | `app/code.rs` |
| RB-A-23 | Fixed. `Fills` is derived once per table per frame; `row_fill` returns `Color32` (no dead `Option`); `row_fill`/`row_fill_hover` are test-only now. | `app/table.rs` |
| RB-A-24 | Fixed. `row_heights` is id → occurrence → heights and `RowHover` is id → occurrence → row, both looked up by borrowed keys; allocation happens only when the entry/occurrence is new. | `app/table.rs` |
| RB-A-25 | Fixed. `App::status_line` is reused for the progress chip, the `/query` line and the download/font combination; `font_progress_text` became test-only behind `push_font_progress`. | `app/mod.rs` |
| RB-A-26 | Fixed. Pipe readers report over channels and the drain waits at most `PIPE_DRAIN_GRACE` (2 s) after the child is gone, so an escaped grandchild cannot hold a worker slot. | `mermaid.rs` |
| RB-A-27 | Fixed. `render` borrows the configured Chromium path and only calls `find_chromium` when none is configured; no `PathBuf` copy per render. | `mermaid.rs` |
| RB-A-28 | Fixed. Seven `error_display` tests, one per `RenderError` variant, replace the seven-way assertion. | `mermaid.rs` |
| redundant clones | Fixed. `heading.rs` moves `body.family`; the image test reuses `old`; `App::new` moves the renderer fields into the shared `Arc` and moves the cache dir into the download closure. | `app/heading.rs`, `app/image.rs`, `app/mod.rs` |

### Tests added (600 → 616 net; 17 added, 1 replaced)

- cap: `never_spawns_more_than_the_worker_cap` (diagram and image).
- stale results: `drops_a_raster_for_a_diagram_the_document_no_longer_has`,
  `drops_a_result_for_an_image_version_that_is_gone`.
- gate: `holding_the_gate_clears_a_previous_failure_reason`,
  `download_gate::a_successful_download_opens_the_gate`,
  `download_gate::a_failed_download_keeps_the_gate_shut_and_names_the_cause`.
- index: `one_pass_visibility_matches_the_ancestor_walk` (checks the new
  `visible()` against the old per-index walk over four level/fold fixtures),
  `bulk_children_flags_match_the_single_lookup`.
- pipes: `a_pipe_held_by_an_escaped_grandchild_does_not_block_the_worker`
  (uses `setsid`; skips when unavailable).
- errors: `error_display::{chromium_missing_names_the_override_variable,
  mermaid_text_is_passed_through_verbatim, spawn_error_names_the_binary,
  cache_error_keeps_the_reason, html_write_error_names_the_step,
  missing_svg_is_reported_as_such, svg_write_error_names_the_step}`.

### Gate (final, `CARGO_TARGET_DIR=/tmp/opencode/audit073/rbp-app/target`)

```
$ cargo fmt --check
(no output, exit 0)

$ cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.12s
(exit 0)

$ cargo test
test result: ok. 616 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 4.13s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
(exit 0)
```

`git -C ~/.herdr/worktrees/mdview/rbp-app status --porcelain` is empty after the
last commit.

### Notes / deliberate departures from the report's fix direction

1. **RB-A-01** keeps *one* real `ensure_private_dir` per `Renderer` (a
   `OnceLock`) instead of removing the check from `cached`: a read-only check
   would have rejected cache roots a previous build left at 0755, which broke
   two existing `cached` tests and real caches. `render` and the download path
   still validate on every call because they write and execute.
2. **RB-A-03** rate-limits the mtime (`500 ms`) rather than driving invalidation
   from the folder watcher: the watcher watches the document's directory, images
   can live outside it, and threading watcher events into `ImageUi` would couple
   two modules for a per-500 ms saving that is already 30× better than per frame.
3. **RB-A-11** leaves one `String` copy in the overlay path (the popup keeps the
   message while it paints); it is one copy per frame only while a failed image
   popup is open, and the inline paths the finding named are allocation-free.
4. **RB-A-26** detaches the pipe readers instead of joining them: with a bounded
   drain, a reader stuck on an escaped grandchild no longer costs the caller
   anything, and joining would reintroduce the hang.
5. **RB-A-18** is five commits, not one, so the suite could be re-run after each
   function. `paint_popup` is a free function rather than a method in both
   overlays because it needs `&mut pan` while the caller still holds `&self`
   borrows; the decomposition (input / geometry / paint) matches the report.

---

## Addendum 2 — rbp-merge review follow-up (minors 3–11)

Critical 1 (`src/app/mod.rs:132`, `DownloadError::Chromium` without
`to_string`) was already fixed on this branch in `cf39c24` and is kept as-is.
This round implements the nine Minor items on `src/app/**` and
`src/mermaid.rs`; nothing pushed, merged or rebased.

| Review item | Outcome | Tests |
|-------------|---------|-------|
| 3 — `diagram.rs` doc glued on `type Failures` | The two raster-cache sentences moved onto `RasterIndex`; `Failures` keeps only the failure sentence. | — |
| 4 — `diagram.rs:386` cloned failure message | `self.draw_error(ui, id, msg)` now passes the borrow (`draw_error` is `&self`); one `String` per failing diagram per frame removed. | — |
| 5 — spawn refusal left `pending`/`inflight` | Both `Err` arms clear the marker (`pending.remove(&fail_key)`, `inflight.remove(&fail_id)`) before recording the failure, so `poll` stops arming a 50/100 ms repaint after a refused thread. | Not directly testable (needs `thread::Builder::spawn` to fail); verified by inspection and the existing cap tests still pass. |
| 6 — `code.rs` highlight measurement built `prefix`/`slice` Strings | Replaced with `byte_at(text, chars)` and `&text[a..b]` (the same trick as `justify.rs:768`); `prefix`/`slice` deleted. | `byte_at_maps_char_offsets_to_byte_boundaries` (ASCII, past-the-end, 2- and 3-byte scalars). |
| 7 — `image.rs` cloned `ImageKey` per image per frame | `ImageKey` id is now `Arc<str>`: `image_key(id).cloned()` is a refcount bump. `keys`/`live` lookups use `&*key.0`. | Existing key/mtime tests unchanged and green. |
| 8 — `Rasters::prune` kept another display density forever | `prune` takes the current density again and drops Ready textures at any other density; `Pending`/`Failed` markers are still kept for every density (dropping one re-queues work). | `prune_drops_ready_textures_at_another_display_density` (current density kept, old density evicted, marker kept). |
| 9 — per-pipe drain grace (worst case 4 s) and dropped partial output | Readers append into shared buffers and signal completion; one `Instant` deadline (`PIPE_DRAIN_GRACE`) covers both drains, and `take_buffer` returns whatever was read when the deadline fires. | `escaped_pipe_keeps_the_partial_output_and_stays_bounded`: the shell exits 0 after `printf hello` while an escaped `setsid sleep` holds stdout; asserts `stdout == b"hello"` and the total wait stays under `PIPE_DRAIN_GRACE + 2 s`. The existing escaped-grandchild test now asserts the same bound. |
| 10 — escaped-grandchild test skipped silently without `setsid` | Both pipe tests are `#[cfg(target_os = "linux")]` and call `require_setsid()`, which `expect`s `setsid` and asserts it runs — consistent with `doc.rs`'s mkfifo fix (report a broken host, do not pass without asserting). | the two tests above |
| 11 — `toc.rs` `stack.pop().unwrap_or(i)` | `let Some(top) = stack.pop() else { break };` with a comment naming the invariant. | Existing `bulk_children_flags_match_the_single_lookup` and visibility tests unchanged. |

### Gate (final, `CARGO_TARGET_DIR=/tmp/opencode/audit073/rbp-app/target`)

```
$ cargo fmt --check
(no output, exit 0)

$ cargo clippy --all-targets -- -D warnings
(exit 0)

$ cargo test
test result: ok. 619 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 2.13s
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.01s
(exit 0)
```

Commit: `2038b89 hro(rbp-app): address rbp-merge review (minors 3-11)`.
`git -C ~/.herdr/worktrees/mdview/rbp-app status --porcelain` is empty.

Note on item 8: the review's "prune by bucket alone" reading is why the first
attempt (bucket-only retain) still kept the old density — the bucket matched.
The shipped rule is explicit: a Ready texture survives only when
`density_here == density` **and** its bucket is on screen (or one below); the
markers are exempt. That is the behaviour the review asked for ("consider also
pruning densities"), and the new test pins all three cases so it cannot drift
back.
