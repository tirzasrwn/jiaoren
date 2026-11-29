//! Fenced-code rendering for the `<mdcode>` html hook: verbatim monospace text
//! on a code-coloured background, soft-wrapped to the reading column with a
//! right-aligned line-number gutter. Continuation rows keep an empty gutter.

use std::collections::HashMap;
use std::rc::Rc;

use super::searchui::SearchUi;
use super::widgets;
use crate::doc::CodeSpec;

/// Shared, interior-mutable state backing the `<mdcode>` render path. Holds the
/// parsed specs and the reading column recorded once per frame.
pub(crate) struct CodeUi {
    specs: HashMap<String, CodeSpec>,
    /// Reading column in effect this frame; `ui.available_width()` inside the
    /// html hook is not that column.
    column: f32,
    /// Document zoom, so the copy icon and its clearance scale with the text.
    zoom: f32,
    /// Per-id occurrence counter so identical code blocks get distinct ids.
    occurrences: HashMap<String, usize>,
    /// Set when a block's copy button was clicked this frame.
    copied: bool,
    /// Wrapped rows and box metrics per (block, column, font, dpi). Scrolling
    /// only translates these, so the expensive layout runs once.
    layouts: HashMap<CodeLayoutKey, CodeLayout>,
}

type CodeLayoutKey = (String, i32, i32, i32);

/// Layouts kept before stale zoom/column/DPI keys are evicted. Every key that
/// matches the current frame is kept, however many blocks the document has.
const MAX_LAYOUT_CACHE: usize = 96;

/// Reading column key, in hundredths of a point.
fn column_key(column: f32) -> i32 {
    (column * 100.0).round() as i32
}

/// Font size key, in hundredths of a point.
fn font_key(font: &egui::FontId) -> i32 {
    (font.size * 100.0).round() as i32
}

/// Display density key, in hundredths of a pixel per point.
fn ppp_key(ui: &egui::Ui) -> i32 {
    (ui.ctx().pixels_per_point() * 100.0).round() as i32
}

/// The code font of the current style, with a fallback for a style without a
/// monospace entry.
fn mono_font(ui: &egui::Ui) -> egui::FontId {
    ui.style()
        .text_styles
        .get(&egui::TextStyle::Monospace)
        .cloned()
        .unwrap_or_else(|| egui::FontId::monospace(14.0))
}

/// Whether two layout keys describe the same column, font and density. The id
/// is deliberately ignored: every block at the current zoom is kept.
fn same_layout_dims(key: &CodeLayoutKey, current: &CodeLayoutKey) -> bool {
    key.1 == current.1 && key.2 == current.2 && key.3 == current.3
}

/// Evict layouts from a previous zoom level or window width once the cache
/// grows, keeping every entry that matches this frame.
fn prune_stale_layouts<V>(layouts: &mut HashMap<CodeLayoutKey, V>, current: &CodeLayoutKey) {
    if layouts.len() > MAX_LAYOUT_CACHE {
        layouts.retain(|key, _| same_layout_dims(key, current));
    }
}

struct CodeLayout {
    rows: Vec<Row>,
    spans: Vec<(usize, usize)>,
    /// Byte offset of every source line, so a row can be sliced without
    /// collecting the block's lines again each frame.
    line_starts: Vec<usize>,
    cell: f32,
    gutter: f32,
    width: f32,
    content_height: f32,
    row_h: f32,
    pad: f32,
    top_pad: f32,
}

impl CodeUi {
    pub(crate) fn new(specs: HashMap<String, CodeSpec>) -> Self {
        CodeUi {
            specs,
            column: 0.0,
            zoom: 1.0,
            occurrences: HashMap::new(),
            copied: false,
            layouts: HashMap::new(),
        }
    }

    /// Record the document's reading column once per frame, before the viewer
    /// runs. Also drops layouts from a previous zoom/DPI/column so the cache
    /// stays bounded without a full clear (which would re-lay out every block on
    /// every zoom step).
    pub(crate) fn begin_frame(&mut self, ui: &egui::Ui, column: f32, zoom: f32) {
        self.column = column;
        self.zoom = zoom;
        self.occurrences.clear();
        let mono = mono_font(ui);
        let current = (
            String::new(),
            column_key(column),
            font_key(&mono),
            ppp_key(ui),
        );
        prune_stale_layouts(&mut self.layouts, &current);
    }

    pub(crate) fn reset(&mut self, specs: HashMap<String, CodeSpec>) {
        self.specs = specs;
        self.occurrences.clear();
        self.copied = false;
        self.layouts.clear();
    }

    /// Take the "a code block was copied" flag for the frame, if the button
    /// fired.
    pub(crate) fn take_copied(&mut self) -> bool {
        std::mem::take(&mut self.copied)
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, id: &str, search: &mut SearchUi) {
        // The spec is borrowed for the frame; every write below touches another
        // field of `self`, so no copy of the block text is needed.
        let Some(spec) = self.specs.get(id) else {
            return; // unknown id: draw nothing, never panic
        };
        let occurrence = {
            let count = self.occurrences.entry(id.to_string()).or_insert(0);
            let occurrence = *count;
            *count += 1;
            occurrence
        };
        let mono = mono_font(ui);
        // The block text is shared per placeholder id: the full source is
        // copied once, not on every frame.
        let text = search.cached_text(id, || spec.text.clone());
        let block = search.record(ui, Rc::clone(&text));
        let (ranges, current) = search.highlights(block);
        let selection = search.selection_range(block);
        // A drag selection (or an active one) owns the visual: the hover row
        // would otherwise light up a second time and read as a second
        // highlight on top of the selection.
        let selecting = search.selection.dragging || search.selection.is_active();
        let key: CodeLayoutKey = (
            id.to_string(),
            column_key(self.column),
            font_key(&mono),
            ppp_key(ui),
        );
        if !self.layouts.contains_key(&key) {
            self.layout(&key, &text, &mono, ui);
        }
        let Some(layout) = self.layouts.get(&key) else {
            return;
        };
        let (rect, content_height) = {
            let gap = crate::justify::block_gap(ui);
            // Reserve the inter-block gap inside the allocation; the background
            // and the block's recorded height stay on the content area.
            let (_, rect) =
                ui.allocate_space(egui::vec2(layout.width, layout.content_height + gap));
            (rect, layout.content_height)
        };
        search.set_height(block, content_height);
        search.set_rect(block, rect);
        // Off-screen blocks keep their height but paint nothing; a 9,000-line
        // document then costs only the visible rows per frame.
        if !ui.is_rect_visible(rect) {
            search.set_char_map(block, Vec::new());
            return;
        }
        // Per-line work only for blocks that actually paint, and only when a
        // search or selection can produce a mark at all. The line spans come
        // from the cached layout, so no per-frame pass over the whole block.
        let marks = LineMarks {
            hits: if ranges.is_empty() {
                Vec::new()
            } else {
                line_highlights_in(&layout.spans, &ranges, current)
            },
            selection: match selection {
                Some(range) => line_highlights_in(&layout.spans, &[range], None),
                None => Vec::new(),
            },
        };
        Self::paint_background(ui, layout, rect, selecting);
        let chars = Self::paint_rows(ui, layout, &text, rect, &mono, &marks);
        search.set_char_map(block, chars);
        let pad = layout.pad;
        self.copy_icon(ui, id, occurrence, rect, pad, &text, search);
    }

    /// Build (and cache) the wrapped rows and box metrics for `text`.
    fn layout(&mut self, key: &CodeLayoutKey, text: &str, mono: &egui::FontId, ui: &egui::Ui) {
        let row_h = ui.fonts_mut(|f| f.row_height(mono));
        let pad = row_h * 0.5;
        let top_pad = code_top_pad(row_h, self.zoom);
        let cell = line_width(ui, "M", mono);
        let spans = code_line_spans(text);
        let line_count = spans.len();
        // The number column plus one cell of gap; the text starts after it.
        let gutter = gutter_width(line_count, cell);
        // Leave the right padding inside the column so glyphs never spill past
        // the block's background.
        let content = content_width(self.column, gutter, pad, cell);
        let rows = layout_rows(text, content, &|s| line_width(ui, s, mono));
        let width = self.column.max(gutter + cell);
        let content_height = rows.len().max(1) as f32 * row_h + top_pad + pad;
        self.layouts.insert(
            key.clone(),
            CodeLayout {
                rows,
                spans,
                line_starts: line_byte_starts(text),
                cell,
                gutter,
                width,
                content_height,
                row_h,
                pad,
                top_pad,
            },
        );
    }

    /// The block background and the hovered source line's fill.
    fn paint_background(ui: &egui::Ui, layout: &CodeLayout, rect: egui::Rect, selecting: bool) {
        let painter = ui.painter().clone();
        let content =
            egui::Rect::from_min_size(rect.min, egui::vec2(layout.width, layout.content_height));
        painter.rect_filled(content, 0.0, ui.visuals().code_bg_color);
        // Like a table row: only the visual code line under the pointer gets the
        // theme's hover fill, painted above the block background and below the
        // glyphs/selection.
        let Some(pos) = ui.ctx().pointer_hover_pos() else {
            return;
        };
        if selecting || !content.contains(pos) {
            return;
        }
        let rel = (pos.y - (rect.top() + layout.top_pad)).max(0.0);
        let hovered_row = (rel / layout.row_h).floor() as usize;
        let Some(row) = layout.rows.get(hovered_row) else {
            return;
        };
        // A wrapped source line owns several visual rows; the hover covers every
        // row that belongs to the same source line.
        let first = layout
            .rows
            .iter()
            .position(|r| r.line == row.line)
            .unwrap_or(0);
        let last = layout
            .rows
            .iter()
            .rposition(|r| r.line == row.line)
            .unwrap_or(first);
        let row_rect = egui::Rect::from_min_size(
            egui::Pos2::new(
                content.left(),
                rect.top() + layout.top_pad + first as f32 * layout.row_h,
            ),
            egui::vec2(content.width(), (last + 1 - first) as f32 * layout.row_h),
        );
        painter.rect_filled(row_rect, 0.0, ui.visuals().widgets.hovered.weak_bg_fill);
    }

    /// Paint every visual row and return the block's char map for hit testing.
    fn paint_rows(
        ui: &egui::Ui,
        layout: &CodeLayout,
        source: &str,
        rect: egui::Rect,
        mono: &egui::FontId,
        marks: &LineMarks,
    ) -> Vec<crate::justify::CharSpan> {
        let selection_fill = crate::justify::selection_color(ui);
        let other_fill = crate::justify::highlight_color(ui, false);
        let current_fill = crate::justify::highlight_color(ui, true);
        let color = ui.visuals().text_color();
        let number_color = ui.visuals().weak_text_color();
        let text_left = rect.left() + layout.pad + layout.gutter;
        let painter = ui.painter().clone();
        let mut chars = Vec::new();
        for (row_index, row) in layout.rows.iter().enumerate() {
            let line_start = layout.line_starts.get(row.line).copied().unwrap_or(0);
            let text = source
                .get(line_start + row.byte..line_start + row.byte + row.byte_len)
                .unwrap_or("");
            let pos = egui::Pos2::new(
                text_left,
                rect.top() + layout.top_pad + row_index as f32 * layout.row_h,
            );
            // The number sits on the first visual row of its source line only;
            // wrapped continuations keep an empty gutter.
            if row.start == 0 {
                let number = format!("{}", row.line + 1);
                let galley = ui.fonts_mut(|f| f.layout_no_wrap(number, mono.clone(), number_color));
                let x = text_left - layout.cell * 0.5 - galley.size().x;
                painter.galley(egui::Pos2::new(x, pos.y), galley, number_color);
            }
            // Selection first, then search hits, both behind the glyphs.
            let row_sel = marks.selection.get(row.line).map_or(&[][..], Vec::as_slice);
            for &(mark_start, mark_end, _) in &clip_marks(row_sel, row) {
                let x = pos.x + line_width(ui, &text[..byte_at(text, mark_start)], mono);
                let w = line_width(
                    ui,
                    &text[byte_at(text, mark_start)..byte_at(text, mark_end)],
                    mono,
                );
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::Pos2::new(x, pos.y),
                        egui::vec2(w, layout.row_h),
                    ),
                    0.0,
                    selection_fill,
                );
            }
            let row_marks = marks.hits.get(row.line).map_or(&[][..], Vec::as_slice);
            for &(mark_start, mark_end, is_current) in &clip_marks(row_marks, row) {
                let x = pos.x + line_width(ui, &text[..byte_at(text, mark_start)], mono);
                let w = line_width(
                    ui,
                    &text[byte_at(text, mark_start)..byte_at(text, mark_end)],
                    mono,
                );
                let fill = if is_current { current_fill } else { other_fill };
                painter.rect_filled(
                    egui::Rect::from_min_size(
                        egui::Pos2::new(x, pos.y),
                        egui::vec2(w, layout.row_h),
                    ),
                    0.0,
                    fill,
                );
            }
            if text.is_empty() {
                continue; // the row is still reserved by `height`
            }
            let galley = ui.fonts_mut(|f| f.layout_no_wrap(text.to_owned(), mono.clone(), color));
            let line_w = galley.size().x.max(1.0);
            chars.push(crate::justify::CharSpan {
                start: layout.spans.get(row.line).map_or(0, |&(start, _)| start) + row.start,
                len: row.len,
                rect: egui::Rect::from_min_size(pos, egui::vec2(line_w, layout.row_h)),
            });
            painter.galley(pos, galley, color);
        }
        chars
    }

    /// Overlay the copy icon inside the block's top-right corner, at the
    /// reading-column edge for over-wide code, so it never takes layout space
    /// or moves with horizontal panning.
    #[expect(
        clippy::too_many_arguments,
        reason = "icon placement needs the block rect, its pad, its text and sinks"
    )]
    fn copy_icon(
        &mut self,
        ui: &mut egui::Ui,
        id: &str,
        occurrence: usize,
        rect: egui::Rect,
        pad: f32,
        text: &str,
        search: &mut SearchUi,
    ) {
        let icon_size = 14.0 * self.zoom;
        let right = (rect.left() + self.column).min(rect.right()) - pad - 2.0 * self.zoom;
        let icon = egui::Rect::from_min_size(
            egui::Pos2::new(right - icon_size, rect.top() + 2.0 * self.zoom),
            egui::vec2(icon_size, icon_size),
        );
        let backdrop = ui.visuals().code_bg_color;
        let (clicked, control) = widgets::copy_button_at(
            ui,
            icon,
            ui.id().with(("code-copy", id, occurrence)),
            "Copy code",
            backdrop,
        );
        // Registered even when not clicked, so a press on the icon is not read
        // as the start of a text selection.
        search.add_control(control, egui::CursorIcon::Default);
        if clicked {
            ui.ctx().copy_text(text.to_string());
            self.copied = true;
        }
    }
}

/// Highlight marks for the painted rows: selection first, then search hits.
struct LineMarks {
    selection: Vec<Vec<(usize, usize, bool)>>,
    hits: Vec<Vec<(usize, usize, bool)>>,
}

/// Split `line` into visual rows no wider than `max_width`, as `(start, len)`
/// char ranges in order. An empty line is one empty row; a single char wider
/// than `max_width` still gets a row of its own.
pub(crate) fn wrap_line(
    line: &str,
    max_width: f32,
    measure: &dyn Fn(&str) -> f32,
) -> Vec<(usize, usize)> {
    let total = line.chars().count();
    let mut rows = Vec::new();
    let mut start = 0usize; // char index of the current row
                            // Per-char advances instead of laying out every growing prefix: the font
                            // atlas caches each glyph, so this is one cheap lookup per char. A tab
                            // counts as four cells; ligatures make the real row narrower, never wider.
    let cell = measure("M");
    let mut row_w = 0.0f32;
    for (index, (_, c)) in line.char_indices().enumerate() {
        let w = if c == '\t' {
            cell * 4.0
        } else {
            measure(c.encode_utf8(&mut [0u8; 4]))
        };
        if index > start && row_w + w > max_width {
            rows.push((start, index - start));
            start = index;
            row_w = 0.0;
        }
        row_w += w;
    }
    if start < total || rows.is_empty() {
        rows.push((start, total - start));
    }
    rows
}

/// One painted visual row: which source line it belongs to, its char range
/// (search hits and selection are char-based) and the same range in bytes, so
/// painting can borrow a `&str` slice instead of collecting a `String`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Row {
    pub line: usize,
    pub start: usize,
    pub len: usize,
    pub byte: usize,
    pub byte_len: usize,
}

/// Visual rows for a whole code block, in paint order.
pub(crate) fn layout_rows(text: &str, max_width: f32, measure: &dyn Fn(&str) -> f32) -> Vec<Row> {
    let mut rows = Vec::new();
    for (line, body) in text.split('\n').enumerate() {
        // Byte offset of every char boundary, plus the line end. Built once per
        // line at layout time so each row can borrow its own slice later.
        let boundaries: Vec<usize> = body
            .char_indices()
            .map(|(byte, _)| byte)
            .chain(std::iter::once(body.len()))
            .collect();
        for (start, len) in wrap_line(body, max_width, measure) {
            let byte = boundaries.get(start).copied().unwrap_or(body.len());
            let end = boundaries.get(start + len).copied().unwrap_or(body.len());
            rows.push(Row {
                line,
                start,
                len,
                byte,
                byte_len: end.saturating_sub(byte),
            });
        }
    }
    rows
}

/// Wrap width left for code text inside `column`: the gutter and a pad on each
/// side are reserved, never less than one cell.
pub(crate) fn content_width(column: f32, gutter: f32, pad: f32, cell: f32) -> f32 {
    (column - gutter - 2.0 * pad).max(cell)
}

/// Top padding: at least enough to clear the 14 px copy icon at the block's
/// top-right, which would otherwise sit on the first visual row.
pub(crate) fn code_top_pad(row_height: f32, zoom: f32) -> f32 {
    (row_height * 0.5).max(18.0 * zoom)
}

/// Width of the line-number gutter: as many cells as digits in the largest
/// line number, plus one cell of gap.
pub(crate) fn gutter_width(line_count: usize, cell: f32) -> f32 {
    let digits = line_count.max(1).ilog10() + 1;
    digits as f32 * cell + cell
}

/// Clip line-local highlight marks to one visual row and shift them to the
/// row's own char origin. Empty intersections are dropped.
pub(crate) fn clip_marks(marks: &[(usize, usize, bool)], row: &Row) -> Vec<(usize, usize, bool)> {
    if marks.is_empty() {
        return Vec::new();
    }
    let end = row.start + row.len;
    marks
        .iter()
        .filter_map(|&(start, stop, current)| {
            let start = start.max(row.start);
            let stop = stop.min(end);
            (start < stop).then(|| (start - row.start, stop - row.start, current))
        })
        .collect()
}

/// `(start, len)` for every code line, in chars. Empty lines keep their slot so
/// later offsets cannot drift.
fn code_line_spans(text: &str) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    let mut start = 0usize;
    for line in text.split('\n') {
        let len = line.chars().count();
        out.push((start, len));
        start += len + 1; // the newline itself
    }
    out
}

/// Highlight ranges for each code line: `(start, end, is_current)` in local
/// chars. A range crossing a newline is clipped to each line and resumes on the
/// next, so a cross-line match highlights the remainder per line.
#[cfg(test)]
pub(crate) fn line_highlights(
    text: &str,
    ranges: &[(usize, usize)],
    current: Option<usize>,
) -> Vec<Vec<(usize, usize, bool)>> {
    line_highlights_in(&code_line_spans(text), ranges, current)
}

/// [`line_highlights`] with the block's precomputed char spans, so the paint
/// path does not rescan every line of the block each frame.
fn line_highlights_in(
    spans: &[(usize, usize)],
    ranges: &[(usize, usize)],
    current: Option<usize>,
) -> Vec<Vec<(usize, usize, bool)>> {
    let mut out = Vec::new();
    for &(line_start, line_len) in spans {
        let line_end = line_start + line_len;
        let mut local = Vec::new();
        for (index, &(start, end)) in ranges.iter().enumerate() {
            let start = start.max(line_start);
            let end = end.min(line_end);
            if start < end {
                local.push((start - line_start, end - line_start, current == Some(index)));
            }
        }
        out.push(local);
    }
    out
}

/// Byte offset of char `count` in `text`, or its length once `count` runs past
/// the end. Highlight marks are char offsets; accepting the `&str` slice here
/// keeps the measurement allocation-free.
fn byte_at(text: &str, count: usize) -> usize {
    text.char_indices()
        .nth(count)
        .map_or(text.len(), |(byte, _)| byte)
}

/// Width of `text` in the code font, for prefix/substring highlight offsets.
fn line_width(ui: &egui::Ui, text: &str, mono: &egui::FontId) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_string(), mono.clone(), egui::Color32::PLACEHOLDER)
            .size()
            .x
    })
}

/// Byte offset of every source line in `text`.
fn line_byte_starts(text: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split('\n') {
        out.push(at);
        at += line.len() + 1;
    }
    out
}

/// The laid-out lines of a code block: spaces and line breaks stay verbatim.
/// Test-only since the paint path slices `Row`'s byte range directly.
#[cfg(test)]
pub(crate) fn code_lines(text: &str) -> Vec<&str> {
    text.split('\n').collect()
}

#[cfg(test)]
mod tests {
    mod cache {
        use super::super::{prune_stale_layouts, same_layout_dims, CodeLayoutKey};
        use std::collections::HashMap;

        fn key(id: &str, column: i32, font: i32, ppp: i32) -> CodeLayoutKey {
            (id.to_string(), column, font, ppp)
        }

        #[test]
        fn pruning_keeps_the_current_zoom_and_drops_old_levels() {
            let mut layouts: HashMap<CodeLayoutKey, ()> = HashMap::new();
            let current = key("", 90_000, 1_600, 100);
            for i in 0..MAX_ENTRIES {
                // Old zoom levels: same column family but another font size.
                layouts.insert(key(&format!("old{i}"), 90_000, 1_400, 100), ());
            }
            layouts.insert(current.clone(), ());
            prune_stale_layouts(&mut layouts, &current);
            assert_eq!(layouts.len(), 1);
            assert!(layouts.contains_key(&current));
        }

        const MAX_ENTRIES: usize = super::super::MAX_LAYOUT_CACHE + 1;

        #[test]
        fn pruning_keeps_every_block_at_the_current_zoom() {
            let mut layouts: HashMap<CodeLayoutKey, ()> = HashMap::new();
            let current = key("", 90_000, 1_600, 100);
            for i in 0..MAX_ENTRIES {
                layouts.insert(key(&format!("block{i}"), 90_000, 1_600, 100), ());
            }
            prune_stale_layouts(&mut layouts, &current);
            assert_eq!(layouts.len(), MAX_ENTRIES);
        }

        #[test]
        fn dims_ignore_the_block_id() {
            assert!(same_layout_dims(&key("a", 1, 2, 3), &key("b", 1, 2, 3)));
            assert!(!same_layout_dims(&key("a", 1, 2, 3), &key("a", 1, 2, 4)));
        }
    }

    mod layout {
        use super::super::{
            byte_at, clip_marks, code_line_spans, code_lines, code_top_pad, content_width,
            gutter_width, layout_rows, line_highlights, wrap_line, Row,
        };

        #[test]
        fn byte_at_maps_char_offsets_to_byte_boundaries() {
            assert_eq!(byte_at("abc", 0), 0);
            assert_eq!(byte_at("abc", 2), 2);
            // Past the end is the string length, never a panic.
            assert_eq!(byte_at("abc", 9), 3);
            // Two- and three-byte scalars: char 1 starts at byte 2, char 2 at 5.
            assert_eq!(byte_at("é東x", 1), 2);
            assert_eq!(byte_at("é東x", 2), 5);
            assert_eq!(byte_at("é東x", 3), 6);
        }

        #[test]
        fn wrap_line_splits_on_width_in_chars() {
            // Every char is 10 px wide.
            let m = |s: &str| s.chars().count() as f32 * 10.0;
            assert_eq!(wrap_line("abcdef", 1000.0, &m), vec![(0, 6)]);
            assert_eq!(wrap_line("abcdef", 30.0, &m), vec![(0, 3), (3, 3)]);
            assert_eq!(wrap_line("", 30.0, &m), vec![(0, 0)]);
            // Leading spaces are kept and count toward the width.
            assert_eq!(wrap_line("  abc", 20.0, &m), vec![(0, 2), (2, 2), (4, 1)]);
            // One char wider than the row still gets its own row.
            assert_eq!(wrap_line("ab", 5.0, &m), vec![(0, 1), (1, 1)]);
            // Multi-byte chars keep char offsets, not byte offsets.
            assert_eq!(wrap_line("ééé", 20.0, &m), vec![(0, 2), (2, 1)]);
            // A tab counts as four cells, like the monospace painter.
            assert_eq!(wrap_line("a\tb", 20.0, &m), vec![(0, 1), (1, 1), (2, 1)]);
        }

        #[test]
        fn rows_split_long_lines_and_keep_line_numbers() {
            let m = |s: &str| s.chars().count() as f32 * 10.0;
            let rows = layout_rows("abcdef\nx", 30.0, &m);
            assert_eq!(
                rows,
                vec![
                    Row {
                        line: 0,
                        start: 0,
                        len: 3,
                        byte: 0,
                        byte_len: 3
                    },
                    Row {
                        line: 0,
                        start: 3,
                        len: 3,
                        byte: 3,
                        byte_len: 3
                    },
                    Row {
                        line: 1,
                        start: 0,
                        len: 1,
                        byte: 0,
                        byte_len: 1
                    },
                ]
            );
            // An empty source line still owns one row.
            let rows = layout_rows("a\n", 100.0, &m);
            assert_eq!(
                rows,
                vec![
                    Row {
                        line: 0,
                        start: 0,
                        len: 1,
                        byte: 0,
                        byte_len: 1
                    },
                    Row {
                        line: 1,
                        start: 0,
                        len: 0,
                        byte: 0,
                        byte_len: 0
                    },
                ]
            );
        }

        #[test]
        fn wrapped_rows_have_disjoint_char_spans() {
            let m = |s: &str| s.chars().count() as f32 * 10.0;
            let rows = layout_rows("abcdef", 20.0, &m);
            let offsets: Vec<usize> = rows.iter().map(|r| r.start).collect();
            assert_eq!(offsets, vec![0, 2, 4]);
            // Row starts plus lengths tile the line without gaps or overlap.
            assert_eq!(
                rows.iter().map(|r| (r.start, r.len)).collect::<Vec<_>>(),
                vec![(0, 2), (2, 2), (4, 2)]
            );
        }

        #[test]
        fn pointer_on_a_continuation_row_maps_to_that_rows_chars() {
            use crate::app::selection::hit_test;
            use crate::justify::CharSpan;
            let spans = vec![
                CharSpan {
                    start: 0,
                    len: 2,
                    rect: egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(20.0, 10.0)),
                },
                CharSpan {
                    start: 2,
                    len: 2,
                    rect: egui::Rect::from_min_size(egui::pos2(0.0, 10.0), egui::vec2(20.0, 10.0)),
                },
            ];
            // Midpoint of the second row: char 3, not char 1.
            assert_eq!(hit_test(&spans, egui::pos2(10.0, 15.0)), Some(3));
        }

        #[test]
        fn content_width_keeps_both_pads() {
            assert_eq!(content_width(1000.0, 20.0, 8.0, 9.0), 964.0);
            // Never narrower than one cell, even when the column is tiny.
            assert_eq!(content_width(30.0, 30.0, 8.0, 9.0), 9.0);
        }

        #[test]
        fn top_pad_clears_the_copy_icon() {
            assert!(code_top_pad(17.0, 1.0) >= 16.0);
            assert_eq!(code_top_pad(40.0, 1.0), 20.0);
            assert_eq!(code_top_pad(8.0, 0.5), 9.0);
        }

        #[test]
        fn gutter_is_digits_plus_one_cell() {
            assert_eq!(gutter_width(1, 8.0), 16.0);
            assert_eq!(gutter_width(9, 8.0), 16.0);
            assert_eq!(gutter_width(10, 8.0), 24.0);
            assert_eq!(gutter_width(999, 8.0), 32.0);
            assert_eq!(gutter_width(0, 8.0), 16.0);
        }

        #[test]
        fn marks_are_clipped_and_shifted_to_the_row() {
            let row = Row {
                line: 0,
                start: 3,
                len: 3,
                byte: 3,
                byte_len: 3,
            };
            assert_eq!(
                clip_marks(&[(1, 5, false), (4, 6, true), (8, 9, true)], &row),
                vec![(0, 2, false), (1, 3, true)]
            );
            assert_eq!(clip_marks(&[], &row), Vec::new());
        }

        #[test]
        fn lines_preserve_leading_spaces_and_breaks() {
            assert_eq!(
                code_lines("    fn main() {\n\tprintln!();\n\n}"),
                vec!["    fn main() {", "\tprintln!();", "", "}"]
            );
            // A trailing newline is stripped in doc.rs; an empty block is one row.
            assert_eq!(code_lines(""), vec![""]);
        }

        #[test]
        fn cross_line_hit_is_split_per_line() {
            // "ab\ncd": chars 1..4 covers `b`, the newline, and `c`.
            let marks = line_highlights("ab\ncd", &[(1, 4), (3, 4)], Some(1));
            assert_eq!(
                marks,
                vec![vec![(1, 2, false)], vec![(0, 1, false), (0, 1, true)]]
            );
            let marks = line_highlights("ab\ncd", &[(1, 4)], Some(0));
            assert_eq!(marks, vec![vec![(1, 2, true)], vec![(0, 1, true)]]);
        }

        #[test]
        fn no_ranges_means_no_marks() {
            assert_eq!(line_highlights("", &[], None), vec![Vec::new()]);
            assert_eq!(
                line_highlights("a\nb", &[(9, 12)], None),
                vec![vec![], vec![]]
            );
        }

        #[test]
        fn empty_line_does_not_drift_char_offsets() {
            assert_eq!(code_line_spans("a\n\nb"), vec![(0, 1), (2, 0), (3, 1)]);
            // A range on `b` stays on the third line even after the empty row.
            assert_eq!(
                line_highlights("a\n\nb", &[(3, 4)], Some(0)),
                vec![vec![], vec![], vec![(0, 1, true)]]
            );
        }
    }
}
