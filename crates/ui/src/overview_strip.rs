//! The overview strip: a narrow strip beside a scroll area that stands for its whole content.
//! Coloured bands (diff changes), an outlined span (the current change), thin ticks (Find
//! matches, the current one taller in the accent colour) and the visible part shaded. A click
//! or drag asks the scroll area, on its next frame, to centre that spot.
//!
//! Positions are content coordinates: 0 is the top of the scrollable content. They are
//! pixels for egui scroll areas and lines for the editor, which scrolls by line.

use egui::{Color32, Rect, Sense, Ui, pos2};

use crate::theme::Tokens;

/// Width of the strip, and the room kept between it and the content.
pub(crate) const WIDTH: f32 = 10.0;
pub(crate) const GAP: f32 = 2.0;
/// The smallest band drawn, so a one-line change in a long file stays visible.
const MIN_BAND: f32 = 2.0;

/// The scroll area the strip stands for, as laid out this frame.
#[derive(Clone, Copy, Debug)]
pub(crate) struct View {
    /// The scroll area on screen (the strip is as tall).
    pub rect: Rect,
    /// The top of the view, how much of the content is in view, and the whole content.
    pub offset: f32,
    pub height: f32,
    pub content: f32,
}

impl View {
    /// An egui scroll area: content coordinates are pixels.
    pub(crate) fn pixels(rect: Rect, offset: f32, content: f32) -> Self {
        Self {
            rect,
            offset,
            height: rect.height(),
            content,
        }
    }
}

/// What to draw on the strip.
#[derive(Default)]
pub(crate) struct Marks {
    /// `(top, bottom, colour)`, in order; bands of one colour that meet are drawn as one.
    pub bands: Vec<(f32, f32, Color32)>,
    pub outline: Option<(f32, f32)>,
    /// Tick positions in order, and the current one.
    pub ticks: Vec<f32>,
    pub current: Option<f32>,
}

fn jump_id(id: egui::Id) -> egui::Id {
    id.with("overview-jump")
}

/// The offset a click or drag on strip `id` asked for, taken once by the scroll area.
pub(crate) fn take_jump(ui: &Ui, id: egui::Id) -> Option<f32> {
    ui.ctx().data_mut(|d| d.remove_temp::<f32>(jump_id(id)))
}

/// The offset that centres content position `at` in a view `view_h` high, kept inside.
pub(crate) fn centred(at: f32, view_h: f32, content: f32) -> f32 {
    (at - view_h / 2.0).clamp(0.0, (content - view_h).max(0.0))
}

/// Draw the strip with its left edge at `x`, as tall as the view, under `id`.
pub(crate) fn show(
    ui: &mut Ui,
    id: egui::Id,
    x: f32,
    view: View,
    marks: &Marks,
    (name, tip): (&str, &str),
    tokens: &Tokens,
) {
    let strip = Rect::from_min_max(
        pos2(x, view.rect.top()),
        pos2(x + WIDTH, view.rect.bottom()),
    );
    let resp = ui
        .interact(strip, id.with("overview-hit"), Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ScrollBar, true, name));
    let resp = crate::kit::always_tip(resp, tip);
    let view_h = view.height;
    let scale = strip.height() / view.content.max(view_h).max(1.0);
    let y = |at: f32| strip.top() + at * scale;
    let painter = ui.painter_at(strip);
    painter.rect_filled(strip, 2.0, tokens.panel);
    // The part in view.
    let shown = Rect::from_min_max(
        pos2(strip.left(), y(view.offset)),
        pos2(strip.right(), y(view.offset + view_h)),
    );
    painter.rect_filled(shown, 2.0, tokens.text_muted.gamma_multiply(0.22));
    let inner = strip.shrink2(egui::vec2(2.0, 0.0));
    let mut run: Option<(f32, f32, Color32)> = None;
    let flush = |run: Option<(f32, f32, Color32)>| {
        if let Some((top, bottom, colour)) = run {
            let rect = Rect::from_x_y_ranges(inner.x_range(), top..=bottom);
            painter.rect_filled(rect, 0.0, colour);
        }
    };
    for &(top, bottom, colour) in &marks.bands {
        let (top, bottom) = (y(top), y(bottom));
        let bottom = bottom.max(top + MIN_BAND);
        run = match run {
            Some((t, b, c)) if c == colour && top <= b + 0.5 => Some((t, bottom.max(b), c)),
            other => {
                flush(other);
                Some((top, bottom, colour))
            }
        };
    }
    flush(run);
    if let Some((top, bottom)) = marks.outline {
        let (top, bottom) = (y(top), y(bottom));
        let bottom = bottom.max(top + MIN_BAND);
        let rect =
            Rect::from_x_y_ranges(strip.x_range(), top..=bottom).expand2(egui::vec2(0.0, 1.0));
        painter.rect_stroke(
            rect,
            1.0,
            egui::Stroke::new(1.5, tokens.accent),
            egui::StrokeKind::Inside,
        );
    }
    // One tick per pixel row, so thousands of matches stay cheap.
    let mut last = f32::NEG_INFINITY;
    for &at in &marks.ticks {
        let top = y(at).round();
        if top > last {
            let rect = Rect::from_x_y_ranges(strip.x_range(), top..=top + 1.0);
            painter.rect_filled(rect, 0.0, tokens.text);
            last = top;
        }
    }
    if let Some(at) = marks.current {
        let top = y(at).round() - 1.0;
        let rect = Rect::from_x_y_ranges(strip.x_range(), top..=top + 3.0);
        painter.rect_filled(rect, 0.0, tokens.accent);
    }
    if (resp.is_pointer_button_down_on() || resp.clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let offset = centred((pos.y - strip.top()) / scale, view_h, view.content);
        if (offset - view.offset).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(jump_id(id), offset));
            ui.ctx().request_repaint();
        }
    }
}

/// "1 match" / "3 matches".
pub(crate) fn matches(n: usize) -> String {
    format!("{n} match{}", if n == 1 { "" } else { "es" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_centres_its_spot_inside_the_content() {
        assert_eq!(centred(500.0, 100.0, 1000.0), 450.0);
        assert_eq!(centred(10.0, 100.0, 1000.0), 0.0);
        assert_eq!(centred(990.0, 100.0, 1000.0), 900.0);
        // Content shorter than the view never scrolls.
        assert_eq!(centred(50.0, 100.0, 60.0), 0.0);
    }

    #[test]
    fn counts_read_naturally() {
        assert_eq!(matches(1), "1 match");
        assert_eq!(matches(0), "0 matches");
        assert_eq!(matches(42), "42 matches");
    }
}
