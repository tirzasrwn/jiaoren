# Audit Results — Part 02 (Hostile and Malformed Input), jiaoren 0.7.2

Re-run of `docs/audit/audit-02-hostile.md` against the release build of jiaoren 0.7.2.
Scope: malformed and adversarial Markdown; no source changes were made. TDD does not apply
to this task because the deliverable is an audit report, not a code change.

**Environment:** 2026-11-28, Linux (`developer-ThinkPad-T14-Gen-2i`), Xvfb `:94`
(1920x1080, no window manager). Window resized to 1500x950. Input file
`docs/audit/audit-02-hostile.md`, 1463 lines / 53186 bytes, SHA-256
`0218f160ac56f0b270063ac77724c948f25e4a55e4de9598d9206777a3688c14`; it stayed
byte-identical (`git diff` empty, `git status` does not list it).

**Binary:** `/home/developer/personal/mdview/target/release/jr` built from commit `9538394`
(v0.7.2). `jr --version`:

```
jiaoren 0.7.2
mermaid 12.3.0
chromium 158.0.8127.36 (managed)
font 3.4.0 (cache)
```

**Method:** launched the release binary directly on the unmodified fixture, drove it with
`xdotool` (`space`, `gg`, `G`, `/`, `Escape`, `q`), captured only the app window with
ImageMagick `import`, and read every screenshot. Mermaid was also exercised with an empty
render cache (`XDG_CACHE_HOME=/tmp/opencode/jr-cache-hostile`) so T-HO-040 and T-HO-041
performed real renders. Responsiveness was measured with `date +%s%N` around a key and the
next changed screenshot; process state with `ps` and `/proc/<pid>/stat`. The fixture was not
re-saved; scratch files lived only under `/tmp/opencode/`.

No `src/`, `Cargo.toml`, test or fixture file was modified. `results-02-hostile.md` and
`evidence-02-hostile/` were left untouched; this run writes `evidence-072-hostile/`.

---

## 1. Full-document run

| Phase | Observation |
|---|---|
| Launch -> window mapped | 57 ms after exec |
| Window -> content | first capture after sizing showed the document; no blank/frozen frame |
| Full-page scroll (`space`) | 160-167 ms per page including screenshot capture overhead; no dropped keys on six pages |
| Jump to EOF (`G`) | reached 100% indicator; `END-OF-PART-2` visible in a code block |
| Crashes / hangs during this run | 0 / 0 |
| Panics in launch logs | 0 (`/tmp/jr-94.log`, `-94b`, `-94c`, `-94-final`, `-hover`) |
| Final quit (`q`) | one controlled launch exits with status `0` |
| Peak RSS while rendering H5 | 434 MB |
| Idle CPU after rendering | 0.0% instant (`/proc/<pid>/stat` over 3 s); no runaway loop |
| Headless Chromium left behind | none (`chrome-headless-shell` gone after renders) |

One unexplained silent exit occurred during the first run; it is reported separately in
section 4 and was not reproduced. Everything in this section is from the runs that survived.

Mermaid is rendered lazily when a diagram enters the viewport, so the full-file run does not
start eight Chromium renders at once. Scrolling into H5 started them on demand.

---

## 2. Verdict table

Legend: **PASS** = matches the EXPECT/behaviour described by the fixture; **FAIL** =
user-visible deviation; **N/A (by design)** = no DOM/JavaScript or an unsupported
parser extension, so the check does not apply to this native viewer.

| ID | Verdict | Note | Evidence |
|---|---|---|---|
| T-HO-001 | PASS | 60-level quote caps gracefully to one bar plus "deep quote"; no hang. | `01-top.png` |
| T-HO-002 | PASS | 40 nested list items all render; indentation caps at depth 5, items 6-40 share one indent. | `02-nesting-redos.png` |
| T-HO-003 | PASS | The 200-backtick line is not a fence opener, so extraction continues; emphasis probes return immediately. Image error prints a truncated path (cosmetic). | `02-nesting-redos.png` |
| T-HO-004 | PASS | All ReDoS probes (long emphasis run, brackets, link, table, autolink, `www.` chain) return at first paint; no lag or freeze. | `02-nesting-redos.png`, `03-...png` |
| T-HO-010 | PASS | NUL, BEL, ESC, DEL and C1 controls are stripped; the line renders `abcdefg` with no tofu. | `03-controls-bidi-line-endings-tables.png` |
| T-HO-011 | PASS | Noncharacters show tofu boxes and U+FFFD shows a diamond fallback; inert, no crash. | `03-...png` |
| T-HO-012 | PASS | RLO and isolates do not reorder the line or the surrounding UI; reads `abc.exe and isolate`. | `03-...png` |
| T-HO-013 | PASS | U+2028/U+2029 become spaces: `a b c`, no tofu and no reordering. | `03-...png` |
| T-HO-014 | PASS | Cyrillic homoglyph link renders as `paypal.com`; hover tooltip shows the real target `https://evil.example/`. | `03-...png`, `11-homoglyph-hover-target.png` |
| T-HO-015 | PASS | Zero-width URL link renders as `x`; hover tooltip shows `https://example.com` (the U+200B is invisible, see F3). | `03-...png`, `12-zero-width-hover-target.png` |
| T-HO-020 | PASS | CRLF paragraph, list and `js` fence render correctly; soft breaks become spaces. | `03-...png` |
| T-HO-021 | **FAIL** | Bare CR is stripped instead of treated as a line ending: `Bare CR linesecond bare CR line` is one run-on line and T-HO-022 joins the same paragraph. See F1. | `03-...png` |
| T-HO-022 | PASS | LF, CRLF and CR inside one `text` fence become four clean code lines. | `03-...png` |
| T-HO-030 | PASS | Unclosed HTML/comment/CDATA/PI/DOCTYPE block is dropped inertly; later content survives. | `03-...png` |
| T-HO-031 | **FAIL** | `\|--\|` stays literal, but `\| :-: \| -:- \|` is accepted by the library fallback and renders as a table. See F2. | `03-...png` |
| T-HO-032 | PASS | Reference definitions resolve; `[a] [b] [loop]` render as links and the self/cyclic references do not recurse or hang. | `03-...png` |
| T-HO-033 | N/A (by design) | Footnotes are unsupported: `[^x]` becomes a reference-style link with a caret label; cyclic definitions are consumed without recursion. Definition prose is not displayed. | `03-...png` |
| T-HO-034 | PASS | All duplicate headings (`duplicate-1`, `duplicate` x2, `duplicate-1`) render; no collision or crash. `[to dup]` is a link. | `03-...png`, `04-...png` |
| T-HO-035 | N/A (by design) | No DOM to clobber; `<a id=root>`, `<div id=app>`, `<form>` are inert text and the UI is unaffected. `### __proto__` renders as strong emphasis "proto", which is correct CommonMark. | `04-h4-headings-inert-html-pollution.png` |
| T-HO-036 | N/A (by design) | No document JavaScript/prototype; the JSON is inert code and the reader is unaffected. Console check has no equivalent. | `04-...png` |
| T-HO-040 | PASS | 200-node rank renders without the old raster panic; app alive, no texture-limit abort. Extremely tall result is scaled to a sliver inline (zoom popup required). | `05-h5-wide-chain.png` |
| T-HO-041 | PASS | 300-node chain renders without panic; UI responsive; scaled sliver inline. | `05-...png` |
| T-HO-042 | PASS | Mermaid's own `Edge limit exceeded. 500 edges found` is contained; app alive. Full 600-line source is printed under the error (cosmetic, F4). | `06-mermaid-042-edge-limit.png` |
| T-HO-043 | PASS | Cyclic subgraphs render (Mermaid 12.3 no longer rejects them); contained, no hang. | `07-mermaid-043-cycle-044-reserved-045.png` |
| T-HO-044 | PASS | Reserved-word flow is a contained parse error; app alive. Error leaks the token list and `--&gt;` text (F4). | `07-...png` |
| T-HO-045 | PASS | 40-participant sequence renders and is fit to width; readable only in the click-to-zoom popup. | `07-...png`, `08-...png` |
| T-HO-046 | PASS | Unterminated Mermaid frontmatter is a contained error; app alive. | `08-mermaid-045-048-frontmatter-proto-tight.png` |
| T-HO-047 | PASS | `__proto__`, `constructor`, `prototype`, `toString` node ids render as nodes; no host-process error or pollution symptom. | `08-...png` |
| T-HO-048 | PASS | No blank line after the Mermaid fence: `Tight1 -> Tight2`, "Text directly after fence." and the list all render. | `08-...png` |
| T-HO-050 | PASS | Closing fence longer than the opener, with trailing spaces, closes the `js` block correctly. | `09-h6-fence-torture.png` |
| T-HO-051 | PASS | A backtick fence whose info string contains backticks is not a fence; the line is a paragraph with inline code. | `09-...png` |
| T-HO-052 | PASS | `-`, `#`, `>` lines inside the `text` fence stay literal code (line numbers 1-3). | `09-...png` |
| T-HO-053 | PASS | `END-OF-PART-2` is inside the final unclosed `text` code block and styled as code (copy button present); nothing after it is lost. | `09-...png`, `10-end-marker-100pct.png` |

Counts over the 33 IDs: **PASS 28, FAIL 2, N/A (by design) 3.**

---

## 3. Findings by severity

### Low

#### F1 — Lone CR is stripped inside paragraphs (T-HO-021)

Expected: a bare CR acts as a line ending, the same as CRLF; `T-HO-021: Bare CR line` and
`second bare CR line` should be separate soft-broken lines, and the following `T-HO-022`
line should start a new paragraph.

Observed: `T-HO-021: Bare CR linesecond bare CR line T-HO-022: Mixed endings in one fence:`
all on one line. The words `line` and `second` are joined with no space, and the paragraph
boundary is lost.

Repro:

```
DISPLAY=:94 jr docs/audit/audit-02-hostile.md
# press / and type T-HO-021, then Enter
```

Evidence: `docs/audit/evidence-072-hostile/03-controls-bidi-line-endings-tables.png`.

Cause (read-only inspection): the paragraph branch of `prepare` joins source lines with
`\n` and passes the result directly to `clean_text` (`src/doc.rs`, paragraph extraction).
`clean_text` removes every control character except `\n` and `\t`, so an internal `\r` is
deleted rather than normalized. Headings, quotes and code paths call
`normalize_newlines` first, which is why T-HO-020/T-HO-022 pass.

Fix: call `normalize_newlines` before `clean_text` in the paragraph path, or normalize the
whole document once before line extraction. Add a regression test for a paragraph containing
a bare CR (there is currently no test for it).

#### F2 — Invalid `-:-` table delimiter is accepted by the library fallback (T-HO-031)

Expected: both malformed tables are literal text; a GFM delimiter cell must be
`:?-+:?`.

Observed: the first table (`|--|`, wrong cell count) renders literally, but the second
(`| :-: | -:- |`) renders as a real 2x2 table. This is inconsistent and contrary to the
fixture's intent.

Repro: `jr docs/audit/audit-02-hostile.md`, jump to `T-HO-031`.

Evidence: `docs/audit/evidence-072-hostile/03-controls-bidi-line-endings-tables.png`.

Cause: the app's own parser is correct — `is_delim_cell("-:-")` is false and
`parse_table_block` returns `None` (unit test
`delimiter_cells_must_be_hyphens_with_optional_edge_colons`). The rejected block is then
emitted unchanged for `egui_commonmark`, whose table parser is more lenient and accepts
`-:-`. The app-level rejection is bypassed by the fallback.

Fix: when a table-like block is rejected for an invalid delimiter, emit it in a form the
library cannot reinterpret (escaped pipes or a verbatim/code block), or make the library's
table detection use the same delimiter rule.

### Low / cosmetic notes (not scored as FAIL)

#### F3 — Zero-width characters are invisible in link tooltips (T-HO-014/T-HO-015)

Hovering the homoglyph and zero-width links does show the real target, so the security UX is
better than the 0.1.0 result. However, `https://exam\u{200B}ple.com` displays as
`https://example.com` with no visual marker for the U+200B, so the two hosts are still
indistinguishable in the tooltip. Consider escaping or marking zero-width/control characters
in tooltip text. Evidence: `12-zero-width-hover-target.png`.

#### F4 — Mermaid errors dump the whole source and parser token lists

T-HO-042 prints 600 lines of source under the error; T-HO-044 prints a long "Expecting
'SEMI', 'NEWLINE', ..." token list that is clipped at the right edge. Both are contained and
do not affect the host, but they push later content far down and expose implementation
detail. Consider collapsing the source dump behind a disclosure or capping it. Evidence:
`06-mermaid-042-edge-limit.png`, `07-...png`.

#### F5 — Oversized diagrams are unreadable inline

T-HO-040 and T-HO-041 are correctly capped and no longer crash, but their intrinsic aspect
ratios (very tall slivers) make the inline result tiny; only the zoom popup is usable.
This is expected for such input, not a regression. Evidence: `05-h5-wide-chain.png`.

#### F6 — Cosmetic leftovers

- T-HO-003's image error prints a truncated absolute path
  (`/home/developer/.herdr/worktrees/.../aaaa...`).
- T-HO-011 noncharacters are tofu and U+FFFD is a diamond; inert but visually noisy.
- T-HO-033 footnote definitions are consumed as reference definitions, so their prose is not
  shown at all; acceptable only because footnotes are unsupported by design.

### Verified historical fixes

- **Oversized raster panic (old T-HO-040/041, fixed `d366135`):** re-verified on a clean
  render cache. Both diagrams rasterized and the app stayed alive; peak RSS 434 MB, no
  `load_texture` panic, no headless Chromium left behind. Renders completed in under ~6 s
  with an empty cache.
- **Backtick-in-info-string fence suppression (old T-HO-003, fixed `2495dc0`):**
  re-verified; the 200-backtick line is inline code, and the H5 diagrams are extracted and
  rendered rather than shown as code.
- **Control characters / U+2028/U+2029 (old T-HO-010/013, fixed `4f23025`):** re-verified;
  controls are stripped and separators become spaces.
- **UTF-8 BOM (old low finding):** re-verified; the first line renders as the H1 heading, not
  as literal `# ...` text.
- **Link target visibility (old S-1):** hover now shows the destination; both hostile links
  were inspected without clicking.

---

## 4. Unverified incident: one silent process exit

During the first full-file session the app window disappeared while it was sitting at the
`END-OF-PART-2` marker (100%); the next `xdotool` call failed with `BadWindow` for window
`0x200003` (2097155). The process was gone before that call.

What was captured:

- `/tmp/jr-94.log` (241 lines) contains only table/extraction diagnostics, **no panic,
  abort, thread, or segfault text**.
- No kernel OOM kill and no core dump were found in the journal.
- Exit status is unavailable: the process had been launched from an earlier shell, so it
  could not be `wait`ed on after the fact. This is a gap in the evidence.
- Not reproduced:
  - reload with `r` in the same session;
  - a second session with the same scroll/search sequence (G, search T-HO-040/041, idle 60 s);
  - a third session with a clean `XDG_CACHE_HOME`, forcing fresh Mermaid renders of
    040/041;
  - a final controlled launch: `q` exits `0`, log has no panic.

No source-level crash was observed and the symptom is consistent with an external kill
(other audit agents were running jiaoren on the same host at the time), but that is not
proven. If it recurs, capture the PID's exit status (launch under a wrapper that writes
`$?`), `/tmp/jr-94.log`, and a core dump if enabled. If it is a real renderer crash, treat
it as High per the audit rules.

---

## 5. `END-OF-PART-2`

`END-OF-PART-2` is rendered **inside the final unclosed `text` code block**, below "This
fence is intentionally never closed.", with the app's line number and copy button on the
block. Nothing after the marker is lost. Also verified by jumping to 100% with `G`; the
marker remains the last content on the page. See `09-h6-fence-torture.png` and
`10-end-marker-100pct.png`.

---

## 6. Evidence index (`docs/audit/evidence-072-hostile/`)

The evidence directory matches the repository's existing `docs/audit/evidence-*/`
convention and is ignored by `.gitignore`, like the historical evidence folder.

| File | Shows |
|---|---|
| `01-top.png` | BOM heading renders as H1; H1 deep quote/list start |
| `02-nesting-redos.png` | 40-level list, emphasis/ReDoS probes, T-HO-003 region |
| `03-controls-bidi-line-endings-tables.png` | controls, bidi, separators, homoglyph and zero-width links, CRLF/CR, malformed tables, references/footnotes |
| `04-h4-headings-inert-html-pollution.png` | duplicate headings, `__proto__` emphasis, inert HTML, prototype-pollution JSON |
| `05-h5-wide-chain.png` | T-HO-040 200-node rank and T-HO-041 300-node chain after rendering |
| `06-mermaid-042-edge-limit.png` | contained 500-edge error and source dump |
| `07-mermaid-043-cycle-044-reserved-045.png` | cyclic subgraphs, reserved-word parse error, 40-participant diagram |
| `08-mermaid-045-048-frontmatter-proto-tight.png` | full 40-participant diagram, frontmatter error, prototype ids, tight fence |
| `09-h6-fence-torture.png` | T-HO-050..053, marker inside the final code block |
| `10-end-marker-100pct.png` | bottom of document at 100%, marker still inside code |
| `11-homoglyph-hover-target.png` | hover tooltip `https://evil.example/` |
| `12-zero-width-hover-target.png` | hover tooltip `https://example.com` (U+200B invisible) |

---

## 7. What to fix

1. **F1 (Low):** normalize bare CR before `clean_text` in paragraph extraction; add a
   regression test for a paragraph containing a lone CR.
2. **F2 (Low):** stop the library fallback from re-parsing a delimiter row the app already
   rejected (`-:-`); make the fallback verbatim/escaped.
3. **F3 (Low, security UX):** escape or mark invisible characters in link tooltips so a
   zero-width host cannot masquerade as a plain one.
4. **F4/F5/F6 (cosmetic):** collapse or cap Mermaid error source dumps; consider a friendlier
   presentation for extreme-aspect diagrams; truncate image error paths.
