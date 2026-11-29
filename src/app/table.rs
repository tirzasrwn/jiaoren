//! Table rendering for the `<mdtable>` html hook: a grid of cells painted by
//! the justify module, with the library as a fallback for images and raw HTML.

use std::collections::HashMap;
use std::rc::Rc;

use egui_commonmark::{CommonMarkCache, CommonMarkViewer};

use crate::doc::TableSpec;

use super::geometry::{cap_column_widths, table_column_widths};
use super::searchui::SearchUi;

/// Cached column widths: the layout key (available width, DPI, font size) and
/// the widths themselves.
type WidthCache = (i32, i32, i32, Vec<f32>);

/// Shared, interior-mutable state backing the `<mdtable>` render path in the
/// html hook. Holds the parsed specs, a per-cell `CommonMarkCache` separate
/// from the outer viewer's (a cell never re-borrows the outer cache), a
/// per-id occurrence counter so identical tables each get a distinct egui `Id`,
/// and the last measured column widths per table.
pub(crate) struct TableUi {
    tables: HashMap<String, TableSpec>,
    cell_cache: CommonMarkCache,
    occurrences: HashMap<String, usize>,
    widths: HashMap<String, WidthCache>,
    /// Visible text of every cell, built once per table id and shared per frame.
    cell_texts: HashMap<String, Rc<[Rc<str>]>>,
    /// Set when a table's `copy csv` button was clicked this frame.
    copied: bool,
    /// Row under the pointer per table id and occurrence, from the previous
    /// frame's rects. Identical tables share an id, so the occurrence is part
    /// of the key or they would fight over one entry.
    hover: RowHover,
    /// Measured row heights per table id, then occurrence. egui's Grid paints
    /// its row colour with a hard-coded 2 px radius, so tables paint their own
    /// square fills from the previous frame's heights instead.
    row_heights: HashMap<String, HashMap<usize, Vec<f32>>>,
    /// Document zoom, so grid spacing and minimum widths shrink with the text.
    zoom: f32,
    /// The document reading column recorded for this frame.
    column: f32,
}

impl TableUi {
    pub(crate) fn new(tables: HashMap<String, TableSpec>) -> Self {
        TableUi {
            tables,
            cell_cache: CommonMarkCache::default(),
            occurrences: HashMap::new(),
            widths: HashMap::new(),
            cell_texts: HashMap::new(),
            copied: false,
            hover: RowHover::default(),
            row_heights: HashMap::new(),
            zoom: 1.0,
            column: 0.0,
        }
    }

    /// Record the document's reading column and zoom once per frame, before the
    /// viewer runs. `ui.available_width()` inside the html hook is not that
    /// column: it is the scroll content width, which a wide table has already
    /// inflated.
    pub(crate) fn begin_frame(&mut self, column: f32, zoom: f32) {
        self.occurrences.clear();
        self.zoom = zoom;
        self.column = column;
    }

    pub(crate) fn reset(&mut self, tables: HashMap<String, TableSpec>) {
        self.tables = tables;
        self.cell_cache = CommonMarkCache::default();
        self.occurrences.clear();
        self.widths.clear();
        self.cell_texts.clear();
        self.copied = false;
        self.hover = RowHover::default();
        self.row_heights.clear();
    }

    /// Take the "a table was copied" flag for the frame, if the button fired.
    pub(crate) fn take_copied(&mut self) -> bool {
        std::mem::take(&mut self.copied)
    }

    pub(crate) fn show(&mut self, ui: &mut egui::Ui, id: &str, search: &mut SearchUi) {
        // Borrow each field separately: the spec, widths, cell texts and row
        // heights are read here while the cell cache and hover state are written
        // below, so no whole-table clone is needed.
        let Some(spec) = self.tables.get(id) else {
            return; // unknown id: draw nothing, never panic
        };
        let ncols = spec
            .header
            .len()
            .max(spec.rows.iter().map(Vec::len).max().unwrap_or(0));
        if ncols == 0 {
            return;
        }
        let occurrence = next_occurrence(&mut self.occurrences, id);
        let available = self.column;
        let spacing = ui.spacing().item_spacing.x;
        let widths = column_widths(
            &mut self.widths,
            ui,
            id,
            spec,
            ncols,
            available,
            spacing,
            80.0 * self.zoom,
        );
        let texts = cell_texts(&mut self.cell_texts, id, spec, ncols);
        // A distinct id per occurrence so two identical tables never share state.
        let grid_id = ui.id().with(("mdtable", id, occurrence));
        let fills = table_fills(ui.visuals().dark_mode);
        let prev_heights: &[f32] = self
            .row_heights
            .get(id)
            .and_then(|by_occurrence| by_occurrence.get(&occurrence))
            .map_or(&[], Vec::as_slice);
        let table_width = widths.iter().sum::<f32>() + spacing * (ncols.saturating_sub(1)) as f32;
        // One hover fill only: a live selection owns the visual.
        let selecting = search.selection.dragging || search.selection.is_active();
        let hovered = if selecting {
            None
        } else {
            self.hover.get(id, occurrence)
        };
        let mut frame_heights: Vec<f32> = Vec::new();
        let mut row_rects: Vec<egui::Rect> = Vec::new();
        // The html hook runs in a wrapping left-to-right layout, where a bare
        // `add_space` would advance horizontally; the vertical wrapper turns the
        // padding into real space below the grid.
        let copied = ui
            .vertical(|ui| {
                // The document already scaled item spacing and interact size by
                // the zoom; Grid rows inherit the scaled minimum.
                // The row colour paints the full table width behind the cells, so
                // the header reads as one bar instead of per-cell chips; data rows
                // alternate from the first one. The row under the pointer uses the
                // hover fill, applied from the previous frame's row rects. While a
                // selection is active the hover fill is suppressed so it does not
                // paint a second colour under the selection.
                let spacing_y = ui.spacing().item_spacing.y;
                let row_ctx = RowContext {
                    widths,
                    texts,
                    ncols,
                    table_width,
                    spacing_y,
                    prev_heights,
                    hovered,
                    fills: &fills,
                };
                egui::Grid::new(grid_id).show(ui, |ui| {
                    Self::paint_row(
                        ui,
                        &mut self.cell_cache,
                        &row_ctx,
                        &spec.header,
                        0,
                        search,
                        &mut frame_heights,
                        &mut row_rects,
                    );
                    for (data_index, row) in spec.rows.iter().enumerate() {
                        Self::paint_row(
                            ui,
                            &mut self.cell_cache,
                            &row_ctx,
                            row,
                            data_index + 1,
                            search,
                            &mut frame_heights,
                            &mut row_rects,
                        );
                    }
                });
                // Overlay the copy icon inside the table's top-right corner instead
                // of giving it a row of its own: a button row above the grid would
                // push the table down and make the gap above differ from the gap
                // below. The backdrop is the header fill so the rear sheet does not
                // cut through it.
                let bounds = ui.min_rect();
                let icon_size = 14.0 * self.zoom;
                let icon = egui::Rect::from_min_size(
                    egui::pos2(
                        bounds.right() - 16.0 * self.zoom,
                        bounds.top() + 2.0 * self.zoom,
                    ),
                    egui::vec2(icon_size, icon_size),
                );
                let header_fill = fills.header;
                let mut clicked = false;
                let (button, control) = super::widgets::copy_button_at(
                    ui,
                    icon,
                    ui.id().with(("table-copy", id, occurrence)),
                    "Copy table as CSV",
                    header_fill,
                );
                search.add_control(control, egui::CursorIcon::Default);
                if button {
                    ui.ctx().copy_text(table_to_csv(spec));
                    clicked = true;
                }
                // Same bottom gap as a paragraph, so table-to-paragraph and
                // paragraph-to-table read as one rhythm. Keep a floor at low
                // zoom: without it two adjacent tables touch and read as one.
                ui.add_space(crate::justify::block_gap(ui).max(8.0));
                clicked
            })
            .inner;
        // Heights and hover seed the next frame; write them once the read
        // borrows used by the draw have ended.
        let changed = frame_heights.len() != prev_heights.len()
            || frame_heights
                .iter()
                .zip(prev_heights)
                .any(|(a, b)| (a - b).abs() > 0.5);
        match self.row_heights.get_mut(id) {
            Some(by_occurrence) => {
                by_occurrence.insert(occurrence, frame_heights);
            }
            None => {
                self.row_heights
                    .insert(id.to_string(), HashMap::from([(occurrence, frame_heights)]));
            }
        }
        if changed {
            ui.ctx().request_repaint();
        }
        let next = ui
            .ctx()
            .pointer_hover_pos()
            .and_then(|pos| hovered_row(&row_rects, pos));
        if self.hover.get(id, occurrence) != next {
            match next {
                Some(row) => self.hover.set(id, occurrence, row),
                None => self.hover.clear(id, occurrence),
            }
            ui.ctx().request_repaint();
        }
        self.copied |= copied;
    }
}

/// Right gutter kept free in the header's last cell for the copy icon, so a
/// long header wraps instead of running under the button.
const COPY_INSET: f32 = 18.0;

/// Per-frame geometry and styles shared by every row of one table.
struct RowContext<'a> {
    widths: &'a [f32],
    texts: &'a [Rc<str>],
    ncols: usize,
    table_width: f32,
    spacing_y: f32,
    prev_heights: &'a [f32],
    hovered: Option<usize>,
    fills: &'a Fills,
}

impl TableUi {
    /// Paint one grid row: its background fill, one searchable block per cell,
    /// then the measured height and hover rect it contributes. The header row is
    /// index 0 and leaves room in its last cell for the overlaid copy icon.
    #[expect(
        clippy::too_many_arguments,
        reason = "one row needs its geometry, cells, cell cache and search sinks"
    )]
    fn paint_row(
        ui: &mut egui::Ui,
        cache: &mut CommonMarkCache,
        row: &RowContext<'_>,
        cells: &[String],
        row_index: usize,
        search: &mut SearchUi,
        heights: &mut Vec<f32>,
        rects: &mut Vec<egui::Rect>,
    ) {
        let row_top = ui.cursor().min.y;
        paint_row_fill(
            ui,
            row_top,
            row.table_width,
            row.spacing_y,
            row.prev_heights.get(row_index).copied(),
            row_index,
            row.hovered,
            row.fills,
        );
        for i in 0..row.ncols {
            let cell = cells.get(i).map_or("", String::as_str);
            // One block per cell, row-major; the row top is enough to jump to
            // it. Cells routed to the library are not searchable, so they are
            // not recorded.
            let (ranges, current, block) = if cell_needs_library_fallback(cell) {
                (Vec::new(), None, None)
            } else {
                let idx = row_index * row.ncols + i;
                let text = row.texts.get(idx).map_or_else(|| Rc::from(""), Rc::clone);
                let block = search.record(ui, text);
                let (ranges, current) = search.highlights(block);
                (ranges, current, Some(block))
            };
            let selection = block.and_then(|b| search.selection_range(b));
            // The last header cell leaves room for the overlaid copy icon, so a
            // long header wraps instead of running under it.
            let inset = if row_index == 0 && i + 1 == row.ncols {
                COPY_INSET
            } else {
                0.0
            };
            let painted = render_cell(
                ui,
                cell_width(row.widths, i),
                inset,
                cell,
                cache,
                &ranges,
                current,
                selection,
            );
            if let Some(block) = block {
                search.set_height(block, painted.height);
                search.set_rect(block, painted.rect);
                search.set_char_map(block, painted.chars);
                for rect in painted.interactives {
                    search.add_control(rect, egui::CursorIcon::PointingHand);
                }
            }
        }
        let bounds = ui.min_rect();
        heights.push((bounds.bottom() - row_top).max(0.0));
        rects.push(hover_rect(
            egui::Rect::from_min_max(
                egui::pos2(bounds.left(), row_top),
                egui::pos2(bounds.right(), bounds.bottom()),
            ),
            row.spacing_y,
        ));
        ui.end_row();
    }
}

/// Next occurrence index for a table id this frame. Allocates only on the first
/// sighting, unlike `entry(id.to_string())`.
fn next_occurrence(occurrences: &mut HashMap<String, usize>, id: &str) -> usize {
    match occurrences.get_mut(id) {
        Some(count) => {
            let occurrence = *count;
            *count += 1;
            occurrence
        }
        None => {
            occurrences.insert(id.to_string(), 1);
            0
        }
    }
}

/// Content-proportional widths for one table, cached by id and layout so the
/// text measurement runs only when the column width, DPI or zoom changes. The
/// cached slice is returned by reference: no per-frame `Vec` clone.
#[expect(
    clippy::too_many_arguments,
    reason = "layout key plus cache, table, width and zoom inputs"
)]
fn column_widths<'a>(
    widths: &'a mut HashMap<String, WidthCache>,
    ui: &egui::Ui,
    id: &str,
    spec: &TableSpec,
    ncols: usize,
    available: f32,
    spacing: f32,
    min_width: f32,
) -> &'a [f32] {
    let available_key = available.round() as i32;
    let ppp_key = (ui.ctx().pixels_per_point() * 100.0).round() as i32;
    let body = egui::TextStyle::Body.resolve(ui.style());
    let font_key = (body.size * 100.0).round() as i32;
    let cached = widths
        .get(id)
        .is_some_and(|(a, p, f, _)| *a == available_key && *p == ppp_key && *f == font_key);
    if !cached {
        let target = (available - spacing * (ncols - 1) as f32).max(0.0);
        let max = if ncols == 1 { target } else { 0.6 * target };
        let desired: Vec<f32> = (0..ncols)
            .map(|i| {
                spec.header
                    .get(i)
                    .into_iter()
                    .chain(spec.rows.iter().filter_map(|row| row.get(i)))
                    .map(|md| measure(ui, &visible_text(md), &body))
                    .fold(1.0_f32, f32::max)
                    .min(max)
            })
            .collect();
        let cols = table_column_widths(&desired, available, spacing, min_width);
        let cols = cap_column_widths(&cols, max);
        widths.insert(id.to_string(), (available_key, ppp_key, font_key, cols));
    }
    widths.get(id).map_or(&[][..], |(_, _, _, cols)| &cols[..])
}

/// Visible text of every cell of one table, row-major with the header first,
/// built once per table id and shared per frame. Cells routed to the library
/// keep an empty string; they are never recorded.
fn cell_texts<'a>(
    cache: &'a mut HashMap<String, Rc<[Rc<str>]>>,
    id: &str,
    spec: &TableSpec,
    ncols: usize,
) -> &'a [Rc<str>] {
    if !cache.contains_key(id) {
        let mut texts: Vec<Rc<str>> = Vec::with_capacity((spec.rows.len() + 1) * ncols);
        for row in std::iter::once(&spec.header).chain(spec.rows.iter()) {
            for i in 0..ncols {
                let cell = row.get(i).map_or("", String::as_str);
                let text = if cell_needs_library_fallback(cell) {
                    Rc::from("")
                } else {
                    Rc::from(crate::justify::search_text(cell))
                };
                texts.push(text);
            }
        }
        cache.insert(id.to_string(), Rc::from(texts));
    }
    cache.get(id).map_or(&[][..], |texts| &texts[..])
}

/// Vertical breathing room around a block: three quarters of a body row reads
/// as balanced without pushing blocks apart from their captions.
pub(crate) fn table_pad(row_height: f32) -> f32 {
    row_height * 0.75
}

/// Background fills for a table: the alternating data-row fill and the header
/// fill, taken from the active Catppuccin palette. Both sit on top of the
/// theme's `base`, so they read as a distinct block rather than loose text.
/// The light theme's header uses `crust`: in Latte the surface roles get
/// darker with elevation, so `surface2` (#acb0be) is darker than `surface1`
/// and would lower the body-text contrast to 3.69:1. `crust` (#dce0e8) is
/// lighter and reaches 6.04:1. The dark theme's `surface1` already passes AA
/// at 5.59:1.
fn table_fills(dark: bool) -> Fills {
    let theme = if dark {
        crate::mermaid::Theme::Dark
    } else {
        crate::mermaid::Theme::Light
    };
    let p = crate::theme::palette(theme);
    let header = if dark { p.surface1 } else { p.crust };
    Fills {
        row: p.surface0.into(),
        header: header.into(),
        // Latte's surface2 would drop body text on the header to 3.69:1, so the
        // light header hovers with surface1; Macchiato's header is already
        // surface1, so its hover uses surface2 to stay visible.
        hover_row: p.surface1.into(),
        hover_header: if dark {
            p.surface2.into()
        } else {
            p.surface1.into()
        },
    }
}

/// The fills one table paints, derived once per table per frame.
pub(crate) struct Fills {
    row: egui::Color32,
    header: egui::Color32,
    hover_row: egui::Color32,
    hover_header: egui::Color32,
}

impl Fills {
    fn for_row(&self, row_index: usize) -> egui::Color32 {
        if row_index == 0 {
            self.header
        } else {
            self.row
        }
    }

    fn for_row_hover(&self, row_index: usize) -> egui::Color32 {
        if row_index == 0 {
            self.hover_header
        } else {
            self.hover_row
        }
    }
}

/// Background fill for `row_index`: the header row, then `surface0` for every
/// data row, so the table reads as one block distinct from `base`. Test-only:
/// `show` derives a [`Fills`] once and indexes it per row.
#[cfg(test)]
fn row_fill(dark: bool, row_index: usize) -> egui::Color32 {
    table_fills(dark).for_row(row_index)
}

/// Hover fill for a table row. Data rows use `surface1`. The header uses
/// `surface1` in the light theme too: Latte's `surface2` would drop the body
/// text to 3.69:1, below AA, while `surface1` stays at 6.04:1. In Macchiato the
/// header normally is `surface1`, so hover uses `surface2` to stay visible.
#[cfg(test)]
pub(crate) fn row_fill_hover(dark: bool, row_index: usize) -> egui::Color32 {
    table_fills(dark).for_row_hover(row_index)
}

/// Hover state per table id, then occurrence. Nested so the per-frame lookup
/// borrows both keys instead of building an owned `(String, usize)`.
#[derive(Default)]
pub(crate) struct RowHover {
    rows: HashMap<String, HashMap<usize, usize>>,
}

impl RowHover {
    pub(crate) fn get(&self, id: &str, occurrence: usize) -> Option<usize> {
        self.rows.get(id)?.get(&occurrence).copied()
    }

    pub(crate) fn set(&mut self, id: &str, occurrence: usize, row: usize) {
        match self.rows.get_mut(id) {
            Some(by_occurrence) => {
                by_occurrence.insert(occurrence, row);
            }
            None => {
                self.rows
                    .insert(id.to_string(), HashMap::from([(occurrence, row)]));
            }
        }
    }

    pub(crate) fn clear(&mut self, id: &str, occurrence: usize) {
        let empty = match self.rows.get_mut(id) {
            Some(by_occurrence) => {
                by_occurrence.remove(&occurrence);
                by_occurrence.is_empty()
            }
            None => false,
        };
        if empty {
            self.rows.remove(id);
        }
    }
}

/// Grow a row rect by half the inter-row spacing on each side, so the pointer
/// never crosses a dead band between two highlighted rows.
pub(crate) fn hover_rect(rect: egui::Rect, spacing_y: f32) -> egui::Rect {
    rect.expand2(egui::vec2(0.0, spacing_y * 0.5))
}

/// Index of the first row rect containing `pos`.
pub(crate) fn hovered_row(rects: &[egui::Rect], pos: egui::Pos2) -> Option<usize> {
    rects.iter().position(|rect| rect.contains(pos))
}

/// CSV for one table: the header row, then every data row, `\n`-separated.
/// Cells are rendered Markdown reduced to plain text, then RFC-4180 quoted.
pub(crate) fn table_to_csv(spec: &TableSpec) -> String {
    let ncols = spec
        .header
        .len()
        .max(spec.rows.iter().map(Vec::len).max().unwrap_or(0));
    if ncols == 0 {
        return String::new();
    }
    let mut out = String::new();
    push_csv_row(&mut out, &spec.header, ncols, true);
    for row in &spec.rows {
        push_csv_row(&mut out, row, ncols, false);
    }
    out
}

/// Append one CSV row, padding short rows with empty cells. `first` marks the
/// header row so an all-empty header still emits its leading blank line.
fn push_csv_row(out: &mut String, cells: &[String], ncols: usize, first: bool) {
    if !first {
        out.push('\n');
    }
    for i in 0..ncols {
        if i > 0 {
            out.push(',');
        }
        let cell = cells.get(i).map_or("", String::as_str);
        out.push_str(&csv_field(&plain_text(cell)));
    }
}

/// Visible text of a Markdown cell: inline markup dropped, code and link
/// labels kept, image syntax reduced to its alt text, raw HTML tags removed.
fn plain_text(md: &str) -> String {
    let mut out = String::new();
    let mut prev_was_text_with_bang = false;
    for run in crate::justify::parse_inline(md) {
        let is_link = matches!(run.kind, crate::justify::RunKind::Link(_));
        let next_prev_bang =
            matches!(run.kind, crate::justify::RunKind::Text) && run.text.ends_with('!');
        let mut text = run.text;
        if !run.kind.is_code() {
            text = crate::justify::strip_html(&text);
        }
        // `parse_inline` has no image rule: `![alt](u)` arrives as a literal
        // `!` text run followed by a link run. Dropping that `!` leaves the alt
        // text (empty alt included); a bang at the end of a link label is not
        // touched.
        if is_link && prev_was_text_with_bang && out.ends_with('!') {
            out.pop();
        }
        out.push_str(&text);
        prev_was_text_with_bang = next_prev_bang;
    }
    out
}

/// Quote a CSV field when it contains a comma, quote or line break.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

/// Visible text of a cell, with Markdown markup removed before measuring:
/// emphasis markers, backticks, HTML tags, and link/image targets. The raw
/// cell text is still what gets rendered.
fn visible_text(md: &str) -> String {
    let mut out = String::with_capacity(md.len());
    let mut i = 0;
    while i < md.len() {
        let rest = &md[i..];
        let Some(c) = rest.chars().next() else {
            break;
        };
        match c {
            '\\' => {
                if let Some(next) = rest[1..].chars().next() {
                    out.push(next);
                    i += 1 + next.len_utf8();
                } else {
                    i += 1;
                }
            }
            '`' | '*' | '_' => i += 1,
            '<' => {
                if let Some(end) = rest.find('>') {
                    i += end + 1;
                } else {
                    out.push('<');
                    i += 1;
                }
            }
            '!' if rest.starts_with("![") => {
                if let Some((label, len)) = bracket(&rest[1..]) {
                    out.push_str(&visible_text(label));
                    i += 1 + len;
                } else {
                    out.push('!');
                    i += 1;
                }
            }
            '[' => {
                if let Some((label, len)) = bracket(rest) {
                    out.push_str(&visible_text(label));
                    i += len;
                } else {
                    out.push('[');
                    i += 1;
                }
            }
            _ => {
                out.push(c);
                i += c.len_utf8();
            }
        }
    }
    out
}

/// `[label](target)` at the start of `s`: the label and bytes consumed.
fn bracket(s: &str) -> Option<(&str, usize)> {
    let mid = s[1..].find("](")? + 1;
    let end = link_end(&s[mid + 2..])?;
    Some((&s[1..mid], mid + 2 + end))
}

/// Byte index just past the closing `)` of a link target, balancing nested
/// parentheses and ignoring those inside a quoted title.
fn link_end(s: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut in_quote = false;
    for (i, c) in s.char_indices() {
        match c {
            '"' => in_quote = !in_quote,
            '(' if !in_quote => depth += 1,
            ')' if !in_quote => {
                if depth == 0 {
                    return Some(i + 1);
                }
                depth -= 1;
            }
            _ => {}
        }
    }
    None
}

/// Single-line width of a cell's visible text. The measurement approximates
/// what the painter will lay out; it only steers the column proportions.
fn measure(ui: &egui::Ui, text: &str, font: &egui::FontId) -> f32 {
    ui.fonts_mut(|f| {
        f.layout_no_wrap(text.to_owned(), font.clone(), egui::Color32::WHITE)
            .size()
            .x
    })
}

/// Paint one table row background: square corners, full table width, using the
/// previous frame's height. egui's Grid row colour is hard-coded to a 2 px
/// radius, so the table draws its own.
#[expect(
    clippy::too_many_arguments,
    reason = "row fill needs geometry, hover state and theme"
)]
fn paint_row_fill(
    ui: &egui::Ui,
    row_top: f32,
    table_width: f32,
    spacing_y: f32,
    height: Option<f32>,
    row: usize,
    hovered: Option<usize>,
    fills: &Fills,
) {
    let height = height.unwrap_or_else(|| ui.text_style_height(&egui::TextStyle::Body) * 1.2);
    let fill = match hovered {
        Some(hover) if hover == row => fills.for_row_hover(row),
        _ => fills.for_row(row),
    };
    let left = ui.cursor().min.x;
    let rect = egui::Rect::from_min_size(
        egui::Pos2::new(left - 2.0, row_top - spacing_y * 0.5),
        // Slightly taller than the measured row: Grid's own advance can be a
        // couple of points larger, and the next row (or the table edge) paints
        // over the overlap, so no hairline gap shows at wide window sizes.
        egui::vec2(table_width + 4.0, height + spacing_y + 6.0),
    );
    ui.painter().rect_filled(rect, 0.0, fill);
}

/// Width for column `i`, falling back to the last measured width for rows that
/// carry more cells than the header.
fn cell_width(widths: &[f32], i: usize) -> f32 {
    widths
        .get(i)
        .or_else(|| widths.last())
        .copied()
        .unwrap_or(80.0)
}

/// Cells with images or raw HTML still need the library: our mini-parser cannot
/// express them. Everything else (plain text, inline styles, code, links) goes
/// through the token-splitting left-aligned painter so long paths wrap.
fn cell_needs_library_fallback(md: &str) -> bool {
    // A lone local image is drawn by our own cell renderer; mixed text+image
    // cells still need the library.
    md.contains('<') || (md.contains("![") && crate::doc::parse_standalone_image(md).is_none())
}

/// Render one cell, capped at `w` so text wraps and inline formatting (bold,
/// code, links) still applies. Long tokens break at separators, so a cell never
/// widens the grid past its column.
#[expect(
    clippy::too_many_arguments,
    reason = "one cell needs its width, inset, markdown and search state"
)]
fn render_cell(
    ui: &mut egui::Ui,
    w: f32,
    right_inset: f32,
    cell_md: &str,
    cache: &mut CommonMarkCache,
    highlights: &[(usize, usize)],
    current: Option<usize>,
    selection: Option<(usize, usize)>,
) -> crate::justify::PaintedBlock {
    // A vertical scope reports the real content height back to the grid; a
    // zero-height `allocate_ui_with_layout` would collapse every row to 0 and
    // let wrapped text paint over the next row.
    ui.vertical(|ui| {
        // Hold the column at `w` even when the text is laid out narrower, so an
        // inset leaves a gutter rather than shrinking the table.
        ui.set_width(w);
        let w = (w - right_inset).max(20.0);
        if let Some((_alt, target, _title)) = crate::doc::parse_standalone_image(cell_md) {
            if target.starts_with("file://") {
                let box_size = egui::vec2(w, (w * 0.6).clamp(40.0, 240.0));
                let image = egui::Image::new(target.as_str()).fit_to_exact_size(box_size);
                let response = ui.add(image);
                return crate::justify::PaintedBlock {
                    height: response.rect.height(),
                    rect: response.rect,
                    chars: Vec::new(),
                    interactives: Vec::new(),
                };
            }
        }
        if cell_needs_library_fallback(cell_md) {
            CommonMarkViewer::new().show(ui, cache, cell_md);
            return crate::justify::PaintedBlock {
                height: ui.min_rect().height(),
                rect: ui.min_rect(),
                chars: Vec::new(),
                interactives: Vec::new(),
            };
        }
        let runs = crate::justify::parse_inline_cached(cell_md);
        if runs.is_empty() {
            // Keep an all-blank row from collapsing to zero height.
            ui.add_space(ui.spacing().interact_size.y);
            return crate::justify::PaintedBlock {
                height: ui.min_rect().height(),
                rect: ui.min_rect(),
                chars: Vec::new(),
                interactives: Vec::new(),
            };
        }
        crate::justify::draw_left(
            ui,
            &runs,
            w,
            crate::justify::MatchHighlight {
                ranges: highlights,
                current,
                selection,
            },
        )
    })
    .inner
}

#[cfg(test)]
mod tests {
    mod table {
        use super::super::cell_needs_library_fallback;
        use super::super::cell_texts;
        use super::super::hover_rect;
        use super::super::hovered_row;
        use super::super::next_occurrence;
        use super::super::row_fill;
        use super::super::row_fill_hover;
        use super::super::table_fills;
        use super::super::table_pad;
        use super::super::table_to_csv;
        use super::super::visible_text;
        use super::super::RowHover;
        use super::super::SearchUi;
        use super::super::TableUi;
        use crate::doc::TableSpec;
        use std::collections::HashMap;

        fn spec(header: &[&str], rows: &[&[&str]]) -> TableSpec {
            TableSpec {
                header: header.iter().map(|s| s.to_string()).collect(),
                rows: rows
                    .iter()
                    .map(|row| row.iter().map(|s| s.to_string()).collect())
                    .collect(),
            }
        }

        #[test]
        fn csv_quotes_commas_quotes_and_newlines() {
            let s = spec(&["a,b", "q\"x", "n\nl"], &[]);
            assert_eq!(table_to_csv(&s), "\"a,b\",\"q\"\"x\",\"n\nl\"");
        }

        #[test]
        fn csv_includes_header_then_rows() {
            let s = spec(&["h1", "h2"], &[&["1", "2"], &["3", "4"]]);
            assert_eq!(table_to_csv(&s), "h1,h2\n1,2\n3,4");
        }

        #[test]
        fn csv_strips_markdown_and_keeps_code_and_link_text() {
            let s = spec(&["**b**", "`c`"], &[&["[t](https://x/y)", "plain"]]);
            assert_eq!(table_to_csv(&s), "b,c\nt,plain");
        }

        #[test]
        fn csv_pads_empty_cells_and_short_rows() {
            let s = spec(&["a", ""], &[&[""], &["x"]]);
            assert_eq!(table_to_csv(&s), "a,\n,\nx,");
        }

        #[test]
        fn csv_strips_images_and_html() {
            let s = spec(&["![alt](u.png)", "![](u.png)"], &[&["<b>x</b>", "a<br>b"]]);
            assert_eq!(table_to_csv(&s), "alt,\nx,ab");
        }

        #[test]
        fn csv_keeps_bang_at_end_of_a_link_label() {
            let s = spec(&["[a!](u)[b](v)"], &[]);
            assert_eq!(table_to_csv(&s), "a!b");
        }

        #[test]
        fn csv_keeps_non_tag_angle_brackets() {
            let s = spec(&["1 < 2"], &[]);
            assert_eq!(table_to_csv(&s), "1 < 2");
        }

        #[test]
        fn csv_all_empty_header_still_emits_the_header_row() {
            let s = spec(&[""], &[&["x"], &["y"]]);
            assert_eq!(table_to_csv(&s), "\nx\ny");
        }

        #[test]
        fn csv_single_column_has_no_commas() {
            let s = spec(&["h"], &[&["1"], &["2"]]);
            assert_eq!(table_to_csv(&s), "h\n1\n2");
        }

        #[test]
        fn visible_text_drops_markup_for_measurement() {
            let md = "**Bold** and `code`, [link text](https://x/y), ![alt text](i.png) <b>x</b>";
            assert_eq!(visible_text(md), "Bold and code, link text, alt text x");
        }

        #[test]
        fn table_fills_use_surface0_rows_and_theme_header() {
            let hex = |c: egui::Color32| crate::theme::Rgb(c.r(), c.g(), c.b()).to_hex();
            let light = table_fills(false);
            assert_eq!(hex(light.row), "#ccd0da");
            assert_eq!(hex(light.header), "#dce0e8");
            let dark = table_fills(true);
            assert_eq!(hex(dark.row), "#363a4f");
            assert_eq!(hex(dark.header), "#494d64");
        }

        #[test]
        fn row_fill_maps_header_then_surface0_for_every_data_row() {
            let hex = |c: egui::Color32| crate::theme::Rgb(c.r(), c.g(), c.b()).to_hex();
            let l = |s: &str| Some(s.to_string());
            let light: Vec<_> = (0..=3).map(|r| Some(hex(row_fill(false, r)))).collect();
            assert_eq!(
                light,
                [l("#dce0e8"), l("#ccd0da"), l("#ccd0da"), l("#ccd0da")]
            );
            let dark: Vec<_> = (0..=3).map(|r| Some(hex(row_fill(true, r)))).collect();
            assert_eq!(
                dark,
                [l("#494d64"), l("#363a4f"), l("#363a4f"), l("#363a4f")]
            );
        }

        #[test]
        fn hover_fill_uses_surface2_header_and_surface1_rows() {
            let hex = |c: egui::Color32| crate::theme::Rgb(c.r(), c.g(), c.b()).to_hex();
            assert_eq!(hex(row_fill_hover(false, 0)), "#bcc0cc");
            assert_eq!(hex(row_fill_hover(false, 1)), "#bcc0cc");
            assert_eq!(hex(row_fill_hover(true, 0)), "#5b6078");
            assert_eq!(hex(row_fill_hover(true, 2)), "#494d64");
        }

        #[test]
        fn hover_keys_distinguish_identical_tables() {
            let mut hover = RowHover::default();
            hover.set("same", 0, 1);
            assert_eq!(hover.get("same", 0), Some(1));
            assert_eq!(hover.get("same", 1), None);
            hover.set("same", 1, 3);
            hover.clear("same", 0);
            assert_eq!(hover.get("same", 1), Some(3));
            assert_eq!(hover.get("same", 0), None);
        }

        #[test]
        fn hover_rect_covers_the_inter_row_band() {
            let row = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(10.0, 20.0));
            let grown = hover_rect(row, 6.0);
            assert!(grown.contains(egui::pos2(5.0, 22.0)));
            assert!(!grown.contains(egui::pos2(5.0, 24.0)));
        }

        #[test]
        fn hovered_row_is_the_containing_rect_or_none() {
            let rect =
                |y: f32| egui::Rect::from_min_size(egui::pos2(10.0, y), egui::vec2(100.0, 20.0));
            let rects = vec![rect(0.0), rect(20.0), rect(40.0)];
            assert_eq!(hovered_row(&rects, egui::pos2(50.0, 10.0)), Some(0));
            assert_eq!(hovered_row(&rects, egui::pos2(50.0, 45.0)), Some(2));
            assert_eq!(hovered_row(&rects, egui::pos2(5.0, 10.0)), None);
            assert_eq!(hovered_row(&[], egui::pos2(5.0, 10.0)), None);
        }

        #[test]
        fn table_pad_is_three_quarters_of_a_row() {
            assert_eq!(table_pad(20.0), 15.0);
        }

        #[test]
        fn cell_falls_back_only_for_images_and_html() {
            assert!(cell_needs_library_fallback("see ![x](a.png)"));
            assert!(cell_needs_library_fallback("a<br>b"));
            assert!(!cell_needs_library_fallback("**bold** and `code`"));
            assert!(!cell_needs_library_fallback("src/db/schema.ts:293-311"));
        }

        #[test]
        fn occurrences_advance_per_id_and_reset_cheaply() {
            let mut occurrences = HashMap::new();
            assert_eq!(next_occurrence(&mut occurrences, "a"), 0);
            assert_eq!(next_occurrence(&mut occurrences, "a"), 1);
            assert_eq!(next_occurrence(&mut occurrences, "b"), 0);
            occurrences.clear();
            assert_eq!(next_occurrence(&mut occurrences, "a"), 0);
        }

        #[test]
        fn table_width_follows_the_column_not_the_hook_width() {
            // The html hook's `ui.available_width()` is the scroll content width,
            // not the reading column: a page shown in a wide ui must still lay its
            // table out to the column recorded for the frame.
            let s = spec(&["h1", "h2"], &[&["a", "b"]]);
            let mut tables = TableUi::new(HashMap::from([("t".to_string(), s)]));
            tables.begin_frame(200.0, 1.0);
            egui::__run_test_ui(|ui| {
                ui.set_width(1200.0);
                let mut search = SearchUi::new();
                tables.show(ui, "t", &mut search);
            });
            let (_, _, _, widths) = tables.widths.get("t").expect("widths measured");
            let total: f32 = widths.iter().sum();
            assert!(
                total <= 200.5,
                "table must stay inside the 200 pt column, got {total}"
            );
        }

        #[test]
        fn cell_texts_are_row_major_and_built_once() {
            let s = spec(&["**h1**", "h2"], &[&["`a`", "b"], &["c"]]);
            let mut cache = HashMap::new();
            let texts = cell_texts(&mut cache, "t", &s, 2);
            assert_eq!(texts.len(), 6);
            assert_eq!(&*texts[0], "h1");
            assert_eq!(&*texts[2], "a");
            assert_eq!(&*texts[4], "c");
            // A missing cell keeps the row stride; the cache wins over a changed
            // spec under the same id.
            let changed = spec(&["changed"], &[]);
            let again = cell_texts(&mut cache, "t", &changed, 2);
            assert_eq!(again.len(), 6);
            assert_eq!(&*again[1], "h2");
        }

        #[test]
        fn copy_button_is_reachable_after_out_of_order_controls() {
            // `TableUi::show` adds the cell link controls while the grid paints,
            // then appends the overlaid copy button whose rect sits at the
            // table's top. The list therefore arrives out of top order.
            let rect =
                |y: f32| egui::Rect::from_min_size(egui::pos2(0.0, y), egui::vec2(14.0, 14.0));
            let mut s = SearchUi::new();
            s.add_control(rect(100.0), egui::CursorIcon::PointingHand);
            s.add_control(rect(140.0), egui::CursorIcon::PointingHand);
            s.add_control(rect(90.0), egui::CursorIcon::Default); // copy button
            s.finish_frame(0.0, 0.0);
            assert!(
                s.pointer_on_control(egui::pos2(5.0, 95.0)),
                "the table copy button must stay clickable"
            );
        }
    }
}
