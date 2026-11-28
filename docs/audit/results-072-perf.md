# Audit 03 — Performance and Scale: Results (jiaoren 0.7.2)

**Status:** completed. Full document opens in 1.6–3.3 s, reaches the final line
in ~4 s after `G`, page scrolls in ~0.5–0.7 s, peak RSS ~570 MiB. No crash, no
OOM, no section that fails to finish. Two cosmetic nits and one open cold-cache
measurement; no scale defect.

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
| Window | native 800x600 at first paint, resized to 1500x950 for all other shots |
| Mermaid cache | warm: 148 SVG rasters in `~/.cache/jiaoren` (298 MB), so no Chromium was spawned |
| Date | 2026-11-28 |
| Caveat | Absolute numbers are **not comparable** to the historical 0.1.0 run (`DISPLAY=:0`, real GPU, idle machine): this is Xvfb/llvmpipe under 4-worker load. Relative behaviour and order of magnitude are the signal. |

## Method

- **First paint:** launch, poll `xdotool search --name jiaoren`, capture with
  `import -window <wid>`; accept the first capture whose ImageMagick grayscale
  `standard_deviation > 0.008` (non-blank), timestamp read when that capture is
  accepted. The app creates its window only after the first frame is prepared,
  so window-mapped ≈ first paint (window mapped 0.19 s after launch).
- **Latency to content:** after a key, poll the window MD5 *and* the capture's
  standard deviation; "first content frame" = image changed **and** non-blank.
  A changed-but-blank image is a repaint in flight, not a rendered frame (this
  distinction matters for `t`; see Findings).
- **Full render:** after first paint and resize, `G`; report time to the first
  content frame and time to a settled image (same MD5 for 8 consecutive polls at
  250 ms). Confirm the fixture's last line visually.
- **Page latency:** fresh state (top of document), `space`, `date +%s%N` before
  the key, poll until the window MD5 changes; 10 samples; min/median/max.
  `import` costs ~0.15 s per capture, so each sample has a small positive bias.
- **RSS:** `ps -o rss= -p <pid>` every 0.5 s; peak reported. **Process census:**
  descendants of the app pid only (other workers' `jr` processes excluded),
  every 2 s.
- **Clean-state control:** `XDG_DATA_HOME` pointed at a temp directory for the
  full and page runs. The app persists zoom, theme and the per-document scroll
  position in `$XDG_DATA_HOME/jiaoren/jiaoren.db` and resumes it; without
  isolation a second run starts at the bottom and in the last theme, which makes
  page-scroll timing meaningless.
- **Isolated sections:** the fixture was sliced by line range into
  `/tmp/opencode/perf072/sections/P{1..9}.md` at the `## Pn` boundaries; the
  fixture itself was not modified.
- Scripts: `/tmp/opencode/perf072/{lib.sh,full.sh,pages2.sh,run2.sh}` (outside
  the repo). TDD does not apply: this is an audit, no source changes.

## Key metrics (full 3.2 MB document)

| Metric | Result |
|---|---|
| First paint | **1.60 s**, **3.34 s** (two clean-state runs; 1.63 s in the page run) |
| RSS at first paint (nearest 0.5 s sample) | 334–494 MiB |
| Peak RSS observed | **569.8 MiB** (`ps` 583,440 KiB; second run 543.7 MiB) |
| `G` → first content frame at the bottom | **0.92 s**, **1.19 s** |
| `G` → settled bottom frame | **3.96 s**, **4.39 s** |
| Final line visible | yes: `End of Part 3. If you can read this, the document fully rendered.` (`full-bottom-final-line.png`, `full-bottom-light.png`) |
| Page scroll (`space`), 10 samples | 723, 545, 524, 539, 556, 567, 574, 563, 556, 549 ms |
| Page scroll min / median / max | **0.52 s / 0.56 s / 0.72 s** |
| Theme switch `t` → first content frame / settled | **0.91 s / 4.36 s** |
| Process census during run | 1 × `jr` (root); **0** descendants, **0** Chromium/headless in all 605 samples (warm Mermaid cache) |
| Crash / panic / OOM / hang | none; `q` exits status 0 in 0.63–0.83 s |
| Resize 800x600 → 1500x950 | repainted fully in one run; in another the newly exposed band stayed black until the next full frame (`full-resize-bands.png`) |

Raw sample series (`rss.txt`, `census.txt`, `events.txt`, `page_samples.txt`)
stayed in `/tmp/opencode/perf072/{full,run2,pages2}/` (not committed, temp only).
Evidence screenshots are in `docs/audit/evidence-072-perf/`.

## Isolated per-section results (measured)

Window resized to 1500x950 after first paint; screenshot taken after the wait.
"Waited" is the settle time before the `-after.png` shot; peak RSS is over that
window.

| Section | First paint | RSS at paint | Waited | Peak RSS | Max Chromium | Screenshots |
|---|---:|---:|---:|---:|---:|---|
| P1 prose, 400 sections (249 KB) | 0.650 s | 183.4 MiB | 10 s | 187 MiB | 0 | `section-P1-{paint,after}.png` |
| P2 2000×8 table (157 KB) | 0.612 s | 220.3 MiB | 10 s | 224 MiB | 0 | `section-P2-{paint,after}.png` |
| P3 60 code blocks (757 KB) | 0.589 s | 174.9 MiB | 45 s | 181 MiB | 0 | `section-P3-{paint,after}.png` |
| P4 120 Mermaid diagrams (18 KB) | 0.289 s | 167.8 MiB | 60 s | 184 MiB | 0 | `section-P4-{paint,after}.png` |
| P5 one large diagram (12 KB) | 0.289 s | 167.0 MiB | 20 s | 174 MiB | 0 | `section-P5-{paint,after}.png` |
| P6 3000-item + 30-level lists (37 KB) | 0.304 s | 176.4 MiB | 10 s | 180 MiB | 0 | `section-P6-{paint,after}.png` |
| P7 footnotes/links/images (51 KB) | 0.352 s | 172.5 MiB | 15 s | 179 MiB | 0 | `section-P7-{paint,after}.png` |
| P8 2 MB paragraph (1.9 MB) | 0.619 s | 448.3 MiB | 10 s | 452 MiB | 0 | `section-P8-{paint,after}.png` |
| P9 math (16 KB) | 0.592 s | 172.4 MiB | 8 s | 179 MiB | 0 | `section-P9-{paint,after}.png` |

Raw run logs are in `docs/audit/evidence-072-perf/section-P*-run.log`.

Notes: P4/P5 paint fast because diagrams start as placeholders; the `-after`
shot shows rendered diagrams. P4 shows 0 Chromium because the rasters were
already in the shared cache. P4's 60 s wait covers the whole batch; it was not a
cold-cache run. P8 remains the heaviest isolated section at 448 MiB, still
4x below the 2 GiB finding threshold.

## Findings

Severity: no critical, no major. The historical P3 hang and 7.6 GiB peak are gone.

- **None (perf):** full document is interactive end to end. No crash, OOM kill,
  deadlock, or section that fails to finish; total launch→final line ≈ 5.6–7.7 s
  (paint + `G` settle) under 4-worker load on llvmpipe.
- **Minor (cosmetic, transient):** after resizing 800x600 → 1500x950, one run
  left the newly exposed 700x350 px band black until the next full frame
  (`full-resize-bands.png`); the other run repainted immediately
  (`full-top-1500.png`). Load-dependent repaint race, not a scale defect.
- **Minor (cosmetic):** the first repaint after `t` can be a blank frame; content
  follows at ~0.9 s. An md5-only probe reports 497 ms and catches the blank
  (`theme-dark.png` from the first pass). Use a non-blank check for theme timing.
- **Minor (usability, not perf):** 0.7.2 binds page scrolling to `space`/`b`
  (and `d`/`u`), not `Page_Down`/`Page_Up` (`src/app/keys.rs`). The audit
  instruction's `xdotool key Page_Down` therefore produces no frame at all,
  which looks like a hang if measured by md5 change.
- **Observation:** census shows no Chromium processes because the Mermaid cache
  was warm (148 rasters). A cold-cache batch was not exercised; the historical
  0.1.0 run showed 3 headless Chromium processes during P4.
- **Observation:** the resumed-scroll preference can silently start a run at the
  bottom. Any future audit must isolate `XDG_DATA_HOME` or delete the position
  row, otherwise page-scroll samples are invalid.

## Comparison with the historical 0.1.0 numbers

Same fixture, different machine and display; 0.1.0 numbers are debug + release
from `DISPLAY=:0` on a real GPU, 0.7.2 numbers are release on Xvfb/llvmpipe
under load. Quote release-vs-release for magnitude:

| Metric | 0.1.0 release | 0.7.2 (this run) |
|---|---:|---:|
| First paint, full 3.2 MB | 8.3 s | **1.6–3.3 s** |
| `G` → first frame | 2.3 s | **0.9–1.2 s** |
| `G` → settled | 11.9 s | **4.0–4.4 s** |
| Page scroll median / worst | 9.5 s / >48 s | **0.56 s / 0.72 s** |
| Peak RSS | 7.6 GiB | **570 MiB** |
| Theme toggle (full doc) | 96.8 s (debug) | **0.9 s first content / 4.4 s settled** |
| P3 isolated first frame | 132–159 s (debug), 1.1 s (post-fix) | **0.59 s**, 181 MiB peak |
| Crash / OOM | none | none |

The P3 code-block hang is gone: P3's isolated first paint is now below most other
sections, and the full document no longer stalls on layout. Memory fell by more
than an order of magnitude. The remaining seconds after `G`/`t` are bounded
layout of the whole document, not waiting on Mermaid (`t` settles in 4.4 s with
warm rasters).

## What to fix

Nothing blocking for ship at this fixture size. In priority order:

1. Repaint the newly exposed area immediately after a window resize, instead of
   leaving it black until the next full frame (minor, cosmetic, intermittent
   under load).
2. Bind `Page_Up`/`Page_Down` as aliases for `b`/`space`, so the documented
   pager keys and muscle memory work; right now they are silent no-ops.
3. Optional: avoid the blank intermediate frame on theme switch (`t`), or accept
   it — content follows in <1 s.
4. Measure one cold-Mermaid-cache run (121 diagrams, no `~/.cache/jiaoren`
   rasters) to confirm the asynchronous batch and Chromium census; not covered
   here because the cache was warm and shared with the other workers.

Re-measure on a quiet machine before quoting headline timings: first paint, `G`
content and settle, the 10 page-scroll samples, theme content/settle, and peak
RSS. The scripts are ready (`/tmp/opencode/perf072/{full.sh,pages2.sh,run2.sh}`,
isolated `XDG_DATA_HOME`) and each run is one command.

## Verdict

**Pass at full-document scale for 0.7.2.** The complete 3.2 MB stress fixture
opens in ~1.6–3.3 s, reaches and renders its final line ~4 s after `G`, scrolls
a page in ~0.5–0.7 s, and peaks at ~570 MiB RSS on llvmpipe under four-worker
load. No crash, OOM, hang, or section that never finishes. The only defects are
cosmetic (resize band, blank theme frame) plus a missing `Page_Up`/`Page_Down`
binding. The historical P3-driven multi-minute hang and 7.6 GiB peak no longer
reproduce.

## Evidence index

| File | Shows |
|---|---|
| `full-paint.png` | First non-blank frame, native 800x600 |
| `full-top-1500.png` | Top of document after resize to 1500x950, fully painted |
| `full-resize-bands.png` | Transient black band after resize (minor finding) |
| `full-bottom-final-line.png`, `full-bottom-light.png` | Final line rendered at the bottom, light theme |
| `full-bottom-dark.png` | Final line after `t`, dark theme |
| `full-page-01.png` … `full-page-10.png` | Ten `space` page scrolls, distinct frames |
| `section-P{1..9}-paint.png`, `section-P{1..9}-after.png` | Isolated section first paint and settled render |
| `section-P{1..9}-run.log` | Raw paint/RSS log for each isolated section |
