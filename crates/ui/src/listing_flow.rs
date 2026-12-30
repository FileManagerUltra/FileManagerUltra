//! List view of a Files pane (capability `listing-view-modes`): names only, filling each
//! column top to bottom, then the next column to the right, scrolling sideways. Cells are
//! the `.` row, the `..` row (below a root) and the entries in sort order. Only the columns
//! in view are painted, so a folder of 200 000 entries costs one screenful per frame.

use std::ops::Range;

use egui::{Key, Ui};
use fm_engine::{DirState, Session};
use fm_layout::{ListingState, PaneId, SortDir, SortKey};
use fm_vfs::VfsUri;

use crate::listing::{RowLayout, current_row, entry_row_ui, parent_row};
use crate::theme::Tokens;

/// Narrowest and widest List column, in logical px (never wider than the pane).
pub(crate) const MIN_COL_W: f32 = 120.0;
pub(crate) const MAX_COL_W: f32 = 360.0;
/// Widest List column the user can drag to (the fitted width stops at [`MAX_COL_W`]).
pub(crate) const MAX_DRAGGED_COL_W: f32 = 900.0;
/// Width of the grab area on a column's right edge.
const EDGE_GRAB_W: f32 = 6.0;
/// Names measured to find the widest (by character count first, so measuring stays cheap).
const MEASURED_NAMES: usize = 64;
/// Height of the horizontal position bar under the cells.
const BAR_H: f32 = 6.0;

/// Pure List geometry over `total` cells (unit-tested without egui).
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Flow {
    pub rows: usize,
    pub col_w: f32,
    pub total: usize,
}

impl Flow {
    /// Whole rows of `pitch` that fit `height` (at least one).
    pub fn new(total: usize, height: f32, pitch: f32, col_w: f32) -> Self {
        let rows = if pitch > 0.0 && height.is_finite() {
            ((height / pitch).floor() as usize).max(1)
        } else {
            1
        };
        Self {
            rows,
            col_w: col_w.max(1.0),
            total,
        }
    }

    pub fn columns(&self) -> usize {
        self.total.div_ceil(self.rows)
    }

    /// (column, row) of cell `i`.
    pub fn cell(&self, i: usize) -> (usize, usize) {
        (i / self.rows, i % self.rows)
    }

    pub fn content_width(&self) -> f32 {
        self.columns() as f32 * self.col_w
    }

    /// Columns that intersect `[scroll_x, scroll_x + view_w)`.
    pub fn visible_columns(&self, scroll_x: f32, view_w: f32) -> Range<usize> {
        let first = (scroll_x.max(0.0) / self.col_w).floor() as usize;
        let last = ((scroll_x.max(0.0) + view_w.max(0.0)) / self.col_w).ceil() as usize;
        first.min(self.columns())..last.min(self.columns())
    }

    /// Columns that fit the view completely (at least one).
    pub fn full_columns(&self, view_w: f32) -> usize {
        ((view_w / self.col_w).floor() as usize).max(1)
    }

    /// Furthest scroll: a whole number of columns, so the leftmost column at the end is
    /// never cut in half (blank space may follow the last column instead).
    pub fn max_scroll(&self, view_w: f32) -> f32 {
        self.snap_up((self.content_width() - view_w).max(0.0))
    }

    /// `x` rounded up to a column boundary.
    fn snap_up(&self, x: f32) -> f32 {
        (x / self.col_w).ceil() * self.col_w
    }

    /// `x` rounded to the nearest column boundary.
    pub fn snap(&self, x: f32) -> f32 {
        (x / self.col_w).round() * self.col_w
    }

    /// The smallest scroll change that shows cell `i`'s column completely.
    pub fn scroll_to_show(&self, i: usize, scroll_x: f32, view_w: f32) -> f32 {
        let (col, _) = self.cell(i);
        let left = col as f32 * self.col_w;
        let right = left + self.col_w;
        let scroll = if left < scroll_x {
            left
        } else if right > scroll_x + view_w {
            // Scroll by whole columns so the leftmost visible column starts on its edge.
            self.snap_up(right - view_w)
        } else {
            scroll_x
        };
        scroll.clamp(0.0, self.max_scroll(view_w))
    }

    /// Where a navigation key moves the cursor from cell `i`.
    pub fn target(&self, i: usize, step: Step, view_w: f32) -> usize {
        let last = self.total.saturating_sub(1);
        let page = (self.full_columns(view_w).saturating_sub(1)).max(1) * self.rows;
        match step {
            Step::Prev => i.saturating_sub(1),
            Step::Next => (i + 1).min(last),
            Step::ColumnLeft => i.saturating_sub(self.rows),
            Step::ColumnRight => (i + self.rows).min(last),
            Step::PageLeft => i.saturating_sub(page),
            Step::PageRight => (i + page).min(last),
            Step::Home => 0,
            Step::End => last,
        }
    }
}

/// A List navigation key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Prev,
    Next,
    ColumnLeft,
    ColumnRight,
    PageLeft,
    PageRight,
    Home,
    End,
}

pub(crate) fn step_of(key: Key) -> Option<Step> {
    Some(match key {
        Key::ArrowUp => Step::Prev,
        Key::ArrowDown => Step::Next,
        Key::ArrowLeft => Step::ColumnLeft,
        Key::ArrowRight => Step::ColumnRight,
        Key::PageUp => Step::PageLeft,
        Key::PageDown => Step::PageRight,
        Key::Home => Step::Home,
        Key::End => Step::End,
        _ => return None,
    })
}

/// The shared column width: widest name plus icon and padding, within bounds and the pane.
pub(crate) fn column_width(widest_name: f32, chrome: f32, pane_w: f32) -> f32 {
    (widest_name + chrome)
        .clamp(MIN_COL_W, MAX_COL_W)
        .min(pane_w.max(1.0))
}

/// Grab areas on the right edge of every visible column. Dragging one sets the width of all
/// columns (the edge follows the pointer); double-clicking fits the names again.
#[allow(clippy::too_many_arguments)]
fn drag_column_edges(
    ui: &mut Ui,
    pane: PaneId,
    location: &VfsUri,
    flow: &Flow,
    cells_rect: egui::Rect,
    scroll_x: f32,
    dragged_id: egui::Id,
    tokens: &Tokens,
) {
    if flow.rows == 0 {
        return;
    }
    for col in flow.visible_columns(scroll_x, cells_rect.width()) {
        let x = cells_rect.left() + (col + 1) as f32 * flow.col_w - scroll_x;
        if x <= cells_rect.left() || x > cells_rect.right() + EDGE_GRAB_W {
            continue;
        }
        let grab = egui::Rect::from_x_y_ranges(
            (x - EDGE_GRAB_W / 2.0)..=(x + EDGE_GRAB_W / 2.0),
            cells_rect.y_range(),
        )
        .intersect(cells_rect);
        let resp = ui
            .interact(
                grab,
                egui::Id::NULL.with(("fm-list-edge", pane, col)),
                egui::Sense::click_and_drag(),
            )
            .on_hover_text("Drag to resize all columns · double-click to fit the names");
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            ui.painter().vline(
                x,
                cells_rect.y_range(),
                egui::Stroke::new(tokens.border_width.max(1.0), tokens.border),
            );
        }
        if resp.double_clicked() {
            ui.ctx().data_mut(|d| d.remove::<(VfsUri, f32)>(dragged_id));
        } else if resp.dragged()
            && let Some(p) = resp.interact_pointer_pos()
        {
            let w = dragged_width(p.x - cells_rect.left() + scroll_x, col);
            ui.ctx()
                .data_mut(|d| d.insert_temp(dragged_id, (location.clone(), w)));
        }
    }
}

/// The shared width that puts the right edge of column `col` at `x` (from the left of the
/// first column), within bounds.
fn dragged_width(x: f32, col: usize) -> f32 {
    (x / (col + 1) as f32).clamp(MIN_COL_W, MAX_DRAGGED_COL_W)
}

/// The cell the cursor is on.
fn cursor_cell(listing: &ListingState, names: usize, specials: usize) -> usize {
    if listing.on_current {
        0
    } else if listing.on_parent {
        1
    } else {
        listing.focused_row.min(names.saturating_sub(1)) + specials
    }
}

/// Put the cursor on cell `t`. With `extend` the special cells are skipped (they are never
/// selected) and the selection grows to the first entry instead.
fn focus_cell(
    listing: &mut ListingState,
    names: &[String],
    t: usize,
    extend: bool,
    has_parent: bool,
) {
    let specials = 1 + usize::from(has_parent);
    if t < specials && !extend {
        if t == 0 {
            listing.focus_current();
        } else {
            listing.focus_parent();
        }
    } else if !names.is_empty() {
        listing.focus_absolute(names, t.saturating_sub(specials), extend);
    }
}

#[derive(Clone)]
struct WidestCache {
    location: VfsUri,
    revision: Option<u64>,
    font: egui::FontId,
    pixels_per_point: f32,
    width: f32,
}

/// Width of the widest display name in the folder, measured once per directory revision,
/// font and scale: the longest names by character count are shaped, never every entry.
fn widest_name(ui: &Ui, pane: PaneId, location: &VfsUri, state: &DirState, tokens: &Tokens) -> f32 {
    let id = egui::Id::NULL.with(("fm-list-widest", pane));
    let pixels_per_point = ui.ctx().pixels_per_point();
    if let Some(cache) = ui.ctx().data_mut(|d| d.get_temp::<WidestCache>(id))
        && cache.location == *location
        && cache.font == tokens.font()
        && cache.pixels_per_point == pixels_per_point
        && (cache.revision == state.revision() || matches!(state, DirState::Loading { .. }))
    {
        return cache.width;
    }
    let mut longest: Vec<(usize, String)> = Vec::new();
    if let DirState::Ready { entries, .. } = state {
        for entry in entries.iter() {
            let mut name = entry.display_name().to_string();
            if entry.is_dir_like() {
                name.push('/');
            }
            let chars = name.chars().count();
            if longest.len() < MEASURED_NAMES {
                longest.push((chars, name));
                if longest.len() == MEASURED_NAMES {
                    longest.sort_by_key(|(c, _)| *c);
                }
            } else if longest.first().is_some_and(|(c, _)| chars > *c) {
                longest.remove(0);
                let at = longest.partition_point(|(c, _)| *c < chars);
                longest.insert(at, (chars, name));
            }
        }
    }
    let width = longest
        .iter()
        .map(|(_, name)| {
            ui.painter()
                .layout_no_wrap(name.clone(), tokens.font(), tokens.text)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            WidestCache {
                location: location.clone(),
                revision: state.revision(),
                font: tokens.font(),
                pixels_per_point,
                width,
            },
        )
    });
    width
}

/// Render List view for one pane. Returns the uri to open, if any.
pub(crate) fn show(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
    parent: Option<&VfsUri>,
) -> Option<VfsUri> {
    let location = s.layout.state(pane).map(|p| p.location.clone())?;
    let dir_state = s.dirs.state(&location);
    let (entries, ix) = s.pane_view(pane)?;
    let has_parent = parent.is_some();
    let specials = 1 + usize::from(has_parent);
    let names: Vec<String> = ix
        .order
        .iter()
        .filter_map(|i| entries.get(*i as usize).map(|e| e.name.clone()))
        .collect();
    let total = names.len() + specials;
    if names.is_empty()
        && let Some(state) = s.layout.state_mut(pane)
        && !state.listing.on_current
        && !state.listing.on_parent
    {
        state.listing.focus_current();
    }

    let area = ui.available_rect_before_wrap();
    let (area, _) = ui.allocate_exact_size(area.size(), egui::Sense::hover());
    let cells_rect = area.with_max_y((area.max.y - BAR_H).max(area.min.y));
    let pitch = tokens.row_height;
    let chrome = 2.0 * tokens.padding + crate::listing::ICON_GUTTER + tokens.padding;
    // Fitted to the names, unless the user dragged a column edge in this folder (not saved:
    // the next folder fits its own names again).
    let dragged_id = egui::Id::NULL.with(("fm-list-dragged-width", pane));
    let dragged = ui
        .ctx()
        .data(|d| d.get_temp::<(VfsUri, f32)>(dragged_id))
        .filter(|(at, _)| *at == location)
        .map(|(_, w)| w.min(cells_rect.width().max(1.0)));
    let col_w = dragged.unwrap_or_else(|| {
        column_width(
            widest_name(ui, pane, &location, &dir_state, tokens),
            chrome,
            cells_rect.width(),
        )
    });
    let flow = Flow::new(total, cells_rect.height(), pitch, col_w);
    let view_w = cells_rect.width();

    // Keyboard, before painting so the scroll follows on the same frame.
    let mut open: Option<VfsUri> = None;
    let mut moved = false;
    let mut revealed = false;
    let mut open_key = false;
    if let Some(state) = s.layout.state_mut(pane)
        && let Some(name) = state.listing.reveal.take()
        && let Some(row) = names.iter().position(|n| *n == name)
    {
        state.listing.select_only(Some(&name), row);
        moved = true;
        revealed = true;
    }
    if let Some(state) = s.layout.state_mut(pane)
        && std::mem::take(&mut state.listing.reveal_cursor)
    {
        moved = true;
    }
    let tree_active = s.layout.state(pane).is_some_and(|p| p.tree.active);
    if pane_focused
        && !tree_active
        && !crate::dialog_style::dialog_open(ui.ctx())
        && !ui.ctx().text_edit_focused()
        && !egui::Popup::is_any_open(ui.ctx())
        && !crate::find_bar::owns_keyboard(ui.ctx())
    {
        crate::listing::esc_clears_filter(ui, s, pane);
        crate::listing::type_to_filter(ui, s, pane);
        let keys: Vec<(Key, egui::Modifiers)> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|ev| match ev {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some((*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        if let Some(state) = s.layout.state_mut(pane) {
            let listing = &mut state.listing;
            for (key, modifiers) in keys {
                if modifiers.command || modifiers.alt {
                    if key == Key::A && modifiers.command {
                        listing.select_all(&names);
                        moved = true;
                    }
                    continue;
                }
                if key == Key::Enter {
                    open_key = true;
                    continue;
                }
                let Some(step) = step_of(key) else {
                    continue;
                };
                let from = cursor_cell(listing, names.len(), specials);
                let to = flow.target(from, step, view_w);
                focus_cell(listing, &names, to, modifiers.shift, has_parent);
                moved = true;
            }
        }
    }

    let saved = s.layout.state(pane).map_or(0.0, |p| p.listing.scroll_x);
    let mut scroll_x = saved.clamp(0.0, flow.max_scroll(view_w));
    let taller = crate::row_density::changed_with_cursor(ui, pane, pitch);
    if (moved || taller)
        && let Some(state) = s.layout.state(pane)
    {
        let cell = cursor_cell(&state.listing, names.len(), specials);
        scroll_x = if revealed {
            let (col, _) = flow.cell(cell);
            flow.snap(col as f32 * flow.col_w + flow.col_w / 2.0 - view_w / 2.0)
                .clamp(0.0, flow.max_scroll(view_w))
        } else {
            flow.scroll_to_show(cell, scroll_x, view_w)
        };
    }
    // The wheel scrolls sideways: List view has nothing to scroll vertically.
    let background = ui.interact(
        area,
        ui.make_persistent_id(("listing-flow-bg", pane)),
        egui::Sense::click(),
    );
    if ui.rect_contains_pointer(area) {
        let delta = ui.input(|i| i.smooth_scroll_delta);
        if delta != egui::Vec2::ZERO {
            scroll_x = (scroll_x - delta.x - delta.y).clamp(0.0, flow.max_scroll(view_w));
            ui.input_mut(|i| i.smooth_scroll_delta = egui::Vec2::ZERO);
        }
    }
    scroll_x = position_bar(ui, pane, area, &flow, scroll_x, view_w, tokens);
    crate::context_menu::attach_folder(&background, s, pane, None);

    let on_parent = s.layout.state(pane).is_some_and(|p| p.listing.on_parent);
    let on_current = s.layout.state(pane).is_some_and(|p| p.listing.on_current);
    if open_key && on_parent {
        open = parent.cloned();
    } else if open_key && !on_current {
        let focus = s.layout.state(pane).map(|p| p.listing.focused_row);
        if let Some(name) = focus.and_then(|row| names.get(row))
            && let Some(entry) = entries.iter().find(|e| e.name == *name)
        {
            open = crate::listing::open_target(s, entry);
        }
    }

    let marks = crate::git_marks::Marks::for_folder(s, &location);
    let mut focus_parent = false;
    let mut child = ui.new_child(egui::UiBuilder::new().max_rect(cells_rect));
    child.set_clip_rect(cells_rect.intersect(ui.clip_rect()));
    let visible = flow.visible_columns(scroll_x, view_w);
    for col in visible {
        for row in 0..flow.rows {
            let i = col * flow.rows + row;
            if i >= total {
                break;
            }
            let min = egui::pos2(
                cells_rect.left() + col as f32 * flow.col_w - scroll_x,
                cells_rect.top() + row as f32 * pitch,
            );
            let rect = egui::Rect::from_min_size(min, egui::vec2(flow.col_w, tokens.row_height));
            if i == 0 {
                current_row(
                    &mut child,
                    s,
                    pane,
                    tokens,
                    rect,
                    RowLayout::List,
                    on_current && pane_focused,
                );
                continue;
            }
            if has_parent && i == 1 {
                parent_row(
                    &mut child,
                    pane,
                    tokens,
                    parent,
                    rect,
                    RowLayout::List,
                    on_parent && pane_focused,
                    &mut open,
                    &mut focus_parent,
                );
                continue;
            }
            let entry_row = i - specials;
            let Some(entry) = ix
                .order
                .get(entry_row)
                .and_then(|idx| entries.get(*idx as usize))
            else {
                continue;
            };
            if let Some(target) = entry_row_ui(
                &mut child,
                s,
                pane,
                tokens,
                pane_focused,
                entry,
                entry_row,
                rect,
                RowLayout::List,
                &marks,
            ) {
                open = Some(target);
            }
        }
    }
    let cursor = s.layout.state(pane).map_or(0, |state| {
        cursor_cell(&state.listing, names.len(), specials)
    });
    let (column, _) = flow.cell(cursor);
    let cursor_seen = flow.visible_columns(scroll_x, view_w).contains(&column);
    crate::row_density::remember(ui, pane, pitch, cursor_seen, 0.0);
    drag_column_edges(
        ui, pane, &location, &flow, cells_rect, scroll_x, dragged_id, tokens,
    );
    if let Some(state) = s.layout.state_mut(pane) {
        state.listing.scroll_x = scroll_x;
        if focus_parent {
            state.listing.focus_parent();
        }
    }
    open
}

/// The thin bar under the cells that shows (and drags) the horizontal position.
fn position_bar(
    ui: &mut Ui,
    pane: PaneId,
    area: egui::Rect,
    flow: &Flow,
    scroll_x: f32,
    view_w: f32,
    tokens: &Tokens,
) -> f32 {
    let content = flow.content_width();
    if content <= view_w || view_w <= 0.0 {
        return scroll_x;
    }
    let track = egui::Rect::from_min_max(egui::pos2(area.left(), area.bottom() - BAR_H), area.max);
    let thumb_w = (view_w / content * track.width())
        .max(24.0)
        .min(track.width());
    let travel = (track.width() - thumb_w).max(1.0);
    let max = flow.max_scroll(view_w);
    let response = ui.interact(
        track,
        ui.make_persistent_id(("listing-flow-bar", pane)),
        egui::Sense::click_and_drag(),
    );
    let mut scroll_x = scroll_x;
    if (response.dragged() || response.clicked())
        && let Some(pos) = response.interact_pointer_pos()
    {
        let t = ((pos.x - track.left() - thumb_w / 2.0) / travel).clamp(0.0, 1.0);
        scroll_x = t * max;
    }
    let left = track.left() + if max > 0.0 { scroll_x / max } else { 0.0 } * travel;
    let thumb = egui::Rect::from_min_size(
        egui::pos2(left, track.top() + 1.0),
        egui::vec2(thumb_w, BAR_H - 2.0),
    );
    let color = if response.hovered() || response.dragged() {
        tokens.text_muted
    } else {
        tokens.border
    };
    ui.painter().rect_filled(thumb, (BAR_H - 2.0) / 2.0, color);
    scroll_x
}

/// The List header: a dropdown button naming the sort key and direction; its menu sets the
/// key (choosing the current key again reverses it) and Folders first.
pub(crate) fn sort_button(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    rect: egui::Rect,
    tokens: &Tokens,
) {
    let Some(sort) = s.layout.state(pane).map(|p| p.listing.sort.clone()) else {
        return;
    };
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(egui::vec2(tokens.padding, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    // Room after the label for the direction triangle, painted as a shape (no glyph needed).
    let label = format!("Sort: {}    ", sort.key.column().label());
    let mut choice: Option<SortKey> = None;
    let mut dirs_first = None;
    let mut direction: Option<SortDir> = None;
    let response = child.menu_button(egui::RichText::new(label).color(tokens.text_muted), |ui| {
        for (key, text) in [
            (SortKey::Name, "Name"),
            (SortKey::Size, "Size"),
            (SortKey::Mtime, "Modified"),
            (SortKey::Type, "Type"),
        ] {
            if ui.radio(sort.key == key, text).clicked() {
                choice = Some(key);
                ui.close();
            }
        }
        if !matches!(
            sort.key,
            SortKey::Name | SortKey::Size | SortKey::Mtime | SortKey::Type
        ) {
            let _ = ui.radio(true, sort.key.column().label());
        }
        ui.separator();
        if ui.radio(sort.dir == SortDir::Asc, "Ascending").clicked() {
            direction = Some(SortDir::Asc);
            ui.close();
        }
        if ui.radio(sort.dir == SortDir::Desc, "Descending").clicked() {
            direction = Some(SortDir::Desc);
            ui.close();
        }
        ui.separator();
        let mut first = sort.dirs_first;
        if ui.checkbox(&mut first, "Folders first").changed() {
            dirs_first = Some(first);
        }
    });
    let button = response.response;
    let size = tokens.font_size * 0.35;
    crate::listing::paint_sort_arrow(
        ui.painter(),
        egui::pos2(
            button.rect.right() - tokens.padding - size,
            button.rect.center().y,
        ),
        size,
        sort.dir,
        tokens,
    );
    let _ = button.on_hover_text("Sort order (choose the current key again to reverse it)");
    let changed = choice.is_some() || direction.is_some() || dirs_first.is_some();
    if let Some(state) = s.layout.state_mut(pane) {
        let spec = &mut state.listing.sort;
        if let Some(key) = choice {
            spec.header_click(key);
        }
        if let Some(dir) = direction {
            spec.dir = dir;
        }
        if let Some(on) = dirs_first {
            spec.dirs_first = on;
        }
    }
    if changed {
        s.invalidate_view(pane);
        if let Some(state) = s.layout.state_mut(pane) {
            state.listing.reveal_cursor = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use fm_testkit::MemFs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[allow(clippy::expect_used)]
    fn photo_session(view: fm_layout::ListingView) -> Session {
        let mut s = Session::new().expect("session");
        let mem = MemFs::new();
        mem.mkdirs_str("/d").expect("mkdirs");
        for i in 0..80 {
            mem.put_str(&format!("/d/P{i:03}.JPG"), b"x").expect("put");
        }
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        let st = s.layout.state_mut(1).expect("pane");
        st.location = uri.clone();
        st.view = Some(view);
        s.submit_read(uri.clone()).expect("submit");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !s.dirs.state(&uri).is_ready() {
            s.poll();
            assert!(Instant::now() < deadline, "read never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        s
    }

    fn harness(s: Session) -> Harness<'static, Session> {
        let tokens = Tokens::dark();
        Harness::builder()
            .with_size(egui::vec2(700.0, 320.0))
            .build_ui_state(
                move |ui, s| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    let _ = crate::listing::show(ui, s, 1, &tokens, true);
                },
                s,
            )
    }

    fn focused(h: &Harness<'_, Session>) -> usize {
        h.state()
            .layout
            .state(1)
            .map_or(usize::MAX, |p| p.listing.focused_row)
    }

    /// Dragging the first column's edge widens every column; a new folder fits its names again.
    #[test]
    fn dragging_a_column_edge_resizes_all_columns_until_the_folder_changes() {
        use egui_kittest::kittest::Queryable;
        let mut h = harness(photo_session(fm_layout::ListingView::List));
        h.run();
        let first = h.get_by_label("P000.JPG").rect();
        let edge = egui::pos2(first.right(), first.center().y);
        let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.event(egui::Event::PointerMoved(edge));
        h.run();
        h.event(press(true, edge));
        h.run();
        let to = edge + egui::vec2(120.0, 0.0);
        h.event(egui::Event::PointerMoved(edge + egui::vec2(60.0, 0.0)));
        h.run();
        h.event(egui::Event::PointerMoved(to));
        h.run();
        h.event(press(false, to));
        h.run();
        let wider = h.get_by_label("P000.JPG").rect();
        assert!(
            (wider.width() - first.width() - 120.0).abs() < 3.0,
            "{} -> {}",
            first.width(),
            wider.width()
        );
        // Another folder: fitted again.
        let mem = MemFs::new();
        mem.mkdirs_str("/e").expect("mkdirs");
        mem.put_str("/e/P000.JPG", b"x").expect("put");
        let e = VfsUri::parse("/e").expect("uri");
        {
            let s = h.state_mut();
            s.backends.register(Arc::new(mem));
            s.layout.state_mut(1).expect("pane").location = e.clone();
            s.submit_read(e.clone()).expect("submit");
            let deadline = Instant::now() + Duration::from_secs(5);
            while !s.dirs.state(&e).is_ready() {
                s.poll();
                assert!(Instant::now() < deadline, "read never ready");
                std::thread::sleep(Duration::from_millis(5));
            }
        }
        h.run();
        let fitted = h.get_by_label("P000.JPG").rect();
        assert!(
            (fitted.width() - first.width()).abs() < 1.0,
            "fits the names again"
        );
    }

    #[test]
    fn dragging_the_details_name_edge_keeps_it_under_the_pointer() {
        use egui_kittest::kittest::Queryable;
        let mut h = harness(photo_session(fm_layout::ListingView::Details));
        h.run();
        let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        for delta in [-40.0, 70.0] {
            let edge = h.get_by_label("Name column edge").rect().center();
            h.event(egui::Event::PointerMoved(edge));
            h.run();
            h.event(press(true, edge));
            h.run();
            let to = edge + egui::vec2(delta, 0.0);
            h.event(egui::Event::PointerMoved(
                edge + egui::vec2(delta / 2.0, 0.0),
            ));
            h.run();
            h.event(egui::Event::PointerMoved(to));
            h.run();
            h.event(press(false, to));
            h.run();
            h.run();
            let now = h.get_by_label("Name column edge").rect().center();
            assert!(
                (now.x - to.x).abs() < 1.5,
                "{delta}: edge at {} not {}",
                now.x,
                to.x
            );
            assert!(
                h.state()
                    .layout
                    .state(1)
                    .is_some_and(|st| st.details_name > 0.0)
            );
        }
    }

    #[test]
    fn double_clicking_a_details_column_line_fits_the_column_left_of_it() {
        use egui_kittest::kittest::Queryable;
        let mut h = harness(photo_session(fm_layout::ListingView::Details));
        // Test frames are far apart in time: allow for that as a quick succession of clicks.
        h.ctx
            .options_mut(|o| o.input_options.max_double_click_delay = 10.0);
        h.run();
        let first = |h: &Harness<'static, Session>| {
            h.state()
                .layout
                .state(1)
                .and_then(|st| st.details.columns().first().map(|c| (c.id, c.width)))
                .expect("a column")
        };
        let label = format!("{} column edge", first(&h).0.label());
        let press = |pressed: bool, pos: egui::Pos2| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        // Drag the line after the first column to the right: that column gets a set width.
        let edge = h.get_by_label(&label).rect().center();
        let to = edge + egui::vec2(60.0, 0.0);
        h.event(egui::Event::PointerMoved(edge));
        h.run();
        h.event(press(true, edge));
        h.run();
        h.event(egui::Event::PointerMoved(edge + egui::vec2(30.0, 0.0)));
        h.run();
        h.event(egui::Event::PointerMoved(to));
        h.run();
        h.event(press(false, to));
        h.run();
        h.run();
        assert!(first(&h).1 > 0.0, "the drag set no width");
        // Double-clicking the line makes it fit its values again.
        let edge = h.get_by_label(&label).rect().center();
        h.event(egui::Event::PointerMoved(edge));
        h.run();
        for _ in 0..2 {
            h.event(press(true, edge));
            h.run();
            h.event(press(false, edge));
            h.run();
        }
        h.run();
        assert_eq!(first(&h).1, 0.0, "double-click did not fit the column");
    }

    #[cfg(unix)]
    #[test]
    fn cell_and_header_tooltips_show_at_the_pointer_not_at_the_left_end() {
        use egui_kittest::kittest::Queryable;
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join("a.txt"), "x").expect("write");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        let st = s.layout.state_mut(1).expect("pane");
        st.location = uri.clone();
        st.view = Some(fm_layout::ListingView::Details);
        s.submit_read(uri.clone()).expect("submit");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !s.dirs.state(&uri).is_ready() {
            s.poll();
            assert!(Instant::now() < deadline, "read never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut h = harness(s);
        // Wide enough that the tips need not shift left to stay on screen.
        h.set_size(egui::vec2(1600.0, 320.0));
        h.run();
        let row = h.get_by_label("a.txt").rect();
        // Walk the pointer leftwards from the row's end until the Permissions tip shows.
        let mut x = row.right() - 4.0;
        let found = loop {
            assert!(x > row.left() + 200.0, "no permissions tooltip on the row");
            let at = egui::pos2(x, row.center().y);
            h.event(egui::Event::PointerMoved(at));
            for _ in 0..3 {
                h.step();
                std::thread::sleep(Duration::from_millis(250));
            }
            h.run();
            if let Some(tip) = h.query_by_label_contains("Owner: read") {
                break (at, tip.rect());
            }
            x -= 20.0;
        };
        let (at, tip) = found;
        // Next to the pointer (egui keeps it on screen, so it may shift left), far from the
        // row's left end where a row-anchored tooltip would sit.
        assert!(
            tip.left() > row.left() + 150.0 && tip.right() >= at.x - 10.0,
            "tooltip at {} for a pointer at {} (row starts at {})",
            tip.left(),
            at.x,
            row.left()
        );

        // The header's column explanation, likewise.
        let header = h.get_by_label("Column headers").rect();
        let mut x = header.right() - 30.0;
        let (at, tip) = loop {
            assert!(x > header.left() + 200.0, "no permissions header tip");
            let at = egui::pos2(x, header.center().y);
            h.event(egui::Event::PointerMoved(at));
            for _ in 0..3 {
                h.step();
                std::thread::sleep(Duration::from_millis(250));
            }
            h.run();
            if let Some(tip) = h.query_by_label_contains("Who may do what") {
                break (at, tip.rect());
            }
            x -= 20.0;
        };
        assert!(
            tip.left() > header.left() + 150.0 && tip.right() >= at.x - 10.0,
            "header tip at {} for a pointer at {}",
            tip.left(),
            at.x
        );
    }

    #[test]
    fn list_keys_walk_rows_and_columns() {
        let mut s = photo_session(fm_layout::ListingView::List);
        if let Some(st) = s.layout.state_mut(1) {
            st.listing.select_only(Some("P000.JPG"), 0);
        }
        let mut h = harness(s);
        h.run();
        h.key_press(Key::ArrowRight);
        h.run();
        let rows = focused(&h); // entry 0 is cell 2; one column on is cell 2 + rows = entry rows
        assert!(rows > 3 && rows < 40, "rows per column: {rows}");
        h.key_press(Key::ArrowLeft);
        h.run();
        assert_eq!(focused(&h), 0);
        h.key_press(Key::ArrowDown);
        h.run();
        assert_eq!(focused(&h), 1);
        h.key_press_modifiers(egui::Modifiers::SHIFT, Key::ArrowRight);
        h.run();
        assert_eq!(focused(&h), 1 + rows);
        assert_eq!(
            h.state()
                .layout
                .state(1)
                .map(|p| p.listing.selected_count()),
            Some(rows + 1),
            "shift extends over every entry in between"
        );
        h.key_press(Key::End);
        h.run();
        assert_eq!(focused(&h), 79);
        assert!(
            h.state()
                .layout
                .state(1)
                .is_some_and(|p| p.listing.scroll_x > 0.0)
        );
        h.key_press(Key::Home);
        h.run();
        assert!(
            h.state()
                .layout
                .state(1)
                .is_some_and(|p| p.listing.on_current)
        );
    }

    #[test]
    fn header_toggle_cycles_the_modes() {
        let mut h = harness(photo_session(fm_layout::ListingView::Regular));
        h.run();
        let view = |h: &Harness<'_, Session>| h.state().layout.state(1).and_then(|p| p.view);
        h.get_by_label("View mode: Regular").click();
        h.run();
        assert_eq!(h.state().notice, None);
        assert_eq!(view(&h), Some(fm_layout::ListingView::Details));
        h.get_by_label("View mode: Details").click();
        h.run();
        assert_eq!(view(&h), Some(fm_layout::ListingView::Thumbnails));
        h.get_by_label("View mode: Thumbnails").click();
        h.run();
        assert_eq!(view(&h), Some(fm_layout::ListingView::List));
        h.get_by_label("View mode: List").click();
        h.run();
        assert_eq!(view(&h), Some(fm_layout::ListingView::Regular));
    }

    #[test]
    fn all_modes_render_in_both_palettes() {
        for view in fm_layout::ListingView::ALL {
            for tokens in [Tokens::dark(), Tokens::light()] {
                let mut h = Harness::builder()
                    .with_size(egui::vec2(500.0, 260.0))
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            let _ = crate::listing::show(ui, s, 1, &tokens, true);
                        },
                        photo_session(view),
                    );
                h.run();
            }
        }
    }

    #[test]
    fn fills_columns_top_to_bottom() {
        // 298 entries plus `.` and `..`, 28 rows: the second column starts with entry 27.
        let f = Flow::new(300, 28.0 * 20.0, 20.0, 150.0);
        assert_eq!(f.rows, 28);
        assert_eq!(f.columns(), 11);
        assert_eq!(f.cell(27), (0, 27));
        assert_eq!(f.cell(28), (1, 0));
        // Cell 28 is entry 26 (0-based), the 27th entry.
        assert_eq!(28 - 2, 26);
    }

    #[test]
    fn at_least_one_row() {
        assert_eq!(Flow::new(10, 3.0, 20.0, 150.0).rows, 1);
        assert_eq!(Flow::new(10, f32::NAN, 20.0, 150.0).rows, 1);
        assert_eq!(Flow::new(0, 100.0, 20.0, 150.0).columns(), 0);
    }

    #[test]
    fn only_visible_columns_for_200k_entries() {
        let f = Flow::new(200_002, 600.0, 20.0, 150.0);
        let range = f.visible_columns(150.0 * 1000.0 + 10.0, 800.0);
        assert_eq!(range, 1000..1006);
        assert!(range.len() * f.rows < 300);
        assert_eq!(f.visible_columns(1e12, 800.0).len(), 0);
    }

    #[test]
    fn keys_move_by_cell_column_and_page() {
        let f = Flow::new(100, 10.0 * 20.0, 20.0, 100.0); // 10 rows, 10 columns
        let w = 450.0; // 4 full columns
        assert_eq!(f.target(2, Step::ColumnRight, w), 12);
        assert_eq!(f.target(12, Step::ColumnLeft, w), 2);
        assert_eq!(
            f.target(9, Step::Next, w),
            10,
            "down wraps to the next column"
        );
        assert_eq!(f.target(10, Step::Prev, w), 9);
        assert_eq!(
            f.target(95, Step::ColumnRight, w),
            99,
            "clamped to the last entry"
        );
        assert_eq!(f.target(3, Step::ColumnLeft, w), 0);
        assert_eq!(f.target(0, Step::PageRight, w), 30, "visible columns − 1");
        assert_eq!(f.target(35, Step::PageLeft, w), 5);
        assert_eq!(f.target(50, Step::Home, w), 0);
        assert_eq!(f.target(50, Step::End, w), 99);
    }

    #[test]
    fn scrolls_just_enough() {
        let f = Flow::new(100, 200.0, 20.0, 100.0);
        // Column 5 (500..600) in a 450 px view: scroll two whole columns, not 150 px.
        assert_eq!(f.scroll_to_show(55, 0.0, 450.0), 200.0);
        assert_eq!(f.scroll_to_show(5, 300.0, 450.0), 0.0);
        assert_eq!(f.scroll_to_show(25, 200.0, 450.0), 200.0);
        // The end is a column boundary too: 600, with blank space after the last column.
        assert_eq!(f.max_scroll(450.0), 600.0);
        assert_eq!(f.max_scroll(2000.0), 0.0);
        assert_eq!(f.snap(149.0), 100.0);
    }

    #[test]
    fn a_dragged_edge_sets_the_width_of_every_column() {
        // The first column's edge at 300 px: 300 wide.
        assert_eq!(dragged_width(300.0, 0), 300.0);
        // The third column's edge at 600 px: three columns of 200.
        assert_eq!(dragged_width(600.0, 2), 200.0);
        assert_eq!(dragged_width(10.0, 0), MIN_COL_W);
        assert_eq!(dragged_width(5000.0, 0), MAX_DRAGGED_COL_W);
    }

    #[test]
    fn column_width_bounds() {
        assert_eq!(column_width(10.0, 30.0, 1000.0), MIN_COL_W);
        assert_eq!(column_width(1000.0, 30.0, 1000.0), MAX_COL_W);
        assert_eq!(column_width(1000.0, 30.0, 200.0), 200.0);
        assert_eq!(column_width(150.0, 30.0, 1000.0), 180.0);
    }

    #[test]
    fn focus_cell_handles_special_cells() {
        let names: Vec<String> = (0..5).map(|i| format!("n{i}")).collect();
        let mut l = ListingState::default();
        focus_cell(&mut l, &names, 0, false, true);
        assert!(l.on_current);
        focus_cell(&mut l, &names, 1, false, true);
        assert!(l.on_parent);
        focus_cell(&mut l, &names, 4, false, true);
        assert_eq!((l.focused_row, l.on_parent), (2, false));
        assert_eq!(cursor_cell(&l, names.len(), 2), 4);
        focus_cell(&mut l, &names, 0, true, true);
        assert_eq!(l.focused_row, 0);
        assert!(!l.on_current);
    }
}
