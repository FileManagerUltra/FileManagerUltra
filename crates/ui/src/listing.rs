//! Virtualized directory listing: one pane's sorted view over the shared
//! [`fm_engine::DirCache`], rendered with `ScrollArea::show_rows`. Sort,
//! selection and scroll live in [`fm_layout::ListingState`]; opening an
//! entry is returned for the caller to dispatch `nav.open`.

use std::time::SystemTime;

use egui::{Key, Modifiers, Ui};
use fm_engine::{DirState, Session};
use fm_layout::{PaneId, SortDir, SortKey, SortSpec};
use fm_vfs::{Entry, EntryKind, VfsUri};

use crate::theme::Tokens;

/// Keyboard/selection outcomes on the entry rows (pure, unit-testable).
#[derive(Debug, PartialEq)]
pub(crate) enum KeyOutcome {
    None,
    Move(isize, bool),
    Absolute(usize, bool),
    Page(isize, bool),
    SelectAll,
    Open,
}

pub(crate) fn key_outcome(key: Key, modifiers: Modifiers) -> KeyOutcome {
    match key {
        Key::ArrowUp => KeyOutcome::Move(-1, modifiers.shift),
        Key::ArrowDown => KeyOutcome::Move(1, modifiers.shift),
        Key::Home => KeyOutcome::Absolute(0, modifiers.shift),
        Key::End => KeyOutcome::Absolute(usize::MAX, modifiers.shift),
        Key::PageUp => KeyOutcome::Page(-1, modifiers.shift),
        Key::PageDown => KeyOutcome::Page(1, modifiers.shift),
        Key::Enter => KeyOutcome::Open,
        Key::A if modifiers.command => KeyOutcome::SelectAll,
        _ => KeyOutcome::None,
    }
}

/// Render the listing for one pane, with the column chooser while it is open. `pane_focused`
/// gates keyboard handling. Returns the uri to open (`nav.open`), if any.
pub fn show(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
) -> Option<VfsUri> {
    crate::column_chooser::escape(ui, s, pane, pane_focused);
    let chooser = crate::column_chooser::place(ui, s, pane, tokens);
    let mut area = ui.available_rect_before_wrap();
    if let Some(place) = chooser.filter(|p| p.docked) {
        area.max.x = place.rect.left();
    }
    let rows = crate::row_density::apply(tokens, crate::row_density::of(s, pane));
    // The same scope open or closed, so the rows and headers keep their ids.
    let open = ui
        .scope_builder(
            egui::UiBuilder::new().id_salt("listing").max_rect(area),
            |ui| show_listing(ui, s, pane, &rows, pane_focused),
        )
        .inner;
    if let Some(place) = chooser {
        crate::column_chooser::show(ui, s, pane, place, tokens);
    }
    open
}

fn show_listing(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
) -> Option<VfsUri> {
    let location = s.layout.state(pane).map(|p| p.location.clone())?;
    let parent = location.parent();
    let dir_state = s.dirs.state(&location);

    let mut open: Option<VfsUri> = None;
    filter_bar(ui, s, pane, tokens);
    let content = content_widths(ui, s, pane, &location, &dir_state, tokens);
    // The view button stands here only while the pane's header has no room for it.
    let own_buttons = !view_in_header(ui, pane);
    let keep = if own_buttons { TOGGLE_W } else { BAR_ROOM };
    let mut sizing = ColumnSizing {
        keep,
        content,
        requested: s.layout.state(pane)?.col_widths,
    };
    let view = fm_engine::view_mode_cmds::view_of(s, pane);
    let gallery = view == fm_layout::ListingView::Thumbnails;
    if gallery {
        ui.scope(|ui| crate::gallery::header(ui, s, pane, tokens));
    }
    let (header_rect, _) = ui.allocate_exact_size(
        // Its buttons need more than a very low row.
        egui::vec2(
            ui.available_width(),
            if gallery {
                0.0
            } else {
                tokens.row_height.max(crate::theme::MIN_TARGET)
            },
        ),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(header_rect, 0.0, tokens.panel);
    let whole = columns_rect(header_rect, keep);
    if own_buttons && !gallery {
        let toggle_rect = header_rect.with_min_x(whole.max.x);
        // Hidden at rest like the icons of the pane's header; its room stays.
        if pane_focused || crate::pane::header_in_use(ui, header_rect) {
            view_toggle(ui, s, pane, view, toggle_rect, tokens);
        }
    }
    let mut details_geo = None;
    match view {
        fm_layout::ListingView::List => {
            crate::listing_flow::sort_button(ui, s, pane, whole, tokens);
        }
        fm_layout::ListingView::Details => {
            // The chooser's arrow closes the row of headings.
            let end = if own_buttons {
                whole.right()
            } else {
                header_rect.right()
            };
            let split = (end - CHOOSER_W).max(whole.left());
            let place = header_rect.with_min_x(split).with_max_x(end);
            crate::column_chooser::button(ui, s, pane, place, tokens);
            details_geo = crate::listing_details::header(
                ui,
                s,
                pane,
                &location,
                &dir_state,
                content,
                whole.with_max_x(split),
                tokens,
            );
        }
        fm_layout::ListingView::Regular | fm_layout::ListingView::Thumbnails => {}
    }
    if view == fm_layout::ListingView::Regular
        && let Some(state) = s.layout.state(pane)
    {
        let action = header(ui, pane, &state.listing.sort, sizing, whole, tokens);
        match action {
            Some(HeaderAction::Sort(key)) => {
                if let Some(state) = s.layout.state_mut(pane) {
                    state.listing.sort.header_click(key);
                    s.invalidate_view(pane);
                }
            }
            Some(HeaderAction::Resize(widths)) => {
                s.dispatch_or_notice(
                    "view.columns.resize",
                    &serde_json::json!({"pane": pane, "widths": widths}),
                );
                sizing.requested = s.layout.state(pane)?.col_widths;
            }
            None => {}
        }
    }

    match dir_state {
        DirState::Absent | DirState::Loading { .. } => {
            match fm_engine::archive_fill::reading(s, &location) {
                Some(r) => reading_note(ui, &r, false, tokens),
                None => {
                    ui.label(tokens.muted("Loading…"));
                }
            }
        }
        DirState::Failed { message, .. }
            if fm_engine::archive_cmds::is_password_message(&message) =>
        {
            crate::archive_password::prompt(ui, s, &location, &message, tokens);
        }
        DirState::Failed { message, .. } => {
            if let Some(problem) = fm_engine::archive_cmds::problem(&location, &message) {
                crate::archive_state::show(ui, s, pane, &location, problem, &message, tokens);
                return open;
            }
            ui.colored_label(tokens.error, message);
            ui.label(tokens.muted("Ctrl+R to retry"));
        }
        DirState::Ready { .. } => {
            if s.dirs.is_filling(&location)
                && let Some(r) = fm_engine::archive_fill::reading(s, &location)
            {
                reading_note(ui, &r, true, tokens);
            }
            open = match (view, details_geo.as_ref()) {
                (fm_layout::ListingView::Thumbnails, _) => {
                    crate::gallery::show(ui, s, pane, tokens, pane_focused)
                }
                (fm_layout::ListingView::List, _) => {
                    crate::listing_flow::show(ui, s, pane, tokens, pane_focused, parent.as_ref())
                }
                (fm_layout::ListingView::Details, Some(geo)) => ready_rows(
                    ui,
                    s,
                    pane,
                    tokens,
                    pane_focused,
                    parent.as_ref(),
                    RowLayout::Details(geo),
                ),
                _ => ready_rows(
                    ui,
                    s,
                    pane,
                    tokens,
                    pane_focused,
                    parent.as_ref(),
                    RowLayout::Regular(sizing),
                ),
            };
        }
    }
    open
}

/// Whether the pane's own header shows the view button, so that the header of the listing
/// leaves it out: there is one, wherever it fits.
pub(crate) fn view_in_header(ui: &Ui, pane: PaneId) -> bool {
    ui.data(|d| d.get_temp(egui::Id::NULL.with(("fm-view-in-header", pane))))
        .unwrap_or(false)
}

pub(crate) fn set_view_in_header(ui: &Ui, pane: PaneId, on: bool) {
    ui.data_mut(|d| d.insert_temp(egui::Id::NULL.with(("fm-view-in-header", pane)), on));
}

/// The view button. Its left part shows the pane's mode and goes to the next one on
/// a click, Enter or Space; the triangle at its right opens the list of modes.
pub(crate) fn view_toggle(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    view: fm_layout::ListingView,
    rect: egui::Rect,
    tokens: &Tokens,
) {
    if rect.width() < 8.0 {
        return;
    }
    let (left, right) = rect.split_left_right_at_fraction(0.5);
    let part = |ui: &mut Ui, rect: egui::Rect, salt: &str, name: &str| {
        let id = ui.make_persistent_id((salt, pane));
        let response = ui.interact(rect, id, egui::Sense::click());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
        crate::find_bar::note_button(ui, &response);
        let lit = response.hovered() || response.has_focus();
        if lit {
            ui.painter()
                .rect_filled(rect.shrink(1.0), tokens.corner_radius, tokens.hover_bg);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.shrink(1.0),
                tokens.corner_radius,
                egui::Stroke::new(tokens.border_width.max(1.5), tokens.accent),
                egui::StrokeKind::Inside,
            );
        }
        let color = if lit { tokens.text } else { tokens.text_muted };
        (response, color)
    };
    let name = format!("View mode: {}", view.label());
    let (cycle, color) = part(ui, left, "listing-view-toggle", &name);
    paint_view_icon(ui.painter(), left.center(), view, color);
    let (menu, color) = part(ui, right, "listing-view-menu", "Choose view mode");
    let c = right.center();
    ui.painter().add(egui::Shape::convex_polygon(
        vec![
            c + egui::vec2(-4.0, -2.0),
            c + egui::vec2(4.0, -2.0),
            c + egui::vec2(0.0, 3.0),
        ],
        color,
        egui::Stroke::NONE,
    ));
    let shortcut = |s: &Session, view| {
        let id = fm_engine::view_mode_cmds::command_of(view);
        s.registry.get(id).and_then(|c| c.shortcut).unwrap_or("")
    };
    let shortcuts: Vec<String> = fm_layout::ListingView::ALL
        .into_iter()
        .filter(|v| !shortcut(s, *v).is_empty())
        .map(|v| format!("{} {}", shortcut(s, v), v.label()))
        .collect();
    let cycle = cycle.on_hover_text(format!(
        "View: {}. Click for {}\n{}",
        view.label(),
        view.next().label(),
        shortcuts.join(" · ")
    ));
    let mut picked = cycle.clicked().then_some("view.mode.cycle");
    let menu = menu.on_hover_text("Choose how this pane lists files");
    egui::Popup::menu(&menu).show(|ui| {
        for other in fm_layout::ListingView::ALL {
            let entry = egui::Button::selectable(other == view, other.label())
                .shortcut_text(shortcut(s, other));
            if ui.add(entry).clicked() {
                picked = Some(fm_engine::view_mode_cmds::command_of(other));
                ui.close();
            }
        }
        ui.separator();
        ui.menu_button("Density", |ui| crate::row_density::menu(ui, s, pane));
    });
    if let Some(id) = picked {
        s.dispatch_or_notice(id, &serde_json::json!({ "pane": pane }));
    }
}

/// A small line drawing of a view mode: List (two columns of names), Regular (rows),
/// Details (rows split into cells), Thumbnails (four tiles).
pub(crate) fn paint_view_icon(
    painter: &egui::Painter,
    c: egui::Pos2,
    view: fm_layout::ListingView,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.5, color);
    let line = |x0: f32, x1: f32, y: f32| {
        painter.line_segment([c + egui::vec2(x0, y), c + egui::vec2(x1, y)], stroke);
    };
    match view {
        fm_layout::ListingView::List => {
            for y in [-4.0, 0.0, 4.0] {
                line(-7.0, -1.5, y);
                line(1.5, 7.0, y);
            }
        }
        fm_layout::ListingView::Regular => {
            for y in [-5.0, -1.7, 1.7, 5.0] {
                line(-7.0, 7.0, y);
            }
        }
        fm_layout::ListingView::Details => {
            for y in [-4.5, 0.0, 4.5] {
                line(-7.0, -2.0, y);
                line(-0.5, 2.5, y);
                line(4.0, 7.0, y);
            }
        }
        fm_layout::ListingView::Thumbnails => {
            for (x, y) in [(-3.5, -3.5), (3.5, -3.5), (-3.5, 3.5), (3.5, 3.5)] {
                painter.rect_stroke(
                    egui::Rect::from_center_size(c + egui::vec2(x, y), egui::Vec2::splat(5.0)),
                    0.0,
                    stroke,
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
}

/// What an archive being read is doing: a percentage when the format knows one, how many
/// entries are listed when the folder is already filling, else how long it has taken.
fn reading_note(ui: &mut Ui, r: &fm_engine::archive_fill::Reading, filling: bool, tokens: &Tokens) {
    let text = match (r.percent, filling) {
        (Some(pct), _) => format!("Reading {}… {pct} %", r.name),
        (None, true) => format!(
            "Still reading {}… {} entries so far ({} s)",
            r.name, r.entries, r.secs
        ),
        (None, false) if r.secs >= 1 => format!(
            "Opening {}… {} s (large archives take a while; leave the folder to stop)",
            r.name, r.secs
        ),
        (None, false) => "Loading…".to_string(),
    };
    ui.label(tokens.muted(text));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(500));
}

/// Name takes spare space; only details compress below their content widths.
const MIN_NAME: f32 = 80.0;
/// Grab width of a column border in the header.
pub(crate) const GRIP_W: f32 = 6.0;

#[derive(Clone, Copy, Debug)]
pub(crate) struct ColumnSizing {
    /// Width kept free at the right end of the header and the rows.
    keep: f32,
    content: [f32; 3],
    requested: [f32; 3],
}

impl ColumnSizing {
    fn preferred(self) -> [f32; 3] {
        std::array::from_fn(|i| {
            let request = self.requested.get(i).copied().unwrap_or(0.0);
            let content = self
                .content
                .get(i)
                .copied()
                .unwrap_or(fm_layout::MIN_COL_WIDTH);
            if request.is_finite() && request > 0.0 {
                request.clamp(fm_layout::MIN_COL_WIDTH, fm_layout::MAX_COL_WIDTH)
            } else {
                content
            }
        })
    }

    fn fit(self, width: f32) -> [f32; 3] {
        let mut widths = self.preferred();
        let budget = (width - MIN_NAME).max(0.0);
        // Give back manually added whitespace before compressing any content.
        let content: [f32; 3] = std::array::from_fn(|i| {
            self.content
                .get(i)
                .copied()
                .unwrap_or(fm_layout::MIN_COL_WIDTH)
                .min(widths.get(i).copied().unwrap_or(0.0))
        });
        shrink_to(&mut widths, &content, budget);
        shrink_to(&mut widths, &[40.0, 80.0, 40.0], budget);
        // Retire the least useful detail gradually instead of leaving three slivers
        // of unrelated text in a narrow split.
        for column in [2, 0, 1] {
            let excess = (widths.iter().sum::<f32>() - budget).max(0.0);
            if let Some(width) = widths.get_mut(column) {
                *width = (*width - excess).max(0.0);
            }
        }
        widths
    }
}

pub(crate) fn shrink_to(widths: &mut [f32], floors: &[f32], budget: f32) {
    let sum: f32 = widths.iter().sum();
    let slack: f32 = widths
        .iter()
        .zip(floors)
        .map(|(w, floor)| (w - floor).max(0.0))
        .sum();
    if sum > budget && slack > 0.0 {
        let fraction = ((sum - budget) / slack).min(1.0);
        for (width, floor) in widths.iter_mut().zip(floors) {
            *width -= (*width - floor).max(0.0) * fraction;
        }
    }
}

#[derive(Clone)]
struct ContentWidths {
    location: VfsUri,
    revision: Option<u64>,
    /// `Session::type_generation` the Type width was measured at.
    types: u64,
    font: egui::FontId,
    padding: f32,
    pixels_per_point: f32,
    widths: [f32; 3],
}

fn content_widths(
    ui: &Ui,
    s: &Session,
    pane: PaneId,
    location: &VfsUri,
    state: &DirState,
    tokens: &Tokens,
) -> [f32; 3] {
    let id = egui::Id::NULL.with(("fm-column-content", pane));
    let pixels_per_point = ui.ctx().pixels_per_point();
    let previous = ui.ctx().data_mut(|d| d.get_temp::<ContentWidths>(id));
    if let Some(cache) = &previous
        && cache.location == *location
        && cache.types == s.type_generation()
        && cache.font == tokens.font()
        && cache.padding == tokens.padding
        && cache.pixels_per_point == pixels_per_point
        && (cache.revision == state.revision() || matches!(state, DirState::Loading { .. }))
    {
        return cache.widths;
    }
    let mut size_examples = vec!["<DIR>".to_string()];
    let mut time_examples = vec!["2000-00-00 00:00".to_string()];
    let mut types: std::collections::BTreeSet<std::borrow::Cow<'static, str>> =
        ["Dir", "File", "Link", "Other"].map(Into::into).into();
    if let DirState::Ready { entries, .. } = state {
        // Only five numeric maxima and two dates need formatting; never shape text
        // for every entry or rescan an unchanged directory while dragging.
        let mut maxima = [0u64; 5];
        let mut earliest = None;
        let mut latest = None;
        for entry in entries.iter() {
            if !entry.is_dir_like()
                && let Some(bytes) = entry.size
            {
                let mut value = bytes;
                let mut bucket = 0;
                while value >= 1024 && bucket < 4 {
                    value /= 1024;
                    bucket += 1;
                }
                if let Some(maximum) = maxima.get_mut(bucket) {
                    *maximum = (*maximum).max(bytes);
                }
            }
            if let Some(time) = entry.modified {
                earliest = Some(earliest.map_or(time, |old: SystemTime| old.min(time)));
                latest = Some(latest.map_or(time, |old: SystemTime| old.max(time)));
            }
        }
        for entry in entries
            .iter()
            .take(crate::listing_details::MEASURED_ENTRIES)
        {
            if types.len() >= crate::listing_details::MEASURED_VALUES {
                break;
            }
            types.insert(s.type_name(entry));
        }
        size_examples.extend(maxima.into_iter().map(human_size));
        time_examples.extend([earliest, latest].into_iter().flatten().map(format_mtime));
    }
    let measure = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.into(), tokens.font(), tokens.text)
            .size()
            .x
    };
    let header = |label: &str| measure(label) + tokens.font_size * 0.7 + tokens.padding;
    let widths = [
        size_examples
            .iter()
            .map(|s| measure(s))
            .fold(header("Size"), f32::max),
        time_examples
            .iter()
            .map(|s| measure(s))
            .fold(header("Modified"), f32::max),
        types
            .iter()
            .map(|t| measure(t))
            .fold(header("Type"), f32::max),
    ]
    .map(|w| {
        (w + 2.0 * tokens.padding)
            .ceil()
            .clamp(fm_layout::MIN_COL_WIDTH, fm_layout::MAX_COL_WIDTH)
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            ContentWidths {
                location: location.clone(),
                revision: state.revision(),
                types: s.type_generation(),
                font: tokens.font(),
                padding: tokens.padding,
                pixels_per_point,
                widths,
            },
        )
    });
    widths
}

/// Per-column rects for one full-width listing row. Shared by the header and
/// the entry rows so clicks, labels and separators all agree on where each
/// column starts and ends.
struct Columns {
    name: egui::Rect,
    size: egui::Rect,
    mtime: egui::Rect,
    ty: egui::Rect,
}

/// Space before every name reserved for the row icon (link arrow).
/// A row's background: an ink-wash pill inset from the edges. A selected or focused row also
/// gets a short accent spine on its left, like the vertical stroke of a seal.
pub(crate) fn paint_row_bg(
    painter: &egui::Painter,
    rect: egui::Rect,
    fill: egui::Color32,
    spine: Option<egui::Color32>,
    tokens: &Tokens,
) {
    let pill = rect.shrink2(egui::vec2(2.0, 1.0));
    painter.rect_filled(pill, tokens.corner_radius, fill);
    if let Some(color) = spine {
        let bar = egui::Rect::from_min_size(
            egui::pos2(pill.left(), pill.top() + 3.0),
            egui::vec2(3.0, (pill.height() - 6.0).max(2.0)),
        );
        painter.rect_filled(bar, 1.5, color);
    }
}

pub(crate) const ICON_GUTTER: f32 = 22.0;

/// A small bent arrow drawn with strokes, so it never depends on font glyphs.
fn paint_link_icon(painter: &egui::Painter, origin: egui::Pos2, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.0, color.gamma_multiply(0.6));
    let (x0, y0) = (origin.x + 1.0, origin.y);
    let corner = egui::pos2(x0 + 1.0, y0 - 2.5);
    let tip = egui::pos2(x0 + 8.0, y0 - 2.5);
    painter.line_segment([egui::pos2(x0 + 1.0, y0 + 3.0), corner], stroke);
    painter.line_segment([corner, tip], stroke);
    painter.line_segment([tip, egui::pos2(x0 + 5.5, y0 - 5.0)], stroke);
    painter.line_segment([tip, egui::pos2(x0 + 5.5, y0)], stroke);
}

/// The archive glyph at gutter size: the badge of an archive file (colour is never the only
/// cue, D14).
pub(crate) fn paint_archive_icon(
    painter: &egui::Painter,
    origin: egui::Pos2,
    color: egui::Color32,
) {
    crate::filetype::paint(
        painter,
        crate::filetype::Kind::Archive,
        origin + egui::vec2(7.0, 0.0),
        15.0,
        color,
    );
}

/// A small padlock: the badge of an encrypted entry inside an archive (add-archive-vfs
/// 7.6; colour is never the only cue).
pub(crate) fn paint_lock_icon(painter: &egui::Painter, origin: egui::Pos2, color: egui::Color32) {
    let stroke = egui::Stroke::new(1.0, color);
    let body = egui::Rect::from_min_size(
        egui::pos2(origin.x + 1.0, origin.y - 1.0),
        egui::vec2(8.0, 6.0),
    );
    painter.rect_filled(body, 1.0, color);
    let (l, r) = (body.left() + 2.0, body.right() - 2.0);
    let top = body.top() - 3.5;
    painter.line_segment(
        [egui::pos2(l, body.top()), egui::pos2(l, top + 1.0)],
        stroke,
    );
    painter.line_segment(
        [egui::pos2(r, body.top()), egui::pos2(r, top + 1.0)],
        stroke,
    );
    painter.line_segment([egui::pos2(l + 0.5, top), egui::pos2(r - 0.5, top)], stroke);
}

/// One continuous layout shared by header, hit-testing and entry rows.
fn columns(rect: egui::Rect, sizing: ColumnSizing) -> Columns {
    let [size_w, mtime_w, type_w] = sizing.fit(rect.width());
    let split = (rect.right() - (size_w + mtime_w + type_w)).max(rect.left());
    let mut right = rect.right();
    let mut take = |width: f32| {
        let col = egui::Rect::from_min_max(
            egui::pos2(right - width, rect.top()),
            egui::pos2(right, rect.bottom()),
        );
        right -= width;
        col
    };
    let ty = take(type_w);
    let mtime = take(mtime_w);
    let size = take(size_w);
    Columns {
        name: egui::Rect::from_min_max(rect.min, egui::pos2(split, rect.bottom())),
        size,
        mtime,
        ty,
    }
}

/// Vertical hairlines between columns (skipped when the detail columns have
/// collapsed, or when a boundary falls on the row edge).
fn column_separators(painter: &egui::Painter, cols: &Columns, rect: egui::Rect, tokens: &Tokens) {
    for x in [cols.size.left(), cols.mtime.left(), cols.ty.left()] {
        if x > rect.left() + 1.0 && x < rect.right() - 1.0 {
            painter.line_segment(
                [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
                egui::Stroke::new(tokens.border_width, tokens.border),
            );
        }
    }
}

/// Sort direction triangle, same style as the tree's disclosure triangles
/// (up = ascending, down = descending).
pub(crate) fn paint_sort_arrow(
    painter: &egui::Painter,
    c: egui::Pos2,
    size: f32,
    dir: SortDir,
    tokens: &Tokens,
) {
    let pts = match dir {
        SortDir::Asc => vec![
            c + egui::vec2(-size, size * 0.5),
            c + egui::vec2(size, size * 0.5),
            c + egui::vec2(0.0, -size * 0.7),
        ],
        SortDir::Desc => vec![
            c + egui::vec2(-size, -size * 0.5),
            c + egui::vec2(size, -size * 0.5),
            c + egui::vec2(0.0, size * 0.7),
        ],
    };
    painter.add(egui::Shape::convex_polygon(
        pts,
        tokens.text_muted,
        egui::Stroke::NONE,
    ));
}

/// What a header interaction asks for.
enum HeaderAction {
    Sort(SortKey),
    Resize([f32; 3]),
}

#[derive(Clone, Copy)]
struct ColumnDrag {
    start_x: f32,
    widths: [f32; 3],
    floors: [f32; 3],
    available: f32,
}

impl ColumnDrag {
    fn resize(self, boundary: usize, pointer_x: f32) -> [f32; 3] {
        let mut widths = self.widths;
        let Some(right) = widths.get(boundary).copied() else {
            return widths;
        };
        let delta = pointer_x - self.start_x;
        let Some(right_widths) = self.widths.get(boundary..) else {
            return widths;
        };
        let original_right: f32 = right_widths.iter().sum();
        let minimum = right_widths.len() as f32 * fm_layout::MIN_COL_WIDTH;
        let maximum = (self.available - MIN_NAME - boundary as f32 * fm_layout::MIN_COL_WIDTH)
            .min(original_right - right + fm_layout::MAX_COL_WIDTH)
            .max(minimum);
        let target = (original_right - delta).clamp(minimum, maximum);
        let minimums = [fm_layout::MIN_COL_WIDTH; 3];
        if let Some(width) = widths.get_mut(boundary) {
            *width = (right + target - original_right)
                .max(self.floors.get(boundary).copied().unwrap_or(right))
                .min(fm_layout::MAX_COL_WIDTH);
        }
        if let (Some(right), Some(floors)) =
            (widths.get_mut(boundary..), self.floors.get(boundary..))
        {
            shrink_to(right, floors, target);
            shrink_to(
                right,
                minimums.get(..right.len()).unwrap_or_default(),
                target,
            );
        }
        if boundary > 0 {
            if let (Some(left), Some(floor)) =
                (widths.get_mut(boundary - 1), self.floors.get(boundary - 1))
            {
                *left = (*left + original_right - target)
                    .max(*floor)
                    .min(fm_layout::MAX_COL_WIDTH);
            }
            if let (Some(left), Some(floors)) =
                (widths.get_mut(..boundary), self.floors.get(..boundary))
            {
                let budget = self.available - MIN_NAME - target;
                shrink_to(left, floors, budget);
                shrink_to(left, minimums.get(..left.len()).unwrap_or_default(), budget);
            }
        }
        widths.map(|w| w.clamp(fm_layout::MIN_COL_WIDTH, fm_layout::MAX_COL_WIDTH))
    }
}

fn header(
    ui: &mut Ui,
    pane: PaneId,
    sort: &SortSpec,
    mut sizing: ColumnSizing,
    rect: egui::Rect,
    tokens: &Tokens,
) -> Option<HeaderAction> {
    let available = rect.width();
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("listing-header", pane)),
        egui::Sense::click(),
    );
    let cols = columns(rect, sizing);
    let mut action = None;
    let mut active_x = None;
    for (ix, cell) in [cols.size, cols.mtime, cols.ty].into_iter().enumerate() {
        let id = egui::Id::NULL.with(("fm-col-grip", pane, ix));
        if cell.width() < fm_layout::MIN_COL_WIDTH - 0.01 {
            continue;
        }
        let grip = egui::Rect::from_center_size(
            egui::pos2(cell.left(), rect.center().y),
            egui::vec2(GRIP_W, rect.height()),
        );
        let resp = ui.interact(grip, id, egui::Sense::click_and_drag());
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
            active_x = Some(ix);
        }
        if resp.double_clicked() {
            if let Some(width) = sizing.requested.get_mut(ix) {
                *width = 0.0;
            }
            action = Some(HeaderAction::Resize(sizing.requested));
        } else if resp.dragged()
            && sizing
                .fit(available)
                .iter()
                .all(|w| *w >= fm_layout::MIN_COL_WIDTH - 0.01)
            && let Some(pointer) = resp.interact_pointer_pos()
        {
            if resp.drag_started() {
                let widths = sizing.fit(available);
                let floors = std::array::from_fn(|i| {
                    sizing
                        .content
                        .get(i)
                        .copied()
                        .unwrap_or(fm_layout::MIN_COL_WIDTH)
                        .min(widths.get(i).copied().unwrap_or(0.0))
                });
                let start_x = pointer.x - resp.total_drag_delta().unwrap_or_default().x;
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        id,
                        ColumnDrag {
                            start_x,
                            widths,
                            floors,
                            available,
                        },
                    )
                });
            }
            if let Some(drag) = ui.ctx().data_mut(|d| d.get_temp::<ColumnDrag>(id)) {
                sizing.requested = drag.resize(ix, pointer.x);
                action = Some(HeaderAction::Resize(sizing.requested));
            }
        }
        if resp.drag_stopped() {
            ui.ctx().data_mut(|d| d.remove::<ColumnDrag>(id));
        }
    }
    // Paint the updated layout now, so header and rows follow the pointer in the same frame.
    let cols = columns(rect, sizing);

    let cells = [
        (SortKey::Name, cols.name, "Name"),
        (SortKey::Size, cols.size, "Size"),
        (SortKey::Mtime, cols.mtime, "Modified"),
        (SortKey::Type, cols.ty, "Type"),
    ];
    for &(key, cell, label) in &cells {
        if cell.width() < 1.0 {
            continue;
        }
        let sorted = sort.key == key;
        let size = tokens.font_size * 0.35;
        let arrow_space = if sorted {
            size * 2.0 + tokens.padding
        } else {
            0.0
        };
        let galley =
            ui.painter()
                .layout_no_wrap(label.to_string(), tokens.font(), tokens.text_muted);
        let y = cell.center().y;
        let arrow_x = if key == SortKey::Name {
            let x = cell.left() + tokens.padding;
            (x + galley.size().x + tokens.padding + size).min(cell.right() - tokens.padding - size)
        } else {
            cell.right() - tokens.padding - size
        };
        let painter = ui.painter().with_clip_rect(cell.intersect(ui.clip_rect()));
        let mut text_rect = cell.shrink2(egui::vec2(tokens.padding, 0.0));
        text_rect.max.x -= arrow_space;
        paint_cell(
            &painter,
            text_rect,
            label,
            tokens.font(),
            tokens.text_muted,
            key != SortKey::Name,
        );
        if sorted {
            paint_sort_arrow(&painter, egui::pos2(arrow_x, y), size, sort.dir, tokens);
        }
    }
    column_separators(ui.painter(), &cols, rect, tokens);

    if let Some(ix) = active_x
        && let Some(cell) = [cols.size, cols.mtime, cols.ty].get(ix)
    {
        ui.painter().line_segment(
            [
                egui::pos2(cell.left(), rect.top()),
                egui::pos2(cell.left(), rect.bottom()),
            ],
            egui::Stroke::new(tokens.border_width.max(2.0), tokens.accent),
        );
    }
    if action.is_some() {
        return action;
    }

    if response.clicked()
        && let Some(pos) = response.interact_pointer_pos()
    {
        for &(key, cell, _) in &cells {
            if cell.width() >= 1.0 && cell.contains(pos) {
                return Some(HeaderAction::Sort(key));
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
fn ready_rows(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
    parent: Option<&VfsUri>,
    layout: RowLayout<'_>,
) -> Option<VfsUri> {
    let (entries, ix) = s.pane_view(pane)?;
    let mut open: Option<VfsUri> = None;
    // A height the pane chose is the whole distance between rows.
    if crate::row_density::of(s, pane) != fm_layout::PaneDensity::Inherit {
        ui.spacing_mut().item_spacing.y = 0.0;
    }
    // Row 0 is always `.` (the pane's own folder); `..` follows below a root.
    let has_parent = parent.is_some();
    let specials = 1 + usize::from(has_parent);
    let total = ix.order.len() + specials;
    if total == 0 {
        ui.label(tokens.muted("(empty)"));
        return None;
    }
    let names: Vec<String> = ix
        .order
        .iter()
        .filter_map(|i| entries.get(*i as usize).map(|e| e.name.clone()))
        .collect();

    // An empty directory owns no entry row: park the cursor on `.` unless the user
    // already chose a special row.
    if names.is_empty()
        && let Some(state) = s.layout.state_mut(pane)
        && !state.listing.on_current
        && !state.listing.on_parent
    {
        state.listing.focus_current();
    }

    // Keyboard once per frame, before painting (so the scroll offset can be
    // applied on the same frame without fighting the wheel).
    let saved_scroll = s
        .layout
        .state(pane)
        .map(|p| p.listing.scroll)
        .unwrap_or(0.0);
    let mut scroll_to: Option<f32> = None;
    let mut open_key = false;
    let pitch = tokens.row_height + ui.spacing().item_spacing.y;
    let page_rows = ((ui.available_height() / pitch).floor() as isize - 1).max(1);
    let tree_active = s.layout.state(pane).is_some_and(|p| p.tree.active);
    // Show in Files: select the revealed item once its folder is listed.
    let mut moved = false;
    let mut revealed = false;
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
    // A dialog such as Preferences owns the keyboard even while this pane stays focused.
    if pane_focused
        && !tree_active
        && !crate::dialog_style::dialog_open(ui.ctx())
        && !ui.ctx().text_edit_focused()
        && !egui::Popup::is_any_open(ui.ctx())
        && !crate::find_bar::owns_keyboard(ui.ctx())
    {
        esc_clears_filter(ui, s, pane);
        type_to_filter(ui, s, pane);
        let outcomes: Vec<KeyOutcome> = ui.input(|i| {
            i.events
                .iter()
                .filter_map(|ev| match ev {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } => Some(key_outcome(*key, *modifiers)),
                    _ => None,
                })
                .collect()
        });
        if !outcomes.is_empty()
            && let Some(state) = s.layout.state_mut(pane)
        {
            let listing = &mut state.listing;
            for outcome in outcomes {
                moved |= matches!(
                    outcome,
                    KeyOutcome::Move(..)
                        | KeyOutcome::Absolute(..)
                        | KeyOutcome::Page(..)
                        | KeyOutcome::SelectAll
                );
                match outcome {
                    KeyOutcome::None => {}
                    KeyOutcome::Move(delta, extend) => {
                        listing.move_focus_with_specials(&names, delta, extend, true, has_parent);
                    }
                    KeyOutcome::Page(dir, extend) => {
                        let last = names.len().saturating_sub(1) as isize;
                        let from = if listing.on_current || listing.on_parent {
                            0
                        } else {
                            listing.focused_row as isize
                        };
                        let to = (from + dir * page_rows).clamp(0, last) as usize;
                        if to == 0 && !extend && dir < 0 && has_parent {
                            listing.focus_parent();
                        } else if to == 0 && !extend && dir < 0 && names.is_empty() {
                            listing.focus_current();
                        } else {
                            listing.focus_absolute(&names, to, extend);
                        }
                    }
                    KeyOutcome::Absolute(idx, extend) => {
                        let idx = if idx == usize::MAX {
                            names.len().saturating_sub(1)
                        } else {
                            idx
                        };
                        if idx == 0 && !extend {
                            listing.focus_current();
                        } else {
                            listing.focus_absolute(&names, idx, extend);
                        }
                    }
                    KeyOutcome::SelectAll => listing.select_all(&names),
                    KeyOutcome::Open => open_key = true,
                }
            }
        }
    }
    let cursor = s.layout.state(pane).map_or(0, |state| {
        let listing = &state.listing;
        if listing.on_current {
            0
        } else if listing.on_parent {
            1 // `..` sits directly below the always-present `.`
        } else {
            listing.focused_row.min(names.len().saturating_sub(1)) + specials
        }
    });
    // Rows of another height: a cursor that was in view stays there.
    let view = ui.available_height();
    let followed = (!moved)
        .then(|| crate::row_density::follow(ui, pane, pitch, cursor, saved_scroll, view))
        .flatten();
    // Keys that do not move focus (bare Shift/Ctrl, letters) must not re-scroll.
    if moved {
        let row = cursor;
        // Scroll just enough to keep the focused row visible.
        let top = row as f32 * pitch;
        let bottom = top + tokens.row_height;
        if revealed {
            // A revealed item sits mid-list, where it stands out, not on an edge.
            scroll_to = Some((top + tokens.row_height / 2.0 - view / 2.0).max(0.0));
        } else if top < saved_scroll {
            scroll_to = Some(top);
        } else if bottom > saved_scroll + view {
            scroll_to = Some(bottom - view);
        }
    }
    let scroll_to = scroll_to.or(followed);
    let on_parent = s.layout.state(pane).is_some_and(|p| p.listing.on_parent);
    let on_current = s.layout.state(pane).is_some_and(|p| p.listing.on_current);
    if open_key && on_parent {
        open = parent.cloned();
    } else if open_key && !on_current {
        let focus = s.layout.state(pane).map(|p| p.listing.focused_row);
        let name = focus.and_then(|row| names.get(row).cloned());
        if let Some(name) = name
            && let Some(entry) = entries.iter().find(|e| e.name == name)
        {
            open = open_target(s, entry);
        }
    }

    let row_height = tokens.row_height;
    let builder = egui::ScrollArea::both()
        .id_salt(format!("fm-list-{pane}"))
        .min_scrolled_height(0.0)
        .auto_shrink([false, false]);
    // The pane state's offset is the source of truth: no ScrollArea is
    // rendered while a refresh shows "Loading…", so the stored position must
    // not depend on egui's state surviving that gap on its own.
    let place = egui::Id::NULL.with(("fm-list-top", pane));
    let builder = match scroll_to {
        Some(offset) => builder.vertical_scroll_offset(offset),
        None => crate::scrollkit::keep_top_row(
            ui,
            builder.vertical_scroll_offset(saved_scroll),
            place,
            pitch,
        ),
    };
    let mut focus_parent = false;
    let marks = match s.layout.state(pane).map(|st| st.location.clone()) {
        Some(loc) => crate::git_marks::Marks::for_folder(s, &loc),
        None => crate::git_marks::Marks::none(),
    };
    let output = builder.show_rows(ui, row_height, total, |ui, row_range| {
        for row in row_range {
            let (rect, _) = ui.allocate_exact_size(
                egui::vec2(ui.available_width(), tokens.row_height),
                egui::Sense::hover(),
            );
            if row == 0 {
                current_row(
                    ui,
                    s,
                    pane,
                    tokens,
                    rect,
                    layout,
                    on_current && pane_focused,
                );
                continue;
            }
            if has_parent && row == 1 {
                parent_row(
                    ui,
                    pane,
                    tokens,
                    parent,
                    rect,
                    layout,
                    on_parent && pane_focused,
                    &mut open,
                    &mut focus_parent,
                );
                continue;
            }
            let entry_row = row - specials;
            let Some(idx) = ix.order.get(entry_row).copied() else {
                continue;
            };
            let Some(entry) = entries.get(idx as usize) else {
                continue;
            };
            if let Some(target) = entry_row_ui(
                ui,
                s,
                pane,
                tokens,
                pane_focused,
                entry,
                entry_row,
                rect,
                layout,
                &marks,
            ) {
                open = Some(target);
            }
        }
    });
    crate::scrollkit::remember_top_row(ui, place, pitch, &output);
    let middle = (cursor as f32 + 0.5) * pitch - output.state.clamped_offset().y;
    let cursor_seen = (0.0..=output.inner_rect.height()).contains(&middle);
    let bottom = (output.content_size.y - output.inner_rect.height()).max(0.0);
    crate::row_density::remember(ui, pane, pitch, cursor_seen, bottom);
    let rows_bottom = output.inner_rect.top() + total as f32 * pitch
        - ui.spacing().item_spacing.y
        - output.state.clamped_offset().y;
    let empty = egui::Rect::from_min_max(
        egui::pos2(
            output.inner_rect.left(),
            rows_bottom.max(output.inner_rect.top()),
        ),
        output.inner_rect.max,
    );
    if empty.is_positive() {
        let response = ui.interact(
            empty,
            ui.make_persistent_id(("listing-folder-menu", pane)),
            egui::Sense::click(),
        );
        crate::context_menu::attach_folder(&response, s, pane, None);
    }
    if let Some(state) = s.layout.state_mut(pane) {
        state.listing.scroll = output.state.clamped_offset().y;
        if focus_parent {
            state.listing.focus_parent();
        }
    }
    open
}

/// The quick-filter bar above the listing, shown while the pane has a filter. Typing narrows
/// the listing (`view.filter`); Esc or the clear button removes it; Enter or Down hands the
/// keyboard back to the rows.
/// Typing in a focused listing opens the filter with the typed text (appending to an
/// open, unfocused filter) and moves the cursor into it. A leading space does not start a
/// filter, so Space keeps its listing meaning.
pub(crate) fn type_to_filter(ui: &Ui, s: &mut Session, pane: PaneId) {
    let typed = crate::quick_filter::typed(ui);
    let Some(existing) = s
        .layout
        .state(pane)
        .map(|state| state.listing.filter.clone())
    else {
        return;
    };
    if typed.is_empty() || (existing.is_none() && typed.trim().is_empty()) {
        return;
    }
    let mut text = existing.unwrap_or_default();
    text.push_str(&typed);
    s.dispatch_or_notice(
        "view.filter",
        &serde_json::json!({"text": text, "focus": true}),
    );
}

fn filter_bar(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let Some(state) = s.layout.state(pane) else {
        return;
    };
    let Some(mut text) = state.listing.filter.clone() else {
        return;
    };
    let focus = state.listing.filter_focus;
    let shown = if fm_engine::view_mode_cmds::view_of(s, pane) == fm_layout::ListingView::Thumbnails
    {
        s.gallery_view(pane).map(|v| v.files)
    } else {
        s.pane_view(pane).map(|(_, ix)| ix.order.len())
    };
    let crate::quick_filter::Outcome {
        changed,
        clear,
        back,
    } = crate::quick_filter::bar(
        ui,
        tokens,
        egui::Id::NULL.with(("fm-listing-filter", pane)),
        &mut text,
        focus,
        shown,
        &crate::quick_filter::Labels {
            hint: "part of a name, or * ? [a-z]",
            tip: "Show only matching names. Wildcards: * any text, ? one character, [a-z] a range; \
                  separate alternatives with ;",
        },
    );
    if let Some(state) = s.layout.state_mut(pane) {
        state.listing.filter_focus = false;
        if back {
            state.tree.active = false;
        }
    }
    if clear || changed || back {
        let _ = s.layout.focus_pane(pane);
    }
    if clear {
        s.dispatch_or_notice("view.filter.clear", &serde_json::Value::Null);
    } else if changed {
        s.dispatch_or_notice("view.filter", &serde_json::json!({ "text": text }));
    }
}

/// Esc in a focused listing clears its quick filter.
pub(crate) fn esc_clears_filter(ui: &Ui, s: &mut Session, pane: PaneId) {
    let has_filter = s
        .layout
        .state(pane)
        .is_some_and(|p| p.listing.filter.is_some());
    if has_filter && ui.input(|i| i.key_pressed(Key::Escape)) {
        s.dispatch_or_notice("view.filter.clear", &serde_json::Value::Null);
    }
}

/// Where an entry's name starts: the Name column after the icon gutter, shared by the
/// special rows so `.`/`..` line up with the files below them.
/// How one row (or List cell) is divided: the Name cell and, in Regular and Details, the
/// other columns.
#[derive(Clone, Copy)]
pub(crate) enum RowLayout<'a> {
    Regular(ColumnSizing),
    Details(&'a crate::listing_details::Geometry),
    /// The whole rect is the name cell.
    List,
}

/// Width kept free at the right of the header for the view button and its menu, and of Regular
/// rows, so that their last column lines up with the header.
pub(crate) const TOGGLE_W: f32 = 2.0 * crate::theme::MIN_TARGET;

/// The same without those buttons: clear of the scroll bar.
const BAR_ROOM: f32 = 12.0;

/// Width of the column chooser's button in the Details header.
const CHOOSER_W: f32 = crate::theme::MIN_TARGET;

/// The part of a full-width row that holds columns.
fn columns_rect(rect: egui::Rect, keep: f32) -> egui::Rect {
    rect.with_max_x((rect.max.x - keep).max(rect.min.x))
}

impl RowLayout<'_> {
    fn name_rect(&self, rect: egui::Rect) -> egui::Rect {
        match self {
            Self::Regular(widths) => columns(columns_rect(rect, widths.keep), *widths).name,
            Self::Details(geo) => geo.name_rect(rect),
            Self::List => rect,
        }
    }
}

fn name_origin(rect: egui::Rect, layout: RowLayout<'_>, tokens: &Tokens) -> egui::Pos2 {
    layout.name_rect(rect).left_center() + egui::vec2(tokens.padding + ICON_GUTTER, 0.0)
}

pub(crate) fn current_row(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    rect: egui::Rect,
    layout: RowLayout<'_>,
    focused: bool,
) {
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("listing-current", pane)),
        egui::Sense::click(),
    );
    if response.clicked()
        && let Some(state) = s.layout.state_mut(pane)
    {
        state.listing.focus_current();
    }
    response.clone().on_hover_text("Current folder");
    crate::context_menu::attach_folder(&response, s, pane, None);
    if focused {
        paint_row_bg(
            ui.painter(),
            rect,
            tokens.selection_bg,
            Some(tokens.accent),
            tokens,
        );
        crate::kit::cursor_outline(ui.painter(), rect, tokens);
    } else if response.hovered() {
        paint_row_bg(ui.painter(), rect, tokens.hover_bg, None, tokens);
    }
    ui.painter().text(
        name_origin(rect, layout, tokens),
        egui::Align2::LEFT_CENTER,
        ".",
        tokens.font(),
        if focused {
            tokens.selection_text
        } else {
            tokens.text
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn parent_row(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    parent: Option<&VfsUri>,
    rect: egui::Rect,
    layout: RowLayout<'_>,
    focused: bool,
    open: &mut Option<VfsUri>,
    focus_parent: &mut bool,
) {
    let response = ui.interact(
        rect,
        ui.make_persistent_id(("listing-parent", pane)),
        egui::Sense::click(),
    );
    if let Some(parent) = parent {
        crate::dnd::register_zone(ui.ctx(), rect, parent.clone(), crate::dnd::ZONE_ROW);
    }
    // Like any folder: one click selects, a double click opens.
    if response.double_clicked()
        && let Some(parent) = parent
    {
        *open = Some((*parent).clone());
    } else if response.clicked() {
        *focus_parent = true;
    }
    if focused {
        paint_row_bg(
            ui.painter(),
            rect,
            tokens.selection_bg,
            Some(tokens.accent),
            tokens,
        );
        crate::kit::cursor_outline(ui.painter(), rect, tokens);
    } else if response.hovered() {
        paint_row_bg(ui.painter(), rect, tokens.hover_bg, None, tokens);
    }
    ui.painter().text(
        name_origin(rect, layout, tokens),
        egui::Align2::LEFT_CENTER,
        "..",
        tokens.font(),
        if focused {
            tokens.selection_text
        } else {
            tokens.text
        },
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn entry_row_ui(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
    entry: &Entry,
    row: usize,
    rect: egui::Rect,
    layout: RowLayout<'_>,
    marks: &crate::git_marks::Marks,
) -> Option<VfsUri> {
    let state = s.layout.state(pane)?;
    let selected = state.listing.is_selected(&entry.name);
    let state_selected_count = state.listing.selected_count();
    let focused =
        state.listing.focused_row == row && !state.listing.on_parent && !state.listing.on_current;

    let response = ui.interact(
        rect,
        ui.make_persistent_id(("listing-entry", pane, &entry.name)),
        egui::Sense::click_and_drag(),
    );
    let usable = entry.meta.unusable.is_none();
    if response.drag_started() && usable {
        let payload = crate::dnd::payload_for(s, pane, &entry.name, &entry.uri);
        response.dnd_set_drag_payload(payload);
    }
    // A folder takes the drop into it; a writable archive file has the items added to it.
    if usable && (entry.is_dir() || (entry.is_file() && s.is_archive_drop_target(&entry.uri))) {
        crate::dnd::register_zone(ui.ctx(), rect, entry.uri.clone(), crate::dnd::ZONE_ROW);
    }

    if response.clicked() {
        let modifiers = ui.input(|i| i.modifiers);
        let names = display_names(s, pane);
        // A tree row left holding egui focus would turn the arrows into widget-focus moves
        // (moving the tree cursor) instead of listing moves.
        ui.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        if let Some(state) = s.layout.state_mut(pane) {
            state.tree.active = false;
            if modifiers.shift {
                state.listing.extend_click(&names, row);
            } else if modifiers.command {
                state.listing.toggle(&entry.name, row);
            } else if selected && state.listing.selected_count() == 1 && !response.double_clicked()
            {
                // Clicking the only selected item again lets go of it: the folder itself (`.`)
                // becomes the target.
                state.listing.focus_current();
            } else {
                state.listing.select_only(Some(&entry.name), row);
            }
        }
    }
    // Right-click acts on the row under the pointer unless it is already part of the selection.
    if response.secondary_clicked() {
        ui.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
        if let Err(err) = s.layout.focus_pane(pane) {
            s.notice = Some(err.to_string());
        }
        if let Some(state) = s.layout.state_mut(pane) {
            state.tree.active = false;
            if !selected {
                state.listing.select_only(Some(&entry.name), row);
            }
        }
    }
    let plain_click = response.clicked() && ui.input(|i| i.modifiers.is_none());
    let mut open = if response.double_clicked() || (s.prefs.single_click_open && plain_click) {
        open_target(s, entry)
    } else {
        None
    };
    if entry.meta.unusable.is_some() {
        // No context menu: every item in it would act on a path that is not this file.
        if response.secondary_clicked() {
            let _ = open_target(s, entry);
        }
    } else if s
        .layout
        .state(pane)
        .is_some_and(|st| st.location.scheme() == fm_vfs::Scheme::Servers)
    {
        crate::context_menu::attach_server(&response, s, &entry.name, &entry.uri, &mut open);
    } else {
        crate::context_menu::attach(&response, s, &entry.uri, &mut open);
    }

    // With a selection, an unselected cursor row (after a Ctrl-click deselect) only gets an
    // outline, so it does not look selected.
    let cursor_only = !selected && focused && pane_focused && state_selected_count > 0;
    let highlighted = selected || (focused && pane_focused && !cursor_only);
    let bg = if highlighted {
        Some(tokens.selection_bg)
    } else if response.hovered() {
        Some(tokens.hover_bg)
    } else {
        None
    };
    if let Some(bg) = bg {
        let spine = highlighted.then_some(tokens.accent);
        paint_row_bg(ui.painter(), rect, bg, spine, tokens);
    }
    if focused && pane_focused {
        crate::kit::cursor_outline(ui.painter(), rect, tokens);
    }
    // Norton-style cues: directories get the accent colour and a trailing slash, links the
    // muted colour and an `@`; plain files keep the primary text colour.
    let mark = marks.mark(&entry.uri);
    // Archive files and everything inside an archive carry the archive colour (D14).
    let archive_file = entry.is_file() && fm_engine::archive_cmds::is_archive_name(&entry.name);
    let in_archive = entry.uri.scheme() == fm_vfs::Scheme::Archive;
    let encrypted = in_archive && entry.is_file() && s.archives.is_encrypted(&entry.uri);
    // An opened archive with staged changes: the editing colour (unsaved, as in the
    // editor), a dot on its icon and a tooltip, so going back up never hides it.
    let unsaved = archive_file
        .then(|| s.archives.of_file(&entry.uri))
        .flatten()
        .and_then(|m| m.opened())
        .filter(|fs| fs.is_dirty())
        .map(|fs| fs.changes().len());
    if let Some(n) = unsaved {
        let noun = if n == 1 { "change" } else { "changes" };
        let _ = response.clone().on_hover_text(format!(
            "{n} unsaved {noun}: right-click › Archive to save, show or discard them"
        ));
    }
    let text_color = if selected {
        tokens.selection_text
    } else if entry.meta.unusable.is_some() {
        tokens.text_muted
    } else if unsaved.is_some() {
        tokens.editing
    } else if let Some(tint) = marks.tint_of(mark, tokens) {
        tint
    } else if archive_file || in_archive {
        tokens.archive
    } else if entry.is_dir_like() {
        tokens.accent_text
    } else if entry.is_symlink() {
        tokens.text_muted
    } else {
        tokens.text
    };
    let display_name = if let EntryKind::Symlink { target } = &entry.kind {
        let slash = if entry.link_to_dir { "/" } else { "" };
        let target = fm_vfs::escaped_name(target.as_bytes(), 300);
        if s.show_link_targets {
            format!("{}{slash} -> {target}", entry.display_name())
        } else {
            format!("{}{slash}", entry.display_name())
        }
    } else if entry.is_dir() && !entry.uri.is_drive_root() {
        format!("{}/", entry.display_name())
    } else {
        entry.display_name().to_string()
    };
    let name_rect = layout.name_rect(rect);
    let mut name_tip: Option<String> = None;
    if name_rect.width() >= 1.0 {
        let mut cell = name_rect.shrink2(egui::vec2(tokens.padding, 0.0));
        // The icon gutter shows the git mark, else the link icon.
        let git = mark.filter(|m| marks.gutter && *m != fm_engine::git::Mark::Ignored);
        if unsaved.is_some() {
            let origin = name_rect.left_center() + egui::vec2(tokens.padding, 0.0);
            let icon = if selected { text_color } else { tokens.editing };
            paint_archive_icon(ui.painter(), origin, icon);
            ui.painter()
                .circle_filled(origin + egui::vec2(10.0, -4.5), 2.5, tokens.editing);
        } else if let Some(m) = git {
            crate::git_marks::paint_gutter(ui.painter(), cell, m, entry.is_dir_like(), tokens);
        } else if entry.is_symlink() {
            let origin = name_rect.left_center() + egui::vec2(tokens.padding, 0.0);
            paint_link_icon(ui.painter(), origin, text_color);
        } else if archive_file {
            let origin = name_rect.left_center() + egui::vec2(tokens.padding, 0.0);
            paint_archive_icon(ui.painter(), origin, tokens.kind.archive);
        } else if encrypted {
            let origin = name_rect.left_center() + egui::vec2(tokens.padding, 0.0);
            paint_lock_icon(ui.painter(), origin, text_color);
        } else {
            let kind = if entry.is_dir_like() {
                crate::filetype::Kind::Folder
            } else {
                crate::filetype::kind_of_name(&entry.name)
            };
            let center = name_rect.left_center() + egui::vec2(tokens.padding + 7.0, 0.0);
            crate::filetype::paint(ui.painter(), kind, center, 15.0, tokens.kind.of(kind));
        }
        cell.min.x += ICON_GUTTER;
        let truncated = paint_cell(
            ui.painter(),
            cell,
            &display_name,
            tokens.font(),
            text_color,
            false,
        );
        // A cut name shows in full on hover (with the path below).
        if truncated {
            name_tip = Some(display_name.clone());
        }
    }
    let mut cell_tip = None;
    match layout {
        RowLayout::Regular(widths) => {
            paint_regular_details(ui, s, entry, rect, widths, archive_file, tokens);
        }
        RowLayout::Details(geo) => {
            let pointer = response.hover_pos();
            cell_tip = crate::listing_details::paint_cells(
                ui, s, entry, rect, geo, selected, pointer, tokens,
            );
        }
        RowLayout::List => {}
    }
    // Screen readers (and UI tests) find a row by its name.
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::ListItem, true, selected, &display_name)
    });
    let mut hover = fm_engine::item_cmds::display_path(&entry.uri);
    if let Some(name) = name_tip {
        hover = format!("{name}\n{hover}");
    }
    let at_cell = cell_tip.is_some();
    if let Some(cell) = cell_tip {
        hover = format!("{cell}\n{hover}");
    }
    if let Some(reason) = entry.meta.unusable {
        hover = format!(
            "{}\nCannot be opened, copied or changed here: {}.\nRename it from a terminal.",
            entry.display_name(),
            reason.explain()
        );
    }
    if let Some(m) = mark {
        hover = format!("{hover}\nGit: {}", crate::git_marks::describe(m));
    }
    // A row is as wide as the pane: a tooltip about one cell shows at the pointer, next to
    // that cell, not under the row's left end.
    if at_cell {
        response.clone().on_hover_text_at_pointer(hover);
    } else {
        response.clone().on_hover_text(hover);
    }
    open
}

/// Size, Modified and Type of a Regular row.
fn paint_regular_details(
    ui: &Ui,
    s: &Session,
    entry: &Entry,
    rect: egui::Rect,
    widths: ColumnSizing,
    archive_file: bool,
    tokens: &Tokens,
) {
    let rect = columns_rect(rect, widths.keep);
    let cols = columns(rect, widths);
    if cols.size.width() >= 1.0 {
        let size = if entry.is_dir_like() {
            "<DIR>".to_string()
        } else {
            entry.size.map(human_size).unwrap_or_default()
        };
        paint_cell(
            ui.painter(),
            cols.size.shrink2(egui::vec2(tokens.padding, 0.0)),
            &size,
            tokens.font(),
            tokens.text_muted,
            true,
        );
    }
    if cols.mtime.width() >= 1.0 {
        let mtime = entry.modified.map(format_mtime).unwrap_or_default();
        paint_cell(
            ui.painter(),
            cols.mtime.shrink2(egui::vec2(tokens.padding, 0.0)),
            &mtime,
            tokens.font(),
            tokens.text_muted,
            true,
        );
    }
    if cols.ty.width() >= 1.0 {
        // Later parts of a split archive say which part they are (design D16).
        let part = (archive_file && fm_engine::archive_cmds::is_later_part(&entry.name))
            .then(|| fm_engine::archive_cmds::part_label(&entry.name))
            .flatten();
        let label = part.map_or_else(|| s.type_name(entry), Into::into);
        paint_cell(
            ui.painter(),
            cols.ty.shrink2(egui::vec2(tokens.padding, 0.0)),
            &label,
            tokens.font(),
            tokens.text_muted,
            true,
        );
    }
    column_separators(ui.painter(), &cols, rect, tokens);
}

fn display_names(s: &mut Session, pane: PaneId) -> Vec<String> {
    let Some((entries, ix)) = s.pane_view(pane) else {
        return Vec::new();
    };
    ix.order
        .iter()
        .filter_map(|i| entries.get(*i as usize).map(|e| e.name.clone()))
        .collect()
}

/// What opening `entry` opens: its uri, or nothing (with a notice) when its name cannot be
/// used as a path here.
pub(crate) fn open_target(s: &mut Session, entry: &Entry) -> Option<VfsUri> {
    match entry.meta.unusable {
        None => Some(entry.uri.clone()),
        Some(reason) => {
            s.notice = Some(format!(
                "\u{201c}{}\u{201d} cannot be opened, copied or changed here: {}. Rename it \
                 from a terminal.",
                entry.display_name(),
                reason.explain()
            ));
            None
        }
    }
}

/// Paint one line of text into `rect`, cut with an ellipsis when too wide. Returns whether it
/// was cut.
pub(crate) fn paint_cell(
    painter: &egui::Painter,
    rect: egui::Rect,
    text: &str,
    font: egui::FontId,
    color: egui::Color32,
    right_aligned: bool,
) -> bool {
    if rect.width() < font.size {
        return !text.is_empty();
    }
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width());
    let galley = painter.layout_job(job);
    let truncated = galley.elided;
    let x = if right_aligned {
        rect.right() - galley.size().x
    } else {
        rect.left()
    };
    painter
        .with_clip_rect(rect.intersect(painter.clip_rect()))
        .galley(
            egui::pos2(x, rect.center().y - galley.size().y * 0.5),
            galley,
            color,
        );
    truncated
}

thread_local! {
    /// Size and date style, set by the app each frame from the preferences (UI thread only).
    static DISPLAY: std::cell::Cell<(fm_engine::SizeUnits, fm_engine::DateFormat)> =
        const { std::cell::Cell::new((fm_engine::SizeUnits::Binary, fm_engine::DateFormat::Iso)) };
    static TIME_ZONE: std::cell::RefCell<jiff::tz::TimeZone> =
        const { std::cell::RefCell::new(jiff::tz::TimeZone::UTC) };
}

/// Choose how sizes and dates are written everywhere in the UI.
pub fn set_display(units: fm_engine::SizeUnits, dates: fm_engine::DateFormat) {
    DISPLAY.with(|d| d.set((units, dates)));
}

/// Use the engine's already-resolved OS timezone; formatting never reads timezone files.
pub fn set_time_zone(zone: &jiff::tz::TimeZone) {
    TIME_ZONE.with(|current| current.replace(zone.clone()));
}

pub(crate) fn human_size(bytes: u64) -> String {
    let (units, _) = DISPLAY.with(std::cell::Cell::get);
    let (base, names): (f64, [&str; 5]) = match units {
        fm_engine::SizeUnits::Binary => (1024.0, ["B", "KiB", "MiB", "GiB", "TiB"]),
        fm_engine::SizeUnits::Decimal => (1000.0, ["B", "kB", "MB", "GB", "TB"]),
        fm_engine::SizeUnits::Bytes => return format!("{bytes} B"),
    };
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= base && unit < names.len() - 1 {
        value /= base;
        unit += 1;
    }
    match names.get(unit) {
        Some(name) if unit > 0 => format!("{value:.1} {name}"),
        _ => format!("{bytes} B"),
    }
}

pub(crate) fn format_mtime(t: SystemTime) -> String {
    let (_, format) = DISPLAY.with(std::cell::Cell::get);
    match jiff::Timestamp::try_from(t) {
        Ok(timestamp) => {
            let date = TIME_ZONE.with(|zone| zone.borrow().to_datetime(timestamp));
            let (y, mo, day, h, mi, sec) = (
                date.year(),
                date.month(),
                date.day(),
                date.hour(),
                date.minute(),
                date.second(),
            );
            match format {
                fm_engine::DateFormat::Iso => format!("{y:04}-{mo:02}-{day:02} {h:02}:{mi:02}"),
                fm_engine::DateFormat::IsoSeconds => {
                    format!("{y:04}-{mo:02}-{day:02} {h:02}:{mi:02}:{sec:02}")
                }
                fm_engine::DateFormat::Eu => format!("{day:02}/{mo:02}/{y:04} {h:02}:{mi:02}"),
                fm_engine::DateFormat::Us => {
                    let (h12, suffix) = match h {
                        0 => (12, "AM"),
                        1..=11 => (h, "AM"),
                        12 => (12, "PM"),
                        _ => (h - 12, "PM"),
                    };
                    format!("{mo:02}/{day:02}/{y:04} {h12}:{mi:02} {suffix}")
                }
            }
        }
        Err(err) => format!("Invalid file time: {err}"),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use fm_layout::ListingState;
    use fm_testkit::MemFs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    #[allow(clippy::expect_used)]
    fn ready_session() -> (Session, VfsUri) {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/d/sub").expect("mkdirs");
        mem.put_str("/d/big.bin", &[0u8; 2048]).expect("put");
        mem.put_str("/d/small.txt", b"s").expect("put");
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        wait_ready(&mut s, &uri);
        (s, uri)
    }

    fn wait_ready(s: &mut Session, uri: &VfsUri) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            s.poll();
            if s.dirs.state(uri).is_ready() {
                break;
            }
            assert!(Instant::now() < deadline, "read never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// Headless render: must not panic in either palette.
    #[allow(clippy::expect_used)]
    fn render_frame(tokens: &Tokens, mut f: impl FnMut(&mut Ui)) {
        let ctx = egui::Context::default();
        crate::theme::apply_to(&ctx, tokens);
        let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| f(ui));
        });
        // No renderer in tests: drop the font-atlas delta intentionally.
        output.textures_delta.clear();
    }

    /// Scrolls a view of a few hundred rows down, changes Line spacing and Density, and checks
    /// that the row at the top is the same one. `scroll` is where the pane keeps its offset.
    pub(crate) fn keeps_top_row(
        s: Session,
        mut show: impl FnMut(&mut Ui, &mut Session, &Tokens),
        scroll: impl Fn(&mut Session) -> &mut f32,
    ) {
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(500.0, 400.0))
            .build_ui_state(
                |ui, s: &mut Session| {
                    let tokens = Tokens::resolve_with(&s.prefs, true);
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    show(ui, s, &tokens);
                },
                s,
            );
        harness.run_steps(3);
        let pitch = |s: &Session| {
            let tokens = Tokens::resolve_with(&s.prefs, true);
            tokens.row_height + tokens.padding
        };
        let start = 120.0 * pitch(harness.state());
        *scroll(harness.state_mut()) = start;
        harness.run_steps(3);
        for density in [fm_engine::Density::Compact, fm_engine::Density::Normal] {
            for pct in [200, 100, 170, 130] {
                harness.state_mut().prefs.density = density;
                harness.state_mut().prefs.line_spacing_pct = pct;
                harness.run_steps(4);
                let s = harness.state_mut();
                let row = *scroll(s) / pitch(s);
                assert!((row - 120.0).abs() < 0.1, "{density:?} {pct} %: row {row}");
            }
        }
    }

    /// Capability `theming`: another line spacing leaves the file at the top there.
    #[test]
    fn another_line_spacing_keeps_the_top_file_in_place() {
        let mut s = Session::default();
        let mem = MemFs::new();
        for i in 0..300 {
            mem.put_str(&format!("/d/file{i:03}.txt"), b"s")
                .expect("put");
        }
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        wait_ready(&mut s, &uri);
        keeps_top_row(
            s,
            |ui, s, tokens| {
                show(ui, s, 1, tokens, true);
            },
            |s| &mut s.layout.state_mut(1).expect("pane").listing.scroll,
        );
    }

    #[test]
    fn key_outcome_mapping() {
        assert_eq!(
            key_outcome(Key::ArrowDown, Modifiers::NONE),
            KeyOutcome::Move(1, false)
        );
        assert_eq!(
            key_outcome(Key::ArrowUp, Modifiers::SHIFT),
            KeyOutcome::Move(-1, true)
        );
        assert_eq!(
            key_outcome(Key::End, Modifiers::NONE),
            KeyOutcome::Absolute(usize::MAX, false)
        );
        assert_eq!(
            key_outcome(Key::A, Modifiers::COMMAND),
            KeyOutcome::SelectAll
        );
        assert_eq!(
            key_outcome(Key::PageDown, Modifiers::SHIFT),
            KeyOutcome::Page(1, true)
        );
        assert_eq!(key_outcome(Key::Enter, Modifiers::NONE), KeyOutcome::Open);
        assert_eq!(key_outcome(Key::Escape, Modifiers::NONE), KeyOutcome::None);
    }

    #[test]
    fn move_focus_via_outcomes() {
        let order: Vec<String> = ["a", "b", "c"].iter().map(|s| s.to_string()).collect();
        let mut listing = ListingState::default();
        listing.select_only(Some("a"), 0);
        if let KeyOutcome::Move(d, e) = key_outcome(Key::ArrowDown, Modifiers::NONE) {
            listing.move_focus(&order, d, e);
        }
        assert_eq!(listing.focused_row, 1);
        assert!(listing.is_selected("b"));
        if let KeyOutcome::SelectAll = key_outcome(Key::A, Modifiers::COMMAND) {
            listing.select_all(&order);
        }
        assert_eq!(listing.selected_count(), 3);
        if let KeyOutcome::Absolute(row, e) = key_outcome(Key::End, Modifiers::SHIFT) {
            let idx = if row == usize::MAX {
                order.len() - 1
            } else {
                row
            };
            listing.focus_absolute(&order, idx, e);
        }
        assert_eq!(listing.focused_row, 2);
        // Shift+End extends from the anchor (row 1) → rows 1..=2.
        assert_eq!(listing.selected_count(), 2);
        assert!(listing.is_selected("c") && !listing.is_selected("a"));
    }

    #[test]
    fn columns_keep_preferred_widths_and_compress_continuously_when_narrow() {
        let rect = |w: f32| egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(w, 20.0));
        let sizing = ColumnSizing {
            content: [60.0, 150.0, 50.0],
            keep: 0.0,
            requested: [100.0, 200.0, 50.0],
        };
        let c = columns(rect(600.0), sizing);
        assert_eq!(
            (c.size.width(), c.mtime.width(), c.ty.width()),
            (100.0, 200.0, 50.0)
        );
        assert_eq!(c.name.width(), 250.0);
        let compact = columns(rect(340.0), sizing);
        assert_eq!(
            (
                compact.size.width(),
                compact.mtime.width(),
                compact.ty.width()
            ),
            (60.0, 150.0, 50.0)
        );
        let narrow = columns(rect(300.0), sizing);
        assert!(narrow.ty.width() > 0.0 && narrow.size.width() > 0.0);
        assert_eq!(narrow.name.width(), MIN_NAME);
        let tiny = columns(rect(100.0), sizing);
        assert!((tiny.name.width() - MIN_NAME).abs() < 0.01);
        let mut previous = sizing.fit(0.0);
        for width in 1..1000 {
            let fitted = sizing.fit(width as f32);
            for (now, before) in fitted.into_iter().zip(previous) {
                assert!(
                    now >= before - 0.001 && now - before <= 1.01,
                    "no column jumps at {width}"
                );
            }
            let c = columns(rect(width as f32), sizing);
            for cell in [c.name, c.size, c.mtime, c.ty] {
                assert!(cell.width() >= -0.001);
                assert!(cell.left() >= -0.001 && cell.right() <= width as f32 + 0.001);
            }
            previous = fitted;
        }
    }

    #[test]
    fn dragging_inner_dividers_trades_adjacent_space_without_moving_name() {
        let drag = ColumnDrag {
            start_x: 300.0,
            widths: [100.0, 200.0, 60.0],
            floors: [60.0, 150.0, 60.0],
            available: 600.0,
        };
        assert_eq!(drag.resize(1, 320.0), [120.0, 180.0, 60.0]);
        assert_eq!(drag.resize(1, 290.0), [90.0, 210.0, 60.0]);
        assert_eq!(drag.resize(1, 1000.0), [280.0, 40.0, 40.0]);
        assert_eq!(drag.resize(1, -1000.0), [60.0, 400.0, 60.0]);
        assert_eq!(drag.resize(0, 330.0), [70.0, 200.0, 60.0]);
        assert_eq!(drag.resize(0, -1000.0), [260.0, 200.0, 60.0]);
        // Absolute pointer positions, not accumulated frame deltas: reverse after hitting a limit.
        assert_eq!(drag.resize(1, 305.0), [105.0, 195.0, 60.0]);
    }

    #[test]
    fn content_fitted_dividers_are_not_locked_when_neighbors_have_no_whitespace() {
        let sizing = ColumnSizing {
            content: [80.0, 160.0, 60.0],
            keep: 0.0,
            requested: [0.0; 3],
        };
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(600.0, 20.0));
        let before = columns(rect, sizing);
        for (boundary, cell) in [before.size, before.mtime, before.ty]
            .into_iter()
            .enumerate()
        {
            let drag = ColumnDrag {
                start_x: cell.left(),
                widths: sizing.fit(rect.width()),
                floors: sizing.content,
                available: rect.width(),
            };
            for delta in [-15.0, -10.0, 10.0, 15.0] {
                let requested = drag.resize(boundary, cell.left() + delta);
                let after = columns(
                    rect,
                    ColumnSizing {
                        requested,
                        ..sizing
                    },
                );
                let edge = [after.size, after.mtime, after.ty]
                    .get(boundary)
                    .expect("column")
                    .left();
                assert!(
                    (edge - cell.left() - delta).abs() < 0.01,
                    "boundary {boundary} must move by {delta}"
                );
            }
        }
    }

    #[test]
    fn type_width_fits_the_types_shown_and_follows_the_patterns() {
        let mut s = Session::default();
        for spec in fm_engine::commands::specs() {
            s.registry.register(spec).expect("register");
        }
        let tokens = Tokens::dark();
        let location = VfsUri::parse("/types").expect("uri");
        let entry = Entry::new(location.join("a.wwwwwwwwww").expect("uri"), EntryKind::File);
        assert_eq!(s.type_name(&entry), "WWWWWWWWWW");
        let state = DirState::Ready {
            revision: 1,
            entries: vec![entry.clone()].into(),
        };
        // One egui context for both frames: the second must not reuse the first width.
        let ctx = egui::Context::default();
        let width = |s: &Session| {
            let mut out = 0.0;
            let mut output = ctx.run_ui(egui::RawInput::default(), |ui| {
                out = content_widths(ui, s, 1, &location, &state, &tokens)[2];
            });
            output.textures_delta.clear();
            out
        };
        let before = width(&s);
        let mut groups = s.prefs.content_filters.0.clone();
        for group in &mut groups {
            if group.kind == fm_engine::content_types::ContentType::Text {
                group.patterns.push("*.wwwwwwwwww".into());
            }
        }
        s.dispatch(
            "prefs.content.filters",
            &serde_json::json!({ "groups": groups }),
        )
        .expect("patterns");
        s.poll();
        assert_eq!(s.type_name(&entry), "Text");
        assert!(width(&s) < before, "refitted without a new read");
    }

    #[test]
    fn details_fit_content_not_long_names_and_follow_font_changes() {
        let s = Session::default();
        for tokens in [Tokens::dark(), Tokens::light()] {
            render_frame(&tokens, |ui| {
                let location = VfsUri::parse("/columns").expect("uri");
                let mut entry = Entry::new(location.join("x").expect("uri"), EntryKind::File);
                entry.size = Some(u64::MAX);
                entry.modified = Some(SystemTime::UNIX_EPOCH);
                let state = |revision, entry: Entry| DirState::Ready {
                    revision,
                    entries: vec![entry].into(),
                };
                let widths =
                    content_widths(ui, &s, 1, &location, &state(1, entry.clone()), &tokens);
                let size_width = ui
                    .painter()
                    .layout_no_wrap(human_size(u64::MAX), tokens.font(), tokens.text)
                    .size()
                    .x;
                let date_width = ui
                    .painter()
                    .layout_no_wrap(
                        format_mtime(SystemTime::UNIX_EPOCH),
                        tokens.font(),
                        tokens.text,
                    )
                    .size()
                    .x;
                assert!(widths[0] >= size_width + 2.0 * tokens.padding);
                assert!(widths[1] >= date_width + 2.0 * tokens.padding);
                entry.name = "very-long-variable-filename".repeat(100);
                assert_eq!(
                    content_widths(ui, &s, 1, &location, &state(2, entry.clone()), &tokens),
                    widths
                );
                let larger = Tokens {
                    font_size: tokens.font_size * 1.5,
                    ..tokens
                };
                let enlarged = content_widths(ui, &s, 1, &location, &state(2, entry), &larger);
                assert!(enlarged.iter().zip(widths).all(|(large, old)| *large > old));
                assert_eq!(
                    content_widths(ui, &s, 1, &location, &DirState::Loading { job: 1 }, &larger),
                    enlarged
                );
            });
        }
    }

    #[test]
    fn header_drag_follows_pointer_and_double_click_restores_content_fit() {
        let ctx = egui::Context::default();
        let tokens = Tokens::dark();
        crate::theme::apply_to(&ctx, &tokens);
        let mut sizing = ColumnSizing {
            content: [60.0, 150.0, 60.0],
            keep: 0.0,
            requested: [100.0, 200.0, 60.0],
        };
        let mut time = 0.0;
        let mut run = |sizing: &mut ColumnSizing, events: Vec<egui::Event>| {
            time += 0.05;
            let mut action = None;
            let mut area = egui::Rect::NOTHING;
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 200.0),
                    )),
                    events,
                    time: Some(time),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.set_width(600.0);
                        area = egui::Rect::from_min_size(
                            ui.cursor().min,
                            egui::vec2(ui.available_width(), tokens.row_height),
                        );
                        let (rect, _) = ui.allocate_exact_size(area.size(), egui::Sense::hover());
                        action = header(ui, 1, &SortSpec::default(), *sizing, rect, &tokens);
                    });
                },
            );
            output.textures_delta.clear();
            if let Some(HeaderAction::Resize(widths)) = &action {
                sizing.requested = *widths;
            }
            (area, action)
        };
        let (rect, _) = run(&mut sizing, vec![]);
        let initial = columns(rect, sizing);
        let start = egui::pos2(initial.mtime.left(), rect.center().y);
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            pressed,
            button: egui::PointerButton::Primary,
            modifiers: Modifiers::NONE,
        };
        run(
            &mut sizing,
            vec![egui::Event::PointerMoved(start), button(start, true)],
        );
        for delta in [10.0, 20.0, 30.0, 15.0] {
            let pointer = start + egui::vec2(delta, 0.0);
            let (_, action) = run(&mut sizing, vec![egui::Event::PointerMoved(pointer)]);
            assert!(matches!(action, Some(HeaderAction::Resize(_))));
            let after = columns(rect, sizing);
            assert!(
                (after.mtime.left() - pointer.x).abs() < 0.01,
                "divider must track pointer"
            );
            assert!((after.name.width() - initial.name.width()).abs() < 0.01);
        }
        let end = start + egui::vec2(15.0, 0.0);
        run(&mut sizing, vec![button(end, false)]);
        // Begin a separate double-click at the Size/Name boundary.
        let edge = egui::pos2(columns(rect, sizing).size.left(), rect.center().y);
        run(
            &mut sizing,
            vec![egui::Event::PointerMoved(edge), button(edge, true)],
        );
        run(&mut sizing, vec![button(edge, false)]);
        run(&mut sizing, vec![button(edge, true)]);
        let (_, action) = run(&mut sizing, vec![button(edge, false)]);
        assert!(matches!(action, Some(HeaderAction::Resize(_))));
        assert_eq!(sizing.requested[0], 0.0);
        assert_eq!(columns(rect, sizing).size.width(), sizing.content[0]);
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human_size(0), "0 B");
        assert_eq!(human_size(1023), "1023 B");
        assert_eq!(human_size(2048), "2.0 KiB");
    }

    #[test]
    fn display_preferences_change_sizes_and_dates() {
        use fm_engine::{DateFormat, SizeUnits};
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(13 * 3600 + 5 * 60 + 9);
        set_display(SizeUnits::Decimal, DateFormat::Us);
        assert_eq!(human_size(2_000_000), "2.0 MB");
        assert_eq!(format_mtime(t), "01/01/1970 1:05 PM");
        set_display(SizeUnits::Bytes, DateFormat::IsoSeconds);
        assert_eq!(human_size(2048), "2048 B");
        assert_eq!(format_mtime(t), "1970-01-01 13:05:09");
        set_display(SizeUnits::Binary, DateFormat::Eu);
        assert_eq!(format_mtime(t), "01/01/1970 13:05");
        set_display(SizeUnits::Binary, DateFormat::Iso);
    }

    #[test]
    fn mtime_formatting_is_stable() {
        let t = SystemTime::UNIX_EPOCH + Duration::from_secs(86_400);
        assert_eq!(format_mtime(t), "1970-01-02 00:00");
        let future = SystemTime::UNIX_EPOCH + Duration::from_secs(2_145_916_800);
        assert!(format_mtime(future).starts_with("2038"));
        let before = SystemTime::UNIX_EPOCH - Duration::from_secs(86_400);
        assert_eq!(format_mtime(before), "1969-12-31 00:00");
        let out_of_range = SystemTime::UNIX_EPOCH
            .checked_add(Duration::from_secs(400_000_000_000))
            .expect("system time");
        assert!(format_mtime(out_of_range).starts_with("Invalid file time:"));
    }

    #[test]
    fn file_times_use_the_dates_dst_offset_not_the_current_offset() {
        let zone = jiff::tz::TimeZone::get("Europe/Amsterdam").expect("timezone");
        set_time_zone(&zone);
        let format = |raw: &str| {
            let timestamp: jiff::Timestamp = raw.parse().expect("timestamp");
            format_mtime(SystemTime::try_from(timestamp).unwrap())
        };
        assert_eq!(format("2026-01-15T12:00:00Z"), "2026-01-15 13:00");
        assert_eq!(format("2026-07-15T12:00:00Z"), "2026-07-15 14:00");
        assert_eq!(format("2026-03-29T00:59:00Z"), "2026-03-29 01:59");
        assert_eq!(format("2026-03-29T01:00:00Z"), "2026-03-29 03:00");
        assert_eq!(format("2026-10-25T00:59:00Z"), "2026-10-25 02:59");
        assert_eq!(format("2026-10-25T01:00:00Z"), "2026-10-25 02:00");
        assert_eq!(format("2026-12-31T23:30:00Z"), "2027-01-01 00:30");
        set_time_zone(&jiff::tz::TimeZone::UTC);
    }

    #[test]
    fn local_times_keep_date_preferences_and_support_fractional_offsets() {
        use fm_engine::{DateFormat, SizeUnits};
        let timestamp: jiff::Timestamp = "2026-10-29T20:30:09Z".parse().expect("timestamp");
        let t = SystemTime::try_from(timestamp).unwrap();
        set_time_zone(&jiff::tz::TimeZone::get("Asia/Kathmandu").expect("timezone"));
        for (style, expected) in [
            (DateFormat::Iso, "2026-10-30 02:15"),
            (DateFormat::IsoSeconds, "2026-10-30 02:15:09"),
            (DateFormat::Eu, "30/10/2026 02:15"),
            (DateFormat::Us, "10/30/2026 2:15 AM"),
        ] {
            set_display(SizeUnits::Binary, style);
            assert_eq!(format_mtime(t), expected);
        }
        set_display(SizeUnits::Binary, DateFormat::Iso);
        set_time_zone(&jiff::tz::TimeZone::get("America/New_York").expect("timezone"));
        let midnight: jiff::Timestamp = "2026-01-01T00:30:00Z".parse().expect("timestamp");
        assert_eq!(
            format_mtime(SystemTime::try_from(midnight).unwrap()),
            "2025-12-31 19:30"
        );
        set_time_zone(&jiff::tz::TimeZone::UTC);
    }

    #[test]
    fn listing_paints_local_times_without_changing_cached_timestamps() {
        let timestamp: jiff::Timestamp = "2026-07-15T12:00:00Z".parse().expect("timestamp");
        let modified = SystemTime::try_from(timestamp).unwrap();
        for tokens in [Tokens::dark(), Tokens::light()] {
            let (mut s, uri) = ready_session();
            let mut entries = s.dirs.entries(&uri).expect("entries").to_vec();
            for entry in &mut entries {
                entry.modified = Some(modified);
            }
            s.dirs.refresh(&uri, entries.into()).expect("new revision");
            set_time_zone(&jiff::tz::TimeZone::get("Europe/Amsterdam").expect("timezone"));
            let ctx = egui::Context::default();
            crate::theme::apply_to(&ctx, &tokens);
            let mut output = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1000.0, 400.0),
                    )),
                    ..Default::default()
                },
                |ui| {
                    egui::CentralPanel::default().show(ui, |ui| {
                        show(ui, &mut s, 1, &tokens, true);
                    });
                },
            );
            assert!(output.shapes.iter().any(|shape| matches!(
                &shape.shape, egui::Shape::Text(text) if text.galley.job.text == "2026-07-15 14:00"
            )), "listing must paint local time");
            assert!(
                s.dirs
                    .entries(&uri)
                    .expect("entries")
                    .iter()
                    .all(|e| e.modified == Some(modified))
            );
            output.textures_delta.clear();
            set_time_zone(&jiff::tz::TimeZone::UTC);
        }
    }

    #[test]
    fn listing_renders_headless_in_both_palettes() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let (mut s, _uri) = ready_session();
            render_frame(&tokens, |ui| {
                let open = show(ui, &mut s, 1, &tokens, true);
                assert!(open.is_none(), "no interaction → no open");
            });
            let mut fresh = Session::default();
            render_frame(&tokens, |ui| {
                let _ = show(ui, &mut fresh, 1, &tokens, false);
            });
        }
    }

    /// Session with `n` files in `/d`, so the listing is taller than a frame.
    #[allow(clippy::expect_used)]
    fn many_session(n: usize) -> (Session, VfsUri) {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/d").expect("mkdirs");
        for i in 0..n {
            mem.put_str(&format!("/d/f{i:03}.txt"), b"x").expect("put");
        }
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        wait_ready(&mut s, &uri);
        (s, uri)
    }

    /// One headless listing frame on a fixed viewport (scroll offsets only
    /// clamp against a real screen rect).
    fn run_listing_frame(ctx: &egui::Context, s: &mut Session, tokens: &Tokens) {
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = show(ui, s, 1, tokens, true);
                    });
            },
        );
        output.textures_delta.clear();
    }

    /// Regression for "a reload must not change my position": the listing's
    /// scroll offset is owned by the pane state and must round-trip through
    /// frames and survive the loading gap of a refresh.
    #[test]
    fn listing_scroll_round_trips_and_survives_a_refresh() {
        let (mut s, uri) = many_session(100);
        let tokens = Tokens::dark();
        let ctx = egui::Context::default();
        run_listing_frame(&ctx, &mut s, &tokens);

        s.layout.state_mut(1).expect("pane").listing.scroll = 300.0;
        run_listing_frame(&ctx, &mut s, &tokens);
        let parked = s.layout.state(1).expect("pane").listing.scroll;
        assert!(
            (parked - 300.0).abs() < 1.0,
            "parked offset round-trips: {parked}"
        );

        // Refresh: the "Loading…" frames must not touch the offset …
        s.refresh_read(uri.clone()).expect("refresh");
        for _ in 0..3 {
            s.poll();
            run_listing_frame(&ctx, &mut s, &tokens);
        }
        assert_eq!(
            s.layout.state(1).expect("pane").listing.scroll,
            300.0,
            "loading frames must not clobber the offset"
        );

        // … and the rows come back at the same place.
        wait_ready(&mut s, &uri);
        run_listing_frame(&ctx, &mut s, &tokens);
        let restored = s.layout.state(1).expect("pane").listing.scroll;
        assert!(
            (restored - 300.0).abs() < 1.0,
            "scroll restored: {restored}"
        );
    }
}
