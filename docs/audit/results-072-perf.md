# Audit 03 — Performance and Scale: Results (jiaoren 0.7.2)

**Status:** IN PROGRESS. Isolated per-section runs P1–P9 are complete (below).
The full-document run (first paint, `G` to bottom, page latency, peak RSS,
process census) and the final verdict are still pending. This file was saved
and committed as a pause point; it is not the final report.

**Target:** `jiaoren 0.7.2`, `mermaid 12.3.0`, `chromium 158.0.8127.36` (managed),
binary `/home/developer/personal/mdview/target/release/jr` at commit
`9538394` (release build).
**Document:** `docs/audit/audit-03-performance.md` — 3,205,567 bytes, 19,948 lines,
121 Mermaid blocks, 2,000-row table, 2 MB paragraph, 400 math expressions.

## Environment

| Item | Value |
|---|---|
| CPU / RAM | 8 logical cores, 15 GiB RAM (shared with 3 other audit workers) |
| Display | **Xvfb `:95`**, 1920x1080x24, **software GL (llvmpipe)**, no window manager |
| Binary | `target/release/jr`, 17.1 MB, `jiaoren 0.7.2` / `mermaid 12.3.0` |
| Date | 2026-11-28 |
| Caveat | Absolute numbers are **not comparable** to the historical 0.1.0 run (`DISPLAY=:0`, real GPU, idle machine). Treat relative behaviour and order of magnitude as the signal. |

## Method

- **First paint:** launch, poll `xdotool search --name jiaoren`, capture with
  `import -window <wid>`; accept the first capture whose ImageMagick grayscale
  `standard_deviation > 0.008` (non-blank). Timestamp read when that capture is
  read. The app creates its window only after the first frame is prepared, so
  window-mapped ≈ first paint.
- **RSS:** `ps -o rss= -p <pid>` every 0.5 s; peak reported.
- **Process census:** descendants of the app pid only (other workers' `jr`
  processes are excluded): `jr` count and Chromium/headless count.
- **Isolated sections:** the fixture was sliced by line range into
  `/tmp/opencode/perf072/sections/P{1..9}.md` at the `## Pn` boundaries;
  the fixture itself was not modified.
- Scripts: `/tmp/opencode/perf072/{lib.sh,full.sh,section.sh}` (outside the repo).
- TDD does not apply: this is an audit, no source changes.

## Isolated per-section results (measured)

Window resized to 1500x950 after first paint; screenshot taken after the wait.

| Section | First paint | RSS at paint | Files | Peak RSS | Max Chromium | Screenshot |
|---|---:|---:|---:|---:|---:|---|
| P1 prose, 400 sections (249 KB) | 0.650 s | 183.4 MiB | 10 s | 187 MiB | 0 | `section-P1-*.png` |
| P2 2000×8 table (157 KB) | 0.612 s | 220.3 MiB | 10 s | 224 MiB | 0 | `section-P2-*.png` |
| P3 60 code blocks (757 KB) | 0.589 s | 174.9 MiB | 45 s | 181 MiB | 0 | `section-P3-*.png` |
| P4 120 Mermaid diagrams (18 KB) | 0.289 s | 167.8 MiB | 60 s | 184 MiB | 0 | `section-P4-*.png` |
| P5 one large diagram (12 KB) | 0.289 s | 167.0 MiB | 20 s | 174 MiB | 0 | `section-P5-*.png` |
| P6 3000-item + 30-level lists (37 KB) | 0.304 s | 176.4 MiB | 10 s | 180 MiB | 0 | `section-P6-*.png` |
| P7 footnotes/links (51 KB) | 0.352 s | 172.5 MiB | 15 s | 179 MiB | 0 | `section-P7-*.png` |
| P8 2 MB paragraph (1.9 MB) | 0.619 s | 448.3 MiB | 10 s | 452 MiB | 0 | `section-P8-*.png` |
| P9 math (16 KB) | 0.592 s | 172.4 MiB | 8 s | 179 MiB | 0 | `section-P9-*.png` |

Raw run logs are in `docs/audit/evidence-072-perf/section-P*-run.log`; RSS
sample series stayed in `/tmp/opencode/perf072/sec*/rss.txt` (not committed).

Note: P4 shows 0 live Chromium processes in the census after 60 s because the
Mermaid rasters for these diagrams were already in the shared
`~/.cache/jiaoren` cache; the screenshot shows rendered diagrams, not
placeholders. A cold-cache Mermaid batch is not covered by this isolated run
and will be noted in the full-document section.

## Still to measure

- Full 3.2 MB document: first paint, RSS at paint, peak RSS, `G` → first new
  frame, `G` → stable bottom, confirmation line visible.
- 10 Page_Down latency samples (min/median/max).
- Process census during the Mermaid batch.
- Theme switch cost, clean exit, final findings and comparison with the
  historical 0.1.0 numbers.
