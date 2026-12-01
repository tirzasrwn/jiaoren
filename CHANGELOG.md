# Changelog

All notable changes to jiaoren. Versions follow [SemVer](https://semver.org/).

## 0.8.0 — 2026-12-01

### Added

- The window title is `jiaoren - <open file>` for the window manager, and it
  follows `]`/`[` navigation to another document.

## 0.7.6 — 2026-11-29

### Fixed

- An angle autolink at the start of a line (`<https://example.com>`,
  `<mailto:me@example.com>`) is paragraph text again instead of a raw HTML block
  that swallowed the URL.
- A paragraph whose first line starts with inline HTML (`<b>…`), 1–3 spaces,
  `#nospace` or an interior `|` stays one paragraph instead of splitting in two.
- Unterminated `<!--` runs and long `<`/`&#` runs parse in linear time; the same
  flood used to cost minutes on a 1 MB document (quadratic re-scan).
- Inline markup inside a link label renders as format, not literal markers:
  `[**bold**](url)` is bold, `~~a [b](u)~~` is struck, not `**bold**` text.
- `` ` a ` `` drops one edge space like CommonMark; an autolink after `(`,
  `*`, `_`, `~` links; a reference title on the line after the destination is
  consumed; `<my file.md>` destinations keep their brackets while `a>b`
  destinations stay bare.
- The legacy `state.toml` migration reads only a regular file of bounded size,
  so a FIFO or a device symlink there can no longer hang startup or allocate
  until the process is killed.
- The state directory and database are owner-only (`0700`/`0600`): the recent
  document list is no longer world-readable.
- Saved positions survive a document path that is not valid UTF-8, two windows
  no longer erase each other's positions, and a corrupt non-finite offset is
  dropped instead of being restored and re-saved forever.
- Rebuilding the cache index runs in one transaction (a warm cache of a few
  thousand SVGs no longer freezes the window at startup).
- A read error while verifying the cached mermaid.js keeps the good copy
  instead of deleting it; the Chromium scratch page URL is escaped, so a `#` or
  `?` in the cache path no longer produces permanently cached render errors.
- Duplicate heading anchors are numbered in constant time per heading instead of
  re-probing every earlier suffix on every frame (a document with thousands of
  repeated headings used to freeze the viewport at ~2.5 s/frame).
- The image zoom overlay is clamped to the same GPU texture limits as diagrams,
  instead of requesting a 9000×4500 upload for a large image at high zoom.
- A diagram download worker that dies without a verdict shows an error instead
  of "preparing diagrams…" forever; a failed raster no longer jumps the scroll
  when the same diagram later succeeds; a file switch starts with an empty jump
  history.
- A non-UTF-8 argument exits with the documented status 2 and a readable error
  instead of panicking (status 101); `--` ends option parsing, so a file whose
  name starts with `-` can be opened.
- `jr --version` names the browser that will actually run (override, system or
  managed) and no longer claims an unusable override; the light theme's Mermaid
  note text is readable (5.17:1, was 2.31:1); Noto CJK/Arabic/Hebrew fallbacks
  are registered even before a FiraCode face exists.

### Changed

- README: entity decoding and the development gate now match the code (common
  named entities and numeric references decode; `--all-features` and the
  Chromium-only `--ignored` note are gone).

## 0.7.5 — 2026-11-29

### Fixed

- Tables laid their columns out from the html hook's available width (the scroll
  content width) instead of the document's reading column, so a wide table
  overflowed the page and kept widening it; they now follow the column like
  every other block.
- A word that mixed inline styles (`` `code`, ``) was never split when it was
  wider than its table cell, so its text bled over the next column; over-wide
  words now break at style boundaries too.
- HTML entities in prose (`&amp;`, `&nbsp;`, numeric references) render as their
  characters instead of staying literal.
- Footnote definitions stay literal text instead of being dropped or reflowed
  into the body.
- Text inside block-level HTML (`<div>`, `<table>`, …) is kept and drawn instead
  of disappearing.
- Non-regular inputs (a FIFO, `/dev/stdin`, `<(…)` process substitution) are
  rejected with a clear "not a regular file" error instead of being read as a
  document.
- One mermaid.js download per process: concurrent diagrams and windows in the
  same process share it instead of each fetching its own copy.
- A transient Mermaid render failure is not cached, so the next attempt or
  launch tries again; a timed-out Chromium process tree is killed, and an
  oversized error message is truncated instead of flooding the document.
- `#fragment` links resolve like GitHub anchors: uppercase, spaces and
  percent-encoded fragments (`#Getting-Started`, `#my%20heading`) reach their
  heading, and duplicate headings answer to `-1`, `-2`, …
- A file that cannot be read (non-UTF-8, too large, unreadable) no longer
  replaces the open document: `]`/`[` keeps the current file and reports why the
  target failed.
- A failed mermaid.js download is reported as such instead of blaming Chromium,
  and diagrams show that reason instead of each retrying the download.
- A `<` in prose no longer hides a later autolink: `values < 10 … https://x.test
  > here` linkifies the URL instead of copying the whole angle-bracket run
  verbatim.
- Zoom and theme changes are written to the database once after a short pause,
  not on every key press, and the write happens without waiting for more input.

### Changed

- `esc`/`ctrl+c` help and README now match the code: the search prompt is
  cancelled before the selection is copied.
- `]`/`[` documentation says a new file opens at the top and a revisit returns
  to the saved position.
- The audit suite describes Mermaid output as a static SVG (animations are not
  run) instead of a suspended-animation SVG.
- Diagram texture caps are defined once (8192 px side, 16 Mpx) and shared by the
  raster and bucket code instead of two drifting copies.

## 0.7.4 — 2026-11-29

### Changed

- Internal cleanup of the justify module, with no visible change: the selection
  highlight span is a named helper next to the search-match span, the paint test
  drives `build_words` instead of a copy of its grouping rule, and the word
  helpers are private.

## 0.7.3 — 2026-11-28

### Fixed

- Heading anchors keep the visible text: an inline link or autolink no longer puts
  its URL in the slug, and `#fragment` jumps resolve against the same slug.
- `~~~three tildes~~~` stays literal instead of showing the tildes *and* a
  strikethrough.
- A bare `\r` now ends a line instead of merging the words around it.
- A malformed table delimiter row (`| :-: | -:- |`) stays literal text; the
  lenient library fallback no longer accepts it as a table.
- HTML comments are stripped from every prose path: paragraphs, pipe paragraphs,
  quoted text, list items, and the raw fallback for lists with an image or inline
  HTML.
- Sequence diagrams keep their quoted participant aliases (`"Service A (v2.1)"`),
  including the ambiguous case, and the autonumber digits are readable on the
  badge in both themes.
- Hebrew text renders shaped instead of tofu: Noto Sans Hebrew is loaded as a
  fallback next to Noto Sans CJK and Arabic.

### Changed

- Mermaid diagrams keep the viewer's palette; a frontmatter `theme:` is
  documented as intentionally ignored.
- `PageUp`/`PageDown` scroll a page like `space`/`b` and repeat while held; they
  are inert while the search prompt is open. The key help lists them once.

### Known limits

- Emoji stay split: epaint draws vector outlines only, so colour bitmap (CBDT)
  emoji fonts and ZWJ/flag sequences cannot render as a single glyph.

## 0.7.2 — 2026-11-28

### Fixed

- Tables stay aligned when zoomed out: grid row spacing and minimum column
  widths now scale with the document zoom instead of keeping full-size gaps.
- The table and code copy icons scale with the document zoom instead of staying
  full size over tiny text.
- Link underlines and strikethrough rules scale with the text instead of staying
  a full-size 1 px bar when zoomed out.
- Document block spacing and widget minimum heights scale with the zoom, so
  paragraph and element gaps no longer overwhelm zoomed-out text.

## 0.7.1 — 2026-11-28

### Fixed

- All overlays, chips and tooltips appear immediately: egui's animation time
  is zero and every overlay sets `fade_in(false)`.
- Tooltips, the `?` shortcut overlay, the heading index and the zoom overlay are
  plain square surfaces: no rounded corners, border or shadow.
- The zoom overlay keeps its window panel but drops the inner padding, so a
  picture reaches the panel edges and is clipped there when zoomed. A click on
  the dim background outside the panel still closes it.
- Holding `}` at the end of the document no longer pushes the scroll offset past
  its limit and fights the clamp.

## 0.7.0 — 2026-11-28

### Added

- `0` resets the zoom overlay to 1× and `a` resets and centres the picture, for
  both diagrams and images.
- Persisted state and cache metadata in one SQLite database at
  `$XDG_DATA_HOME/jiaoren/jiaoren.db` (else
  `~/.local/share/jiaoren/jiaoren.db`): zoom, theme, per-document positions and
  an index of cached SVG renders, `mermaid.min.js`, fonts and Chromium.
- One-time import of the legacy `state.toml` zoom, theme and positions on first
  launch; the file is deleted after a successful import.

### Changed

- State is no longer written to `state.toml`; the database is the only store.
- `--clean-cache` and startup pruning update the cache index, while cache
  payload files (SVG, `mermaid.min.js`, fonts, Chromium) stay on disk. The
  state database is never removed, and the 32 most recent positions are kept.

## 0.6.0 — 2026-11-28

### Added

- `}` / `{` jump to the next / previous block start, repeating while held.
- `ctrl+o` / `ctrl+i` walk a bounded jump list populated by index, anchor,
  search and block jumps.
- Reading positions are saved per document (32 most recent) and restored on
  reopen, `]` and `[`.
- Live reload keeps the heading at the top of the viewport in place when text
  above it changes, plus the committed search pattern and index folds.
- The heading index opens at the section being read.
- `/` starts matching from the block under the viewport and wraps; `↑`/`↓`
  browse the last 20 committed queries.
- A bottom-right chip shows reading progress while scrolled.
- Standalone images draw their Markdown title, falling back to alt text, as a
  caption.
- Inline images and mermaid diagrams are capped to 75% of the viewport height,
  keeping their aspect ratio; click opens the full picture.

### Fixed

- The heading index now reads the section at the viewport's vertical middle, so
  jumping to a heading and reopening the index keeps that heading selected.

### Changed

- Table columns stay flush left by design; alignment markers are documented as
  intentionally ignored.
- The demo GIF now covers the full feature tour.

## 0.5.4 — 2026-11-26

### Fixed

- A list whose markers are indented by two spaces (common in YAML-shaped
  Markdown) is claimed by the justified list painter again instead of falling
  back to the ragged library renderer. Odd indents keep the library path.

## 0.5.3 — 2026-11-26

### Changed

- Refreshed `docs/assets/demo.gif`: it now also shows the heading index with
  fold and jump, the `ctrl+g` path status, the `?` shortcut overlay, zoom and
  pan, `yy`, and the theme switching inside the diagram overlay. The recorder
  runs on a private Xvfb display, so it no longer needs a desktop or i3.

## 0.5.2 — 2026-11-26

### Changed

- Scrolling units follow the rendered text: `j`/`k` move one body line and
  `h`/`l` one monospace column at every zoom instead of a fixed 40 px. A held
  key now repeats only scrolling; `yy`, `gg`, `G`, `r`, `t`, `]`, `[`, Tab and
  quit wait for a fresh press.

### Fixed

- A document with deeply nested emphasis no longer overflows the stack; nesting
  past 32 levels renders the markers literally.
- `    ---` / `    ===` at four-space indent stay a paragraph instead of
  becoming a setext heading and dropping the line.
- Image syntax inside inline code is no longer rewritten to a `file://` URL.
- The table copy button and table links are clickable again: controls are
  sorted by top before the lookup.
- Typing in `/` no longer copies the whole document per keystroke; block texts
  are borrowed and one char buffer is reused.
- Quote blocks no longer clone their spec and re-join their text every frame.
- An invalid-UTF-8 SVG keeps its bytes so the parse error names the encoding.
- Reading a document with a BOM no longer copies the whole file.

## 0.5.1 — 2026-11-26

### Fixed

- `]` / `[` home the new document's reading column again. The horizontal
  offset only homed on the very first frame of a session, so a navigated
  document drew its column one pad to the right.

## 0.5.0 — 2026-11-26

### Changed

- The heading index no longer paints the shortcut hint chip; the `?` overlay
  still lists the keys.

### Fixed

- A window resize keeps the content that was in the middle of the viewport in
  the middle when the reader has panned sideways; at home the column stays
  anchored to its left edge. Above 1× zoom the wider column is no longer
  snapped back to its left edge.
- `t` still switches the theme while a diagram or image zoom overlay is open;
  the overlay redraws in the other theme instead of ignoring the key.

## 0.4.1 — 2026-11-25

### Changed

- The release profile strips symbols and uses thin LTO, and the direct `resvg`
  matches the version `egui_extras` already pulls in: the binary is 15.1 MiB
  instead of 21.3 MB.

### Fixed

- Inline runs are memoised per block and cleared on reload, so a pathological
  line (many unclosed `[` or backticks, dense emphasis) no longer re-parses
  every frame and freezes the window.
- A document larger than 32 MiB is rejected with a message instead of being
  read into memory.
- Opening a link reaps the browser process instead of leaving a zombie per
  click.
- A failed render removes its HTML scratch page and `.tmp` file, and
  `--clean-cache` leaves another instance's fresh `.tmp` files alone.

## 0.4.0 — 2026-11-25

### Added

- `]` / `[` open the next/previous Markdown file in the document's folder,
  wrapping, at the top of the file.
- `o` opens the hovered `http(s)`/`mailto` link in the desktop browser
  (`$BROWSER`, `xdg-open`, `gio open`, `sensible-browser`); other schemes stay
  inert.
- Zoom and theme persist between sessions in
  `$XDG_CONFIG_HOME/jiaoren/state.toml` (or `~/.config/jiaoren/state.toml`);
  `--dark` still wins over a saved light theme.
- A window resize re-homes the reading column, so a resize no longer leaves the
  document off-centre until `a` is pressed.
- `tests/cli.rs` end-to-end CLI tests.
- SHA-256 pinning for every downloaded artifact (mermaid.js, the Chromium zip,
  both FiraCode faces), verified before use; downloads have byte and stall
  caps.
- `examples/demo-2.md` and a refreshed `docs/assets/demo.gif`.

### Changed

- Zoom-driven image re-resizes and SVG raster caps run off the UI thread.
- Block text, cell text and scaled text styles are cached per document instead
  of rebuilt every frame; hit testing searches only the blocks under the
  pointer; off-screen code blocks skip per-line work.
- `+` accepts Shift (Shift+= on most layouts); plain bindings ignore modifier
  chords.
- Per-UID `0700` cache fallback when neither `XDG_CACHE_HOME` nor `HOME` is set.

### Fixed

- Drag-to-select works from gaps and margins, and releasing the drag copies the
  selection while keeping it (so `Esc` clears it instead of quitting).
- Only one highlight at a time: table hover and search fills yield to a live
  selection.
- `h`/`l` in the heading index no longer panic on a document without headings.
- `Ctrl+G` shows the file name first, then the full path.
- Mermaid fences after a plain line get their leading blank line, so diagrams
  no longer silently disappear; indented reference-like lines are kept, a UTF-8
  BOM is stripped, hard breaks at EOF no longer paint a backslash, quoted tables
  expand links like top-level cells, multi-backtick code spans close on an
  equal-length run.
- Chromium renders are killed after a 20 s wall clock; the sandbox is kept when
  the OS can provide one and `--no-sandbox` is only a fallback.

### Known limits

- Per-frame character maps are still recomputed; live search copies the block
  texts once per keystroke.
