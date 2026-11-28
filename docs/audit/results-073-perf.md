> Scripts named below are under `/tmp/opencode/audit073/audit-perf/` and were not committed.

# Audit 03 — Performance and Scale: Results (jiaoren 0.7.3)

**Status:** completed. Re-run of the 0.7.2 scale audit on the same 3.2 MB fixture.
The full document opens in **1.41–1.91 s**, its bottom is fully painted **0.91–1.29 s**
after `G`, a page scrolls in **0.51–0.94 s** (median 0.54 s), peak RSS is
**526.7–544.3 MiB**, and no run crashed, hung or spawned a Chromium process.
No perf regression: three minor improvements, everything else unchanged. The new
`PageUp`/`PageDown` repeat does not runaway-scroll, and a zoomed (1.331x) document
still renders the full fixture without OOM.

**Target:** `jiaoren 0.7.3`, `mermaid 12.3.0`, `chromium 158.0.8127.36` (managed),
binary `/home/developer/personal/mdview/target/release/jr` at commit `a75bca5`
(release build, not rebuilt).
**Baseline:** `docs/audit/results-072-perf.md` (0.7.2, commit `9538394`).

## Environment

| Item | Value |
|---|---|
| CPU / RAM | 8 logical cores, 15 GiB RAM; 3 audit workers on the host |
| Load average during runs | 1.25 / 1.66 / 1.88 (1 min / 5 min / 15 min) — lower than the 0.7.2 baseline's 4-worker load, a small favourable bias |
| Display | **Xvfb `:98`**, 1920x1080x24, **software GL (llvmpipe)**, no window manager. The instructed `:93` was already owned by another agent (`1400x900`), so this run used its own `:98` with the same parameters |
| Window | native 800x600 at first paint, resized to 1500x950 for all other shots |
| Binary | `target/release/jr`, 17.1 MB, `jiaoren 0.7.3` / `mermaid 12.3.0` / `chromium 158.0.8127.36` |
| Mermaid cache | **warm**: 296 MB, 84 top-level artifacts (72 SVG) in `~/.cache/jiaoren`; no Chromium spawned in 168 census samples |
| Fixture | `docs/audit/audit-03-performance.md` — 3,205,567 bytes, 19,948 lines, 121 Mermaid blocks, 2,000-row table, 2 MB paragraph, 400 math expressions |
| Date | 2026-11-28/29 |

**Caveat:** Xvfb + llvmpipe on a machine shared with 3 concurrent audit workers.
Absolute numbers are **not comparable** to a real-GPU idle machine; relative
behaviour and order of magnitude are the signal. The 0.7.2 baseline ran under the
same class of conditions (Xvfb/llvmpipe, 4 workers), so the deltas below are
like-for-like in method, not in machine state.

## Method

Same approach as 0.7.2 so the numbers line up:

- **First paint:** launch, poll `xdotool search --name jiaoren`, capture with
  `import -window <wid>`; accept the first capture whose ImageMagick grayscale
  `standard_deviation > 0.008` (non-blank); timestamp accepted from the launch
  timestamp. The window maps at ~0.06 s; the app builds its first frame before
  mapping, so paint is dominated by parse/layout/fonts, not by X.
- **Latency after a key:** timestamp the first capture whose pixels changed
  **and** are non-blank (changed-but-blank = repaint in flight). For page scroll
  the 0.7.2-compatible lean probe (`import` + file MD5, no extra `convert` per
  poll) was used, because an extra `convert` per poll added ~0.2 s of bias and
  made 0.7.3 look slower for no reason. Both are reported.
- **Bottom / theme render:** besides the 0.7.2 "same MD5 8x at 250 ms" settle
  rule, the **last frame change** was measured (lean polling). The 8x rule is
  detector-bound (8 captures x ~0.4 s = ~3.2 s floor); the last-change number is
  the actual render finish and is the one used for the verdict.
- **Page latency:** fresh top state per sample (`gg`, verified by MD5 against the
  captured top frame), `space`, `date +%s%N` before the key, poll to MD5 change;
  10 samples x 2 runs; min/median/max. `import` costs ~0.15 s per capture (bias).
- **Held `PageDown`:** `keydown Page_Down`, 1 s hold, `keyup`; distinct frames
  counted during the hold and the image checked for 2 s after keyup; 3 rounds.
- **RSS:** `ps -o rss= -p <pid>` every 0.5 s, peak reported.
- **Process census:** descendants of the app pid only, every 2 s, Chromium
  identified by `comm`.
- **Clean state:** a fresh `XDG_DATA_HOME` per run; the app persists zoom, theme
  and per-document scroll in `$XDG_DATA_HOME/jiaoren/jiaoren.db` and resumes them.
- **Isolated sections:** sliced by line range at the `## Pn` boundaries into
  `/tmp/opencode/audit073/audit-perf/sections/P{1..9}.md` (fixture untouched);
  byte counts match the 0.7.2 slices.
- **Zoom:** three `=` presses (the `+` keysym sent by `xdotool key plus` is
  flaky under XTEST; `=` maps to the same `ZoomIn` action) with a settle between
  each, then `G`.

### Scripts (all outside the repo, kept for reproducibility)

`/tmp/opencode/audit073/audit-perf/`:

| Script | Purpose |
|---|---|
| `lib.sh` | helpers: launch (pid-scoped window lookup), capture, non-blank, MD5, settle, RSS/census samplers, isolated XDG |
| `full.sh` | full-document run: paint, resize, `G`, theme, resize, RSS, census, quit |
| `pages_lean.sh` | 10 page-scroll samples, lean 0.7.2-compatible timing |
| `pagedown.sh` | held `PageDown` x3, movement + 2 s post-keyup stability |
| `pagedown_probe.sh` | 12 s post-keyup frame/strip log used to separate scroll from late paint |
| `gsettle.sh` | 3 lean `G` runs, no samplers |
| `lastchange.sh` | `G` first/last frame change |
| `themelast.sh` | `t` first/last frame change |
| `startup.sh` | launch → window mapped → first paint split |
| `zoom.sh` | 3 zoom steps + `G` at 1.331x |
| `section.sh` | one isolated section: paint, wait, peak RSS, census |
| `stats.sh` | aggregates all run logs into min/median/max |
| `smoke.sh` | display/key/focus smoke test |

Run directories under the same path: `full{,2,3,4}/`, `pageslean{,2}/`,
`pagedown{,2}/`, `gsettle/`, `lastchange{,3}/`, `themelast/`, `zoom3/`,
`sections-run/P*`, plus `sections/`, `shots/`.

## Key metrics (full 3.2 MB document) vs 0.7.2

Deltas are 0.7.3 minus 0.7.2. "n" is the number of samples behind the 0.7.3 number.

| Metric | 0.7.2 baseline | 0.7.3 | Delta | Verdict |
|---|---:|---:|---:|---|
| First paint (from launch) | 1.60–3.34 s (3 runs, median 1.63) | **1.41 / 1.44 / 1.91 s** (min/median/max, n=7) | −0.19 s median | **improvement** |
| Bottom render after `G`: first content | 0.92–1.19 s | 0.91–1.29 s, median 1.17 (n=8) | +0.0 s | unchanged |
| Bottom render after `G`: fully painted | 3.96–4.39 s by the 8x250 ms rule | **0.91–1.29 s** last frame change; 4.71–5.15 s by the same 8x rule | render finish ≤ baseline's first-content; the 4.7 s is detector cadence | unchanged (method note) |
| Page scroll (`space`) | 0.52 / 0.56 / 0.72 s | **0.512 / 0.544 / 0.941 s** (n=20; steady-state max 0.694, first sample cold) | −0.02 s median | **unchanged** |
| Theme `t`: first content | 0.91 s | **0.61–0.85 s** (n=4) | −0.06 to −0.30 s | **improvement** |
| Theme `t`: fully repainted | 4.36 s by the 8x rule | **0.98–1.01 s** last frame change (n=2); 4.58–5.10 s by the 8x rule | complete ~1 s | **improvement** |
| Resize 800x600 → 1500x950 | one run left a 700x350 black band | fully painted on the first capture in **4/4** runs; 8x-rule settle 3.39–4.01 s | no black band | **improvement** |
| Peak RSS | 569.8 MiB (second run 543.7) | **526.7 / 533.9 / 544.3 MiB** (n=8) | −35.9 MiB (−6.3%) vs 569.8 | **improvement** |
| Quit `q` | 0.63–0.83 s | **0.71–0.79 s** (n=4) | +0.02 s | unchanged |
| Process census | 0 descendants, 0 Chromium (605 samples) | **0 descendants, 0 Chromium (168 samples)** | 0 | unchanged |
| Crash / panic / OOM / hang | none | **none** | 0 | unchanged |
| Small-doc first paint (P4/P5) | 0.289 s each (n=1) | medians **0.498 / 0.508 s** (4 repeats each; P4 0.480–0.532, P5 0.488–0.653) | +0.21 s | **possible minor regression, inconclusive** |
| Zoomed full doc, 1.331x (new) | not measured in 0.7.2 | paint 1.53 s; `G` last frame 1.32 s; peak **603.4 MiB**; final line visible | n/a | pass, no OOM |
| Held `PageDown`, 1 s (new) | key was unbound | 3/3 rounds advance Section 1 → 113/113/119 (~19–20 screens, 0–1% → 3%), then pixel-stable 2 s after keyup | n/a | pass, repeat works, no runaway |

Notes:

- **`G` "settle" needs the caveat.** The 0.7.2 8x250 ms rule cannot return faster
  than ~3.2 s because each `import` costs ~0.15 s; 0.7.3's 4.7–5.2 s is that
  cadence plus a ~1.0–1.3 s render. Measured by last frame change, the bottom is
  finished in 0.91–1.29 s, i.e. the same as the baseline's 0.92–1.19 s first
  content. Do not read the 4.7 s as a render regression.
- The `0.29–0.34 s` "`G` first content" seen in `full.sh` was a transient from a
  resize repaint still in flight, not the scroll frame; `gsettle.sh` and
  `lastchange.sh` (base captured 1.5 s after resize) give the 0.91–1.29 s figure.
- Page scroll numbers measured with the non-blank gate `pages.sh` ran 0.74–1.12 s;
  the gap is the extra `convert` per poll in that probe, not the app. The lean
  probe is the comparable one.
- **Small-doc paint:** the +0.2 s is consistent across 4 repeats per file on
  `:98`, but the 0.7.2 side is one sample per file and ±0.2 s is within the
  llvmpipe noise seen elsewhere (P1 improved 0.65 → 0.53, P3 and P9 unchanged).
  Not enough to call a regression; see Still open.

## Isolated per-section results

Window resized to 1500x950 after first paint; screenshot taken after the wait
from `section.sh`. Peak RSS is over that window. `after_stddev > 0.008` means the
settled frame is non-blank.

| Section | 0.7.3 paint | 0.7.2 paint | 0.7.3 peak RSS | 0.7.2 peak | Max Chromium | Evidence | Verdict |
|---|---:|---:|---:|---:|---:|---|---|
| P1 prose, 400 sections (249 KB) | 0.529 s | 0.650 s | 186.2 MiB | 187 MiB | 0 | `sections-run/P1/after.png` | pass, −0.12 s |
| P2 2000x8 table (157 KB) | 0.722 s | 0.612 s | 222.6 MiB | 224 MiB | 0 | `sections-run/P2/after.png` (table rendered) | pass, +0.11 s noise |
| P3 60 code blocks (757 KB) | 0.589 s | 0.589 s | 179.5 MiB | 181 MiB | 0 | `sections-run/P3/after.png` | pass, unchanged |
| P4 120 Mermaid diagrams (18 KB) | 0.480 s | 0.289 s | 183.3 MiB | 184 MiB | 0 | `sections-run/P4/after.png` (diagrams rendered) | pass, +0.19 s (see caveat) |
| P5 one large diagram (12 KB) | 0.653 s | 0.289 s | 173.0 MiB | 174 MiB | 0 | `sections-run/P5/after.png` | pass with mermaid limit error (below) |
| P6 lists, 3000 items / 30 levels (37 KB) | 0.534 s | 0.304 s | 178.7 MiB | 180 MiB | 0 | `sections-run/P6/after.png` | pass, +0.23 s (see caveat) |
| P7 footnotes/links/images (51 KB) | 0.558 s | 0.352 s | 178.5 MiB | 179 MiB | 0 | `sections-run/P7/after.png` | pass, +0.21 s (see caveat) |
| P8 one 2 MB paragraph (1.9 MB) | 0.876 s | 0.619 s | **450.8 MiB** | 452 MiB | 0 | `sections-run/P8/after.png` | pass, −1.2 MiB |
| P9 math, 300 inline + 100 block (16 KB) | 0.573 s | 0.592 s | 177.7 MiB | 179 MiB | 0 | `sections-run/P9/after.png` | pass, −0.02 s |

Repeat paints for the two lightest sections on `:98`: P4 0.480/0.496/0.499/0.532 s,
P5 0.488/0.494/0.522/0.653 s. Peak RSS is 1–2 MiB lower than 0.7.2 in every
section; P8 remains the heaviest at 450.8 MiB, ~4.4x below the 2 GiB threshold.

**P5 functional limit (pre-existing, not perf):** the 500-node/700-edge diagram
prints `diagram error: Edge limit exceeded. 500 edges found, but the limit is 500.`
Mermaid's default `maxEdges` is 500 and the fixture has 700. `a75bca5` changes only
the version and docs, and no `maxEdges` setting exists in the tree, so this is not
a 0.7.3 regression — the 0.7.2 report's "rendered" wording covered the same error
text. It is a fixture/config limit, not a scaling defect.

## Crash / hang log

| Run | Event |
|---|---|
| 4 full-document runs | no panic, no OOM, no deadlock; `q` exits 0 in 0.71–0.79 s |
| 3 lean `G` runs, 2 last-change `G` runs, 2 theme runs | no panic |
| 9 isolated sections | all alive after the wait; 0 Chromium; 0 descendants |
| 2 page-scroll runs (20 samples) | no blank frame before content on any sample |
| 3 held-`PageDown` rounds + 1 probe | paged, then pixel-identical for 2 s / 12 s after keyup |
| 1 zoomed (1.331x) run | 603.4 MiB peak, no OOM, final line rendered |

One **audit-harness** incident, not an app defect: an early probe called
`import -window ""` after a stale-window race, which wedged Xvfb `:97`. The
display was restarted as `:98`, the helpers were hardened (pid-verified window
lookup, `timeout` on `import`/`xwininfo`, non-empty wid guard), and the affected
probe was re-run. No reported number comes from the wedged interval. Sessions
that ran on `:97` before the wedge: the first 3 full runs, all 9 isolated
sections, `pages`/`pages2`, `pagedown`, `zoom3`; after the restart: `full4`,
`pageslean*`, `pagedown2`, `gsettle`, `lastchange*`, `themelast`, `startup`,
P4/P5 repeats.

## Regressions

- **None attributable to 0.7.3.** The only candidate is the +0.2 s first paint on
  the lightest isolated sections (P4/P5/P6/P7). It is one baseline sample per
  file, it does not scale with document size, and P1/P3/P9 and the full document
  do not show it. Tracked as open, not asserted as a regression.
- No change in page latency, bottom render, quit time, process census or crash
  behaviour.

## Improvements

- Full-document first paint 1.63 s → 1.44 s median (−0.19 s, −12%), max 3.34 s →
  1.91 s.
- Peak RSS 569.8 MiB → 533.9 MiB median (−35.9 MiB, −6.3%; −9.8 MiB vs the
  baseline's best 543.7, and 544.3 max is on par with it).
- Theme switch is fully repainted in ~1.0 s, not the baseline's 4.36 s
  detector-settle, and its first content is 0.61–0.85 s vs 0.91 s.
- Resize no longer leaves the newly exposed 700x350 band black (4/4 runs fully
  painted on the first capture; 0.7.2 saw it intermittently).
- New zoomed-document and held-`PageDown` behaviour verified: 1.331x renders the
  whole 3.2 MB at 603.4 MiB, and a 1 s `Page_Down` hold advances ~19–20 screens
  (Section 1 → 113/113/119, 0–1% → 3%), then freezes within one frame of keyup —
  no runaway scroll. One tap still pages once; the distance comes from OS
  autorepeat, so "one page per second of hold" is not what this build does.

## P-section pass/fail counts

The fixture has 9 `## Pn` sections and no embedded assertions (its "fail" strings
are table data). Pass = first paint non-blank, settled frame non-blank, app alive,
peak RSS < 2 GiB, no Chromium needed with the warm cache.

| Result | Count |
|---|---:|
| Clean pass | **8** (P1, P2, P3, P4, P6, P7, P8, P9) |
| Pass with documented Mermaid edge-limit message | **1** (P5: 700 edges > mermaid's 500 default) |
| Fail (no render / crash / OOM / hang) | **0** |

## Still open

1. **Cold Mermaid cache** not measured: 121 diagrams with an empty
   `~/.cache/jiaoren` (Chromium spawn + batch) is still uncovered; this run was
   warm (296 MB, 72 SVGs, 0 Chromium in 168 samples), same as 0.7.2.
2. **Small-doc first-paint delta** (+0.2 s on P4–P7): re-run 0.7.2 and 0.7.3
   back-to-back on the same Xvfb/load to decide whether the added Hebrew fallback
   font load costs fixed startup time; current evidence is inconclusive.
3. **Zoom range** only 1.331x; the 2.0x and 3.0x ceiling and `A` (fit) were not
   measured on the full fixture.
4. **Absolute timings** remain llvmpipe numbers under 3 workers; quote them as
   relative behaviour, not desktop expectations. Re-measure on an idle GPU box
   before publishing headline timings.
5. **P5 edge limit** (700 > mermaid default 500) is a fixture/config limit worth a
   one-line decision (raise `maxEdges` or document it), out of scope here.
6. **Observation, not perf:** the P9 `$$…$$` math blocks render as literal text
   (bottom screenshots). That is pre-existing viewer behaviour, not a 0.7.3
   change, and is covered by the conformance audit, not this one.

## Verdict

**Pass at full-document scale for 0.7.3, with no regression against 0.7.2.** The
3.2 MB fixture paints in 1.41–1.91 s (was 1.60–3.34 s), its bottom is fully
painted 0.91–1.29 s after `G` (same as 0.7.2's first content), pages scroll in
0.51–0.94 s (median 0.54 s, was 0.56 s), and peak RSS fell to 526.7–544.3 MiB
(was 569.8 MiB). Theme and resize repaint improved; there is no crash, OOM, hang
or unexpected process. The new paging keys repeat under a held key and stop on
keyup, and a zoomed document still renders the complete fixture at 603.4 MiB. The
only open perf question is a possible +0.2 s fixed startup cost on tiny documents,
which needs a same-machine 0.7.2 A/B run before it is called a regression.
