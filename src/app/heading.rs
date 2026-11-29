//! Heading rendering for the `<mdheading>` html hook: one left-aligned,
//! wrapped row per heading, scaled by level and painted in the strong colour.

use std::collections::HashMap;

use super::searchui::SearchUi;
use crate::doc::HeadingSpec;
use crate::justify;

/// Shared, interior-mutable state backing the `<mdheading>` render path. Holds
/// the parsed specs and the reading column recorded once per frame.
pub(crate) struct HeadingUi {
    specs: HashMap<String, HeadingSpec>,
    /// Reading column in effect this frame; `ui.available_width()` inside the
    /// html hook is not that column.
    column: f32,
}

impl HeadingUi {
    pub(crate) fn new(specs: HashMap<String, HeadingSpec>) -> Self {
        HeadingUi { specs, column: 0.0 }
    }

    /// Record the document's reading column once per frame, before the viewer
    /// runs.
    pub(crate) fn begin_frame(&mut self, column: f32) {
        self.column = column;
    }

    pub(crate) fn reset(&mut self, specs: HashMap<String, HeadingSpec>) {
        self.specs = specs;
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, id: &str, search: &mut SearchUi) {
        // Borrow the spec for the frame; nothing in `self` is mutated here.
        let Some(spec) = self.specs.get(id) else {
            return; // unknown id: draw nothing, never panic
        };
        let column = self.column;
        let body = justify::body_font(ui);
        let size = heading_size(spec.level, body.size);
        let font = egui::FontId::new(size, body.family);
        let color = ui.visuals().strong_text_color();
        let runs = justify::parse_inline_cached(&spec.text);
        let row_h = ui.text_style_height(&egui::TextStyle::Body);
        // Vertical breathing room in body rows. The gap above stays at one row
        // (it matches the old `<mdspace>` spacing); the gap below is tightened
        // so a heading does not float away from the body that belongs to it.
        let before = row_h * 0.55;
        let after = row_h * 1.2;
        // The html hook runs in a wrapping left-to-right layout, where a bare
        // `add_space` would advance horizontally; the vertical wrapper makes the
        // gaps above and below real vertical space.
        ui.vertical(|ui| {
            if spec.space_before {
                ui.add_space(before);
            }
            // Record at the heading's text top, after the gap above, so a jump
            // does not leave a blank band.
            let text = search.cached_text(id, || justify::search_text(&spec.text));
            let block = search.record(ui, text);
            record_heading_anchor(search, &spec.text, block);
            search.record_heading(&spec.id, block);
            let (ranges, current) = search.highlights(block);
            let highlights = justify::MatchHighlight {
                ranges: &ranges,
                current,
                selection: search.selection_range(block),
            };
            if runs.is_empty() {
                // `#` still owns a heading row, not just the gaps.
                let row_h = ui.fonts_mut(|f| f.row_height(&font));
                ui.allocate_space(egui::vec2(column, row_h));
                search.set_height(block, row_h);
            } else {
                let painted = justify::draw_with(ui, &runs, column, font, color, false, highlights);
                search.set_height(block, painted.height);
                search.set_rect(block, painted.rect);
                search.set_char_map(block, painted.chars);
                for rect in painted.interactives {
                    search.add_control(rect, egui::CursorIcon::PointingHand);
                }
            }
            if spec.space_after {
                ui.add_space(after);
            }
        });
    }
}

/// Record `text`'s GitHub-style anchor for `block`. The plain slug is used
/// unless an earlier heading this frame claimed it; then `-1`, `-2`, … is
/// appended, so a click on `#duplicate-1` reaches the second heading. Anchors
/// live for one frame and headings are painted in document order, so the
/// suffix numbering is stable.
pub(crate) fn record_heading_anchor(search: &mut SearchUi, text: &str, block: usize) {
    let slug = crate::doc::slug(text);
    let anchor = search.claim_anchor(&slug);
    search.record_anchor(&anchor, block);
}

/// Font size of a heading at `body` size: H1 = 1.6×, H2 1.4×, H3 1.2×,
/// H4 1.1×, H5/H6 1.0×.
pub(crate) fn heading_size(level: u8, body: f32) -> f32 {
    let scale = match level {
        1 => 1.6,
        2 => 1.4,
        3 => 1.2,
        4 => 1.1,
        _ => 1.0,
    };
    body * scale
}

#[cfg(test)]
mod tests {
    mod anchors {
        use super::super::record_heading_anchor;
        use crate::app::searchui::SearchUi;

        #[test]
        fn a_free_slug_is_recorded_as_is() {
            let mut search = SearchUi::new();
            record_heading_anchor(&mut search, "Intro", 3);
            assert_eq!(search.anchor_block("intro"), Some(3));
        }

        #[test]
        fn duplicate_headings_get_github_style_suffixes() {
            // GitHub anchors the second copy of `## Same` as `same-1`, the
            // third as `same-2`; a click on either must reach that heading.
            let mut search = SearchUi::new();
            record_heading_anchor(&mut search, "Same", 1);
            record_heading_anchor(&mut search, "Same", 7);
            record_heading_anchor(&mut search, "Same", 9);
            assert_eq!(search.anchor_block("same"), Some(1));
            assert_eq!(search.anchor_block("same-1"), Some(7));
            assert_eq!(search.anchor_block("same-2"), Some(9));
        }

        #[test]
        fn suffixing_skips_a_slug_that_already_ends_in_a_number() {
            // `same-1` written as its own heading keeps its slug; the second
            // `Same` must then take `same-2` rather than stealing it.
            let mut search = SearchUi::new();
            record_heading_anchor(&mut search, "Same", 1);
            record_heading_anchor(&mut search, "Same-1", 2);
            record_heading_anchor(&mut search, "Same", 3);
            assert_eq!(search.anchor_block("same-1"), Some(2));
            assert_eq!(search.anchor_block("same-2"), Some(3));
        }

        #[test]
        fn suffix_numbering_restarts_each_frame() {
            // Anchors live for one frame; the suffix cursor must reset with them
            // or the second frame's first duplicate jumps to `same-42`.
            let mut search = SearchUi::new();
            record_heading_anchor(&mut search, "Same", 1);
            record_heading_anchor(&mut search, "Same", 2);
            assert_eq!(search.anchor_block("same-1"), Some(2));
            search.begin_frame();
            record_heading_anchor(&mut search, "Same", 3);
            record_heading_anchor(&mut search, "Same", 4);
            assert_eq!(search.anchor_block("same"), Some(3));
            assert_eq!(search.anchor_block("same-1"), Some(4));
        }
    }

    mod size {
        use super::super::heading_size;

        #[test]
        fn scales_per_level() {
            let approx = |level: u8, body: f32, want: f32| {
                let got = heading_size(level, body);
                assert!((got - want).abs() < 1e-4, "{level}: {got} != {want}");
            };
            approx(1, 14.0, 22.4);
            approx(2, 14.0, 19.6);
            approx(3, 14.0, 16.8);
            approx(4, 14.0, 15.4);
            approx(5, 14.0, 14.0);
            approx(6, 14.0, 14.0);
            // Out-of-range levels fall back to body size, never panic.
            assert_eq!(heading_size(0, 10.0), 10.0);
            assert_eq!(heading_size(7, 10.0), 10.0);
        }
    }
}
