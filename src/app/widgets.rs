//! Small painted controls shared by the render hooks.

use egui::{Color32, CornerRadius, Id, Key, Rect, Sense, Stroke, StrokeKind};

/// The same icon at a caller-chosen rect, for overlaying a block corner without
/// taking layout space. `id` must be unique per visible instance.
pub(crate) fn copy_button_at(
    ui: &mut egui::Ui,
    rect: Rect,
    id: Id,
    tooltip: &str,
    backdrop: Color32,
) -> (bool, Rect) {
    // `Sense::click()` is focusable, unlike `Sense::CLICK`, so the button can be
    // reached with Tab and activated with Enter/Space as well as the mouse.
    let response = ui.interact(rect, id, Sense::click());
    // Give screen readers a button with a name; painted-only controls are
    // otherwise invisible to the accessibility tree.
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::WidgetType::Button, ui.is_enabled(), tooltip)
    });
    let activated = response.clicked()
        || (response.has_focus()
            && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)));
    (
        paint_copy_button(ui, rect, response, activated, tooltip, backdrop),
        rect,
    )
}

fn paint_copy_button(
    ui: &egui::Ui,
    rect: Rect,
    response: egui::Response,
    activated: bool,
    tooltip: &str,
    backdrop: Color32,
) -> bool {
    let response = crate::justify::plain_tooltip(response, tooltip);
    let hovered = response.hovered() || response.has_focus();
    let visuals = ui.visuals();
    let hover_bg = visuals.widgets.hovered.weak_bg_fill;
    // The caller sizes the rect with the document zoom; everything inside is
    // proportional to the nominal 14 px icon so it shrinks with the text.
    let scale = (rect.width() / 14.0).clamp(0.2, 4.0);
    let hover_radius = CornerRadius::same((3.0 * scale).round().max(1.0) as u8);
    if hovered {
        ui.painter().rect_filled(rect, hover_radius, hover_bg);
    }
    let color = if hovered {
        visuals.strong_text_color()
    } else {
        visuals.weak_text_color()
    };
    let stroke = Stroke::new((1.0 * scale).max(0.5), color);
    // A 14×14 icon: back sheet 9×9 at the top-left, front sheet 9×9 offset by
    // 4 px. The front is filled with the local background so the back outline
    // does not cut through it.
    let sheet = egui::vec2(9.0 * scale, 9.0 * scale);
    let back = Rect::from_min_size(rect.min + egui::vec2(0.5, 0.5) * scale, sheet);
    let front = Rect::from_min_size(rect.min + egui::vec2(4.5, 4.5) * scale, sheet);
    let radius = CornerRadius::same((1.0 * scale).round().max(1.0) as u8);
    let painter = ui.painter();
    painter.rect_stroke(back, radius, stroke, StrokeKind::Inside);
    painter.rect_filled(front, radius, if hovered { hover_bg } else { backdrop });
    painter.rect_stroke(front, radius, stroke, StrokeKind::Inside);
    activated
}
