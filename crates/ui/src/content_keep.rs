//! Keeps a text selection alive while its start (or end) is scrolled out of view.
//!
//! egui's label selection drops the selection in any frame where it does not see the labels
//! holding both of its ends, and `egui::Label` skips that bookkeeping for labels outside the
//! clip rect. So dragging a selection down past the bottom lost it the moment its first line
//! scrolled off the top. [`label`] does the bookkeeping for off-screen labels too, while a
//! selection exists; [`rows`] lays out, for views that only build the visible rows, the rows
//! between where the selection started and what is on screen, with ids that do not depend on
//! the scroll position.

use std::ops::Range;

use egui::text_selection::LabelSelectionState;
use egui::{Id, Rect, Response, Stroke, Ui, UiBuilder, pos2};

/// Most rows laid out beyond the visible ones to keep a selection: a selection started
/// further away than this from what is on screen is dropped, as egui would.
const MAX_KEPT_ROWS: usize = 2000;

/// Whether a label text selection exists (in any viewport).
fn selecting(ui: &Ui) -> bool {
    ui.ctx()
        .plugin::<LabelSelectionState>()
        .lock()
        .has_selection()
}

/// Adds a selectable, non-interactive label; while a selection exists it also takes part
/// in it when scrolled out of view, so the selection is not dropped. A drag selects from
/// and to the text nearest the pointer, so it may start or pass over empty space.
pub(super) fn label(ui: &mut Ui, label: egui::Label) -> Response {
    // Outside the area the selection started in (see `select_scope`) it takes no labels.
    if !crate::select_scope::selectable(ui) {
        return ui.add(label);
    }
    let pressed = ui.input(|i| i.pointer.primary_pressed());
    if !selecting(ui) && !pressed {
        let response = ui.add(label);
        nearest(ui, response.id, response.rect);
        return response;
    }
    let (pos, galley, response) = label.layout_in_ui(ui);
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::accesskit::Role::Label, ui.is_enabled(), galley.text())
    });
    // As `egui::Label` paints a selectable label, but also when it is not visible: painting
    // outside the clip rect costs nothing on screen.
    let color = ui.style().visuals.text_color();
    let mut stand_in = response.clone();
    let near = nearest(ui, response.id, response.rect);
    if near.drag && !response.contains_pointer() {
        stand_in.flags |= egui::response::Flags::CONTAINS_POINTER;
    }
    if near.start && !response.hovered() {
        // A press on empty space starts the selection at the nearest text, as on it.
        stand_in.flags |= egui::response::Flags::HOVERED
            | egui::response::Flags::CONTAINS_POINTER
            | egui::response::Flags::IS_POINTER_BUTTON_DOWN_ON;
    }
    if clicking(ui) {
        // egui scrolls a label that does not fit the view to the selection's moving end, and
        // a double- or triple-click puts that at the end of the word or line: a long line
        // jumped sideways. It only checks the label's rect for that, so hand it one in view.
        stand_in.rect = Rect::from_center_size(ui.clip_rect().center(), egui::Vec2::ZERO);
    }
    LabelSelectionState::label_text_selection(ui, &stand_in, pos, galley, color, Stroke::NONE);
    response
}

/// A press or release this frame: a click, not a drag, is changing the selection.
fn clicking(ui: &Ui) -> bool {
    ui.input(|i| i.pointer.any_pressed() || i.pointer.any_released())
}

/// A label's place, and the visible area of the view it is in.
#[derive(Clone, Copy)]
struct Placed {
    id: Id,
    rect: Rect,
    view: Rect,
}

/// The labels of the last two frames, and which one the dragged pointer is closest to.
#[derive(Clone, Default)]
struct Labels {
    pass: u64,
    previous: Vec<Placed>,
    current: Vec<Placed>,
    nearest: Option<Id>,
    /// The press this frame landed on empty space beside the labels, not on one.
    on_space: bool,
}

/// What [`nearest`] found for one label.
struct Near {
    /// The selection is dragged and this label is closest to the pointer.
    drag: bool,
    /// The press this frame landed on empty space and this label is closest to it.
    start: bool,
}

/// Most labels remembered for the nearest-label search.
const MAX_LABELS: usize = 50_000;

/// egui extends a dragged selection only into the label under the pointer, and starts one
/// only on a label, so it froze where the pointer left the text (on the gap between lines,
/// right of a short line, beside or past the pane) and ignored a press beside the text.
/// While the button is down this reports whether the label `id` is the one closest to the
/// pointer, among the labels of the view the press landed in (the pointer held inside that
/// view), judged by the previous frame's layout, so that label can act as if under it.
fn nearest(ui: &Ui, id: Id, rect: Rect) -> Near {
    let key = Id::NULL.with("fm-select-nearest");
    let pass = ui.ctx().cumulative_pass_nr();
    let (down, pressed, pointer, origin) = ui.input(|i| {
        let p = &i.pointer;
        (
            p.primary_down() || p.primary_pressed(),
            p.primary_pressed(),
            p.latest_pos(),
            p.press_origin(),
        )
    });
    let scroll = &ui.spacing().scroll;
    let bar = scroll.bar_inner_margin + scroll.bar_width + scroll.bar_outer_margin;
    let view = ui.clip_rect();
    // Widgets that would take the press (links, buttons…), with their rects; read before
    // `data_mut`, which holds the context lock.
    let takers: Vec<Rect> = if pressed {
        let hovered: Vec<Id> = ui
            .ctx()
            .interaction_snapshot(|i| i.hovered.iter().copied().collect());
        hovered
            .into_iter()
            .filter_map(|h| ui.ctx().read_response(h))
            .filter(|r| r.sense.senses_click() || r.sense.senses_drag())
            .map(|r| r.rect)
            .collect()
    } else {
        Vec::new()
    };
    ui.data_mut(|d| {
        let state = d.get_temp_mut_or_default::<Labels>(key);
        if state.pass != pass {
            state.previous = std::mem::take(&mut state.current);
            state.pass = pass;
            state.on_space = false;
            state.nearest = None;
            if let (true, Some(p), Some(o)) = (down, pointer, origin) {
                let in_view: Vec<&Placed> = state
                    .previous
                    .iter()
                    .filter(|l| l.view.contains(o))
                    .collect();
                if let Some(area) = in_view.first().map(|l| l.view) {
                    let p = p.clamp(area.min, area.max);
                    // Lines count more than columns: a pointer level with a row belongs to it.
                    let cost = |r: &Rect| {
                        let d = r.distance_to_pos(p);
                        let dy = (p.y - p.y.clamp(r.top(), r.bottom())).abs();
                        d * d + dy * dy * 8.0
                    };
                    state.nearest = in_view
                        .iter()
                        .min_by(|a, b| cost(&a.rect).total_cmp(&cost(&b.rect)))
                        .map(|l| l.id);
                    // Not on a label, nor on the scroll bars floating over the view's edges.
                    let text_area = Rect::from_min_max(area.min, area.max - egui::vec2(bar, bar));
                    // Nor on another widget; the view itself and what holds it do not count.
                    let on_widget = takers.iter().any(|r| !r.contains_rect(area));
                    state.on_space = pressed
                        && text_area.contains(o)
                        && !on_widget
                        && !in_view.iter().any(|l| l.rect.contains(o));
                }
            }
        }
        if state.current.len() < MAX_LABELS {
            state.current.push(Placed { id, rect, view });
        }
        let is_nearest = state.nearest == Some(id);
        Near {
            drag: is_nearest,
            start: is_nearest && state.on_space,
        }
    })
}

/// Lays out `range` of a `show_rows` view (rows `stride` apart, `total` in all) with `row`,
/// plus, while a text selection exists, the rows between the one it started in and the
/// visible ones, out of view, so it survives scrolling. Call inside the `show_rows` closure.
pub(super) fn rows(
    ui: &mut Ui,
    range: Range<usize>,
    total: usize,
    stride: f32,
    mut row: impl FnMut(&mut Ui, usize),
) {
    let base = ui.scope_id().with("keep-rows");
    let anchor_key = base.with("anchor");
    let top = ui.cursor().top();
    let left = ui.max_rect().left();
    let width = ui.max_rect().width();
    // Remember the row a press lands in; a press elsewhere forgets it.
    let press = ui.input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    if let Some(origin) = press {
        let anchor = (ui.clip_rect().contains(origin) && stride > 0.0)
            .then(|| range.start + ((origin.y - top) / stride).max(0.0) as usize)
            .filter(|r| *r < total);
        ui.data_mut(|d| match anchor {
            Some(r) => {
                d.insert_temp(anchor_key, r);
            }
            None => d.remove::<usize>(anchor_key),
        });
    }
    let anchor = ui
        .data(|d| d.get_temp::<usize>(anchor_key))
        .filter(|_| selecting(ui));
    let (before, after) = kept_ranges(anchor, &range, total);
    let row_ui = |ui: &mut Ui, i: usize, y: f32, row: &mut dyn FnMut(&mut Ui, usize)| {
        let rect = Rect::from_min_size(pos2(left, y), egui::vec2(width, stride.max(1.0)));
        let mut child = ui.new_child(
            UiBuilder::new()
                .scope_id(row_id(base, i))
                .max_rect(rect)
                .layout(*ui.layout()),
        );
        row(&mut child, i);
    };
    // In order, top to bottom: egui works out what is selected from the order labels come in.
    for i in before {
        let y = top - (range.start - i) as f32 * stride;
        row_ui(ui, i, y, &mut row);
    }
    for i in range.clone() {
        ui.scope_builder(UiBuilder::new().scope_id(row_id(base, i)), |ui| row(ui, i));
    }
    let below = ui.cursor().top();
    for i in after {
        let y = below + (i - range.end) as f32 * stride;
        row_ui(ui, i, y, &mut row);
    }
}

/// Like [`rows`], for rows of different heights placed by the caller: row `i` sits at
/// `place(i)` = (top, height) below `origin` (the screen y of the content's top), and
/// `at(y)` is the row at content height `y`. Rows are `width` wide.
pub(super) fn rows_placed(
    ui: &mut Ui,
    range: Range<usize>,
    total: usize,
    (origin, width): (f32, f32),
    place: impl Fn(usize) -> (f32, f32),
    at: impl Fn(f32) -> usize,
    mut row: impl FnMut(&mut Ui, usize),
) {
    let base = ui.scope_id().with("keep-rows");
    let anchor_key = base.with("anchor");
    let left = ui.max_rect().left();
    let press = ui.input(|i| {
        i.pointer
            .any_pressed()
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    if let Some(p) = press {
        let anchor = ui
            .clip_rect()
            .contains(p)
            .then(|| at(p.y - origin))
            .filter(|r| *r < total);
        ui.data_mut(|d| match anchor {
            Some(r) => {
                d.insert_temp(anchor_key, r);
            }
            None => d.remove::<usize>(anchor_key),
        });
    }
    let anchor = ui
        .data(|d| d.get_temp::<usize>(anchor_key))
        .filter(|_| selecting(ui));
    let (before, after) = kept_ranges(anchor, &range, total);
    // In order, top to bottom: egui works out what is selected from the order labels come in.
    for i in before.chain(range).chain(after) {
        let (top, height) = place(i);
        let rect =
            Rect::from_min_size(pos2(left, origin + top), egui::vec2(width, height.max(1.0)));
        let mut child = ui.new_child(
            UiBuilder::new()
                .scope_id(row_id(base, i))
                .max_rect(rect)
                .layout(*ui.layout()),
        );
        row(&mut child, i);
    }
}

/// The id of row `i`, the same wherever it is laid out.
fn row_id(base: Id, i: usize) -> Id {
    base.with(i)
}

/// The rows to lay out out of view before and after `range` for a selection started in
/// row `anchor`: none without one, or when it is too far away.
fn kept_ranges(
    anchor: Option<usize>,
    range: &Range<usize>,
    total: usize,
) -> (Range<usize>, Range<usize>) {
    let none = (range.start..range.start, range.end..range.end);
    let Some(a) = anchor.filter(|a| *a < total) else {
        return none;
    };
    if a < range.start && range.start - a <= MAX_KEPT_ROWS {
        (a..range.start, range.end..range.end)
    } else if a >= range.end && a - range.end < MAX_KEPT_ROWS {
        (range.start..range.start, range.end..a + 1)
    } else {
        none
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Modifiers, PointerButton, Pos2, RawInput, ScrollArea};

    /// Presses on the first line, drags a little, then scrolls that line out of view with the
    /// button still down; returns whether a selection is left.
    fn selection_survives_scrolling(kept: bool, lines: Option<usize>) -> bool {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
        let frame = |offset: f32, events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let area = ScrollArea::vertical().vertical_scroll_offset(offset);
                let label = |ui: &mut Ui, i: usize| {
                    let l = egui::Label::new(format!("line number {i}")).selectable(true);
                    if kept {
                        label(ui, l);
                    } else {
                        ui.add(l);
                    }
                };
                match lines {
                    None => {
                        area.show(ui, |ui| (0..200).for_each(|i| label(ui, i)));
                    }
                    Some(n) => {
                        let row_h = ui.text_style_height(&egui::TextStyle::Body);
                        area.show_rows(ui, row_h, n, |ui, range| {
                            let stride = row_h + ui.spacing().item_spacing.y;
                            if kept {
                                rows(ui, range, n, stride, label);
                            } else {
                                range.for_each(|i| label(ui, i));
                            }
                        });
                    }
                }
            });
            out.textures_delta.clear();
        };
        let at = |p: Pos2| Event::PointerMoved(p);
        let button = |p: Pos2, pressed: bool| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        let start = pos2(10.0, 8.0);
        frame(0.0, vec![at(start)]);
        frame(0.0, vec![button(start, true)]);
        frame(0.0, vec![at(pos2(60.0, 40.0))]);
        frame(0.0, vec![at(pos2(60.0, 120.0))]);
        let selected_before = ctx.plugin::<LabelSelectionState>().lock().has_selection();
        assert!(selected_before, "the drag must select");
        for offset in [100.0, 200.0, 400.0] {
            frame(offset, vec![at(pos2(60.0, 290.0))]);
        }
        ctx.plugin::<LabelSelectionState>().lock().has_selection()
    }

    #[test]
    fn a_selection_survives_its_start_scrolling_out_of_view() {
        // Plain egui labels lose it; that is the bug this module works around.
        assert!(!selection_survives_scrolling(false, None));
        assert!(selection_survives_scrolling(true, None));
        // A view that lays out only the visible rows.
        assert!(!selection_survives_scrolling(false, Some(500)));
        assert!(selection_survives_scrolling(true, Some(500)));
    }

    /// Triple-clicks the start of a line far wider than the view; returns how far the view
    /// scrolled sideways.
    fn sideways_after_triple_click(kept: bool) -> f32 {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(300.0, 200.0));
        let mut offset = 0.0;
        let mut frame = |events: Vec<Event>| {
            let input = RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                let shown = ScrollArea::both().show(ui, |ui| {
                    for i in 0..3 {
                        let text = format!("line {i} {}", "wide ".repeat(80));
                        let l = egui::Label::new(text).selectable(true).extend();
                        if kept {
                            label(ui, l);
                        } else {
                            ui.add(l);
                        }
                    }
                });
                offset = shown.state.clamped_offset().x;
            });
            out.textures_delta.clear();
        };
        let at = pos2(10.0, 8.0);
        let button = |pressed: bool| Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at)]);
        for _ in 0..3 {
            frame(vec![button(true)]);
            frame(vec![button(false)]);
        }
        for _ in 0..3 {
            frame(vec![]);
        }
        assert!(
            ctx.plugin::<LabelSelectionState>().lock().has_selection(),
            "the clicks must select"
        );
        offset
    }

    #[test]
    fn a_triple_click_on_a_long_line_does_not_scroll_sideways() {
        // Plain egui labels jump to the end of the line; that is the bug worked around here.
        assert!(sideways_after_triple_click(false) > 0.0);
        assert_eq!(sideways_after_triple_click(true), 0.0);
    }

    /// Presses right of a short line, on empty space, drags two lines down and copies;
    /// returns what was copied.
    fn copied_after_a_drag_from_empty_space(kept: bool) -> String {
        copied_after_a_drag_from(kept, 250.0)
    }

    fn copied_after_a_drag_from(kept: bool, x: f32) -> String {
        let ctx = egui::Context::default();
        let screen = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
        let mut copied = String::new();
        // Real times: at time zero egui takes the first press for the third of a triple-click.
        let mut time = 10.0;
        let mut frame = |events: Vec<Event>| {
            time += 0.1;
            let input = RawInput {
                screen_rect: Some(screen),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(input, |ui| {
                ScrollArea::vertical().show(ui, |ui| {
                    for i in 0..10 {
                        let l = egui::Label::new(format!("row {i}")).selectable(true);
                        if kept {
                            label(ui, l);
                        } else {
                            ui.add(l);
                        }
                    }
                });
            });
            for cmd in &out.platform_output.commands {
                if let egui::OutputCommand::CopyText(t) = cmd {
                    copied.clone_from(t);
                }
            }
            out.textures_delta.clear();
        };
        let start = pos2(x, 8.0);
        let button = |p: Pos2, pressed: bool| Event::PointerButton {
            pos: p,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(start)]);
        frame(vec![]);
        frame(vec![button(start, true)]);
        for y in [20.0, 40.0, 50.0] {
            frame(vec![Event::PointerMoved(pos2(250.0, y))]);
        }
        frame(vec![button(pos2(250.0, 50.0), false)]);
        frame(vec![Event::Copy]);
        frame(vec![]);
        copied
    }

    #[test]
    fn a_drag_can_start_on_empty_space_beside_the_text() {
        // Plain egui labels select nothing; that is the bug worked around here.
        assert_eq!(copied_after_a_drag_from_empty_space(false), "");
        // As a press at the end of the pressed row's text (egui copies a label whose part
        // of the selection is empty whole, so both include "row 0").
        let copied = copied_after_a_drag_from_empty_space(true);
        assert!(copied.ends_with("row 2"), "{copied:?}");
        assert_eq!(copied, copied_after_a_drag_from(true, 31.0));
    }

    #[test]
    fn keeps_the_rows_between_the_selection_start_and_the_view() {
        let view = 100..130;
        assert_eq!(kept_ranges(None, &view, 1000), (100..100, 130..130));
        assert_eq!(kept_ranges(Some(110), &view, 1000), (100..100, 130..130));
        assert_eq!(kept_ranges(Some(40), &view, 1000), (40..100, 130..130));
        assert_eq!(kept_ranges(Some(200), &view, 1000), (100..100, 130..201));
        // Out of bounds or too far away: nothing extra.
        assert_eq!(kept_ranges(Some(5000), &view, 1000), (100..100, 130..130));
        let far = 10_000..10_030;
        assert_eq!(
            kept_ranges(Some(0), &far, 20_000),
            (10_000..10_000, 10_030..10_030)
        );
    }
}
