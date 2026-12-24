//! Scroll helpers shared by the editor, the preview and the terminal: the handle look, the
//! handle position, and the speed of the scroll that follows a selection dragged past an
//! edge.

use egui::{Id, Rect, ScrollArea, Ui, pos2};

use crate::theme::{SCROLL_BAR_SLIM, SCROLL_BAR_WIDE, SCROLL_HANDLE_REST, Tokens};

/// The row at the top of a view of equally high rows, kept from frame to frame.
#[derive(Clone, Copy)]
struct TopRow {
    row_h: f32,
    /// Rows scrolled past, with a fraction.
    row: f32,
    /// The highest offset the scroll area allowed.
    bottom: f32,
    /// Moved this frame, inside the old content height: move once more on the next frame,
    /// when the scroll area knows the new height (an offset past the old one springs back).
    pending: bool,
    /// [`keep_top_row`] moved the view this frame.
    moved: bool,
}

/// The rows of a view changed height (line spacing, zoom): scroll `area` so that the row at
/// the top stays there. `id` names the view; [`remember_top_row`] must follow every frame.
pub(crate) fn keep_top_row(ui: &Ui, area: ScrollArea, id: Id, row_h: f32) -> ScrollArea {
    let Some(mut top) = ui.data(|d| d.get_temp::<TopRow>(id)) else {
        return area;
    };
    let changed = (top.row_h - row_h).abs() > f32::EPSILON;
    if !changed && !top.pending {
        return area;
    }
    let mut offset = top.row * row_h;
    if changed {
        offset = offset.min(top.bottom);
        ui.ctx().request_repaint();
    }
    top.row_h = row_h;
    top.pending = changed;
    top.moved = true;
    ui.data_mut(|d| d.insert_temp(id, top));
    area.vertical_scroll_offset(offset.max(0.0))
}

/// Note where the view `id` is, after its scroll area `output` was shown.
pub(crate) fn remember_top_row<R>(
    ui: &Ui,
    id: Id,
    row_h: f32,
    output: &egui::scroll_area::ScrollAreaOutput<R>,
) {
    let bottom = (output.content_size.y - output.inner_rect.height()).max(0.0);
    let row = output.state.clamped_offset().y / row_h.max(1.0);
    ui.data_mut(|d| {
        let kept = d
            .get_temp::<TopRow>(id)
            .filter(|top| top.moved && top.pending);
        d.insert_temp(
            id,
            TopRow {
                row_h,
                row: kept.map_or(row, |top| top.row),
                bottom,
                pending: kept.is_some(),
                moved: false,
            },
        );
    });
}

/// Distance from a view's edge (points) where dragging a selection starts to scroll.
pub(crate) const EDGE_ZONE: f32 = 24.0;

/// Scroll speed in points per second while a selection is dragged near or past an edge:
/// slow at the edge zone, up to ten times faster well past the edge. `start` and `end` are
/// how far the pointer is beyond the start (top/left) and end (bottom/right) edges, negative
/// when inside. Positive scrolls towards the end.
pub(crate) fn edge_speed(start: f32, end: f32) -> f32 {
    let past = |d: f32| ((d + EDGE_ZONE) / EDGE_ZONE).clamp(0.0, 10.0);
    if end > -EDGE_ZONE {
        past(end) * 240.0
    } else if start > -EDGE_ZONE {
        -past(start) * 240.0
    } else {
        0.0
    }
}

/// Where the vertical thumb starts: at the track's top for position 0, flush with its bottom
/// at `last`, the highest position (positions may be fractional).
pub(crate) fn thumb_top_f(track_top: f32, track_h: f32, thumb_h: f32, top: f32, last: f32) -> f32 {
    track_top + (track_h - thumb_h) * (top / last.max(1.0)).clamp(0.0, 1.0)
}

/// A scroll handle in the preview's style (`theme::scroll_style`): slim and faint at rest,
/// wide and stronger under the pointer or while dragged; `full` is its widest rectangle.
pub(crate) fn scroll_thumb(
    painter: &egui::Painter,
    full: Rect,
    vertical: bool,
    hovered: bool,
    dragged: bool,
    tokens: &Tokens,
) {
    scroll_thumb_in(painter, full, vertical, hovered, dragged, tokens.code.text);
}

/// [`scroll_thumb`] in an explicit colour (the terminal's own foreground).
pub(crate) fn scroll_thumb_in(
    painter: &egui::Painter,
    full: Rect,
    vertical: bool,
    hovered: bool,
    dragged: bool,
    color: egui::Color32,
) {
    let hot = hovered || dragged;
    let width = if hot {
        SCROLL_BAR_WIDE - 4.0
    } else {
        SCROLL_BAR_SLIM
    };
    let opacity = if dragged {
        0.85
    } else if hovered {
        0.6
    } else {
        SCROLL_HANDLE_REST
    };
    // Slim handles hug the outer edge, as the preview's floating bars do.
    let rect = if vertical {
        Rect::from_min_max(pos2(full.right() - width, full.top()), full.max)
    } else {
        Rect::from_min_max(pos2(full.left(), full.bottom() - width), full.max)
    };
    painter.rect_filled(rect, width / 2.0, color.gamma_multiply(opacity));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_speed_is_zero_inside_and_grows_past_the_edge() {
        assert_eq!(edge_speed(-100.0, -100.0), 0.0);
        assert_eq!(edge_speed(-30.0, -30.0), 0.0);
        let at_zone = edge_speed(-100.0, -24.0);
        let at_edge = edge_speed(-100.0, 0.0);
        let far = edge_speed(-100.0, 500.0);
        assert!(
            at_zone == 0.0 && at_edge == 240.0 && far == 2400.0,
            "{at_zone} {at_edge} {far}"
        );
        // Past the start edge scrolls the other way, symmetrically.
        assert_eq!(edge_speed(0.0, -100.0), -240.0);
        assert_eq!(edge_speed(500.0, -100.0), -2400.0);
    }
}
