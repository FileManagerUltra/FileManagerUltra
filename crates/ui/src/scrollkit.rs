//! Scroll helpers shared by the editor, the preview and the terminal: the handle look, the
//! handle position, and the speed of the scroll that follows a selection dragged past an
//! edge.

use egui::{Rect, pos2};

use crate::theme::{SCROLL_BAR_SLIM, SCROLL_BAR_WIDE, SCROLL_HANDLE_REST, Tokens};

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
/// at `last`, the highest position.
pub(crate) fn thumb_top(
    track_top: f32,
    track_h: f32,
    thumb_h: f32,
    top: usize,
    last: usize,
) -> f32 {
    track_top + (track_h - thumb_h) * (top as f32 / last.max(1) as f32).clamp(0.0, 1.0)
}

/// [`thumb_top`] for a fractional position.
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

    #[test]
    fn thumb_spans_the_track() {
        assert_eq!(thumb_top(10.0, 500.0, 100.0, 0, 139), 10.0);
        assert_eq!(thumb_top(10.0, 500.0, 100.0, 139, 139), 410.0);
        assert_eq!(thumb_top(10.0, 500.0, 100.0, 0, 0), 10.0);
    }
}
