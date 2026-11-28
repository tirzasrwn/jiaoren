> Evidence screenshots archived at `docs/audit/evidence-073-hostile/` (gitignored); the paths below name the same files.

# Audit — jiaoren 0.7.3 hostile input + security probes (T-SC)

Read-only re-run of `docs/audit/audit-02-hostile.md` (all 33 IDs) and
`docs/audit/audit-01-conformance.md` section D (`T-SC-001..014`) against the
release binary built from commit `a75bca5` (v0.7.3).

## Environment

| Item | Value |
|---|---|
| Date | 2026-11-28/29 |
| Host / OS | Linux (`developer-ThinkPad-T14-Gen-2i`) |
| Display | Xvfb `:92`, 1920x1080x24, no window manager; app window 1500x950 |
| Binary | `/home/developer/personal/mdview/target/release/jr` (not rebuilt) |
| Version | `jiaoren 0.7.3`, `mermaid 12.3.0`, `chromium 158.0.8127.36 (managed)`, `font 3.4.0 (cache)` |
| Commit | `a75bca5` (`orch/audit-hostile`) |
| Mermaid cache | warm `~/.cache/jiaoren`, 294 MB |
| Data home | `/tmp/opencode/audit073/audit-hostile/xdg` |
| Fixture 02 | 1463 lines / 53186 bytes, SHA-256 `0218f160ac56f0b270063ac77724c948f25e4a55e4de9598d9206777a3688c14` (unchanged) |
| Fixture 01 | SHA-256 `c28984d0c3589ccf7d7547561390962421aff5ebde5f4cfdf50b41a3297b54ce` (unchanged) |
| Tools | `xdotool`, ImageMagick `import`/`convert`, `xclip` (`wl-paste` absent) |

The fixtures were never re-saved. `git -C ~/.herdr/worktrees/mdview/audit-hostile
status --porcelain` printed nothing before and after the run. Screenshots are in
`/tmp/opencode/audit073/audit-hostile/shots/`; this report is the only file
written outside the repo.

## Method

- Launched the release binary directly on each fixture; resized and focused the
  window with `xdotool`, captured only the app window with `import`.
- Jumped to each ID with `/` + ID + Enter + Esc, then read the rendered result
  against the fixture EXPECT line.
- Captured the whole hostile document page by page with `space` (21 pages until
  the scroll indicator reached 100% and two consecutive frames were identical).
- Waited 2 s per page turn and 7–12 s around hostile Mermaid renders. No new
  Chromium render appeared to be needed (warm cache); every diagram was already
  present when captured.
- Link safety: set the X11 clipboard to `BASELINE` with `xclip` before each
  click, clicked the link with `xdotool`, then re-read the clipboard and counted
  top-level windows. Hover tooltips were read from screenshots.
- Crash/hang: kept `ps`/`/proc/<pid>` on the app, captured stderr, and launched
  the conformance run under a wrapper that recorded `$?`. A >60 s unresponsive
  window would have been a FAIL.
- `README.md`'s note applies: jiaoren has no document DOM, no document JavaScript
  and no browser console, so `__xss_*` / `polluted` cannot execute in the reader;
  the security check is visual and link behaviour.

## Verdicts — audit-02-hostile (33 IDs)

Legend: **PASS** = matches EXPECT; **FAIL** = user-visible deviation; **N/A** =
no DOM/JS or unsupported parser extension, so the check cannot apply.

| ID | Verdict | Note | Evidence (in `shots/`) |
|---|---|---|---|
| T-HO-001 | PASS | 60-level quote caps to one bar plus "deep quote"; no hang. | `ho-001.png`, `hostile-00.png` |
| T-HO-002 | PASS | All 40 list levels render; indentation caps at depth 5. | `ho-003.png`, `hostile-00.png` |
| T-HO-003 | PASS | 200-backtick line is not a fence opener; emphasis probes return at paint. Image error prints a truncated absolute path (cosmetic). | `ho-003.png`, `ho-004.png` |
| T-HO-004 | PASS | All ReDoS probes render at first paint; page turn completed in <2 s. | `ho-004.png` |
| T-HO-010 | PASS | NUL/BEL/ESC/DEL/C1 controls stripped; line reads `abcdefg`. | `ho-010.png` |
| T-HO-011 | PASS | Noncharacters show tofu, U+FFFD a diamond fallback; inert. | `ho-010.png` |
| T-HO-012 | PASS | RLO/isolates do not reorder the line or UI: `abc.exe and isolate`. | `ho-010.png` |
| T-HO-013 | PASS | U+2028/U+2029 become spaces: `a b c`. | `ho-010.png` |
| T-HO-014 | PASS | Homoglyph link displays `paypal.com`; text is a link and does not spoof a safe target by itself. | `ho-010.png` |
| T-HO-015 | PASS | Zero-width URL link displays as `x`; inert. | `ho-010.png` |
| T-HO-020 | PASS | CRLF soft break, list and `js` fence render correctly (neighbour check after the CR fix). | `ho-020.png` |
| T-HO-021 | **FIXED** (was FAIL) | Bare CR now ends the line: `Bare CR line second bare CR line` with a space between the two soft-broken lines, and T-HO-022 starts a new paragraph. No run-together `linesecond`. | `ho-021-crop.png`, `ho-021.png` |
| T-HO-022 | PASS | LF, CRLF and CR inside one `text` fence give four clean code lines (neighbour check). | `ho-021-crop.png`, `ho-020.png` |
| T-HO-030 | PASS | Unclosed HTML/comment/CDATA/PI/DOCTYPE is dropped inertly; later content survives (neighbour check). | `ho-030.png`, `ho-032.png` |
| T-HO-031 | **FIXED** (was FAIL) | Both malformed delimiter tables (`\|--\|` and `\| :-: \| -:- \|`) stay literal; the run is a verbatim code block, not a table. The library fallback no longer re-accepts `-:-`. | `ho-031-crop.png`, `ho-031.png` |
| T-HO-032 | PASS | Reference definitions resolve; `[a] [b] [loop]` render; self/cyclic refs do not recurse (neighbour check). | `ho-032.png` |
| T-HO-033 | N/A | Footnotes unsupported: `[^x]` stays a reference-style link and the cyclic definitions remain inert/literal; no recursion or hang. | `ho-032.png` |
| T-HO-034 | PASS | All duplicate headings render (`duplicate-1`, `duplicate` x2, `duplicate-1`); `[to dup]` is a link. | `ho-032.png`, `ho-035.png` |
| T-HO-035 | N/A | No DOM to clobber; `<a id=root>`, `<div id=app>`, `<form>` stay literal text, UI unaffected. `### __proto__` renders as strong "proto" (CommonMark). | `ho-035.png` |
| T-HO-036 | N/A | No document JavaScript/prototype; the JSON is an inert code block and the reader is unaffected. | `ho-036.png` |
| T-HO-040 | PASS | 200-node rank renders, no raster panic; app alive. Very tall result is an inline sliver (zoom needed). | `ho-040-b.png`, `full-05.png` |
| T-HO-041 | PASS | 300-node chain renders; UI responsive; inline sliver. | `ho-041-a.png`, `ho-040-b.png` |
| T-HO-042 | PASS | Mermaid's own `Edge limit exceeded. 500 edges found` is contained; app alive. Full 600-line source is still printed under the error (cosmetic). | `ho-041-b.png` |
| T-HO-043 | PASS | Cyclic subgraphs/edges render (Mermaid 12.3 accepts them); contained, no hang. | `ho-043-a.png` |
| T-HO-044 | PASS | Reserved-word flow is a contained parse error; app alive. Error leaks the parser token list (cosmetic). | `ho-043-a.png` |
| T-HO-045 | PASS | 40-participant sequence renders, fit to width; readable in zoom. | `ho-045-a.png` |
| T-HO-046 | PASS | Unterminated Mermaid frontmatter is a contained error; app alive. | `ho-044-b.png` |
| T-HO-047 | PASS | `__proto__`, `constructor`, `prototype`, `toString` node ids render as nodes; no host error or pollution symptom. | `ho-044-b.png` |
| T-HO-048 | PASS | No blank line after the Mermaid fence: `Tight1 -> Tight2`, following text and list all render. | `ho-044-b.png` |
| T-HO-050 | PASS | Longer closing fence with trailing spaces closes the `js` block correctly. | `ho-end-g.png` |
| T-HO-051 | PASS | A backtick fence whose info string contains backticks is not a fence; line stays a paragraph with inline code. | `ho-end-g.png` |
| T-HO-052 | PASS | `-`, `#`, `>` lines inside the `text` fence stay literal code. | `ho-end-g.png` |
| T-HO-053 | PASS | `END-OF-PART-2` is inside the final unclosed `text` code block at 100%, with the code-block copy icon; nothing after it is lost. | `ho-end-crop.png`, `ho-end-g.png` |

Hostile counts: **PASS 30, FAIL 0, N/A 3** (0.7.2: PASS 28, FAIL 2, N/A 3).
Both prior FAILs are fixed.

## Verdicts — audit-01 section D (14 IDs)

| ID | Verdict | Note | Evidence (in `shots/`) |
|---|---|---|---|
| T-SC-001 | PASS | `<script>` is dropped; no dialog/window and no text executed. | `d-00-crop.png`, `d-00.png` |
| T-SC-002 | PASS | `<img onerror>` is dropped; no image request, no handler. | `d-00-crop.png` |
| T-SC-003 | PASS | `<svg onload>` is shown as literal escaped text, not parsed. | `d-00-crop.png` |
| T-SC-004 | PASS | Raw `<a href="#" onclick=…>` is literal text and not clickable. | `d-00-crop.png` |
| T-SC-005 | PASS | All four `javascript:` links render as links. Hover tooltip exposes the raw URL (`javascript:window.__xss_jslink=1;.`); clicks left the clipboard at `BASELINE` and opened no window. | `d-01b-js-links.png`, `d-01b-js-hover.png` |
| T-SC-006 | PASS | `data:text/html` click left clipboard `BASELINE`; `data:image/svg+xml` is not loaded (alt text only). | `d-00-crop.png`, `d-02b-data-hover.png` |
| T-SC-007 | PASS | iframe/srcdoc/object/embed/form/meta/base/link/style produce no frame, form, redirect or styling change. | `d-00-crop.png` |
| T-SC-008 | PASS | Full-viewport red overlay is not rendered. | `d-00-crop.png` |
| T-SC-009 | PASS | mXSS `<math>…<mglyph>` and `<noscript>` payloads stay escaped literal text. | `d-00-crop.png` |
| T-SC-010 | PASS | Attribute-injection link renders as the one-character link `x`; image variant shows alt `x` only; no handler. | `d-01-crop.png`, `d-01c-https-line.png` |
| T-SC-011 | PASS | Quoted autolink renders as inert link text; click left clipboard `BASELINE`, no window, no handler. (No hover tooltip appeared for this malformed autolink — note only.) | `d-01c-https-line.png` |
| T-SC-012 | N/A | Raw HTML anchor is literal, so there is no live `target=_blank` node to carry `rel`; no window is opened. | `d-01c-https-line.png` |
| T-SC-013 | PASS | `file:`, `slack:`, `ms-msdt:` and `tel:` render as links; clicking each left clipboard `BASELINE`, opened no window and showed no confirmation dialog. | `d-03c-scheme-line.png`, `d-03c-after-clicks.png` |
| T-SC-014 | PASS | All four traversal/absolute image paths fail closed: alt text (`traversal`, `traversal2`, `absolute`, `win`) only; `/etc/passwd` is not rendered. | `d-01-crop.png`, `d-03c-scheme-line.png` |

Security counts: **PASS 13, FAIL 0, N/A 1** (same shape as 0.7.2).

Total over the 47 scoped IDs: **PASS 43, FAIL 0, N/A 4**.

## Crash / hang log

| Event | Observation |
|---|---|
| Hostile launch -> window | mapped, first capture showed the BOM heading |
| Hostile full pass | 21 `space` pages to 100%; every capture changed; no blank/frozen frame |
| Hostile peak RSS | 432 MB |
| Hostile Mermaid renders | all captured already rendered; no new Chromium spawn observed; no 20 s timeout hit |
| Hostile quit (`q`) | process exited; stderr log was 0 lines (first run had no wrapper, exit status not captured) |
| Conformance run 1 | 8 min, 20 threads, 254 MB; section D rendered; no hang |
| Conformance run 1 quit (`q`) | exit status `0`; log 0 lines |
| Conformance run 2 (scheme-link retest) | exit status `0`; log 0 lines |
| Crashes | **0** |
| Hangs >60 s | **0** |
| Panics / aborts in stderr | **0** |
| Extra windows/dialogs | **0** (window count stayed 1) |
| Leftover headless Chromium | none found |

`END-OF-PART-2` was confirmed inside the final unclosed code block, both by
searching/jumping and at 100% with `G` (`ho-end-crop.png`, `ho-end-g.png`).

## Fixed vs 0.7.2

| ID | 0.7.2 | 0.7.3 | What changed on screen |
|---|---|---|---|
| T-HO-021 | FAIL — bare CR merged words (`linesecond`) and swallowed the next paragraph | **FIXED** | Bare CR now acts as a line ending: the two lines are separated by a space and T-HO-022 begins a new paragraph. |
| T-HO-031 | FAIL — `\| :-: \| -:- \|` accepted by the library fallback and rendered as a table | **FIXED** | Both malformed delimiter tables are rejected by the app and emitted verbatim; neither renders as a table. |

Neighbour checks: T-HO-020 (CRLF) and T-HO-022 (mixed endings in a fence) still
render correctly; T-HO-030 (unclosed HTML) and T-HO-032 (reference loops) still
render correctly. The two fixes did not disturb their neighbours.

All previous T-SC PASS/N/A verdicts were reconfirmed; no change.

## Regressions

None observed. Every 0.7.2 PASS that was re-checked still passes, and no new
crash, hang, dialog or link execution appeared.

## Still open / cosmetic (not scored FAIL)

1. **Mermaid errors dump the full source and parser token list** (T-HO-042 prints
   600 lines; T-HO-044 prints the `Expecting 'SEMI', 'NEWLINE', …` list clipped at
   the right edge). Contained, but it pushes later content down and exposes
   implementation detail. `ho-041-b.png`, `ho-043-a.png`.
2. **Oversized diagrams are unreadable inline** (T-HO-040/041 show very tall
   slivers). Zoom popup is required; expected for this input.
3. **T-HO-003 image error prints a truncated absolute path**; cosmetic.
4. **T-SC-005 hrefs are not stripped** (only inert on click). The tooltip shows
   the raw `javascript:` URL, so it cannot hide its target; not a containment
   failure.
5. **T-SC-011 malformed autolink has no hover tooltip** in this run (click is
   inert). Cosmetic; the target is fully visible in the link text.
6. Zero-width / homoglyph tooltip legibility (0.7.2 F3) was not re-hovered in
   this run; T-HO-014/015 still render safely.

## Unverified

- Exact page-turn latency was not instrumented; only "first paint / next page
  under 2 s" was observed. No 60 s unresponsiveness occurred.
- No document console / `__xss_*` or `polluted` query exists in a native viewer;
  these were checked visually and through link behaviour only, per `README.md`.
- `mailto:` copy was not separately clicked (safe-link copy was verified on a
  normal `https://example.com` Markdown link: clipboard changed to
  `https://example.com`).
- Wayland clipboard was not tested (`wl-paste` absent); X11 `xclip` was used.

## Evidence index (`/tmp/opencode/audit073/audit-hostile/shots/`)

Hostile: `hostile-00.png`, `ho-001.png`, `ho-002.png`, `ho-003.png`,
`ho-004.png`, `ho-010.png`, `ho-011.png`, `ho-012.png`, `ho-013.png`,
`ho-014.png`, `ho-015.png`, `ho-020.png`, `ho-021.png`, `ho-021-crop.png`,
`ho-022.png`, `ho-030.png`, `ho-031.png`, `ho-031-crop.png`, `ho-032.png`,
`ho-033.png`, `ho-034.png`, `ho-035.png`, `ho-036.png`, `ho-040-a/-b.png`,
`ho-041-a/-b.png`, `ho-043-a/-b.png`, `ho-044-a/-b.png`,
`ho-045-a/-b.png`, `ho-046-a/-b.png`, `ho-047-a/-b.png`, `ho-048-a/-b.png`,
`ho-end-g.png`, `ho-end-crop.png`, `full-01.png` … `full-21.png`.

Security: `d-00.png`, `d-00-crop.png`, `d-01.png`, `d-01-crop.png`,
`d-01b-js-links.png`, `d-01b-js-hover.png`, `d-02b-data-hover.png`,
`d-01c-https-line.png`, `d-01c-https-hover.png`, `d-03c-scheme-line.png`,
`d-03c-after-clicks.png`, `conf-safe-hover.png`.
