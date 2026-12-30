//! Details view of a Files pane (capability `listing-columns`): Name plus the pane's chosen
//! columns. Name stays pinned on the left; when the columns do not fit beside it they scroll
//! sideways (Shift+wheel or a horizontal swipe), header and rows together. The Columns button
//! or a right-click on the header opens the column chooser; drag a column's left edge to
//! resize it, double-click to fit it, and drag the header itself to move the column.

use std::time::SystemTime;

use egui::Ui;
use fm_engine::{DirState, Session};
use fm_layout::{ColumnId, DetailsColumns, PaneId, SortKey};
use fm_vfs::{Entry, EntryKind, VfsUri};

use crate::listing::{GRIP_W, format_mtime, human_size, paint_cell, paint_sort_arrow, shrink_to};
use crate::theme::Tokens;

/// Name keeps at least this much room before the columns start scrolling.
pub(crate) const MIN_NAME_W: f32 = 160.0;
/// In a wide pane Name keeps this share of the width (up to [`MAX_NAME_FLOOR`]), so wide
/// value columns scroll instead of squeezing the names.
const NAME_SHARE: f32 = 0.35;
const MAX_NAME_FLOOR: f32 = 420.0;
/// Distinct values measured per column for content fitting.
pub(crate) const MEASURED_VALUES: usize = 256;
/// Entries looked at per column for property values (the start of the folder).
pub(crate) const MEASURED_ENTRIES: usize = 5_000;
/// Widest a column fits itself to its values; longer values are cut and show in a tooltip.
const MAX_FIT_W: f32 = 360.0;
/// While property values are still arriving, widths are re-measured at most this often.
const REFIT_EVERY: std::time::Duration = std::time::Duration::from_millis(250);

/// Where everything is in one frame (shared by header and rows).
#[derive(Clone, Debug)]
pub(crate) struct Geometry {
    /// Left and right of the Name cell.
    name_left: f32,
    name_right: f32,
    /// Right end of the scrolled column area.
    right: f32,
    scroll_x: f32,
    columns: Vec<(ColumnId, f32)>,
}

impl Geometry {
    pub(crate) fn name_rect(&self, row: egui::Rect) -> egui::Rect {
        egui::Rect::from_x_y_ranges(self.name_left..=self.name_right, row.y_range())
    }

    fn area(&self, row: egui::Rect) -> egui::Rect {
        egui::Rect::from_x_y_ranges(
            self.name_right..=self.right.max(self.name_right),
            row.y_range(),
        )
    }

    /// Each column's rect in `row` (may lie outside the visible area when scrolled).
    fn cells(&self, row: egui::Rect) -> impl Iterator<Item = (ColumnId, egui::Rect)> + '_ {
        let mut x = self.name_right - self.scroll_x;
        self.columns.iter().map(move |(id, w)| {
            let rect = egui::Rect::from_x_y_ranges(x..=x + w, row.y_range());
            x += w;
            (*id, rect)
        })
    }
}

/// Pure layout of Name and the columns in `width` (unit-tested).
pub(crate) fn layout(width: f32, preferred: &[f32], name_pref: f32) -> (f32, f32) {
    let sum: f32 = preferred.iter().sum();
    // A Name width the user set replaces the automatic share as Name's floor.
    let floor = if name_pref > 0.0 {
        name_pref
    } else {
        (width * NAME_SHARE).clamp(MIN_NAME_W, MAX_NAME_FLOOR)
    };
    let name = (width - sum).max(floor.min(width)).max(0.0);
    let area = (width - name).max(0.0);
    (name, (sum - area).max(0.0))
}

/// Values that are read letter by letter line up; the rest uses the interface font, whose
/// digits are all equally wide.
fn cell_font(id: ColumnId, tokens: &Tokens) -> egui::FontId {
    match id {
        ColumnId::Permissions | ColumnId::PermissionsOctal | ColumnId::Attributes => {
            egui::FontId::monospace(tokens.font_size)
        }
        _ => tokens.font(),
    }
}

/// Text of one cell, or empty when the value is unknown.
pub(crate) fn cell_text(s: &Session, entry: &Entry, id: ColumnId) -> String {
    let principal = |name: &Option<std::sync::Arc<str>>, num: Option<u32>| {
        name.as_deref()
            .map(str::to_string)
            .or_else(|| num.map(|n| n.to_string()))
            .unwrap_or_default()
    };
    let time = |t: Option<SystemTime>| t.map(format_mtime).unwrap_or_default();
    match id {
        ColumnId::Name => entry.display_name().to_string(),
        ColumnId::Size => {
            if entry.is_dir_like() {
                "<DIR>".to_string()
            } else {
                entry.size.map(human_size).unwrap_or_default()
            }
        }
        ColumnId::Type => s.type_name(entry).into_owned(),
        ColumnId::Modified => time(entry.modified),
        ColumnId::Created => time(entry.meta.created),
        ColumnId::Accessed => time(entry.meta.accessed),
        ColumnId::Extension => {
            if entry.is_dir_like() {
                String::new()
            } else {
                fm_layout::extension_of(&entry.name)
                    .unwrap_or_default()
                    .to_string()
            }
        }
        ColumnId::LinkTarget => match &entry.kind {
            EntryKind::Symlink { target } => target.clone(),
            _ => String::new(),
        },
        ColumnId::Permissions => entry.permissions.map(permission_string).unwrap_or_default(),
        ColumnId::PermissionsOctal => entry
            .permissions
            .map(|p| format!("{:04o}", p & 0o7777))
            .unwrap_or_default(),
        // On Windows the names are read after the listing (security descriptors).
        ColumnId::Owner if entry.meta.owner.is_none() && entry.meta.uid.is_none() => {
            fm_engine::props::text(s, entry, id).unwrap_or_default()
        }
        ColumnId::Group if entry.meta.group.is_none() && entry.meta.gid.is_none() => {
            fm_engine::props::text(s, entry, id).unwrap_or_default()
        }
        ColumnId::Owner => principal(&entry.meta.owner, entry.meta.uid),
        ColumnId::Group => principal(&entry.meta.group, entry.meta.gid),
        ColumnId::Attributes => entry
            .meta
            .attributes
            .map(|bits| crate::win_attrs::letters(bits, entry.kind == EntryKind::Dir))
            .unwrap_or_default(),
        other => fm_engine::props::text(s, entry, other).unwrap_or_default(),
    }
}

/// `rwxr-xr-x`, with setuid/setgid/sticky shown as `s`/`S` and `t`/`T`.
pub(crate) fn permission_string(mode: u32) -> String {
    let bit = |m: u32, c: char| if mode & m != 0 { c } else { '-' };
    let special =
        |exec: u32, flag: u32, on: char, off: char| match (mode & exec != 0, mode & flag != 0) {
            (true, true) => on,
            (false, true) => off,
            (true, false) => 'x',
            (false, false) => '-',
        };
    [
        bit(0o400, 'r'),
        bit(0o200, 'w'),
        special(0o100, 0o4000, 's', 'S'),
        bit(0o040, 'r'),
        bit(0o020, 'w'),
        special(0o010, 0o2000, 's', 'S'),
        bit(0o004, 'r'),
        bit(0o002, 'w'),
        special(0o001, 0o1000, 't', 'T'),
    ]
    .into_iter()
    .collect()
}

#[derive(Clone)]
struct ContentCache {
    location: VfsUri,
    revision: Option<u64>,
    ids: Vec<ColumnId>,
    font: egui::FontId,
    pixels_per_point: f32,
    /// The fitted widths shared with Regular view: Type follows the file type patterns.
    regular: [f32; 3],
    /// Property generation the widths were measured at (`None`: no property columns).
    props: Option<u64>,
    measured_at: std::time::Instant,
    widths: Vec<f32>,
}

/// Content-fitted width of each chosen column, measured once per directory revision, column
/// set, font and scale. Only a bounded set of distinct values is shaped.
#[allow(clippy::too_many_arguments)]
fn content_widths(
    ui: &Ui,
    s: &Session,
    pane: PaneId,
    location: &VfsUri,
    state: &DirState,
    ids: &[ColumnId],
    regular: [f32; 3],
    tokens: &Tokens,
) -> Vec<f32> {
    let id = egui::Id::NULL.with(("fm-details-content", pane));
    let pixels_per_point = ui.ctx().pixels_per_point();
    let props = ids
        .iter()
        .any(|c| fm_engine::props::filled_later(*c))
        .then(|| s.props.generation());
    if let Some(cache) = ui.ctx().data_mut(|d| d.get_temp::<ContentCache>(id))
        && cache.location == *location
        && cache.ids == ids
        && cache.regular == regular
        && cache.font == tokens.font()
        && cache.pixels_per_point == pixels_per_point
        && (cache.revision == state.revision() || matches!(state, DirState::Loading { .. }))
    {
        if cache.props == props {
            return cache.widths;
        }
        // New values arrived: re-measure, but not on every frame of a long fill.
        let wait = REFIT_EVERY.saturating_sub(cache.measured_at.elapsed());
        if !wait.is_zero() {
            ui.ctx().request_repaint_after(wait);
            return cache.widths;
        }
    }
    let measure_in = |text: &str, font: egui::FontId| {
        ui.painter()
            .layout_no_wrap(text.into(), font, tokens.text)
            .size()
            .x
    };
    let measure = |text: &str| measure_in(text, tokens.font());
    let entries: &[Entry] = match state {
        DirState::Ready { entries, .. } => entries,
        _ => &[],
    };
    let distinct = |f: &dyn Fn(&Entry) -> Option<String>| {
        let mut seen = std::collections::BTreeSet::new();
        for e in entries {
            if seen.len() >= MEASURED_VALUES {
                break;
            }
            if let Some(v) = f(e) {
                seen.insert(v);
            }
        }
        seen.iter().map(|v| measure(v)).fold(0.0, f32::max)
    };
    let widths = ids
        .iter()
        .map(|col| {
            let header = measure(col.label()) + tokens.font_size * 0.7 + tokens.padding;
            let content = match col {
                ColumnId::Size => regular[0] - 2.0 * tokens.padding,
                ColumnId::Modified
                | ColumnId::Created
                | ColumnId::Accessed
                | ColumnId::DateTaken => regular[1] - 2.0 * tokens.padding,
                ColumnId::Type => regular[2] - 2.0 * tokens.padding,
                ColumnId::Permissions => measure_in("rwxrwxrwx", cell_font(*col, tokens)),
                ColumnId::PermissionsOctal => measure_in("0000", cell_font(*col, tokens)),
                ColumnId::Attributes => measure_in("RHSA", cell_font(*col, tokens)),
                ColumnId::Owner => distinct(&|e| {
                    e.meta
                        .owner
                        .as_deref()
                        .map(str::to_string)
                        .or(e.meta.uid.map(|u| u.to_string()))
                        .or_else(|| fm_engine::props::cached_text(s, e, ColumnId::Owner))
                }),
                ColumnId::Group => distinct(&|e| {
                    e.meta
                        .group
                        .as_deref()
                        .map(str::to_string)
                        .or(e.meta.gid.map(|u| u.to_string()))
                        .or_else(|| fm_engine::props::cached_text(s, e, ColumnId::Group))
                }),
                ColumnId::Extension => distinct(&|e| {
                    (!e.is_dir_like())
                        .then(|| fm_layout::extension_of(&e.name).map(str::to_string))
                        .flatten()
                }),
                ColumnId::LinkTarget => 200.0,
                // Read from the files: fit the values known so far (re-measured as more
                // arrive); a column with none yet is as wide as its header.
                c => {
                    let mut seen = std::collections::BTreeSet::new();
                    for e in entries.iter().take(MEASURED_ENTRIES) {
                        if seen.len() >= MEASURED_VALUES {
                            break;
                        }
                        if let Some(v) = fm_engine::props::cached_text(s, e, *c) {
                            seen.insert(v);
                        }
                    }
                    seen.iter()
                        .map(|v| measure(v))
                        .fold(0.0, f32::max)
                        .min(MAX_FIT_W)
                }
            };
            (header.max(content) + 2.0 * tokens.padding)
                .ceil()
                .clamp(fm_layout::MIN_DETAILS_WIDTH, fm_layout::MAX_DETAILS_WIDTH)
        })
        .collect::<Vec<_>>();
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            ContentCache {
                location: location.clone(),
                revision: state.revision(),
                ids: ids.to_vec(),
                regular,
                font: tokens.font(),
                pixels_per_point,
                props,
                measured_at: std::time::Instant::now(),
                widths: widths.clone(),
            },
        )
    });
    widths
}

#[derive(Clone)]
struct Drag {
    start_x: f32,
    /// Every column's width when the drag started.
    widths: Vec<f32>,
    /// Name's width when the drag started.
    name: f32,
}

/// Widths after dragging the line at the left of column `ix` by `delta`, as Regular view
/// does: the line moves width between its two sides, so Name and the total stay put and
/// the line stays under the pointer. The column it moves towards shrinks first, then the
/// ones beyond it share the rest proportionally, each down to its fitted width (`fits`)
/// before going below it to the minimum. The line after Name resizes the first column
/// (unit-tested).
fn dragged_widths(start: &[f32], fits: &[f32], ix: usize, delta: f32) -> Vec<f32> {
    let (min, max) = (fm_layout::MIN_DETAILS_WIDTH, fm_layout::MAX_DETAILS_WIDTH);
    let mut out = start.to_vec();
    let Some(left_ix) = ix.checked_sub(1) else {
        if let Some(w) = out.get_mut(ix) {
            *w = (*w - delta).clamp(min, max).round();
        }
        return out;
    };
    let floors: Vec<f32> = start
        .iter()
        .zip(fits.iter().chain(std::iter::repeat(&min)))
        .map(|(w, fit)| fit.clamp(min, w.max(min)))
        .collect();
    let minimums = vec![min; start.len()];
    // (the side that grows, the columns that give way, nearest first)
    let (grow, give): (usize, Vec<usize>) = if delta >= 0.0 {
        (left_ix, (ix..start.len()).collect())
    } else {
        (ix, (0..ix).rev().collect())
    };
    let room = max - start.get(grow).copied().unwrap_or(max);
    let wanted = delta.abs().min(room.max(0.0));
    let mut side: Vec<f32> = give.iter().filter_map(|i| start.get(*i).copied()).collect();
    let side_floors: Vec<f32> = give
        .iter()
        .filter_map(|i| floors.get(*i).copied())
        .collect();
    let before: f32 = side.iter().sum();
    let budget = before - wanted;
    // The nearest column gives first, down to its fit; the rest share what is left.
    if let (Some(first), Some(floor)) = (side.first_mut(), side_floors.first()) {
        *first = (*first - wanted).max(*floor);
    }
    shrink_to(&mut side, &side_floors, budget);
    shrink_to(&mut side, &minimums, budget);
    let taken = before - side.iter().sum::<f32>();
    for (i, w) in give.iter().zip(side) {
        if let Some(slot) = out.get_mut(*i) {
            *slot = w;
        }
    }
    if let Some(w) = out.get_mut(grow) {
        *w += taken;
    }
    out.iter_mut().for_each(|w| *w = w.round());
    out
}

/// Name's width after dragging the line after it by `delta`, and the columns' widths:
/// as in Regular view the line stays under the pointer. Moving it left narrows Name (to
/// at least 160 px) and the first column takes up the room; moving it right widens Name
/// while the columns give way, the first one first, each down to its fit, after which
/// they scroll (unit-tested).
fn dragged_name(
    width: f32,
    start_name: f32,
    start: &[f32],
    fits: &[f32],
    delta: f32,
) -> (f32, Vec<f32>) {
    let most = (width - fm_layout::MIN_DETAILS_WIDTH).max(fm_layout::MIN_DETAILS_NAME_WIDTH);
    let name = (start_name + delta)
        .clamp(
            fm_layout::MIN_DETAILS_NAME_WIDTH,
            most.min(fm_layout::MAX_DETAILS_NAME_WIDTH),
        )
        .round();
    let mut out = start.to_vec();
    let sum: f32 = start.iter().sum();
    let room = width - name;
    if room > sum {
        if let Some(first) = out.first_mut() {
            *first = (*first + room - sum)
                .min(fm_layout::MAX_DETAILS_WIDTH)
                .round();
        }
    } else if room < sum {
        let floors: Vec<f32> = start
            .iter()
            .zip(
                fits.iter()
                    .chain(std::iter::repeat(&fm_layout::MIN_DETAILS_WIDTH)),
            )
            .map(|(w, fit)| fit.clamp(fm_layout::MIN_DETAILS_WIDTH, *w))
            .collect();
        if let (Some(first), Some(floor)) = (out.first_mut(), floors.first()) {
            *first = (*first - (sum - room)).max(*floor);
        }
        shrink_to(&mut out, &floors, room);
        out.iter_mut().for_each(|w| *w = w.round());
    }
    (name, out)
}

/// The grip on the line after Name: dragging sets Name's width ([`dragged_name`]),
/// double-clicking makes it automatic again.
#[allow(clippy::too_many_arguments)]
fn name_grip(
    ui: &mut Ui,
    pane: PaneId,
    rect: egui::Rect,
    name_w: f32,
    widths: &[f32],
    fits: &[f32],
    active: &mut Option<f32>,
    new_name: &mut Option<f32>,
    new_requested: &mut Option<Vec<f32>>,
    columns: &[fm_layout::ColumnPref],
) {
    if widths.is_empty() {
        return;
    }
    let x = rect.left() + name_w;
    let grip = egui::Rect::from_center_size(
        egui::pos2(x, rect.center().y),
        egui::vec2(GRIP_W, rect.height()),
    );
    let gid = egui::Id::NULL.with(("fm-details-name-grip", pane));
    let resp = ui.interact(grip, gid, egui::Sense::click_and_drag());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Name column edge"));
    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        *active = Some(x);
    }
    if resp.double_clicked() {
        *new_name = Some(0.0);
    } else if resp.dragged()
        && let Some(pointer) = resp.interact_pointer_pos()
    {
        if resp.drag_started() {
            let start_x = pointer.x - resp.total_drag_delta().unwrap_or_default().x;
            let start = Drag {
                start_x,
                widths: widths.to_vec(),
                name: name_w,
            };
            ui.ctx().data_mut(|d| d.insert_temp(gid, start));
        }
        if let Some(drag) = ui.ctx().data_mut(|d| d.get_temp::<Drag>(gid)) {
            let (name, next) = dragged_name(
                rect.width(),
                drag.name,
                &drag.widths,
                fits,
                pointer.x - drag.start_x,
            );
            let mut requested: Vec<f32> = columns.iter().map(|c| c.width).collect();
            for ((r, new), old) in requested.iter_mut().zip(&next).zip(&drag.widths) {
                if (new - old).abs() > 0.01 {
                    *r = *new;
                }
            }
            *new_name = Some(name);
            *new_requested = Some(requested);
        }
    }
    if resp.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<Drag>(gid));
    }
}

/// Paint the Details header in `rect` and handle sorting, resizing, horizontal scrolling and
/// the column chooser. Returns the geometry the rows use this frame.
#[allow(clippy::too_many_arguments)]
pub(crate) fn header(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    location: &VfsUri,
    dir_state: &DirState,
    regular: [f32; 3],
    rect: egui::Rect,
    tokens: &Tokens,
) -> Option<Geometry> {
    let state = s.layout.state(pane)?;
    let set = state.details.clone();
    let sort = state.listing.sort.clone();
    let saved_scroll = state.listing.scroll_x;
    let mut name_pref = state.details_name;
    let ids: Vec<ColumnId> = set.columns().iter().map(|c| c.id).collect();
    let content = content_widths(ui, s, pane, location, dir_state, &ids, regular, tokens);
    let mut widths: Vec<f32> = set
        .columns()
        .iter()
        .zip(&content)
        .map(|(c, fit)| if c.width > 0.0 { c.width } else { *fit })
        .collect();

    // Clicks to sort, drags to move a column. Registered before the column lines so those lie on top: egui gives a
    // click to the topmost widget that takes clicks, and a double-click on a line must fit
    // that column rather than sort.
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("listing-details-header", pane)),
        egui::Sense::click_and_drag(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Column headers"));

    // Resizing: drag a column's left edge (the column grows to the left).
    let (name_w, _) = layout(rect.width(), &widths, name_pref);
    let mut x = rect.left() + name_w - saved_scroll;
    let mut new_requested: Option<Vec<f32>> = None;
    let mut active = None;
    let mut new_name: Option<f32> = None;
    name_grip(
        ui,
        pane,
        rect,
        name_w,
        &widths,
        &content,
        &mut active,
        &mut new_name,
        &mut new_requested,
        set.columns(),
    );
    for ix in 0..widths.len() {
        let w = widths.get(ix).copied().unwrap_or(0.0);
        let left = x;
        x += w;
        // The line at the first column's left edge is Name's own (above).
        if ix == 0 || left < rect.left() + name_w - 1.0 || left > rect.right() {
            continue;
        }
        let grip = egui::Rect::from_center_size(
            egui::pos2(left, rect.center().y),
            egui::vec2(GRIP_W, rect.height()),
        );
        let gid = egui::Id::NULL.with(("fm-details-grip", pane, ix));
        let resp = ui.interact(grip, gid, egui::Sense::click_and_drag());
        let before = ids.get(ix.saturating_sub(1)).map_or("", |id| id.label());
        resp.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{before} column edge"))
        });
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            active = Some(left);
        }
        let mut requested: Vec<f32> = set.columns().iter().map(|c| c.width).collect();
        if resp.double_clicked() {
            // As in Regular view (and file managers generally): the column left of the
            // line fits its values again.
            if let Some(r) = requested.get_mut(ix.saturating_sub(1)) {
                *r = 0.0;
            }
            new_requested = Some(requested);
        } else if resp.dragged()
            && let Some(pointer) = resp.interact_pointer_pos()
        {
            if resp.drag_started() {
                let start_x = pointer.x - resp.total_drag_delta().unwrap_or_default().x;
                let start = Drag {
                    start_x,
                    widths: widths.clone(),
                    name: name_w,
                };
                ui.ctx().data_mut(|d| d.insert_temp(gid, start));
            }
            if let Some(drag) = ui.ctx().data_mut(|d| d.get_temp::<Drag>(gid)) {
                let next = dragged_widths(&drag.widths, &content, ix, pointer.x - drag.start_x);
                // Only the column that changed becomes a fixed width.
                for ((r, new), old) in requested.iter_mut().zip(&next).zip(&drag.widths) {
                    if (new - old).abs() > 0.01 {
                        *r = *new;
                    }
                }
                new_requested = Some(requested);
            }
        }
        if resp.drag_stopped() {
            ui.ctx().data_mut(|d| d.remove::<Drag>(gid));
        }
    }
    if let Some(name) = new_name {
        name_pref = name;
    }
    if new_requested.is_some() || new_name.is_some() {
        let requested =
            new_requested.unwrap_or_else(|| set.columns().iter().map(|c| c.width).collect());
        let next = set.with_widths(&requested);
        dispatch_columns(s, pane, &next, new_name);
        for ((w, r), fit) in widths.iter_mut().zip(&requested).zip(&content) {
            *w = if *r > 0.0 { *r } else { *fit };
        }
    }

    // Horizontal scrolling over the whole listing (header and rows).
    let (name_w, max_scroll) = layout(rect.width(), &widths, name_pref);
    let listing = rect.union(ui.available_rect_before_wrap());
    let mut scroll_x = saved_scroll.clamp(0.0, max_scroll);
    if max_scroll > 0.0 && ui.rect_contains_pointer(listing) {
        let dx = ui.input(|i| i.smooth_scroll_delta.x);
        if dx != 0.0 {
            scroll_x = (scroll_x - dx).clamp(0.0, max_scroll);
            ui.input_mut(|i| i.smooth_scroll_delta.x = 0.0);
        }
    }
    // A column moved from the chooser comes into view.
    if let Some(id) = ui.data(|d| d.get_temp::<ColumnId>(reveal_key(pane)))
        && let Some(ix) = set.position(id)
    {
        ui.data_mut(|d| d.remove::<ColumnId>(reveal_key(pane)));
        let left: f32 = widths.iter().take(ix).sum();
        let right = left + widths.get(ix).copied().unwrap_or(0.0);
        let view = rect.width() - name_w;
        scroll_x = scroll_x.max(right - view).min(left).clamp(0.0, max_scroll);
    }
    if let Some(st) = s.layout.state_mut(pane) {
        st.listing.scroll_x = scroll_x;
    }
    let geo = Geometry {
        name_left: rect.left(),
        name_right: rect.left() + name_w,
        right: rect.right(),
        scroll_x,
        columns: ids.iter().copied().zip(widths.iter().copied()).collect(),
    };

    // Paint and click to sort (`response`, registered above).
    let progress = fm_engine::props::fill_progress(s, pane);
    if progress.is_some() {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let mut cells: Vec<(ColumnId, egui::Rect)> = vec![(ColumnId::Name, geo.name_rect(rect))];
    cells.extend(geo.cells(rect));
    let area = geo.area(rect);
    for (id, cell) in &cells {
        let clip = if *id == ColumnId::Name {
            cell.intersect(ui.clip_rect())
        } else {
            cell.intersect(area).intersect(ui.clip_rect())
        };
        if clip.width() < 1.0 {
            continue;
        }
        let painter = ui.painter().with_clip_rect(clip);
        let sorted = sort.key.column() == *id;
        let size = tokens.font_size * 0.35;
        let mut text_rect = cell.shrink2(egui::vec2(tokens.padding, 0.0));
        if sorted {
            text_rect.max.x -= size * 2.0 + tokens.padding;
        }
        let right = id.right_aligned();
        let available = fm_engine::props::available_at(location, *id);
        paint_cell(
            &painter,
            text_rect,
            id.label(),
            tokens.font(),
            if available {
                tokens.text_muted
            } else {
                tokens.border
            },
            right,
        );
        if sorted {
            let arrow = egui::pos2(cell.right() - tokens.padding - size, cell.center().y);
            paint_sort_arrow(&painter, arrow, size, sort.dir, tokens);
            // Values still being read for this sort: a bar along the cell's bottom edge.
            if let Some((done, total)) = progress.filter(|(_, t)| *t > 0) {
                let frac = done as f32 / total as f32;
                let h = tokens.border_width.max(2.0);
                let bar = egui::Rect::from_min_size(
                    egui::pos2(cell.left(), rect.bottom() - h),
                    egui::vec2(cell.width() * frac, h),
                );
                painter.rect_filled(bar, 0.0, tokens.accent);
            }
        }
        if *id != ColumnId::Name && cell.left() > area.left() + 1.0 {
            painter.line_segment(
                [
                    egui::pos2(cell.left(), rect.top()),
                    egui::pos2(cell.left(), rect.bottom()),
                ],
                egui::Stroke::new(tokens.border_width, tokens.border),
            );
        }
    }
    // The edge between Name and the columns, where the first column's grip is.
    if !geo.columns.is_empty() {
        let x = geo.name_right;
        ui.painter().with_clip_rect(ui.clip_rect()).line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(tokens.border_width, tokens.border),
        );
    }
    if let Some(x) = active {
        ui.painter().line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            egui::Stroke::new(tokens.border_width.max(2.0), tokens.accent),
        );
    }
    let columns = cells.get(1..).unwrap_or_default();
    let moving = crate::column_reorder::drag(ui, pane, &response, &set, columns, area, tokens);
    if let Some(next) = &moving.set {
        dispatch_columns(s, pane, next, None);
    }
    if moving.scroll != 0.0
        && let Some(st) = s.layout.state_mut(pane)
    {
        st.listing.scroll_x = (scroll_x + moving.scroll).clamp(0.0, max_scroll);
    }
    if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
        && let Some((id, _)) = cells
            .iter()
            .find(|(id, c)| c.contains(pos) && (*id == ColumnId::Name || area.contains(pos)))
    {
        let key = SortKey::of_column(*id);
        if let Some(st) = s.layout.state_mut(pane) {
            st.listing.sort.header_click(key);
        }
        s.invalidate_view(pane);
    }
    let hovered = response.hover_pos().and_then(|pos| {
        cells
            .iter()
            .find(|(_, c)| c.contains(pos))
            .map(|(id, _)| *id)
    });
    let tip = header_tip(hovered, location, sort.key.column(), progress);
    // The header spans the pane: the tip about one column shows at the pointer, under it.
    let response = if crate::column_reorder::held(ui, pane).is_some() {
        response
    } else {
        response.on_hover_text_at_pointer(tip)
    };
    if response.secondary_clicked() {
        s.dispatch_or_notice(
            "view.details.choose",
            &serde_json::json!({"pane": pane, "open": true}),
        );
    }
    Some(geo)
}

fn reveal_key(pane: PaneId) -> egui::Id {
    egui::Id::NULL.with(("fm-details-reveal", pane))
}

/// Scroll the column `id` into view in the next frame.
pub(crate) fn reveal(ui: &Ui, pane: PaneId, id: ColumnId) {
    ui.data_mut(|d| d.insert_temp(reveal_key(pane), id));
    ui.ctx().request_repaint();
}

const PERMISSIONS_HELP: &str = "Who may do what with the item, in three groups of three letters: \
the owner, the group, then everyone else.\n\
r  read: open a file, list a folder\n\
w  write: change a file, add or remove items in a folder\n\
x  execute: run a file as a program, open a folder\n\
-  not allowed\n\
s / S  in the owner's or group's x place: the program runs as that owner or group \
(setuid / setgid; S when it cannot be run)\n\
t / T  in the last place: sticky, only an item's owner may delete it from this folder";

const OCTAL_HELP: &str = "The permissions as digits: owner, group, everyone else, each the \
sum of 4 read, 2 write and 1 execute (755 = rwxr-xr-x). A leading digit adds 4 setuid, \
2 setgid and 1 sticky.";

/// A permission or attribute cell spelled out, for its tooltip.
pub(crate) fn explain_cell(entry: &Entry, id: ColumnId) -> Option<String> {
    match id {
        ColumnId::Permissions | ColumnId::PermissionsOctal => {
            entry.permissions.map(permission_words)
        }
        ColumnId::Attributes => entry
            .meta
            .attributes
            .map(|bits| crate::win_attrs::words(bits, entry.kind == EntryKind::Dir)),
        _ => None,
    }
}

/// `Owner: read, write · Group: read · Others: read`, plus any special bits.
fn permission_words(mode: u32) -> String {
    let who = |shift: u32, name: &str| {
        let bits = (mode >> shift) & 0o7;
        let words: Vec<&str> = [(4, "read"), (2, "write"), (1, "execute")]
            .into_iter()
            .filter(|(b, _)| bits & b != 0)
            .map(|(_, w)| w)
            .collect();
        let words = if words.is_empty() {
            "nothing".to_string()
        } else {
            words.join(", ")
        };
        format!("{name}: {words}")
    };
    let mut lines = vec![who(6, "Owner"), who(3, "Group"), who(0, "Others")];
    for (bit, text) in [
        (0o4000, "Runs as its owner (setuid)"),
        (0o2000, "Runs as its group (setgid)"),
        (0o1000, "Sticky: only owners may delete items here"),
    ] {
        if mode & bit != 0 {
            lines.push(text.to_string());
        }
    }
    format!(
        "{}  ({:04o})\n{}",
        permission_string(mode),
        mode & 0o7777,
        lines.join("\n")
    )
}

/// The header's tooltip for the hovered column.
fn header_tip(
    hovered: Option<ColumnId>,
    location: &VfsUri,
    sorted: ColumnId,
    progress: Option<(usize, usize)>,
) -> String {
    let base = match hovered {
        None | Some(ColumnId::Name) => "Click to sort · right-click to choose columns",
        _ => "Click to sort · drag to move · right-click to choose columns",
    };
    match hovered {
        Some(id) if !fm_engine::props::available_at(location, id) => {
            format!(
                "{} is not available on this location (local files only)",
                id.label()
            )
        }
        Some(id) if id == sorted && progress.is_some() => {
            let (done, total) = progress.unwrap_or_default();
            format!("Reading values to sort: {done} of {total}")
        }
        Some(ColumnId::Permissions) => format!("{PERMISSIONS_HELP}\n\n{base}"),
        Some(ColumnId::PermissionsOctal) => format!("{OCTAL_HELP}\n\n{base}"),
        Some(ColumnId::Attributes) => format!("{}\n\n{base}", crate::win_attrs::HELP),
        _ => base.to_string(),
    }
}

/// `name` sets the Name width too (0 = automatic); `None` leaves it.
pub(crate) fn dispatch_columns(
    s: &mut Session,
    pane: PaneId,
    set: &DetailsColumns,
    name: Option<f32>,
) {
    let columns: Vec<_> = set
        .columns()
        .iter()
        .map(|c| serde_json::json!({"id": c.id.as_str(), "width": c.width}))
        .collect();
    let mut params = serde_json::json!({"pane": pane, "columns": columns});
    if let (Some(name), Some(map)) = (name, params.as_object_mut()) {
        map.insert("name_width".into(), serde_json::json!(name));
    }
    s.dispatch_or_notice("view.details.columns", &params);
}

/// Paint the chosen columns of one row (Name is painted by the shared row code). Returns
/// `Column: value` for a cut-off cell under `pointer`, for the row's tooltip.
#[allow(clippy::too_many_arguments)]
pub(crate) fn paint_cells(
    ui: &Ui,
    s: &Session,
    entry: &Entry,
    row: egui::Rect,
    geo: &Geometry,
    selected: bool,
    pointer: Option<egui::Pos2>,
    tokens: &Tokens,
) -> Option<String> {
    let mut tip = None;
    let area = geo.area(row);
    let color = if selected {
        tokens.selection_text
    } else {
        tokens.text_muted
    };
    for (id, cell) in geo.cells(row) {
        let clip = cell.intersect(area).intersect(ui.clip_rect());
        if clip.width() < 1.0 {
            continue;
        }
        let painter = ui.painter().with_clip_rect(clip);
        let text = cell_text(s, entry, id);
        if !text.is_empty() {
            let cut = paint_cell(
                &painter,
                cell.shrink2(egui::vec2(tokens.padding, 0.0)),
                &text,
                cell_font(id, tokens),
                color,
                id.right_aligned(),
            );
            if pointer.is_some_and(|p| clip.contains(p)) {
                if let Some(words) = explain_cell(entry, id) {
                    tip = Some(format!("{}: {words}", id.label()));
                } else if cut {
                    tip = Some(format!("{}: {text}", id.label()));
                }
            }
        } else if fm_engine::props::pending(s, entry, id) {
            painter.text(
                cell.center(),
                egui::Align2::CENTER_CENTER,
                "·  ·  ·",
                tokens.font(),
                tokens.border,
            );
        }
    }
    tip
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    /// Where the line between column `ix - 1` (Name for 0) and column `ix` lies, from the
    /// header's left edge, in a header `width` wide scrolled by `scroll`.
    fn boundary_x(width: f32, widths: &[f32], ix: usize, scroll: f32) -> f32 {
        let (name, max_scroll) = layout(width, widths, 0.0);
        let before: f32 = widths.get(..ix).map_or(0.0, |w| w.iter().sum());
        name - scroll.clamp(0.0, max_scroll) + before
    }

    #[test]
    fn the_line_after_name_sets_its_width_and_stays_under_the_pointer() {
        let start = [80.0, 140.0, 100.0];
        let fits = [60.0, 120.0, 60.0];
        let name_line = |width: f32, w: &[f32], pref: f32| layout(width, w, pref).0;
        for width in [900.0, 500.0] {
            let at = name_line(width, &start, 0.0);
            for delta in [-15.0, 30.0] {
                let (name, next) = dragged_name(width, at, &start, &fits, delta);
                assert_eq!(name, at + delta);
                assert_eq!(name_line(width, &next, name), at + delta, "width {width}");
                assert!(next.iter().zip(&fits).all(|(w, f)| w >= f));
            }
        }
        // Left: the first column takes the room Name gives up.
        let (_, next) = dragged_name(900.0, 580.0, &start, &fits, -100.0);
        assert_eq!(next, vec![180.0, 140.0, 100.0]);
        // Never narrower than 160 px.
        assert_eq!(dragged_name(900.0, 580.0, &start, &fits, -5000.0).0, 160.0);
        // Right past what the columns can give: they keep their fit and scroll.
        let (name, next) = dragged_name(500.0, 200.0, &start, &fits, 250.0);
        assert_eq!(name, 450.0);
        assert_eq!(next, vec![60.0, 120.0, 60.0]);
        assert!(layout(500.0, &next, name).1 > 0.0);
    }

    #[test]
    fn a_dragged_line_moves_width_between_its_sides_like_regular_view() {
        let start = [80.0, 140.0, 200.0, 100.0];
        let fits = [60.0, 120.0, 90.0, 60.0];
        let sum = |w: &[f32]| w.iter().sum::<f32>();
        for width in [900.0, 500.0] {
            for scroll in [0.0, 50.0] {
                let at = boundary_x(width, &start, 1, scroll);
                for delta in [20.0, -15.0] {
                    let next = dragged_widths(&start, &fits, 1, delta);
                    assert_eq!(sum(&next), sum(&start), "the total stays");
                    assert_eq!(next.first(), Some(&(80.0 + delta)));
                    assert_eq!(boundary_x(width, &next, 1, scroll), at + delta);
                }
            }
        }
        // Past the neighbour's fit, the columns beyond it give way too, keeping the line on
        // the pointer; nothing goes below the minimum.
        let next = dragged_widths(&start, &fits, 1, 100.0);
        assert_eq!(next.first(), Some(&180.0));
        assert_eq!(next.get(1), Some(&120.0), "Modified stops at its fit");
        assert!(next.get(2).is_some_and(|w| *w < 200.0));
        assert_eq!(sum(&next), sum(&start));
        let next = dragged_widths(&start, &fits, 1, 10_000.0);
        assert!(next.iter().all(|w| *w >= fm_layout::MIN_DETAILS_WIDTH));
    }

    #[test]
    fn name_takes_the_rest_until_its_minimum() {
        assert_eq!(layout(800.0, &[100.0, 100.0], 0.0), (600.0, 0.0));
        let (name, scroll) = layout(400.0, &[100.0, 100.0, 100.0], 0.0);
        assert_eq!(name, MIN_NAME_W);
        assert_eq!(scroll, 300.0 - (400.0 - MIN_NAME_W));
        assert_eq!(layout(100.0, &[50.0], 0.0).0, 100.0);
        // A wide pane keeps 35 % for Name (at most 420 px); the rest scrolls.
        assert_eq!(layout(1000.0, &[900.0], 0.0), (350.0, 250.0));
        assert_eq!(layout(2400.0, &[2300.0], 0.0).0, 420.0);
        assert_eq!(layout(0.0, &[], 0.0), (0.0, 0.0));
    }

    #[test]
    fn header_tips_explain_missing_and_filling_columns() {
        let remote = VfsUri::parse("sftp://host/photos").expect("uri");
        let local = VfsUri::parse("/photos").expect("uri");
        let tip = header_tip(Some(ColumnId::CameraModel), &remote, ColumnId::Name, None);
        assert!(tip.contains("not available on this location"), "{tip}");
        let tip = header_tip(Some(ColumnId::Owner), &remote, ColumnId::Name, None);
        assert!(tip.starts_with("Click to sort"), "{tip}");
        let tip = header_tip(
            Some(ColumnId::Width),
            &local,
            ColumnId::Width,
            Some((3, 10)),
        );
        assert_eq!(tip, "Reading values to sort: 3 of 10");
    }

    #[test]
    fn permissions_and_attributes_are_spelled_out() {
        assert_eq!(
            permission_words(0o4754),
            "rwsr-xr--  (4754)\nOwner: read, write, execute\nGroup: read, execute\nOthers: read\nRuns as its owner (setuid)"
        );
        assert!(permission_words(0).contains("Others: nothing"));
        let local = VfsUri::parse("/photos").expect("uri");
        for id in [
            ColumnId::Permissions,
            ColumnId::PermissionsOctal,
            ColumnId::Attributes,
        ] {
            let tip = header_tip(Some(id), &local, ColumnId::Name, None);
            assert!(
                tip.ends_with("Click to sort · drag to move · right-click to choose columns"),
                "{tip}"
            );
            assert!(tip.len() > 100, "{tip}");
        }
    }

    #[test]
    fn permission_strings() {
        assert_eq!(permission_string(0o755), "rwxr-xr-x");
        assert_eq!(permission_string(0o644), "rw-r--r--");
        assert_eq!(permission_string(0o4755), "rwsr-xr-x");
        assert_eq!(permission_string(0o2644), "rw-r-Sr--");
        assert_eq!(permission_string(0o1777), "rwxrwxrwt");
        assert_eq!(permission_string(0), "---------");
    }

    /// Every digit takes the same room, so right-aligned times and sizes line up digit by
    /// digit; permissions line up letter by letter in any interface font.
    #[test]
    fn times_and_permissions_line_up() {
        let tokens = Tokens::dark();
        let ctx = egui::Context::default();
        crate::theme::apply_to(&ctx, &tokens);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
            let width = |text: &str, id| {
                ui.painter()
                    .layout_no_wrap(text.into(), cell_font(id, &tokens), tokens.text)
                    .size()
                    .x
            };
            for digit in '0'..='9' {
                let text = digit.to_string().repeat(10);
                let zeros = width(&"0".repeat(10), ColumnId::Modified);
                assert!(
                    (width(&text, ColumnId::Modified) - zeros).abs() < 0.5,
                    "{digit}"
                );
            }
            let id = ColumnId::Permissions;
            assert!((width("rwxrwxrwx", id) - width("---------", id)).abs() < 0.5);
            assert_eq!(cell_font(id, &tokens).family, egui::FontFamily::Monospace);
        });
        output.textures_delta.clear();
        assert!(ColumnId::Size.right_aligned() && ColumnId::Modified.right_aligned());
    }

    /// Scrolled sideways, the highlight of a selected row is one piece from Name to the
    /// last column.
    #[test]
    fn a_selected_row_is_highlighted_across_pinned_and_scrolled_columns() {
        use egui_kittest::kittest::Queryable;
        let mut h = crate::column_chooser::tests::harness(500.0);
        let pane = h.state().layout.focused();
        {
            let listing = &mut h.state_mut().layout.state_mut(pane).expect("pane").listing;
            listing.select_only(Some("f2.txt"), 2);
            listing.scroll_x = 1e6;
        }
        h.run_steps(3);
        assert!(h.state().layout.state(pane).expect("pane").listing.scroll_x > 0.0);
        let row = h.get_by_label("f2.txt").rect();
        let fill = Tokens::dark().selection_bg;
        let painted: Vec<egui::Rect> = h
            .output()
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Rect(r) if r.fill == fill => Some(r.rect.intersect(s.clip_rect)),
                _ => None,
            })
            .collect();
        let [one] = painted.as_slice() else {
            panic!("{painted:?}");
        };
        assert!(one.width() > row.width() - 5.0 && one.height() > row.height() - 3.0);
    }
}
