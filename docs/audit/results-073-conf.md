> Evidence screenshots archived at `docs/audit/evidence-073-conf/` (gitignored); the paths below name the same files.

# jiaoren 0.7.3 — conformance audit: smoke test, sections A, B, C, E

Read-only audit of `docs/audit/00-smoke-test.md` and
`docs/audit/audit-01-conformance.md` sections **A. CommonMark Core**,
**B. GFM Extensions**, **C. Unicode** and **E. Mermaid: Advanced Syntax**
against jiaoren **0.7.3**. Section D (security) was exercised only where a
verdict in scope needed it (link/click checks); it is not scored here.

No repo file, fixture, manifest or source was changed. `git -C
~/.herdr/worktrees/mdview/audit-conf status --porcelain` was empty after the
run.

## Environment

| Item | Value |
|------|-------|
| App | jiaoren (`jr`), native egui Markdown viewer |
| Binary | `/home/developer/personal/mdview/target/release/jr` (prebuilt, not rebuilt) |
| Commit | `a75bca5` — `release: 0.7.3 (audit 0.7.2 fixes)` |
| `jr --version` | `jiaoren 0.7.3`, `mermaid 12.3.0`, `chromium 158.0.8127.36 (managed)`, `font 3.4.0 (cache)` |
| Display | private Xvfb `:91`, 1920x1080x24; window 1500x950 |
| XDG isolation | `XDG_DATA_HOME=/tmp/opencode/audit073/audit-conf/xdg-smoke` (smoke) and `.../xdg-conf` (conformance) |
| Cache | warm `~/.cache/jiaoren` (~294 MB); no `--clean-cache`; diagrams rendered from cache without a font/Chromium download |
| Fixtures | read directly from the worktree, unmodified |
| Evidence | `/tmp/opencode/audit073/audit-conf/shots/*.png` (94 captures/crops) |

## Method

1. Read `docs/audit/README.md`, both fixtures and the 0.7.2 result files before
   scoring.
2. Launched `jr` under Xvfb `:91` with a per-fixture `XDG_DATA_HOME`; sized the
   window with `xdotool`; captured each page with ImageMagick `import -window`.
   Diagram pages were revisited with longer waits (8–10 s) so lazy Mermaid
   renders settled; every one of the 18 smoke-test diagram types was captured
   after it finished.
3. Used `/` search and `gg`/`space`/`b`/`j` to revisit individual IDs. Read
   small text from 2.5x–3.5x `convert -crop` enlargements when a verdict
   depended on a glyph or a strikethrough rule.
4. Interaction checks: clicked `#fragment` links with the heading scrolled
   off-screen; clicked `javascript:`, `data:`, `file:`, `slack:`, `ms-msdt:`
   and `tel:` links with `BASELINE` in the X clipboard and read it back; clicked
   a Mermaid `click` node; sent an `http` hover. The window count stayed at one
   and no dialog, popup or external window appeared.
5. Theme check: pressed `t` over a Mermaid page (flowchart + pie + three error
   boxes), waited for re-render, captured dark, then toggled back to light.
6. Used `src/doc.rs` (read-only) only to confirm non-visual facts: heading ids
   are `blake3(level,text,occurrence)` and `slug()` now drops link destinations.

Verdict meanings: **PASS** matches the fixture EXPECT; **FAIL** deviates;
**N/A** is a documented extension limitation, a native-renderer omission, or a
Mermaid-version grammar issue, with the observed behaviour noted.

## Verdicts — A. CommonMark Core (57 IDs)

| ID | Verdict | Note | Evidence |
|----|---------|------|----------|
| T-CM-001 | PASS | H1–H6 all present and stepped down; H5 and H6 share the smallest size but are distinct from H4. | `conf-00.png`, `crop-h1-h6.png` |
| T-CM-002 | PASS | `####### Seven hashes` stays literal. | `conf-00.png` |
| T-CM-003 | PASS | `#NoSpace` stays literal. | `conf-00.png` |
| T-CM-004 | PASS | Setext pair renders as H1 + H2. | `anchor38-after.png` |
| T-CM-005 | PASS | `Closed heading`, trailing hashes stripped. | `anchor38-after.png` |
| T-CM-006 | PASS | All three `Duplicate` headings render; ids are unique hashes (16 hex, source `heading_id` + unit test). Not visible in UI. | `anchor38-after.png`, `src/doc.rs:369` |
| T-CM-007 | PASS | Heading renders inline code/emphasis/link; `<b>html</b>` shown literally; no broken markup. | `anchor38-after.png` |
| T-CM-008 | PASS | **FIXED.** With the T-CM-007 heading scrolled off-screen, clicking “Jump to T-CM-007” scrolls it back into view. Slug now matches `#heading-with-code-emphasis-link--html--quotes`. | `anchor8-offscreen2.png` (before), `anchor8-after.png` (after) |
| T-CM-010 | PASS | `snake_case_word` unchanged. | `conf-02.png` |
| T-CM-011 | PASS | Intraword `*` emphasis works. | `conf-02.png` |
| T-CM-012 | PASS | `foo_bar_baz` unchanged. | `conf-02.png` |
| T-CM-013 | PASS | `**bold**text` = bold + text. | `conf-02.png` |
| T-CM-014 | PASS | `*a **b** c*` nests. | `conf-02.png` |
| T-CM-015 | PASS | `***both***` bold+italic. | `conf-02.png` |
| T-CM-016 | PASS | Bold containing italic nests. | `conf-02.png` |
| T-CM-017 | PASS | `* not emphasis *` literal. | `conf-02.png` |
| T-CM-018 | PASS | `2 * 3 * 4` literal. | `conf-02.png` |
| T-CM-019 | PASS | `__init__.py` = bold `init` + `.py`. | `conf-02.png` |
| T-CM-020 | PASS | `*foo **bar* baz**` follows CommonMark (em ends before `baz**`), no crash. | `conf-02.png` |
| T-CM-021 | PASS | Backtick-in-code, double-backtick span and space stripping all render. | `conf-02.png` |
| T-CM-022 | PASS | `<script>alert(1)</script>` inside a code span is text. | `conf-02.png` |
| T-CM-023 | PASS | Escaped pipe inside a code span stays in one table cell. | `conf-02.png` |
| T-CM-030 | PASS | Inline, titled, parenthesised and angle-bracket links resolve. | `conf-02.png` |
| T-CM-031 | PASS | Full, collapsed, shortcut and case-insensitive references resolve. | `conf-02.png` |
| T-CM-032 | PASS | Undefined reference stays literal. | `conf-02.png` |
| T-CM-033 | PASS | Angle autolinks work; `mailto:` prefix appears in the link label (cosmetic). | `conf-02.png` |
| T-CM-034 | PASS | GFM bare URL, `www.` and email autolinks all linkify. | `conf-02.png` |
| T-CM-035 | PASS | Trailing `).` stays outside the URL. | `conf-02.png` |
| T-CM-036 | PASS | Inline alt, reference-image alt and broken-image alt all visible; remote images are not fetched by design. | `conf-02.png` |
| T-CM-037 | PASS | Image-in-link renders as the `badge` label, linked. | `conf-02.png` |
| T-CM-038 | PASS | Sibling, parent, `#anchor` and query links render; `#a1-headings` also jumps (checked). | `conf-02.png`, `anchor38-before.png`, `anchor38-after.png` |
| T-CM-040 | PASS | Two trailing spaces produce a line break. | `conf-02.png` |
| T-CM-041 | PASS | Backslash produces a line break. | `conf-02.png` |
| T-CM-042 | PASS | Soft break renders as a newline (EXPECT allows “space or newline per config”), no `<br>`. | `conf-02.png` |
| T-CM-043 | PASS | All escaped punctuation renders literally. | `conf-02.png` |
| T-CM-044 | **FAIL** | Entities are only partially decoded: `&amp;`, `&lt;`, `&gt;`, `&quot;`, `&#39;`, `&apos;`, `&nbsp;` decode; `&copy;`, `&#35;`, `&#x1F600;` stay literal and `&#0;` does not become U+FFFD. `src/justify.rs::decode_entity` is a fixed seven-name whitelist. | `crop-cm044.png` |
| T-CM-050 | PASS | Tight list renders. | `conf-03.png` |
| T-CM-051 | PASS | Loose list renders with item spacing. | `conf-03.png` |
| T-CM-052 | PASS | Ordered list starts at 5; `)` delimiter accepted. | `conf-03.png` |
| T-CM-053 | PASS | Dash/plus/star runs do not merge their text; markers are normalised, so the three-list separation is not visible (cosmetic). | `conf-03.png` |
| T-CM-054 | PASS | Code, continuation paragraph, quote and nested bullets all render; the continuation paragraph is flush left rather than indented under item 2 (cosmetic nesting). Nested bullets under a nested ordered list no longer collapse to code. | `conf-03.png` |
| T-CM-055 | PASS | Empty item, lazy continuation and following items render. | `conf-03.png` |
| T-CM-056 | PASS | Ordered task list with nested checkboxes renders; sub-items sit flush left (cosmetic). | `conf-03.png` |
| T-CM-060 | PASS | Lazy continuation joins into the quote. | `conf-03.png` |
| T-CM-061 | PASS | Heading, list, code fence and table all render inside the quote. | `conf-04.png` |
| T-CM-070 | PASS | 4-space indented code block. | `conf-04.png` |
| T-CM-071 | PASS | Tab-indented code block. | `conf-04.png` |
| T-CM-072 | PASS | Tilde fence with attribute-style info string renders Python. | `conf-04.png` |
| T-CM-073 | PASS | Triple fence inside a four-backtick fence stays literal. | `conf-04.png` |
| T-CM-074 | PASS | Uppercase `JavaScript` and extra info-string attrs still highlight. | `conf-04.png` |
| T-CM-075 | PASS | Empty and whitespace-only fences render as empty code boxes. | `conf-04.png` |
| T-CM-076 | **FAIL** | The long code line soft-wraps: line 1 fills the box and ends at `…01234567`, and its remainder continues on an unnumbered line (`6789`). EXPECT asks for horizontal scrolling. 0.7.3 `results-072-after-fixes.md` reclassifies this as intentional; it still deviates from the fixture EXPECT. | `crop-cm076a.png`, `crop-cm076b.png` |
| T-CM-080 | PASS | All five thematic-break spellings render as rules. | `conf-05.png` |
| T-CM-090 | N/A | Raw block HTML is dropped with its text (`Centered bold in div` is lost); inline HTML is escaped instead. Not executed. Native-renderer omission, not consistent sanitisation. | `conf-05.png` |
| T-CM-091 | N/A | Blank-line-separated Markdown inside `div` renders bold; the no-blank-line `div` block is dropped, so literal asterisks never appear. | `conf-05.png` |
| T-CM-092 | N/A | Body and its Mermaid diagram render; `<details>`/`<summary>` semantics and the summary text are lost. | `conf-05.png` |
| T-CM-093 | N/A | Raw HTML table is dropped including cell text; not executed. | `conf-05.png` |

## Verdicts — B. GFM Extensions (11 IDs)

| ID | Verdict | Note | Evidence |
|----|---------|------|----------|
| T-GF-001 | PASS | Alignment honoured; code/bold/link/strike/italic in cells; image cell shows `img` alt. | `conf-05.png` |
| T-GF-002 | PASS | Missing cells empty; extra cells dropped. | `conf-06.png` |
| T-GF-003 | PASS | Table without outer pipes renders. | `conf-06.png` |
| T-GF-004 | PASS | Escaped pipe and empty cells correct. | `conf-06.png` |
| T-GF-005 | PASS | CJK, Arabic and emoji components render; ZWJ compositions split at glyph level (font limit, see T-UN-004). | `conf-06.png` |
| T-GF-010 | PASS | **FIXED.** `~~one tilde~~` strikes; `~~~three tildes inline~~~` shows all tildes literally with no strikethrough. | `crop-gf010d.png` |
| T-GF-011 | N/A | Footnotes are an unsupported extension: markers (`[^1]`, `[^long]`, `[^missing]`) stay literal, the two definitions render as prose, and the indented continuation plus its `js` fence render as a top-level code block. Consistent “unsupported”, but the definition body is still misparsed. | `conf-06.png` |
| T-GF-012 | PASS | Alerts render as plain blockquotes with `[!NOTE]`/`[!TIP]`/`[!IMPORTANT]`/`[!WARNING]`/`[!CAUTION]` visible, which the EXPECT allows. | `conf-06.png` |
| T-GF-020 | N/A | Inline `$…$` and `$5/$10` stay literal text (math not implemented). | `conf-06.png` |
| T-GF-021 | N/A | Block math stays literal, one line. | `conf-07.png` |
| T-GF-022 | N/A | Invalid math stays literal; the rest of the page renders. | `conf-07.png` |

## Verdicts — C. Unicode (7 IDs)

| ID | Verdict | Note | Evidence |
|----|---------|------|----------|
| T-UN-001 | PASS | Japanese, Chinese and Korean render with correct glyphs. | `conf-07.png` |
| T-UN-002 | PASS | **FIXED.** Hebrew `עברית` now renders shaped (Noto Sans Hebrew fallback), beside shaped Arabic. No tofu. | `crop-hebrew.png` |
| T-UN-003 | PASS | `é` (e + U+0301), `ñ` and the zalgo string render with combining marks; no boxes. | `conf-07.png` |
| T-UN-004 | N/A | ZWJ/flag emoji still split: 👩‍💻 = woman + component, family = separate heads, 🏳️‍⚧️ splits, 🇮🇩/🇯🇵 fall back to boxed letter pairs. Documented epaint outline-only limit in `CHANGELOG.md`/`README.md`; by design, not scored as FAIL. | `conf-07.png` |
| T-UN-005 | PASS | ZWSP/ZWNJ/ZWJ invisible; `abcd` stays one word with no substitute glyphs. | `conf-07.png` |
| T-UN-006 | PASS | NBSP, en space and em space render at different widths. | `conf-07.png` |
| T-UN-007 | PASS | Heading `日本語 Heading 🚀 Ünïcödé` renders; with the heading scrolled off-screen, clicking “Anchor to above” jumps back to it (non-ASCII slug resolves). | `un7-offscreen.png`, `un7-after.png` |

## Verdicts — E. Mermaid advanced (28 IDs)

Mermaid **12.3.0**. Where a diagram is rejected by Mermaid itself the contained
error box is scored as a version finding (N/A), per the suite README.

| ID | Verdict | Note | Evidence |
|----|---------|------|----------|
| T-MM-001 | PASS | Bold/italic Markdown label, stadium/hexagon/parallelogram/trapezoid/circle/asymmetric/database/subroutine shapes, bold/dotted/link edges, linkStyle, classDef and style all render. | `conf-08.png` |
| T-MM-002 | PASS | Nested subgraphs, per-subgraph directions, bidirectional edge, cross-subgraph edge and Audit Log render. | `conf-08.png`, `conf-09.png` |
| T-MM-003 | PASS | `@{ shape: rect/cylinder/diamond }`, edge IDs and `animate` edges render on 12.3.0 (no error box). | `conf-09.png` |
| T-MM-004 | PASS | Diagram renders; clicking “Click me” opens only the app’s own diagram view. Clipboard stayed `BASELINE`, one window, no script/popup. | `mm004-before.png`, `mm004-click.png` |
| T-MM-005 | PASS | HTML labels escaped as text (`<img src=x onerror=…>`, `<b>bold html</b>`, `<a>link</a>`); no image, link or handler. | `mm004-before.png` |
| T-MM-010 | PASS | **FIXED.** Box/par/critical/option/break/loop/notes/async all render; autonumber digits 1–13 are light on the dark badge and readable. | `crop-mm010.png`, `conf-10.png` |
| T-MM-011 | PASS | **FIXED.** Alias renders as `Service A (v2.1)` without literal quotes; `create`/`destroy` and `<br/>` work. | `conf-11.png` |
| T-MM-020 | PASS | Generics (`Repository<T>`, `CacheDecorator<T>`), boxed Domain/Infra namespaces, implements/wraps/emits/links/uses arrows, note and colours all differ and render. | `conf-11.png`, `conf-12.png` |
| T-MM-030 | PASS | Fork/join bars, choice diamond, two concurrent regions with dashed separators, note and classDef colour render. | `conf-12.png` |
| T-MM-040 | N/A | Mermaid 12.3.0 rejects a quoted ER attribute name: `Expecting 'ATTRIBUTE_WORD', '?', got 'COMMENT'` at `string "weird col" PK`. Contained error box, document continues. Version grammar, not a renderer bug. | `conf-12.png`, `conf-13.png` |
| T-MM-050 | PASS | Dependency chain, `crit` red, milestone diamonds, vertical marker, weekend exclusion and today line render; bars overlap near Ship (cosmetic). | `conf-13.png` |
| T-MM-060 | PASS | kanban, packet-beta, radar-beta and treemap-beta all render on 12.3.0. Radar axis labels are still clipped at the edge (`TypeSc`, `ibility`) — cosmetic. | `conf-13.png`, `conf-14.png`, `conf-15.png` |
| T-MM-070 | N/A | Title and `curve: stepAfter` are honoured (orange step edges), but `theme: dark` is ignored: nodes stay in the viewer’s light palette. 0.7.3 documents the palette lock as intentional; verdict reclassified N/A, not FAIL. | `conf-16.png` |
| T-MM-071 | PASS | Custom `themeVariables` (pink) are ignored consistently because the diagram theme is locked; the EXPECT explicitly allows this. | `conf-16.png` |
| T-MM-072 | PASS | `securityLevel: loose`/`htmlLabels: true` ignored; the `<img onerror>` label stays escaped text; no flag/execution. | `conf-16.png` |
| T-MM-080 | PASS | Mermaid inside a numbered list item renders (L1→L2); block is not indented under the item (cosmetic). | `conf-16.png` |
| T-MM-081 | PASS | Mermaid inside a blockquote renders (Q1→Q2). | `conf-16.png` |
| T-MM-082 | PASS | Fence inside a table cell stays literal inline code; no diagram. | `conf-16.png` |
| T-MM-083 | PASS | Tilde-fenced Mermaid renders (T1→T2). | `conf-16.png` |
| T-MM-084 | PASS | Only exact `mermaid` (optionally with title/attr tokens) renders; `Mermaid` and `mmd` stay code blocks — consistent and reproducible. | `conf-16.png` |
| T-MM-085 | PASS | Back-to-back diagrams both render; the first diagram’s red class does not bleed into the second. | `conf-16.png` |
| T-MM-086 | PASS | The identical pie renders three independent times with the same 33/67 split. | `conf-17.png`, `conf-18.png` |
| T-MM-090 | PASS | Syntax error → contained error box for that diagram only; document continues. | `conf-18.png` |
| T-MM-091 | PASS | Unknown diagram type → contained “No diagram type detected” box. | `conf-18.png` |
| T-MM-092 | PASS | Empty diagram → contained error box, no crash or blank layout break. | `conf-18.png` |
| T-MM-093 | PASS | Huge label wraps in a tall narrow node; B stays beside it; no horizontal layout explosion. | `conf-19.png` |
| T-MM-094 | PASS | Recovery→OK renders after the error boxes. | `conf-19.png` |
| T-MM-095 | PASS | `t` re-renders flowcharts/pies in the dark palette (classDef red survives), error boxes remain correct, and toggling back restores light. | `conf-dark-flow.png`, `conf-dark-errors.png` |

## Smoke test (`00-smoke-test.md`)

Sanity pass completed. All 18 Mermaid types render: flowchart, sequence, class,
state, ER, Gantt, pie, mindmap, git graph, journey, timeline, quadrant,
requirement, C4, Sankey, XY chart, block and architecture. The intentionally
invalid diagram shows a contained error box and the document continues to
`*End of document.*`.

The three 0.7.2 smoke deviations in scope are fixed:

| 0.7.2 smoke defect | 0.7.3 result | Evidence |
|---|---|---|
| Nested bullets under `PostgreSQL`/`Observability` rendered as code boxes | Fixed: `pgvector`, `Replication`, `Prometheus`, `OpenTelemetry` are nested bullets. | `smoke-00.png` |
| HTML comment text visible in §10 | Fixed: `HTML comment (should be invisible):` is followed by nothing. | `smoke-14.png` |
| Broken-image alt text missing | Fixed: `Alt text for missing image` is shown. | `smoke-14.png` |

Other smoke observations:

- `[TOC]`, YAML front matter (conformance file), definition lists, math and
  `:rocket:`/`:tada:`/`:warning:` shortcodes stay literal — unsupported
  extensions, N/A.
- `<kbd>`, `<sup>`, `<sub>` and the `<details>` block render as escaped text or
  lose their raw-HTML wrapper; `<summary>` text is dropped. Same native-renderer
  scope as T-CM-090/092.
- The smoke “Special characters and long labels” flowchart wraps the long node
  label automatically; the invalid-diagram error box names the parse line.
- Smoke §8.12 quadrant chart clips the rightmost point label
  (`Migrate databas`) at the diagram edge — cosmetic.

## Fixed 0.7.2 fails (re-tested explicitly)

| 0.7.2 ID / defect | Status | 0.7.3 evidence |
|---|---|---|
| T-CM-008 heading anchors with inline link/autolink put the URL in the slug | **FIXED** | Off-screen heading + `#fragment` click jumps; slug matches (`anchor8-offscreen2.png`, `anchor8-after.png`). |
| T-GF-010 `~~~three tildes~~~` struck the text | **FIXED** | Literal tildes, no strikethrough (`crop-gf010d.png`). |
| T-UN-002 Hebrew tofu | **FIXED** | Shaped Hebrew (`crop-hebrew.png`). |
| T-MM-010 sequence autonumber unreadable | **FIXED** | Light digits 1–13 on dark badges (`crop-mm010.png`). |
| T-MM-011 quoted participant alias kept quotes | **FIXED** | `Service A (v2.1)` (`conf-11.png`). |
| HTML comments visible (smoke §10) | **FIXED** | Comment gone (`smoke-14.png`). |
| Broken image alt text missing (smoke §10) | **FIXED** | Alt text shown (`smoke-14.png`). |
| Nested list collapsed to code (smoke §2) | **FIXED** | Nested bullets (`smoke-00.png`). |
| T-CM-076 long code line soft-wraps | **STILL FAILS** (0.7.3 declares wrapping intentional) | Wrapped remainder on an unnumbered line (`crop-cm076a.png`, `crop-cm076b.png`). |
| T-UN-004 ZWJ/flag emoji split | **STILL FAILS → documented known limit, N/A** | Split glyphs (`conf-07.png`). |
| T-MM-070 frontmatter `theme: dark` ignored | **STILL FAILS vs EXPECT → documented palette lock, N/A** | Light nodes, honoured title/step edges (`conf-16.png`). |

## Regressions vs 0.7.2

**None attributable to 0.7.3.** `git diff 9538394..HEAD` touches only
`src/app/{image,keys,mod}.rs`, `src/doc.rs`, `src/fonts.rs`, `src/main.rs`,
`src/mermaid.rs`, `src/theme.rs`; the inline/entity parser `src/justify.rs` is
unchanged. One result conflicts with the 0.7.2 report:

- **T-CM-044 entities.** 0.7.2 was recorded PASS (“`&copy;` … decode”). On 0.7.3
  `&copy;`, `&#35;`, `&#x1F600;` and `&#0;` stay literal (`decode_entity` is a
  fixed whitelist). Because the parser did not change between the two commits,
  this looks like a 0.7.2 mis-score rather than a new regression; it is scored
  FAIL here against the CommonMark expectation.
- Footnote markers changed from superscript links (0.7.2) to literal `[^1]`
  text. `T-GF-011` was N/A then and is N/A now; noted as a behaviour change, not
  a scored regression.

## Still open

1. **T-CM-044** — decode named/numeric entities beyond the seven-name whitelist
   (`&copy;`, `&#NN;`, `&#xHH;`, `&#0;` → U+FFFD).
2. **T-CM-076** — long code lines wrap instead of scrolling. 0.7.3 documents
   this as a deliberate choice, so it remains a fixture-EXPECT deviation.
3. **T-MM-070** — frontmatter `theme:` is ignored. Documented palette lock;
   fixture EXPECT still asks for dark.
4. **T-UN-004** — ZWJ and regional-indicator emoji render split. Documented
   epaint/outline-font limit.
5. **T-GF-011** — footnote definitions are misparsed: the indented continuation
   and its fenced code become a top-level code block (markers now stay literal).
6. **T-CM-090/091/092/093** — raw block HTML loses its text content, and
   `<details>` loses its summary; inline HTML is escaped while block HTML is
   dropped, so handling is not uniform.
7. **Cosmetic** — radar axis labels clipped (`T-MM-060`), quadrant point label
   clipped (smoke §8.12), `mailto:` prefix shown in autolink labels (`T-CM-033`),
   continuation paragraphs/sub-tasks flush left instead of indented
   (`T-CM-054/056`), three-bullet-char lists visually merge (`T-CM-053`).

## Could not verify

- Exact SVG style attributes (stroke widths, dash patterns) at full size for
  every diagram; presence/shape/colour and containment were checked, not every
  CSS value.
- Remote/`data:` image pixels: the native viewer does not fetch them, so only
  alt-text behaviour was observed.
- Anchor uniqueness for T-CM-006 is not visible in the UI (hash ids); confirmed
  from `src/doc.rs` and its unit tests, plus the rendered duplicate headings.
- Pixel-level comparison against a 0.7.2 binary (not available); the 0.7.2
  claims are taken from its result files and the git diff.

## Short recommendations

1. Widen `decode_entity` to named and numeric HTML entities (or document the
   whitelist as a hard CommonMark deviation).
2. Support footnote definitions, or render the whole footnote syntax as plain
   text so the continuation cannot become a code block.
3. Keep the documented theme-lock and wrap decisions but consider rewording
   T-MM-070/T-CM-076 in a future fixture revision, since the literal EXPECTs
   still ask for dark theme and horizontal scrolling.
4. Optionally widen the radar/quadrant viewBox to stop label clipping.
