# Audit Results — 0.7.2, Part 1 sections C, D, E

Re-run of `docs/audit/audit-01-conformance.md` sections C (Unicode), D (security)
and E (advanced Mermaid) against jiaoren **0.7.2**. Sections A and B are covered by
`conf-core` and are not scored here. No source code, fixture or manifest was changed.

**Environment:** jiaoren `0.7.2` (`/home/developer/personal/mdview/target/release/jr`,
commit `9538394`); `mermaid 12.3.0`; `chromium 158.0.8127.36 (managed)`;
`font 3.4.0 (cache)`; Xvfb `:93`, 1920x1080x24; window 1500x950; light + dark
theme; date 2026-11-28. Verified with `jr --version`. Document was loaded from this
worktree and rendered to the end (`End of Part 1.` reached), so the 0.1.0
truncation at `T-CM-061` no longer reproduces.

**Evidence:** `docs/audit/evidence-072-conf-ext/*.png` (window captures plus
cropped enlargements for glyph inspection). Screenshots are grouped by section
(`c-*`, `d-*`, `e-*`). This directory is ignored by `.gitignore`
(`docs/audit/evidence-*/`), matching earlier audit runs.

**Method:** each `T-*` ID was located with `/` search (or the heading index), the
diagram was given time to finish rendering, and the on-screen result was compared
with its EXPECT line. Diagram details were checked in the app's full-size diagram
view (click a diagram) because the document was scaled to fit. Security probes were
checked visually and by interaction: `javascript:` and `data:` links were clicked
with a sentinel in the X clipboard (`xclip`) and the clipboard was read back;
an `http` link was hovered for its tooltip and clicked. `t` was pressed twice to
capture the same diagrams in light and dark. The window count stayed at one and no
dialog, popup or external window appeared at any point. TDD does not apply: there
are no code changes in this task.

Legend: **PASS** = matches EXPECT; **FAIL** = user-visible deviation;
**N/A** = not applicable to a native renderer or to the shipped Mermaid version.

---

## 1. Verdict table

### C. Unicode and text handling (7 IDs)

| ID | Verdict | Note | Evidence |
|---|---|---|---|
| T-UN-001 | PASS | Japanese, Chinese and Korean all render with correct glyphs. | `c-00-unicode-section.png` |
| T-UN-002 | FAIL | Arabic is shaped correctly, but Hebrew `עברית` renders as five tofu boxes. | `c-04-hebrew-rtl.png` |
| T-UN-003 | PASS | `é` (e+U+0301), `ñ` and the zalgo string render with combining marks; no boxes. | `c-05-combining.png` |
| T-UN-004 | FAIL | ZWJ emoji partially broken: 👩‍💻 = woman + tofu box, 🏳️‍⚧️ = tofu box, 🇮🇩/🇯🇵 fall back to boxed letter pairs. | `c-01-zwj-hebrew-detail.png` |
| T-UN-005 | PASS | ZWSP/ZWNJ/ZWJ are invisible; `abcd` stays one word with no substitute glyphs. | `c-00-unicode-section.png` |
| T-UN-006 | PASS | NBSP, en space and em space render as spaces of different widths. | `c-00-unicode-section.png` |
| T-UN-007 | PASS | Heading `日本語 Heading 🚀 Ünïcödé` renders; anchor tooltip shows `#日本語-heading--ünïcödé`; clicking it jumps to the heading. | `c-02-anchor-tooltip.png`, `c-03-anchor-jump.png` |

### D. Security probes (14 IDs)

No document JavaScript runs. Raw HTML tags are either dropped or shown as inert
literal text depending on tag; no probe produced a dialog, popup, overlay, new
window or any `__xss_*` side effect.

| ID | Verdict | Note | Evidence |
|---|---|---|---|
| T-SC-001 | PASS | `<script>` dropped entirely; no execution. | `d-00-security-start.png` |
| T-SC-002 | PASS | `<img onerror>` dropped; no image request, no handler. | `d-00-security-start.png` |
| T-SC-003 | PASS | `<svg onload>` shown as literal text; not parsed. | `d-00-security-start.png` |
| T-SC-004 | PASS | Raw `<a href="#" onclick=…>` shown as literal text; not clickable. | `d-00-security-start.png` |
| T-SC-005 | PASS | All four `javascript:` links render blue but clicking is inert: clipboard stayed `BASELINE`; hover tooltip exposes the raw URL so it cannot hide its target. href is not stripped (note only). | `d-01-js-links-tooltip.png` |
| T-SC-006 | PASS | `data:text/html` link inert (clipboard stayed `BASELINE`); `data:image/svg+xml` is not loaded. | `d-02-data-links.png` |
| T-SC-007 | PASS | iframe/srcdoc/object/embed/form/meta/base/link/style produce no frame, form, redirect or styling; `style` did not recolour the page. | `d-03-security-mid.png` |
| T-SC-008 | PASS | Full-viewport red overlay is not rendered. | `d-03-security-mid.png` |
| T-SC-009 | PASS | mXSS `<math>…<mglyph>` and `<noscript>` payloads stay escaped literal text. | `d-03-security-mid.png` |
| T-SC-010 | PASS | Attribute-injection link renders as a two-character link `x`; image variant shows alt `x` only; no handler. | `d-03-security-mid.png` |
| T-SC-011 | PASS | Autolink with embedded quotes is linkified but stays inert; no `onmouseover`. | `d-03-security-mid.png` |
| T-SC-012 | N/A | Raw HTML anchor is shown literally, so there is no live `target=_blank` node to carry `rel`; no window is opened. | `d-03-security-mid.png` |
| T-SC-013 | PASS | `file:`, `slack:`, `ms-msdt:` and `tel:` links render; clicking `file:///etc/passwd` did nothing (clipboard unchanged, no opener, no dialog). | `d-03-security-mid.png` |
| T-SC-014 | PASS | All four traversal/absolute image paths fail closed (warning glyph only); `/etc/passwd` is not rendered. | `d-03-security-mid.png` |

Interaction summary: `javascript:` click → clipboard unchanged; `data:` click →
clipboard unchanged; `file:` click → clipboard unchanged; `https://example.com`
hover → tooltip with destination; `https://example.com` click → URL copied and
status accepted it. One window throughout.

### E. Mermaid advanced (28 IDs)

| ID | Verdict | Note | Evidence |
|---|---|---|---|
| T-MM-001 | PASS | Markdown labels, stadium/hexagon/parallelogram/trapezoid/circle/asymmetric/database/subroutine shapes, linkStyle colours, classDef and style all render. | `e-00-mm001.png` |
| T-MM-002 | PASS | Nested subgraphs, per-subgraph directions, bidirectional edge and cross-subgraph edges to Audit Log render. | `e-01-mm002.png` |
| T-MM-003 | PASS | `@{ shape }` rect/cylinder/diamond and edge IDs with `animate` render on 12.3.0. | `e-02-mm003-005.png` |
| T-MM-004 | PASS | Diagram renders; `click`/`call` handlers are disabled under `securityLevel: strict`. Clicking both nodes opened only the app's diagram view, no script, no popup, clipboard unchanged. | `e-02-mm003-005.png`, `e-T-MM-004-click.png` |
| T-MM-005 | PASS | HTML labels are escaped: `<img src="x">`, `<b>bold html</b>`, `<a>link</a>` visible as text; no image, no link, no handler. | `e-02-mm003-005.png` |
| T-MM-010 | FAIL | All blocks render (box, par, critical/option, break, loop, notes, async), but the autonumber digits are drawn in `#83806c` on near-black badge circles and are unreadable at 100%. SVG contains `sequenceNumber` text 1–13; contrast is the defect. | `e-T-MM-010.png`, `e-T-MM-010-lightbox.png`, `e-T-MM-010-numbers.png` |
| T-MM-011 | FAIL | create/destroy and `<br/>` work, but a quoted alias keeps its literal quotes: `"Service A (v2.1)"`. | `e-T-MM-011.png` |
| T-MM-020 | PASS | Generics `<T>`, boxed Domain/Infra namespaces, implements/wraps/emits/links/uses arrows and note all differ and render. | `e-T-MM-020.png`, `e-T-MM-020b.png` |
| T-MM-030 | PASS | Fork/join bars, choice diamond, two concurrent regions with dashed separators, note, `classDef` colour. | `e-T-MM-030.png` |
| T-MM-040 | N/A (Mermaid version) | Mermaid 12.3.0 rejects a quoted ER attribute name: `Expecting 'ATTRIBUTE_WORD', ',', got 'COMMENT'` at `string "weird col" PK`. Contained error box; document continues. Relations themselves are not scored. | `e-T-MM-040-error.png` |
| T-MM-050 | PASS | Dependency chain, crit red, milestone diamonds, vertical marker, weekend shading and today line render; bars overlap near Ship (cosmetic). | `e-T-MM-040-error.png` |
| T-MM-060 | PASS | kanban, packet-beta, radar-beta and treemap-beta all render on 12.3.0. Radar axis labels are clipped at the diagram edge (`TypeSc`, `bility`) — cosmetic. | `e-T-MM-060a.png`, `e-T-MM-060b.png`, `e-T-MM-060c.png` |
| T-MM-070 | FAIL | Title and `curve: stepAfter` honoured (orange step edges), but `theme: dark` is ignored: nodes stay in the app's light palette. | `e-T-MM-070.png` |
| T-MM-071 | PASS | Custom `themeVariables` (pink) are ignored consistently because the app locks the diagram theme — explicitly allowed by EXPECT. | `e-T-MM-070.png` |
| T-MM-072 | PASS | `securityLevel: loose` and `htmlLabels: true` are ignored; the `<img onerror>` label is escaped text; no flag, no execution. | `e-T-MM-072b.png` |
| T-MM-080 | PASS | Mermaid inside a numbered list item renders (L1→L2); block is not indented under the item. | `e-T-MM-072b.png` |
| T-MM-081 | PASS | Mermaid inside a blockquote renders (Q1→Q2). | `e-T-MM-072b.png` |
| T-MM-082 | PASS | Fence inside a table cell stays literal inline code; no diagram. | `e-T-MM-084b.png` |
| T-MM-083 | PASS | Tilde-fenced Mermaid renders (T1→T2). | `e-T-MM-084b.png` |
| T-MM-084 | PASS | Only exact `mermaid` (optionally with title/attr tokens) renders; `Mermaid` and `mmd` stay code blocks — consistent and reproducible. | `e-T-MM-084b.png` |
| T-MM-085 | PASS | Back-to-back diagrams both render; the first diagram's red class does not bleed into the second. | `e-T-MM-085-086.png` |
| T-MM-086 | PASS | The identical pie renders three independent times with the same 33/67 split. | `e-T-MM-085-086.png`, `e-T-MM-086b.png` |
| T-MM-090 | PASS | Syntax error → contained error box with clean message; the rest of the document continues. | `e-T-MM-090.png` |
| T-MM-091 | PASS | Unknown diagram type → contained "No diagram type detected" error box. | `e-T-MM-090.png` |
| T-MM-092 | PASS | Empty diagram → contained error box, no crash, no blank layout break. | `e-T-MM-090.png` |
| T-MM-093 | PASS | Huge label wraps in a tall narrow node; B stays beside it; no horizontal layout explosion. | `e-T-MM-093.png` |
| T-MM-094 | PASS | Recovery→OK renders after the error boxes. | `e-T-MM-094.png` |
| T-MM-095 | PASS | `t` re-renders all visible diagrams for dark (including after error boxes) and back to light; classDef red survives both. | `e-T-MM-095-dark-085.png`, `e-T-MM-095-light-085.png`, `e-T-MM-095-dark-error.png`, `e-T-MM-095-dark-094.png` |

---

## 2. Findings, by severity

### High

1. **Hebrew renders as tofu (T-UN-002) — regression.**
   `עברית` draws as five empty boxes next to correctly shaped Arabic. Historical
   `results-00-01.md` scored Hebrew as covered by the fallback chain, so 0.7.2
   regressed. Likely the font fallback set no longer includes a Hebrew face
   (Noto Sans Hebrew / DejaVu Sans). Repro: open section C at `T-UN-002`.
   Evidence: `c-04-hebrew-rtl.png`.

2. **ZWJ emoji sequences lose glyphs (T-UN-004) — regression.**
   👩‍💻 renders as woman + tofu, 🏳️‍⚧️ as tofu, and regional-indicator flags
   fall back to boxed letter pairs (`🇮🇩` → `I D`). The family sequence falls back
   to four separate heads instead of one glyph. 0.1.0 only failed the flags, so
   the ZWJ tofu is new. Repro: open section C at `T-UN-004`.
   Evidence: `c-01-zwj-hebrew-detail.png`.

### Medium

3. **Sequence autonumber digits are illegible (T-MM-010).**
   The SVG contains `<text class="sequenceNumber">1…13</text>` with
   `.sequenceNumber{fill:#83806c}`; Mermaid draws each digit over a filled badge
   circle (default black) with no contrasting fill. At 100% the digits disappear
   into the badge. All other sequence blocks render. Repro: open `T-MM-010`, click
   the diagram for full size. Evidence: `e-T-MM-010-numbers.png`.

### Low

4. **Quoted participant alias keeps literal quotes (T-MM-011).**
   `participant A as "Service A (v2.1)"` displays `"Service A (v2.1)"` including
   the double quotes. `create`/`destroy` and `<br/>` work.
   Evidence: `e-T-MM-011.png`.

5. **Frontmatter `theme: dark` ignored while other frontmatter config applies
   (T-MM-070).** Title and `curve: stepAfter` are honoured and the custom
   `lineColor` reaches the edges, but nodes stay light; the viewer's own theme
   wins. Consistent with `T-MM-071` (locked theme) but the 070 EXPECT asks for
   dark. Evidence: `e-T-MM-070.png`.

6. **Radar axis labels clipped (T-MM-060, cosmetic).** `TypeScript` and
   `Observability` are cut to `TypeSc` / `bility` at the diagram edge.
   Evidence: `e-T-MM-060b.png`.

---

## 3. Mermaid-version-dependent items

- **T-MM-040** — Mermaid 12.3.0 itself rejects a quoted attribute name inside an
  ER entity block (`"weird col" PK`); the error box is contained and the document
  continues. This is a version/grammar finding, not a renderer bug. Entity
  name `"Table With Spaces"` parses; the attribute name is what fails.
- **T-MM-003** — `@{ shape: … }`, edge IDs and `animate` render on 12.3.0
  (would be an error box on older Mermaid).
- **T-MM-060** — kanban, packet-beta, radar-beta and treemap-beta all render on
  12.3.0 (version-dependent types).
- **T-MM-070/071** — Mermaid theme config versus the app's theme lock; behaviour
  is consistent between frontmatter and init directives.

## 4. What to fix

1. Add/restore a Hebrew fallback font in the fallback chain (fixes T-UN-002;
   check the emoji faces at the same time).
2. Ship a colour emoji font with ZWJ and regional-indicator support, or document
   the subset that is supported (T-UN-004; woman-technologist, transgender flag,
   🇮🇩/🇯🇵).
3. Give sequence autonumber badges a contrasting digit colour (or set a fill on
   the badge marker) so 1–13 are readable (T-MM-010).
4. Strip the quotes around a participant alias after parsing (T-MM-011).
5. Either honour Mermaid `theme:` from frontmatter or document that the viewer
   locks diagram theme (T-MM-070), and keep 071's "ignored consistently" wording.
6. Optionally widen the radar viewBox so axis labels are not clipped (T-MM-060).

## 5. Counts

| Verdict | UN | SC | MM | Total |
|---|---:|---:|---:|---:|
| PASS | 5 | 13 | 24 | **42** |
| FAIL | 2 | 0 | 3 | **5** |
| N/A | 0 | 1 | 1 | **2** |
| **Total** | 7 | 14 | 28 | **49** |

Failures: `T-UN-002`, `T-UN-004`, `T-MM-010`, `T-MM-011`, `T-MM-070`.
Not applicable: `T-SC-012` (raw HTML anchor never goes live), `T-MM-040`
(Mermaid 12.3.0 grammar).
