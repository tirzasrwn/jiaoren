# jiaoren 0.7.2 — audit: smoke test, Part 01 sections A and B

Audit date: 2026-11-28
Worker scope: `00-smoke-test.md` sanity pass, `audit-01-conformance.md`
sections **A. CommonMark Core** (`T-CM-*`) and **B. GFM Extensions**
(`T-GF-*`). Section C onward belongs to `conf-ext`.

## Environment and binary

| Item | Value |
|------|-------|
| App | jiaoren (`jr`), native egui Markdown viewer |
| Binary | `/home/developer/personal/mdview/target/release/jr` |
| Source commit | `9538394` (v0.7.2) |
| `jr --version` | `jiaoren 0.7.2`, `mermaid 12.3.0`, `chromium 158.0.8127.36 (managed)`, `font 3.4.0 (cache)` |
| Display | private Xvfb `:92`, 1920x1080x24; window 1500x950 |
| Fixtures | `docs/audit/00-smoke-test.md`, `docs/audit/audit-01-conformance.md` (unmodified) |
| Evidence | `docs/audit/evidence-072-conf-core/*.png` |

No source, manifest, or fixture was changed. TDD does not apply: this is a
read-only audit, so there is no red-green cycle to run.

## Method

1. Started Xvfb `:92`, launched the release binary on the smoke fixture, sized
   the window with `xdotool`, focused it, and captured pages with
   ImageMagick `import -window <id>`.
2. Repeated for `audit-01-conformance.md`, scrolling one page at a time
   (`space`), with `gg` to reset to the top and `/` search to revisit specific
   tests. Mermaid renders were allowed to settle (2 s+) before capture.
3. Scored each ID against its `EXPECT` line. Screenshots were opened and
   inspected, including 1.4x–5x crops of small text.
4. Re-ran the anchor-link test from a clean launch (the first attempt was
   invalid because the search prompt still owned input).
5. Read `src/doc.rs` only to confirm non-visual facts (heading id uniqueness,
   anchor slug source); nothing was edited.

Verdict meanings: **PASS** conforms to the `EXPECT` line; **FAIL** deviates;
**N/A** parser-dependent extension or by-design omission, with the observed
behaviour noted.

## Totals

| Verdict | Count |
|---------|:-----:|
| PASS | 57 |
| FAIL | 3 |
| N/A (by design) | 8 |
| **Total IDs** | **68** (57 `T-CM-*` + 11 `T-GF-*`) |

## Verdict table — A. CommonMark Core

| ID | Verdict | Note | Evidence |
|----|---------|------|----------|
| T-CM-001 | PASS | H1–H6 all render at distinct sizes. | `10-cm-top.png` |
| T-CM-002 | PASS | `####### Seven hashes` stays literal paragraph text. | `10-cm-top.png` |
| T-CM-003 | PASS | `#NoSpace` stays literal. | `10-cm-top.png` |
| T-CM-004 | PASS | Setext lines produce two headings (H1/H2). | `10-cm-anchor-before.png` |
| T-CM-005 | PASS | `Closed heading`, trailing hashes stripped. | `10-cm-anchor-before.png` |
| T-CM-006 | PASS | Duplicates all render; ids are `blake3(level,text,occurrence)` (16 hex), so unique. Not externally visible. | `10-cm-anchor-before.png` (code: `src/doc.rs:302`) |
| T-CM-007 | PASS | Heading renders inline code/emphasis/link; anchor stable (hash id), no broken HTML. | `10-cm-anchor-before.png` |
| T-CM-008 | **FAIL** | Clicking “Jump to T-CM-007” does not scroll; the written fragment does not match the recorded anchor slug. | `10-cm-anchor-before.png`, `10-cm-anchor-after.png` |
| T-CM-010 | PASS | `snake_case_word` unchanged. | `10-cm-p11.png` |
| T-CM-011 | PASS | Intraword `*` works. | `10-cm-p11.png` |
| T-CM-012 | PASS | `foo_bar_baz` unchanged. | `10-cm-p11.png` |
| T-CM-013 | PASS | `**bold**text` = bold + text. | `10-cm-p11.png` |
| T-CM-014 | PASS | Nested emphasis renders. | `10-cm-p11.png` |
| T-CM-015 | PASS | `***both***` = bold italic. | `10-cm-p11.png` |
| T-CM-016 | PASS | `**bold *italic* bold**` nests. | `10-cm-p11.png` |
| T-CM-017 | PASS | `* not emphasis *` literal. | `10-cm-p11.png` |
| T-CM-018 | PASS | `2 * 3 * 4` literal. | `10-cm-p11.png` |
| T-CM-019 | PASS | `__init__.py` = bold `init` + `.py`. | `10-cm-p11.png` |
| T-CM-020 | PASS | `*foo **bar* baz**` follows CommonMark, no crash. | `10-cm-p11.png` |
| T-CM-021 | PASS | Backtick-in-code, double-backtick span, space strip all correct. | `10-cm-p11.png` |
| T-CM-022 | PASS | `<script>…` inside a code span shows as text. | `10-cm-p11.png` |
| T-CM-023 | PASS | Escaped pipe in a code span stays inside one cell. | `10-cm-p11.png` |
| T-CM-030 | PASS | Inline, title, parenthesised and angle-bracket links all resolve. | `10-cm-p12.png` |
| T-CM-031 | PASS | Full, collapsed, shortcut and case-insensitive references resolve. | `10-cm-p12.png` |
| T-CM-032 | PASS | Undefined reference stays literal. | `10-cm-p12.png` |
| T-CM-033 | PASS | Angle autolinks work; `mailto:` prefix is shown in the link label (cosmetic). | `10-cm-p12.png` |
| T-CM-034 | PASS | GFM bare URL, `www.` and email autolinks resolve. | `10-cm-p12.png` |
| T-CM-035 | PASS | Trailing `).` stays outside the URL. | `10-cm-p12.png` |
| T-CM-036 | PASS | Remote/reference images show alt text (remote fetch is not done by design); broken local image shows only a warning glyph, no alt text. | `10-cm-p12.png` |
| T-CM-037 | PASS | Image inside a link renders as the `badge` alt label, linked. | `10-cm-p12.png` |
| T-CM-038 | PASS | Sibling, parent, anchor-only and query links all render. | `10-cm-p12.png` |
| T-CM-040 | PASS | Two-space hard break produces a line break. | `10-cm-p12.png` |
| T-CM-041 | PASS | Backslash hard break produces a line break. | `10-cm-p12.png` |
| T-CM-042 | PASS | Soft break joins the paragraph without `<br>`. | `10-cm-p12.png` |
| T-CM-043 | PASS | All escaped punctuation renders literally. | `10-cm-p12.png` |
| T-CM-044 | PASS | `&copy; &amp; &lt; … &#35; &#x1F600;` decode; `&unknown;` literal; `&#0;` replacement char. | `10-cm-p12.png` |
| T-CM-050 | PASS | Tight list renders. | `10-cm-p12.png` |
| T-CM-051 | PASS | Loose list renders with item spacing. | `10-cm-p12.png` |
| T-CM-052 | PASS | Ordered list starts at 5; `)` delimiter accepted. | `10-cm-p12.png`, `10-cm-p13.png` |
| T-CM-053 | PASS | Dash/plus/star bullets render as three runs; markers are normalised so separation is not visible, but text does not merge. | `10-cm-p13.png` |
| T-CM-054 | PASS | Content order and fence inside item 2 are right; continuation paragraph/quote are not indented under the item (known nesting limitation). | `10-cm-p13.png`, `10-cm-054-list-nesting.png` |
| T-CM-055 | PASS | Empty item, lazy continuation and following items all render. | `10-cm-p13.png` |
| T-CM-056 | PASS | Task list inside an ordered list renders with nested checkboxes. | `10-cm-p13.png`, `10-cm-quote-heading.png` |
| T-CM-060 | PASS | Lazy continuation joins the quote lines. | `10-cm-quote-heading.png` |
| T-CM-061 | PASS | Heading, list, code fence and table all render inside the quote. | `10-cm-quote-heading.png` |
| T-CM-070 | PASS | 4-space indented code block. | `10-cm-p14.png` |
| T-CM-071 | PASS | Tab-indented code block. | `10-cm-p14.png` |
| T-CM-072 | PASS | Tilde fence with attribute-style info string renders Python. | `10-cm-p14.png` |
| T-CM-073 | PASS | Triple fence inside four backticks stays literal, not a diagram. | `10-cm-p14.png` |
| T-CM-074 | PASS | Uppercase `JavaScript` and extra info-string attrs still highlight. | `10-cm-p14.png` |
| T-CM-075 | PASS | Empty and whitespace-only fences render as empty code boxes. | `10-cm-p14.png` |
| T-CM-076 | **FAIL** | The very long code line soft-wraps over three lines instead of scrolling horizontally; layout itself stays intact. | `10-cm-076-long-line.png` |
| T-CM-080 | PASS | All five thematic-break spellings render as rules. | `10-cm-p15.png` |
| T-CM-090 | N/A | Raw block HTML (`div` with text) is dropped entirely; inline HTML is shown escaped. Not executed. | `10-cm-p15.png`, `11-cm-html-blocks.png` |
| T-CM-091 | N/A | Blank-line-separated Markdown renders; the no-blank-line `div` block is dropped, so the expected literal asterisks never appear. | `11-cm-html-blocks.png` |
| T-CM-092 | N/A | Diagram and body render, but `<details>`/`<summary>` semantics and the summary text are dropped. | `10-cm-p15.png` |
| T-CM-093 | N/A | Raw HTML table is dropped, including cell text. Not executed. | `10-cm-p15.png`, `11-cm-html-blocks.png` |

## Verdict table — B. GFM Extensions

| ID | Verdict | Note | Evidence |
|----|---------|------|----------|
| T-GF-001 | PASS | Alignment honoured; code/bold/link/strike/italic in cells; image cell shows `img` alt text. | `10-cm-p15.png`, `10-cm-p16.png` |
| T-GF-002 | PASS | Missing cells empty, extra cells dropped. | `10-cm-p16.png` |
| T-GF-003 | PASS | Table without outer pipes renders. | `10-cm-p16.png` |
| T-GF-004 | PASS | Escaped pipe and empty cells correct. | `10-cm-p16.png` |
| T-GF-005 | PASS | CJK, Arabic and emoji present; ZWJ sequences render as separate glyphs (font limitation). | `10-cm-p16.png` |
| T-GF-010 | **FAIL** | `~~~three tildes inline~~~` keeps all three tildes visible *and* strikes the text; only 1–2 tildes are delimiters. | `10-cm-p16.png`, `12-gf-010-three-tildes.png` |
| T-GF-011 | N/A | Footnote markers become superscript links, but definitions are not supported: “Simple footnote.” is lost and the continuation is shown as an indented code block (a Low defect, see findings). | `10-cm-p16.png` |
| T-GF-012 | PASS | Alerts render as plain blockquotes with `[!NOTE]` etc. visible, which the EXPECT allows. | `10-cm-p16.png` |
| T-GF-020 | N/A | Inline math and `$5/$10` stay plain text. | `10-cm-p17.png` |
| T-GF-021 | N/A | Block math stays literal on one line. | `10-cm-p17.png` |
| T-GF-022 | N/A | Invalid math stays literal; rest of page renders. | `10-cm-p17.png` |

## Smoke test (`00-smoke-test.md`)

Basics are sound: headings, emphasis, nested blockquotes, tables, all code
blocks, footnotes markers, every requested Mermaid type and the invalid-diagram
error box all render. The 18 diagram types observed: flowchart, sequence,
class, state, ER, Gantt, pie, mindmap, git graph, journey, timeline, quadrant,
requirement, C4, Sankey, XY chart, block, architecture.

Observed deviations (not scored by ID; the smoke fixture has no EXPECT lines):

- **Nested list under an ordered list inside a bullet becomes a code block.**
  In §2, `pgvector`/`Replication` under `PostgreSQL` and `Prometheus`/
  `OpenTelemetry` under `Observability` are drawn as fenced code boxes.
  Evidence: `01-smoke-02.png`.
- **Inline HTML comment is visible.** §10 shows
  `<!-- this should not render -->` as text. Evidence:
  `01-smoke-html-comment.png`.
- **Broken image alt text is missing.** §10 shows only a warning triangle for
  `![Alt text for missing image](./does-not-exist.png)`. Evidence:
  `01-smoke-15.png`.
- `[TOC]`, YAML front matter, math, emoji shortcodes and definition lists stay
  literal — expected for unsupported extensions. Evidence: `01-smoke-top.png`,
  `01-smoke-04.png`, `01-smoke-15.png`.

## Findings, by severity

### Medium

1. **Anchor links to headings that contain inline markup do not jump
   (`T-CM-008`).**
   Repro: open `docs/audit/audit-01-conformance.md`, click
   “Jump to T-CM-007” under the heading. The view does not move (4% before and
   after). The fragment is
   `#heading-with-code-emphasis-link--html--quotes`; the anchor map is keyed by
   `slug(heading_text)` where `heading_text` still contains the backticks,
   emphasis markers and the link destination, so the slug includes
   `…linkhttpsexamplecom…bhtmlb…` and never matches.
   Evidence: `10-cm-anchor-before.png`, `10-cm-anchor-after.png`.
   Code path: `src/app/heading.rs:62`, `src/doc.rs:290`,
   `src/justify.rs:1729`.

2. **Second-level list nesting can collapse into a code block (smoke §2).**
   Repro: open `docs/audit/00-smoke-test.md`, go to “2. Lists”. The bullet
   children of `PostgreSQL` and `Observability` (indented to the ordered item’s
   content column) are shown as code boxes instead of nested bullets.
   Evidence: `01-smoke-02.png`.

### Low

3. **Long code lines soft-wrap instead of scrolling (`T-CM-076`).**
   The 300-character line is broken over three visual lines; the EXPECT asks
   for horizontal scrolling. Repro: `audit-01`, A8, last test.
   Evidence: `10-cm-076-long-line.png`.

4. **Three-tilde runs are delimited and kept (`T-GF-010`).**
   `~~~three tildes inline~~~` renders as three visible tildes on each side
   with strikethrough applied. GFM consumes at most two tildes as delimiters.
   Evidence: `12-gf-010-three-tildes.png`.

5. **Raw block HTML is dropped with its text (`T-CM-090/091/093`, `092`).**
   The `div` content “Centered bold in div”, the no-blank-line div text and the
   raw HTML table cells are all silently lost; `<details>` renders its body but
   loses the summary. Inline HTML is instead shown escaped, so sanitisation is
   not consistent. Native-renderer scope makes this N/A, but the content loss
   is worth documenting. Evidence: `11-cm-html-blocks.png`.

6. **Footnote definitions are misparsed (`T-GF-011`).**
   Markers are superscript links, but “Simple footnote.” disappears and the
   indented continuation plus its `js` fence are rendered as a top-level code
   block. Repro: `audit-01`, B2. Evidence: `10-cm-p16.png`.

7. **Inline HTML comments are visible (smoke §10).**
   The comment text is painted literally. Evidence:
   `01-smoke-html-comment.png`.

8. **Broken images show no alt text (smoke §10, `T-CM-036`).**
   Only a warning glyph is drawn for a missing local image; the alt text is not
   exposed. Evidence: `01-smoke-15.png`.

## What to fix

1. Normalise heading text before `slug()` — strip inline markup and link
   destinations (or store a GitHub-style slug alongside the hash id) so
   hand-written `#fragment` links resolve.
2. Fix list-item content-column handling for nested lists under a nested
   ordered list; ensure 5-column children of `  2.` are not indented code.
3. Disable soft wrap in fenced code and rely on `h`/`l` horizontal pan, per
   `T-CM-076`.
4. Parse tilde delimiter runs per GFM: consume at most two, leave extras
   literal without applying strikethrough.
5. Either document raw-HTML block dropping as a hard limitation or retain the
   text content of dropped blocks; make inline/block HTML handling consistent.
6. Support footnote definitions (or treat the whole footnote syntax as plain
   text) instead of emitting the definition body as an indented code block.
7. Suppress HTML comments and render alt text for missing images.

## Unverified / limitations

- Anchor ids are 16-hex hashes and are not visible in the UI; `T-CM-006`
  uniqueness was confirmed from `src/doc.rs` plus the rendered duplicates, not
  from an inspector.
- Remote/data images are deliberately not fetched by the native viewer, so
  only alt-text behaviour could be observed; no network image pixels were
  verified.
- Diagram internals were checked for presence/containment, not for every
  Mermaid style attribute; the advanced Mermaid section belongs to `conf-ext`.
