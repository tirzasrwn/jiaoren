# Audit 0.7.3 — summary and fix outcome

Full regression audit of jiaoren **0.7.3** (`a75bca5`) against the suite in this
directory, four parallel workers, 2026-11-28/29. Read-only findings and the
fixes they produced are listed here; the per-area reports hold the evidence.

| Area | Report | Result |
|---|---|---|
| Smoke + conformance A/B/C/E | `results-073-conf.md` | 3 defects, 8 by-design/N/A, no regressions |
| Hostile input + security probes | `results-073-hostile.md` | 43 PASS, 0 FAIL, 4 N/A; both 0.7.2 defects confirmed fixed |
| Performance and scale (3.2 MB) | `results-073-perf.md` | no regression; first paint −0.19 s, peak RSS −35.9 MiB |
| Code and repository | `results-073-code.md` | 0 Critical, 0 High, 5 Medium, 15 Low; gate green |

## Defects fixed on top of 0.7.3

Parser (`src/doc.rs`, `src/justify.rs`, `src/app/image.rs`):

- HTML entities: numeric references and a common named set now decode
  (`&copy;`, `&#35;`, `&#x1F600;`, `&#0;` → U+FFFD, Windows-1252 range).
- Footnote definitions render as literal prose; the indented continuation and
  its fence no longer become a top-level code block.
- Block-level raw HTML keeps and escapes its text (`<div>`, `<summary>`,
  adjacent cells separated); `script/style/iframe/object/embed/math/noscript`
  content, comments, CDATA, PI and DOCTYPE stay dropped.
- Document and image reads reject non-regular files (FIFO, `/dev/stdin`) and
  enforce the size cap during the read.

Cache and render (`src/mermaid.rs`, `src/download.rs`):

- `--clean-cache` refuses a symlinked cache root and never follows entry
  symlinks; the startup prune does not recurse through a symlinked `chromium`.
- Cache privacy fails closed, including `cached()`; a cached `mermaid.min.js` is
  hash-verified; the managed Chromium must be a regular file owned by the user.
- mermaid.js install is single-flight per process with unique temp names,
  verify-before-rename; downloads are counted while streaming and aborted at the
  cap instead of filling the disk.
- Only deterministic render failures are cached (parse/lexical errors, no-SVG
  after a clean exit); transient failures retry. Timeout kills the process
  group and always waits/joins; oversized error text is truncated;
  `slice_svg` can no longer panic.

App (`src/app/**`, `src/prefs.rs`):

- `#fragment` lookup percent-decodes and slugs like the recorded anchor, with
  GitHub-style `-1`/`-2` duplicate suffixes.
- A failed `]`/`[` load keeps the current document and names the file that
  failed; a failed first-run download no longer blames Chromium and does not
  open the diagram gate (no retry storm).
- Prefs writes are debounced with a repaint armed, so an idle app still flushes;
  exit still flushes.
- Docs corrected (Esc/Ctrl+C order, `]`/`[` wording, audit-suite static SVG,
  `x-www-browser`), texture caps shared, `AGENTS.md` pre-release checks added.

## Deliberately not changed

- `T-CM-076` long code lines wrap: documented design choice, fixture EXPECT
  still asks for horizontal scrolling.
- `T-MM-070` frontmatter `theme:` ignored: the viewer owns the diagram palette.
- `T-UN-004` ZWJ/regional-indicator emoji split: epaint outline rasterizer limit.
- `C-10` write-only `cache_artifacts` index, `C-16` missing historical release
  tags, `C-19` `cargo audit`/MSRV run: out of the fix scope (C-19 is now a
  documented pre-release step).

## Gate after the fixes

```
cargo fmt --check                          exit 0
cargo clippy --all-targets -- -D warnings  no issues
cargo test                                 600 passed, 0 failed, 6 ignored (bin)
                                           5 passed (tests/cli.rs)
```

The 6 ignored tests need fonts or a headless Chromium and are documented in
`results-073-code.md`.
