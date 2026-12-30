//! Moving a Details column by dragging its header (capability `listing-columns`). A line shows
//! where the column will land and its name travels with the pointer; Escape, or letting go
//! away from the header, leaves everything as it was.

use egui::{Id, Rect, Ui};
use fm_layout::{ColumnId, DetailsColumns, PaneId};

use crate::theme::Tokens;

fn key(pane: PaneId) -> Id {
    Id::NULL.with(("fm-details-reorder", pane))
}

/// The column being dragged in `pane`.
pub(crate) fn held(ui: &Ui, pane: PaneId) -> Option<ColumnId> {
    ui.data(|d| d.get_temp::<ColumnId>(key(pane)))
}

fn let_go(ui: &Ui, pane: PaneId) {
    ui.data_mut(|d| d.remove::<ColumnId>(key(pane)));
}

/// The gap `x` is nearest to: 0 before the first column, then one after each (unit-tested).
fn slot_at(cells: &[(ColumnId, Rect)], x: f32) -> usize {
    cells.iter().filter(|(_, c)| c.center().x < x).count()
}

/// Where the line for `slot` goes.
fn slot_x(cells: &[(ColumnId, Rect)], slot: usize) -> Option<f32> {
    cells
        .get(slot)
        .map(|(_, c)| c.left())
        .or_else(|| cells.last().map(|(_, c)| c.right()))
}

/// What a frame of dragging asks for.
#[derive(Default)]
pub(crate) struct Outcome {
    /// The new order, once dropped.
    pub set: Option<DetailsColumns>,
    /// Scroll the columns by this much: the pointer is at an end of them.
    pub scroll: f32,
}

/// Follow a drag on the header `response` and paint it. `cells` are the columns after Name
/// as painted, `area` the part of the header they scroll in.
pub(crate) fn drag(
    ui: &Ui,
    pane: PaneId,
    response: &egui::Response,
    set: &DetailsColumns,
    cells: &[(ColumnId, Rect)],
    area: Rect,
    tokens: &Tokens,
) -> Outcome {
    let mut out = Outcome::default();
    if response.drag_started_by(egui::PointerButton::Primary) {
        let from = ui.input(|i| i.pointer.press_origin());
        // Name stays first, so it does not lift.
        let id = from
            .filter(|p| area.contains(*p))
            .and_then(|p| cells.iter().find(|(_, c)| c.contains(p)).map(|(id, _)| *id));
        if let Some(id) = id {
            ui.data_mut(|d| d.insert_temp(key(pane), id));
        }
    }
    let Some(id) = held(ui, pane) else {
        return out;
    };
    let dropped = response.drag_stopped();
    if !dropped && !response.dragged()
        || ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        let_go(ui, pane);
        return out;
    }
    let Some(pointer) = ui.input(|i| i.pointer.interact_pos()) else {
        return out;
    };
    let reach = area.height() * 2.0;
    let near = (area.top() - reach..=area.bottom() + reach).contains(&pointer.y);
    let slot = slot_at(cells, pointer.x.clamp(area.left(), area.right()));
    let next = near.then(|| set.moved(id, slot)).flatten();
    if dropped {
        let_go(ui, pane);
        out.set = next;
        return out;
    }
    if near {
        let speed = crate::scrollkit::edge_speed(area.left() - pointer.x, pointer.x - area.right());
        out.scroll = speed * ui.input(|i| i.stable_dt).min(0.1);
        if speed != 0.0 {
            ui.ctx().request_repaint();
        }
    }
    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    paint(ui, id, cells, area, next.map(|_| slot), pointer, tokens);
    out
}

fn paint(
    ui: &Ui,
    id: ColumnId,
    cells: &[(ColumnId, Rect)],
    area: Rect,
    slot: Option<usize>,
    pointer: egui::Pos2,
    tokens: &Tokens,
) {
    let accent = egui::Stroke::new(tokens.border_width.max(2.0), tokens.accent);
    let painter = ui
        .painter()
        .with_clip_rect(area.expand2(egui::vec2(3.0, 0.0)));
    if let Some((_, cell)) = cells.iter().find(|(c, _)| *c == id) {
        painter.rect_stroke(
            cell.shrink(1.0),
            tokens.corner_radius,
            egui::Stroke::new(tokens.border_width.max(1.0), tokens.accent),
            egui::StrokeKind::Inside,
        );
    }
    if let Some(x) = slot.and_then(|slot| slot_x(cells, slot)) {
        let x = x.clamp(area.left(), area.right() - 1.0);
        painter.vline(x, area.y_range(), egui::Stroke::new(3.0, tokens.accent));
    }
    let top = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        Id::NULL.with("fm-details-reorder-name"),
    ));
    let name = top.layout_no_wrap(id.label().to_owned(), tokens.font(), tokens.text);
    let pad = egui::vec2(tokens.padding + 2.0, tokens.padding);
    let size = name.size() + pad * 2.0;
    let chip = Rect::from_min_size(pointer + egui::vec2(12.0, 8.0), size);
    top.rect(
        chip,
        tokens.corner_radius,
        tokens.panel,
        accent,
        egui::StrokeKind::Inside,
    );
    top.galley(chip.min + pad, name, tokens.text);
}

#[cfg(test)]
#[allow(clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_gap_is_where_a_column_lands() {
        let cell = |id, l: f32, r: f32| {
            let rect = Rect::from_min_max(egui::pos2(l, 0.0), egui::pos2(r, 20.0));
            (id, rect)
        };
        let cells = [
            cell(ColumnId::Size, 100.0, 200.0),
            cell(ColumnId::Modified, 200.0, 400.0),
        ];
        assert_eq!(slot_at(&cells, 120.0), 0);
        assert_eq!(slot_at(&cells, 180.0), 1);
        assert_eq!(slot_at(&cells, 290.0), 1);
        assert_eq!(slot_at(&cells, 310.0), 2);
        assert_eq!(slot_x(&cells, 0), Some(100.0));
        assert_eq!(slot_x(&cells, 1), Some(200.0));
        assert_eq!(slot_x(&cells, 2), Some(400.0));
        assert_eq!(slot_x(&[], 0), None);
    }

    use crate::column_chooser::tests::{columns, harness};
    use egui_kittest::kittest::Queryable;

    type Harness = egui_kittest::Harness<'static, fm_engine::Session>;

    fn button(h: &mut Harness, pos: egui::Pos2, pressed: bool) {
        h.event(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        });
        h.run_steps(1);
    }

    fn move_to(h: &mut Harness, pos: egui::Pos2) {
        h.event(egui::Event::PointerMoved(pos));
        h.run_steps(1);
    }

    /// Size, Modified and Type with set widths, and the middle of a header cell.
    fn three() -> (Harness, impl Fn(&Harness, usize) -> egui::Pos2) {
        let mut h = harness(900.0);
        h.state_mut()
            .dispatch(
                "view.details.columns",
                &serde_json::json!({"columns": [
                    {"id": "size", "width": 100},
                    {"id": "modified", "width": 160},
                    {"id": "type", "width": 80},
                ]}),
            )
            .expect("columns");
        h.run_steps(3);
        let at = |h: &Harness, ix: usize| {
            let header = h.get_by_label("Column headers").rect();
            let set = columns(h);
            let widths: Vec<f32> = set.columns().iter().map(|c| c.width).collect();
            let right: f32 = widths[ix..].iter().sum();
            egui::pos2(header.right() - right + widths[ix] / 2.0, header.center().y)
        };
        (h, at)
    }

    fn ids(h: &Harness) -> Vec<(ColumnId, f32)> {
        columns(h)
            .columns()
            .iter()
            .map(|c| (c.id, c.width))
            .collect()
    }

    const START: [(ColumnId, f32); 3] = [
        (ColumnId::Size, 100.0),
        (ColumnId::Modified, 160.0),
        (ColumnId::Type, 80.0),
    ];

    #[test]
    fn dragging_a_header_moves_the_column_and_nothing_else() {
        let (mut h, at) = three();
        assert_eq!(ids(&h), START);
        let pane = h.state().layout.focused();
        let sort = |h: &Harness| {
            h.state()
                .layout
                .state(pane)
                .expect("pane")
                .listing
                .sort
                .clone()
        };
        let before = sort(&h);
        let (from, to) = (at(&h, 0), at(&h, 2) + egui::vec2(20.0, 0.0));
        move_to(&mut h, from);
        button(&mut h, from, true);
        move_to(&mut h, from + egui::vec2(30.0, 0.0));
        move_to(&mut h, to);
        assert_eq!(ids(&h), START, "only on letting go");
        button(&mut h, to, false);
        h.run_steps(2);
        assert_eq!(ids(&h), [START[1], START[2], START[0]]);
        assert_eq!(sort(&h), before);
        // A plain click still sorts.
        let at_first = at(&h, 0);
        move_to(&mut h, at_first);
        button(&mut h, at_first, true);
        button(&mut h, at_first, false);
        h.run_steps(2);
        assert_eq!(sort(&h).key.column(), ColumnId::Modified);
    }

    #[test]
    fn escape_letting_go_elsewhere_and_name_move_nothing() {
        let (mut h, at) = three();
        let (from, to) = (at(&h, 0), at(&h, 2) + egui::vec2(20.0, 0.0));
        let name = h.get_by_label("Column headers").rect().left_center() + egui::vec2(40.0, 0.0);
        let away = to + egui::vec2(0.0, 300.0);
        for (from, to, escape) in [(from, to, true), (from, away, false), (name, to, false)] {
            move_to(&mut h, from);
            button(&mut h, from, true);
            move_to(&mut h, from + egui::vec2(20.0, 0.0));
            move_to(&mut h, to);
            if escape {
                h.key_press(egui::Key::Escape);
                h.run_steps(1);
            }
            button(&mut h, to, false);
            h.run_steps(2);
            assert_eq!(ids(&h), START);
        }
    }
}
