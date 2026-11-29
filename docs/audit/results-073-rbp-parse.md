# RB-P — rust-best-practices audit: `src/doc.rs`, `src/justify.rs`, `src/search.rs`

Base: `7e03751` (master after the 0.7.3 audit fixes), branch `orch/rbp-parse`.
Read-only audit. Scope: the three files above and their `#[cfg(test)]` modules.
Skill: `rust-best-practices` — `/home/developer/.agents/skills/rust-best-practices/references/chapter_01..09.md`.

Baseline checks run: `cargo clippy --all-targets -- -D warnings` → "No issues found";
`git status --porcelain` → empty. Every finding below is therefore *past* the
`all`+`perf` clippy gate (they are design/alloc-level; `needless_collect` and
`redundant_clone` are nursery lints, not enabled here).

## 1. Verdict

The three modules stand up well against the skill: errors are a real
`thiserror` enum (`DocError`, doc.rs:12-39) with no `unwrap`/`expect` outside
tests (ch4 §4.2-§4.3), pointer choices are correct for a single-threaded UI
(`RefCell<HashMap<_, Rc<_>>>` thread-local at justify.rs:63-68, `Arc<Galley>`
returned by egui, `Rc<str>` link targets — ch9 §9.1-§9.2), and `search.rs` is
small, documented, allocation-aware and Copy-correct (ch1 §1.2, ch3 §3.4).
The strongest chapter is ch4/ch9; the weakest is **ch1 §1.8**: `prepare()`
(doc.rs:731-1182) re-implements the existing `push_placeholder` helper seven
times and the "first 16 hex chars" id ritual eight times, and four `///` blocks
are attached to the wrong item (the weakest ch8 spot too). Performance findings
are confined to `justify.rs`, where the paint path recomputes per-frame work
that could be computed once at fragment-build time.

## 2. Findings

| ID | sev | chapter | file:line | what | why it matters | fix direction | effort |
|---|---|---|---|---|---|---|---|
| RB-P-01 | High | ch1 §1.6 | doc.rs:731-1182 | `prepare()` is one 452-line function: `while i < lines.len()` → `match open.take()` → the `None` arm holds eight sibling block detectors (footnote, raw HTML, quote-mermaid, quote-table, table, list, paragraph/setext, blockquote, ATX) nested four levels deep, sectioned by narrative comments ("Footnotes are unsupported…", "Table block: …", "List block: …") and carrying three `'outer: continue`-style `i = j; continue;` exits. | Every parser change lands in the hardest-to-read function in the module; the step comments are exactly the ch1 §1.6 trigger for splitting. | Extract `fn take_footnote(lines, i, ctx) -> Option<(usize, () )>`, `take_raw_html`, `take_quote_table`, `take_table`, `take_list`, `take_paragraph`, `take_atx`, each returning `Option<(next_i, Emitted)>`; `prepare` keeps only the fence state machine and the dispatch. While splitting, replace `let mut open: Option<(char, usize, String, String)>` (doc.rs:750) with a named `struct OpenFence { ch: char, len: usize, info: String, open_line: String }` — the 4-tuple is currently explained by a comment at 749-750 and destructured in four places. | L |
| RB-P-02 | Medium | ch1 §1.8 | doc.rs:822-825, 851-854, 901-906, 943-946, 1024-1027, 1035-1040, 1090-1093 | Seven inline copies of `if !out.is_empty() && !out.ends_with("\n\n") { out.push('\n'); } out.push_str(&format!("<tag id=\"{id}\">\n\n"));` — byte-for-byte the body of `push_placeholder` (doc.rs:461-466), which the other six call sites already use. | Same decision, seven times: a change to placeholder framing has to be made in eight places, and the copies hide which tag each path emits. | Call `push_placeholder(&mut out, "mermaid"/"mdtable"/"mdlist"/"mdimg"/"mdpara"/"mdquote", &id)`. Pure deletion, ~21 lines → 7; keeps the explained blank-line rule in one place. | S |
| RB-P-03 | Medium | ch8 §8.3 | doc.rs:313-317, 702-710, 1184-1190, 1909-1913 | Four `///` blocks describe the *next* item, not the one they are attached to. `/// Stable 16-hex-character id for a heading's level, text and occurrence.` (313) sits on `slug`, leaving `heading_id` (395) undocumented; "Drop the 1–3 space hanging indent…" (702-704) sits on `paragraph_line` while `strip_hanging_indent` (724) has none; `/// Parse a full table block … Malformed blocks return `None` …` (1184-1187) sits on `push_verbatim_block`, so `parse_table_block` (1367) looks like it has no contract; 1909-1913 merges `is_standalone_image_start`'s doc into `collect_reference_definitions`. | Stale/misplaced docs are worse than none (ch8 §8.4): a reader editing `push_verbatim_block` is told it validates delimiter rows, and `heading_id`'s contract ("occurrence disambiguates repeated headings") is invisible. | Split each block: move 313 to `heading_id`, 702-704 to `strip_hanging_indent`, 1184-1187 to `parse_table_block`, 1909-1911 to `is_standalone_image_start`; re-read each sentence against the body before moving. | S |
| RB-P-04 | Medium | ch1 §1.8 | doc.rs:183, 231, 242, 248, 279, 310, 398, 408 | Eight copies of the id ritual `let hex = blake3::hash(canon.as_bytes()).to_hex(); hex.as_str()[..16].to_string()` inside `quote_id`, `diagram_id`, `table_id`, `paragraph_id`, `list_id`, `hash_image`, `heading_id`, `code_id`. | One decision ("ids are the first 16 hex chars of a stable canonical string") expressed eight times; the truncation width is a load-bearing contract for placeholder ids. `to_hex()` also allocates 64 chars per id for 16 used. | `fn hash16(canon: &str) -> String` (doc.rs near `hash_image`) and call it from all eight; `heading_id` can then drop its intermediate `format!`. | S |
| RB-P-05 | Medium | ch3 §3.4 | justify.rs:933, 941-975 | `fragment_plan` allocates a fresh `String` per painted word, per block, **per frame**: `text: run.text.clone()` for code runs (933) and `buf.push(ch)` for each non-code word (941-963). | The paint path runs every frame in egui immediate mode; the source `run.text` already outlives the plan, so the copy buys nothing. It is the largest self-inflicted allocation on the paint path (galley layout per word is inherent to justification, this is not). | Make `PlanFragment<'a> { text: &'a str, … }` — the offsets are already computed by `RecordedCursor`, so byte ranges within `run.text` are available. `Frag.text` can stay `String` (one moved allocation instead of a clone) or become `Cow<'a, str>` if the full win is wanted; `split_overwide` (1632-1672) is the only place that must own new substrings. | M |
| RB-P-06 | Medium | ch3 §3.4 | justify.rs:1500, 1557, 1688, 1747; 1506-1514, 1707-1715 | `frag.text.chars().count()` is recomputed four times per fragment per row per frame; the selection chip (1506-1514) and `range_span` (1707-1715) additionally build `prefix: String` and `piece: String` with `.chars().take().collect()` and lay out two extra galleys per intersecting range per frame. | O(word length) work and 2 heap allocations + 2 font layouts repeated for every visible match/selection on every repaint; a page with a live search highlight pays it per frame. | Store `chars: usize` on `Frag` (set once in `push_frag` and `split_overwide`) and use it at all four sites. For the prefix/point measurement, measure once per (frag, split point) and reuse, or cache the measured prefix width on the `Frag`. No behavior change. | M |
| RB-P-07 | Medium | ch3 §3.2 | justify.rs:1778 | `link_is_safe` does `url.trim().to_ascii_lowercase()` — a fresh `String` per call; called once per link fragment per frame (1824) and again on every click (1808). | Pure per-frame allocation for a three-way prefix test; links are dense in technical documents. | Compare heads without allocating: `url.get(..8).is_some_and(\|s\| s.eq_ignore_ascii_case("https://")) \|\| …` for the four accepted prefixes. Guard order (`javascript:`, `data:`, `file:`) is unchanged. | S |
| RB-P-08 | Medium | ch5 §5.1 | doc.rs:4327-4334 | `document_at_the_limit_still_opens` writes `"# hi\n"` (5 bytes) and asserts it reads back. The file is nowhere near `MAX_DOC_BYTES` (32 MiB), so the behavior in the test name — the boundary — is never exercised; the test cannot fail for the case it claims. | False confidence in the one guard that protects the viewer from allocating an unbounded document; the neighbouring `oversized_document_is_rejected_before_reading` does test `MAX_DOC_BYTES + 1` via `set_len`. | Test the exact boundary: `File::create` + `set_len(MAX_DOC_BYTES)` (sparse, no 32 MiB write) and assert `read_doc` returns `Ok` with a length-checked read, or rename this one to `small_document_opens` and add the boundary case beside it. Keep exactly one behavior per test. | S |
| RB-P-09 | Medium | ch1 §1.1 | doc.rs:2108-2141 (esp. 2121, 2134, 2140) | `reference_or_inline` returns `Option<(String /*replacement*/, String /*url*/, usize)>`; both callers discard the url — doc.rs:2069 literally says `let _ = url;` and 2074 binds `_url`. The url is produced by `refs.get(&normalize_ref(&id))?.clone()` (2134), a `String` clone per reference link. | A dead return value kept alive by a `.clone()` on the hot preparse path; `let _ = url;` is the tell that the signature is wrong. | Return `Option<(String, usize)>` (the inline branch already knows it needs no url) and drop the clone at 2134. | S |
| RB-P-10 | Low | ch1 §1.5 | doc.rs:450-451 | `is_thematic_break` collects `let marks: Vec<char> = t.chars().filter(…).collect()` then checks `marks.first()` and `marks.iter().all(…)`. Called per line via `is_paragraph_start` (422) and `list_marker` (1853). | One heap allocation per scanned line for a three-way predicate; the decision is a pure iterator fold. | `let mut marks = t.chars().filter(\|c\| !c.is_whitespace()); let Some(m) = marks.next() else { return false }; matches!(m, '-' \| '*' \| '_') && marks.all(\|c\| c == m)` — note the count check folds into `all` plus "at least 3", so keep a counter if the `>= 3` rule must stay. | S |
| RB-P-11 | Low | ch3 §3.4 | doc.rs:1730 | `is_block_boundary` calls `split_row(t)` (Vec<String> + one String per cell + a `replace` pass) only to ask "is this line a delimiter row?". Runs for every `-`/`*`/`+` line while scanning tables (877-884) and lists. | Allocating parse machinery for a boolean shape test on a per-line path. | `fn is_delim_row(line: &str) -> bool` walking chars: strip the optional edge pipes, split on unescaped `\|`, require each cell to be `-`/`:` only. `looks_like_delimiter_row` (1436-1442) becomes `is_delim_row` with a `cells.len() > 1` guard. | S |
| RB-P-12 | Low | ch1 §1.5 | doc.rs:1428 | `cells.iter_mut().for_each(\|c\| *c = c.replace("\\\\\|", "\|"))` — `str::replace` allocates a new `String` even when the needle is absent, for every cell of every row. | Most rows contain no escaped pipe, so this is an allocation per cell for nothing. Also mixes `iter_mut().for_each` with the plain `for` loops used above. | `for c in &mut cells { if c.contains("\\\\\|") { *c = c.replace("\\\\\|", "\|"); } }`. | S |
| RB-P-13 | Low | ch1 §1.3 | justify.rs:1121-1126 | `Marker::label` matches `Marker::Task(true, ordered) \| Marker::Task(false, ordered)` and then recovers the flag it just destructured with `matches!(self, Marker::Task(true, _))`. | A `match` that throws away a bound value and re-tests the scrutinee — the exact pattern ch1 §1.3 warns about (match to destructure, once). | `Marker::Task(done, ordered) => { let boxed = if done { "☑" } else { "☐" }; … }`. | S |
| RB-P-14 | Low | ch5 §5.1 | justify.rs:2031, 2049, 2072, 2086, 2099; doc.rs:3758, 3777, 3795, 3816, 3828, 3854, 4056, 4385 | The identical `joined` closure (`parse_inline(s).iter().map(\|r\| r.text.as_str()).collect::<String>()`) is copy-pasted five times in `justify::tests::parse`; the identical prose-flattening setup (`p.paragraphs.values().cloned().collect::<Vec<_>>().join("\n")`) eight times in `doc::tests`. | Shared *setup* is exactly what ch5 §5.1 allows to be factored (assertions must stay inline); eight copies mean a change to how prose is flattened touches eight tests. | One `fn joined(src: &str) -> String` in the `parse` test module and one `fn prose(p: &Prepared) -> String` in `doc::tests`; leave every assertion where it is. | S |
| RB-P-15 | Low | ch5 §5.1 | doc.rs:2620-2629, 2982-2994, 3008-3026; justify.rs:2402-2413; search.rs:386-394 | Tests asserting five or more unrelated behaviors: `backtick_info_string_cannot_contain_a_backtick` (5 asserts, two fence kinds), `delimiter_cells_must_be_hyphens_with_optional_edge_colons` (7 asserts mixing `is_delim_cell` and `parse_table_block`), `block_structures_stop_a_table_run` (8 asserts over two documents), `lines_touching_a_split_token_are_not_stretched` (mixes `justify::touches_split` and `justify::justified_grow`), `empty_pattern_has_no_status` (pattern, hits, `next`, `current_match`). | ch5 §5.1/§5.4: a failure points at eight candidate causes; the name only describes the first. | Split by behavior (`is_delim_cell_…` vs `parse_table_block_rejects_…`; `touches_split_…` vs `justified_grow_…`) or table-drive the inputs with a named case per behaviour inside a single test that asserts per case. | S |
| RB-P-16 | Low | ch5 §5.1 | doc.rs:2745 | `fn id_is_stable_and_content_sensitive` (in `mod fences`) exercises only `diagram_id`; `code_id` has its own test at 2737. The name says "id", not which one. | Test names are the test index (ch5 §5.1); `mod fences::id_is_…` reads as if it covered every id. | Rename to `diagram_id_is_stable_and_content_sensitive` (or drop it in favour of a shared `mod ids` with one test per id function). | S |
| RB-P-17 | Low | ch5 §5.3 | doc.rs:4337-4349 | `fifo_document_is_rejected_instead_of_blocking` shells out to `mkfifo`; when that fails it prints `"mkfifo unavailable; skipping"` and `return`s — a *pass*. | A green test that asserts nothing on the platform where it cannot run; ch5 §5.3 says mark unrunnable tests `#[ignore = "reason"]`, not silently pass. | `#[cfg(unix)]` gate + treat a missing `mkfifo` as a failure (`.expect("mkfifo is required to test FIFO rejection")`), or `#[ignore = "needs mkfifo"]` so the skip is visible in `cargo test` output. | S |
| RB-P-18 | Low | ch1 §1.1 | doc.rs:2323 | `rewrite_images` computes `let full = doc_dir.join(target);` (a `PathBuf` allocation plus a join) *before* the `skip` branch, and never uses it when `skip` is true (remote/`data:`/absolute targets). | Allocation for targets that are deliberately never touched, on the per-image path. | Move `let full = doc_dir.join(target);` into the `else if`/`else` arms (or compute it after `if skip { … continue; }`). | S |
| RB-P-19 | Low | ch8 §8.7 | justify.rs:1145-1148, 1154-1159 | `pub struct CharSpan` and `pub struct PaintedBlock` document the type but not their fields (`start`/`len`/`rect`, `height`/`rect`/`chars`/`interactives`), while every neighbouring struct (`Run`, `Frag`, `Word`, `PlanFragment`, `Marker`) documents each field. | Inconsistent API docs at the one module boundary other modules read (`chars` is a hit-testing map, `interactives` suppresses selection — both non-obvious). | Add `///` per field, copying the intent already stated in the struct-level comments and in `paint_at` ("char map for selection hit testing", "pressing these must not start a selection"). | S |
| RB-P-20 | Low | ch1 §1.8 | doc.rs:2080-2088 | `expand_links` treats **any** `<` as the start of a tag: `if let Some(end) = rest.find('>') { out.push_str(&rest[..=end]); … }`. So `1 < 2 … https://x.test … > end` is copied verbatim and the URL inside is never linkified. The "is this a tag-like `<…>`?" decision already exists twice — `doc::slug_tag_len` (364-375, rejects autolinks) and `justify::html_tag_len` (768-775) — and this is the third site, implemented as "the next `>`". | Third occurrence of the same decision (Rule of Three reached), currently the loosest one; the visible effect is a silently missed autolink, and the comment above it ("Inline HTML and autolinks: copy the tag verbatim") describes the intended narrow rule, not the implemented one. | Guard the branch with the existing shape test (after `<`, require `is_ascii_alphabetic()` or `/`/`!`/`?`, then the next `>`), i.e. reuse/hoist `slug_tag_len`'s predicate instead of `find('>')`. | S |

Severity counts: **1 High, 8 Medium, 11 Low, 0 Critical.** No finding is a bug
that loses or corrupts document content; the closest to a behavior bug is
RB-P-20 (missed linkification), which affects rendering, not stored text.

## 3. Deliberate, leave alone

- `unwrap`/`expect` outside tests: none. Every fallback in scope uses `unwrap_or`, `unwrap_or_else`, `unwrap_or_default` or a `let … else` (doc.rs:579, 662-663, 971, 1149, 1502; justify.rs:338, 615, 625, 679, 788) — the repo's zero-`unwrap` rule holds, so ch4 §4.2 needs no work here.
- `#[expect(clippy::too_many_arguments, reason = "…")]` at justify.rs:996-999 and 1378-1381 — this is ch2 §2.4 exactly: `expect` (not `allow`) plus a written reason.
- `thread_local! RefCell<HashMap<String, Rc<Vec<Run>>>>` (justify.rs:63-83) — single-threaded UI cache; `Rc`/`RefCell` are the correct pointers there and `Arc`/`Mutex` would be pointless cost (ch9 §9.1-§9.2). The wholesale `cache.clear()` on overflow is documented and bounded.
- `RunKind::Link(Rc<str>)` (justify.rs:42) — deliberate refcount bump instead of a `String` copy per painted fragment; correct per ch1 §1.1 "when you have `Arc` or `Rc`".
- `Arc<Galley>` (`Frag.galley`, `layout` at 1092-1097) — egui hands back `Arc<Galley>` and the galley is shared into the painter; not a clone trap.
- `parse_inline_at` (justify.rs:100-251) at 152 lines — a flat left-to-right dispatch where each branch is `flush → push run → advance → continue`. Splitting it would scatter the single-scan invariant; its quadratic risk is explicitly bounded by `MAX_INLINE_DEPTH` (61) plus the memoised cache (63-68). Documented ceiling, leave it.
- Per-word galley layout in `build_words`/`paint_at` — epaint has no justification, so one galley per word is the design (module doc, justify.rs:1-3). Caching layouts is a larger architectural change than this audit should order; RB-P-05/06 only remove work that is *not* inherent to that design.
- `doc::slug_tag_len` vs `justify::html_tag_len` — similar scanners, different decisions (the slug version must keep autolinks visible; the painter version drops every tag). Not coincidental-duplication cleanup (ch1 §1.8); RB-P-20 is about the *third* site that has no rule at all.
- `is_thematic_break`'s whitespace filter, `strip_prose_comments`'s per-line `strip_html_comments` call, `split_row`'s escape scan — small, single-purpose, and the string work is proportional to input; no measurable-by-reading waste.
- `let lines: Vec<&str> = md.split_inclusive('\n').collect()` (doc.rs:752) — required: `prepare` random-accesses lines (`lines[j]`, `rposition`, `lines[i..j]`), so an owned `Vec<&str>` is the right shape.
- `#[cfg(test)] pub fn wrap_words` (justify.rs:594-598) — a thin test entry point for the break-less case; keeps `wrap_words_with_breaks` free of a flag argument (ch1 §1.8 flag-argument smell avoided).
- `search.rs` as a whole: `Hit` is small and `Copy` (ch1 §1.2), the case-sensitive path is zero-copy via `match_indices`, the case-insensitive path reuses one `hay` buffer, `block_highlights` binary-searches with `partition_point` instead of scanning. Its per-call `Vec<((usize,usize))>` return is what `MatchHighlight` needs — leave it.

## 4. Top 5 if you only do five

1. **RB-P-03** (S) — repoint the four misplaced `///` blocks. Smallest change with the highest risk removed: today two functions (`heading_id`, `parse_table_block`) look undocumented and one (`push_verbatim_block`) is documented as something it is not.
2. **RB-P-02** (S) — replace the seven inline placeholder emissions with `push_placeholder`. Pure deletion, no behavior change, and it makes RB-P-01's split smaller.
3. **RB-P-07** (S) — drop the `to_ascii_lowercase()` in `link_is_safe`. One per-frame allocation per link removed for a three-prefix test.
4. **RB-P-06** (M) — cache the fragment char count and stop rebuilding `prefix`/`piece` per match per frame. Removes four O(n) recounts and two galleys per highlighted range, every repaint.
5. **RB-P-01** (L) — split `prepare()` into `take_*` helpers. Do it last and on a green suite: it is the structural change, and items 1-3 shrink the diff and remove the copy-paste inside the function being split.

---

# Addendum — fix round (branch `orch/rbp-parse`, base `7e03751`)

All 20 findings were implemented; none were skipped. Each landed as one focused
commit. The infra report's `clippy::redundant_clone` at `src/justify.rs:808`
(`mono_style.family.clone()`, the family is moved in the other match arm) is
fixed in the first commit.

## Per-ID outcome

| ID | outcome | commit | note |
|---|---|---|---|
| RB-P-01 | done | `4858534` | `prepare` is now ~70 lines (was 452). New `Prep` walk state, `take_block` (order documented in one place), nine `take_*` methods, `push_heading` (setext + ATX) and `expand_table_cells` (quoted + top-level) each replace two copies; the fence tuple became `OpenFence`. |
| RB-P-02 | done | `2a1553e` | 7 inline emissions → `push_placeholder`; the type-7 HTML rationale moved into its doc comment (−34/+10 lines). |
| RB-P-03 | done | `a4c1b80` | All four doc blocks reattached (`heading_id`, `strip_hanging_indent`, `parse_table_block`, `is_standalone_image_start`). |
| RB-P-04 | done | `3bc9a21` | `short_id` names the id format; `hash_image` (an exact duplicate) is gone. |
| RB-P-05 | done | `a3330a0` | `PlanFragment<'a>.text: &'a str`, `Frag<'a>.text: Cow<'a, str>`, `Word<'a>`; `fragment_plan` slices the run text by byte offset instead of pushing chars into a `String`. Only `split_overwide` produces owned pieces. |
| RB-P-06 | done | `4703394` | `Frag.chars` cached at build time (4 recount sites gone); selection/highlight rects measure `&text[..a]` / `&text[a..b]` via a new `byte_at` instead of collecting two Strings per fragment. |
| RB-P-07 | done | `4692142` | `link_is_safe` compares the three prefixes with `eq_ignore_ascii_case`, no lowercased `String`. |
| RB-P-08 | done | `a57ef8f` | Boundary test now uses a sparse file of exactly `MAX_DOC_BYTES` (`set_len`, nothing written) and asserts the read length. |
| RB-P-09 | done | `7a026f6` | `reference_or_inline` returns `Option<(String, usize)>`; the URL is borrowed for the `format!`, `let _ = url;` is gone. |
| RB-P-10 | done | `2e931df` | `is_thematic_break` checks the predicate as the chars arrive. |
| RB-P-11 | done | `2e931df` | New `is_delimiter_row_shape` (no allocation) replaces `split_row` in `is_block_boundary`; `looks_like_delimiter_row` and `split_row` are unchanged for the real parse. |
| RB-P-12 | done | `2e931df` | `split_row` only rebuilds a cell that contains `\|`. |
| RB-P-13 | done | `4692142` | `Marker::Task(done, ordered)` destructures once. |
| RB-P-14 | done | `88a5856` | `justify::tests::parse::joined` (5 copies) and `doc::tests::prose_text` (8 copies, `pub(super)` for `audit_regressions`). Assertions untouched. |
| RB-P-15 | done | `88a5856` | Split: `tilde_fence_info_string_may_contain_a_backtick`, `three_or_more_markers_open_a_fence`, `parse_table_block_rejects_an_invalid_delimiter_cell` (cells test now table-driven), `indented_code_after_a_row_is_not_a_data_row`, `touches_split_detects_pieces_on_this_or_the_next_line` (grow asserts folded into the grow test), `stepping_without_hits_keeps_the_current_match`. |
| RB-P-16 | done | `88a5856` | `fences::diagram_id_is_stable_and_content_sensitive`. |
| RB-P-17 | done | `88a5856` | `#[cfg(unix)]` + `expect`/`assert` on `mkfifo`: a broken environment now fails instead of passing silently. |
| RB-P-18 | done | `2e931df` | `doc_dir.join(target)` is built only for targets that are rewritten. |
| RB-P-19 | done | `4692142` | `CharSpan`/`PaintedBlock` fields documented. |
| RB-P-20 | done | `8f49d30` | New `tag_shape_len` (the shape predicate `slug_tag_len` needed anyway) guards the copy in `expand_links`; `slug_tag_len` is expressed on top of it, so the autolink rejection stays where it belongs. |
| infra `redundant_clone` | done | `f5b93c9` | `FontId::new(…, mono_style.family)`; `cargo clippy -W clippy::redundant_clone` now reports nothing in `doc.rs`/`justify.rs`/`search.rs` (4 hits remain in `src/app/**`, another worker's files). |

## Tests added / changed

New tests (8 net; 600 → 608):
- `doc::tests::read::document_at_the_limit_still_opens` — rewritten to the real boundary (RB-P-08).
- `doc::tests::links::angle_bracket_prose_does_not_hide_later_autolinks` — red first (failed on `values < 10 and see https://x.test > here`), then green (RB-P-20).
- `doc::tests::links::inline_html_attribute_urls_stay_verbatim` — guards the narrow rule the fix keeps.
- `doc::tests::tables::is_delimiter_row_shape_agrees_with_split_row_and_is_delim_cell` — pins the no-alloc predicate to `split_row` + `is_delim_cell` over 10 shapes (RB-P-11).
- Split tests: `tilde_fence_info_string_may_contain_a_backtick`, `three_or_more_markers_open_a_fence`, `parse_table_block_rejects_an_invalid_delimiter_cell`, `indented_code_after_a_row_is_not_a_data_row`, `touches_split_detects_pieces_on_this_or_the_next_line`, `search::tests::state::stepping_without_hits_keeps_the_current_match`.
- Renamed: `fences::id_is_stable_and_content_sensitive` → `diagram_id_is_stable_and_content_sensitive`.

RB-P-05/06/01 are behavior-preserving refactors covered by the existing suite
(608 tests, including every preparse/paint-offset test); no new test was
invented for them. RB-P-08 was strengthened rather than red-first: `read_doc`
already allowed exactly `MAX_DOC_BYTES`, so the old test was merely not reaching
the code it named.

## Gate (final tree)

```
$ CARGO_TARGET_DIR=/tmp/opencode/audit073/rbp-parse/target cargo fmt --check
fmt rc=0
$ CARGO_TARGET_DIR=… cargo clippy --all-targets -- -D warnings
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.13s
$ CARGO_TARGET_DIR=… cargo test
running 614 tests
test result: ok. 608 passed; 0 failed; 6 ignored; 0 measured; 0 filtered out; finished in 0.30s
running 5 tests
test result: ok. 5 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
```

The 6 ignored unit tests are pre-existing (`src/fonts.rs` ×4 need local Nerd
Fonts, `src/mermaid.rs` ×2 need headless chromium) and out of this scope.
`git status --porcelain` is empty. 13 commits, no push/merge/rebase, no repo git
config touched.

## Notes / deviations

- RB-P-15 folded the `justified_grow` assertions of the mixed test into the
  existing `gaps_grow_at_most_twice_the_space_width` test instead of creating a
  third grow test: one behavior, one home.
- RB-P-11 keeps `split_row`-based `looks_like_delimiter_row` for the per-block
  rejection path (called once per candidate block, and it needs the looser
  "only `-` and `:`" rule); only the per-line boundary scan switched to the
  allocation-free predicate. The equivalence test covers both readings.
- RB-P-01's `take_block` uses an `or_else` chain for the claim order; an array
  of `fn` pointers read better but tripped `clippy::type_complexity`, and the
  chain keeps the order visible in one expression without an `#[allow]`.
