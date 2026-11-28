# Audit 0.7.2 — findings re-scored after the 0.7.3 fixes

**What this is:** the four 0.7.2 reports (`results-072-conf-core.md`,
`results-072-conf-ext.md`, `results-072-hostile.md`, `results-072-perf.md`) were recorded
against 0.7.2. They stay unchanged as historical evidence; this file records the verdict for
every item that was `FAIL` there, against the merged 0.7.3 tree (`6f78fce`, four audit-fix
branches merged into `master`).

No item that passed on 0.7.2 is re-scored here. `results-072-perf.md` had no failures.

## Re-scored findings

| ID | 0.7.2 verdict | 0.7.3 verdict | Evidence |
|---|---|---|---|
| `T-CM-008` | FAIL — a heading with an inline link put the link destination in the anchor slug | **PASS** | `doc::tests::anchors::anchor_slug_ignores_link_destination`, `slug()` drops `<https://…>` destinations and keeps the visible label; probe: `See <https://example.com> now` → `see-httpsexamplecom-now` |
| `T-CM-076` | FAIL — a very long code line soft-wraps instead of scrolling horizontally | **Intentional** | Design decision, not a defect: wrapping keeps layout, selection and search geometry intact for a reader. Documented in `README.md` (code blocks) and in the plan's Decision 1 |
| `T-GF-010` | FAIL — `~~~three tildes~~~` showed the tildes *and* struck the text | **PASS** | `doc::audit_regressions::three_tildes_are_not_strikethrough`; rendered probe on the merged build shows `~~~three tildes~~~` literal |
| `T-UN-002` | FAIL — Hebrew `עברית` rendered as tofu boxes | **PASS** | `fonts::tests::fallbacks_cover_hebrew` (ignored-by-design, machine-dependent); Noto Sans Hebrew loaded as a fallback; rendered probe on the merged build shows shaped Hebrew next to shaped Arabic |
| `T-UN-004` | FAIL — ZWJ/flag emoji fall back to components | **Known limit** | Not fixable in the app: epaint rasterizes emoji through the outline rasterizer, so a colour/ZWJ glyph (CBDT/COLR table) is not a single glyph. Documented in `src/fonts.rs` and in `README.md`; tofu is gone for the fonts that are present, the tone/ZWJ composition is what remains |
| `T-MM-010` | FAIL — autonumber digits drawn `#83806c` on a near-black badge | **PASS** | `theme::tests::theme::sequence_number_colour_is_readable_on_the_badge`; the sequence-number text now takes a light colour on the dark badge |
| `T-MM-011` | FAIL — a quoted alias kept its literal quotes | **PASS** | `mermaid::tests::mermaid::quoted_participant_alias_loses_its_quotes`, plus the ambiguous and CRLF variants; `"Service A (v2.1)"` renders as `Service A (v2.1)` |
| `T-MM-070` | FAIL — frontmatter `theme: dark` ignored | **Intentional** | The viewer owns the diagram palette so light/dark stays consistent, stated in `README.md` (colours section) and enforced by `theme::mermaid_variables` |
| `T-HO-021` | FAIL — a bare CR merged the words around it | **PASS** | `doc::tests::bare_cr_breaks_the_line`; probe text keeps both lines and the following paragraph separate |
| `T-HO-031` | FAIL — `\| :-: \| -:- \|` re-accepted by the lenient library | **PASS** | `doc::tests::tables::malformed_delimiter_falls_back_to_verbatim` and the three delimiter-shape tests; rendered probe shows the malformed run as a literal code block |

## Merged-build gate

```
cargo fmt --check                              -> exit 0
cargo clippy --all-targets -- -D warnings      -> cargo clippy: No issues found
cargo test                                     -> 556 passed, 6 ignored (2 suites)
cargo build                                    -> warning-free
```

Rendered probe (Xvfb `:93`, 1400x900, merged build): `/tmp/opencode/after-fixes/probe.png` —
`T-GF-010`, `T-UN-002`, `T-HO-021`, `T-HO-031` checked on screen. Mermaid items are covered by
the unit tests above and by the worker screenshots recorded in
`.tasks/fix-mermaid.report.md`; `T-CM-008` by its slug test and the anchor-jump tests.

## Remaining, not blocking

- Multi-line `<!-- … -->` in a quote or a pipe paragraph still paints (pre-existing).
- `justify::html_tag_len` and `doc::slug_tag_len` are duplicates; copying a table cell with
  `<https://…>` as CSV drops the URL. Follow-up, `src/justify.rs` was out of scope.
- `parse_list_block`'s doc comment still describes the old indent rule.
