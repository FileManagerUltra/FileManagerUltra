//! Thumbnails view of a Files pane (capability `content-thumbnails`): the header with
//! "Include subfolders", size, sort and grouping, the virtualized grid, and the status line
//! of a gallery with subfolders. Tiles, selection and scanning live in the engine
//! ([`fm_engine::gallery`]); this draws them and reports clicks and keys.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Align, Id, Key, Rect, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2};
use fm_content::thumbs::{EDGES, Thumb, ThumbKind, classify};
use fm_engine::Session;
use fm_engine::gallery::{
    GalleryView, Group, Phase, Pick, Step, Tile, can_include_subfolders, includes_subfolders,
    shows_pictures,
};
use fm_engine::thumb_cmds::SIZE_NAMES;
use fm_engine::thumbs::{ThumbService, ThumbState};
use fm_layout::{ColumnId, PaneId, SortDir, SortKey};
use fm_vfs::VfsUri;
use serde_json::json;

use crate::find_bar::note_button;
use crate::kit::{self, Glyph};
use crate::theme::{MIN_TARGET, Tokens};

/// Lines a full file name may take under its tile.
const NAME_ROWS: usize = 8;
const SLIDER_W: f32 = 64.0;

/// The sorts offered, with their command value.
const SORTS: [(SortKey, &str, &str); 5] = [
    (SortKey::Name, "name", "Name"),
    (SortKey::Size, "size", "Size"),
    (SortKey::Mtime, "modified", "Modified"),
    (
        SortKey::Column(ColumnId::DateTaken),
        "date_taken",
        "Date taken",
    ),
    (SortKey::Type, "type", "Type"),
];

/// Header controls the gallery has besides the view button.
struct Header {
    /// Subfolders can be included here (a folder on this computer).
    local: bool,
    /// Tiles can have pictures here.
    pictures: bool,
    recursive: bool,
    size: usize,
    sort: SortKey,
    dir: SortDir,
    group: bool,
}

impl Header {
    fn of(s: &Session, pane: PaneId) -> Option<Self> {
        let st = s.layout.state(pane)?;
        Some(Self {
            local: can_include_subfolders(&st.location),
            pictures: shows_pictures(&st.location),
            recursive: includes_subfolders(st),
            size: st.gallery.size.min(SIZE_NAMES.len() - 1),
            sort: st.listing.sort.key,
            dir: st.listing.sort.dir,
            group: st.gallery.group,
        })
    }

    fn sort_label(&self) -> &'static str {
        SORTS
            .iter()
            .find(|(key, ..)| *key == self.sort)
            .map_or(self.sort.column().label(), |(_, _, label)| label)
    }
}

/// The header of Thumbnails view. "Include subfolders" always stands at the right end; the other controls go to a second row when the pane is too narrow for one.
pub(crate) fn header(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let Some(h) = Header::of(s, pane) else {
        return;
    };
    let row_h = tokens.row_height.max(MIN_TARGET) + 4.0;
    ui.spacing_mut().interact_size.y = ui.spacing().interact_size.y.max(MIN_TARGET);
    // The rows touch: a gap would show as a stripe in the panel colour.
    let line_gap = std::mem::replace(&mut ui.spacing_mut().item_spacing.y, 0.0);
    let (row, _) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::hover());
    ui.painter().rect_filled(row, 0.0, tokens.panel);
    // The view button stands here only while the pane's header has no room for it.
    let mut view_rect = row.with_min_x(row.right());
    if !crate::listing::view_in_header(ui, pane) {
        view_rect.min.x = (row.right() - crate::listing::TOGGLE_W).max(row.left());
        let view = fm_layout::ListingView::Thumbnails;
        if s.layout.focused() == pane || crate::pane::header_in_use(ui, row) {
            crate::listing::view_toggle(ui, s, pane, view, view_rect, tokens);
        }
    }

    let gap = ui.spacing().item_spacing.x;
    let text_w = |ui: &Ui, text: &str| {
        let font = egui::TextStyle::Button.resolve(ui.style());
        ui.painter()
            .layout_no_wrap(text.to_string(), font, tokens.text)
            .size()
            .x
    };
    let room = view_rect.left() - row.left() - gap;
    let box_w = ui.spacing().icon_width + ui.spacing().icon_spacing;
    // The full words where they fit, a shorter label in a very narrow pane.
    let full = box_w + text_w(ui, "Include subfolders") + gap <= room;
    let label = if full {
        "Include subfolders"
    } else {
        "Subfolders"
    };
    let check_w = box_w + text_w(ui, label) + gap * 2.0;
    let combo = |ui: &Ui, text: &str| {
        text_w(ui, text) + ui.spacing().icon_width + ui.spacing().button_padding.x * 3.0
    };
    let size_w = 2.0 * (MIN_TARGET + 6.0) + SLIDER_W + 3.0 * gap;
    let mut order_w =
        combo(ui, &format!("Sort: {}", h.sort_label())) + MIN_TARGET + 6.0 + 3.0 * gap;
    if h.recursive {
        order_w += combo(ui, "Group: Folder") + gap;
    }
    let one_row = order_w + size_w + check_w <= room;
    let size_on_top = size_w + check_w <= room;

    let mut actions: Vec<(&'static str, serde_json::Value)> = Vec::new();
    let area = row.with_max_x(view_rect.left() - gap);
    let at = |id: &'static str, layout: egui::Layout| {
        egui::UiBuilder::new()
            .id_salt((id, pane))
            .max_rect(area)
            .layout(layout)
    };
    ui.scope_builder(
        at("gallery-scope", egui::Layout::right_to_left(Align::Center)),
        |ui| include_subfolders(ui, &h, label, &mut actions),
    );
    if size_on_top {
        ui.scope_builder(
            at("gallery-tools", egui::Layout::left_to_right(Align::Center)),
            |ui| {
                ui.add_space(gap);
                if one_row {
                    order(ui, pane, &h, &mut actions);
                }
                size(ui, &h, tokens, &mut actions);
            },
        );
    }
    if !one_row {
        let row = egui::Frame::NONE.fill(tokens.panel);
        let row = row.inner_margin(egui::Margin::symmetric(gap as i8, 0));
        row.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = line_gap;
            ui.horizontal_wrapped(|ui| {
                order(ui, pane, &h, &mut actions);
                if !size_on_top {
                    size(ui, &h, tokens, &mut actions);
                }
            });
        });
    }
    if !h.local {
        let why = if h.pictures {
            "Subfolders can be included only for folders on this computer."
        } else {
            "Pictures and subfolders are shown only for folders on this computer."
        };
        ui.horizontal_wrapped(|ui| {
            ui.add_space(gap);
            ui.label(tokens.muted(why));
        });
    }
    for (id, mut params) in actions {
        if let Some(o) = params.as_object_mut() {
            o.insert("pane".into(), json!(pane));
        }
        s.dispatch_or_notice(id, &params);
        ui.ctx().request_repaint();
    }
}

type Actions = Vec<(&'static str, serde_json::Value)>;

fn include_subfolders(ui: &mut Ui, h: &Header, label: &str, actions: &mut Actions) {
    let mut on = h.recursive;
    let tip = if h.local {
        "Also show the files of every folder below this one"
    } else {
        "Works only for folders on this computer"
    };
    let response = ui.add_enabled(h.local, egui::Checkbox::new(&mut on, label));
    let local = h.local;
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, local, on, "Include subfolders"));
    note_button(ui, &response);
    if response
        .on_hover_text(tip)
        .on_disabled_hover_text(tip)
        .changed()
    {
        actions.push(("content.thumbs.recursive", json!({ "on": on })));
    }
}

/// Sort, its direction and, with subfolders, grouping.
fn order(ui: &mut Ui, pane: PaneId, h: &Header, actions: &mut Actions) {
    let sort = egui::ComboBox::from_id_salt(("gallery-sort", pane))
        .selected_text(format!("Sort: {}", h.sort_label()))
        .width(0.0)
        .show_ui(ui, |ui| {
            for (key, by, label) in SORTS {
                if ui.selectable_label(h.sort == key, label).clicked() && h.sort != key {
                    actions.push(("content.thumbs.sort", json!({ "by": by })));
                }
            }
        })
        .response;
    note_button(ui, &sort);
    sort.on_hover_text("Order of the tiles, shared with the other views of this pane");
    let (glyph, now, other) = match h.dir {
        SortDir::Asc => (Glyph::Up, "ascending", "desc"),
        SortDir::Desc => (Glyph::Down, "descending", "asc"),
    };
    let tip = format!("Sorted {now}. Reverse the order");
    let by = SORTS.iter().find(|(key, ..)| *key == h.sort);
    let flip = kit::icon_only(ui, by.is_some(), glyph, &tip);
    note_button(ui, &flip);
    if flip.clicked()
        && let Some((_, by, _)) = by
    {
        actions.push(("content.thumbs.sort", json!({ "by": by, "dir": other })));
    }
    if !h.recursive {
        return;
    }
    let shown = if h.group { "Folder" } else { "None" };
    let group = egui::ComboBox::from_id_salt(("gallery-group", pane))
        .selected_text(format!("Group: {shown}"))
        .width(0.0)
        .show_ui(ui, |ui| {
            for (on, label) in [(false, "None"), (true, "Folder")] {
                if ui.selectable_label(h.group == on, label).clicked() && h.group != on {
                    actions.push(("content.thumbs.group", json!({ "on": on })));
                }
            }
        })
        .response;
    note_button(ui, &group);
    group.on_hover_text("One run of tiles, or a heading for every folder");
}

/// Minus, a slider with three stops, plus.
fn size(ui: &mut Ui, h: &Header, tokens: &Tokens, actions: &mut Actions) {
    let last = SIZE_NAMES.len() - 1;
    let mut size = h.size;
    // In a narrow pane the three go to the next line together.
    let spacing = ui.spacing();
    let icon = egui::TextStyle::Body.resolve(ui.style()).size * 1.2;
    let button = (icon + 2.0 * spacing.button_padding.x).max(spacing.interact_size.y);
    let wanted = 2.0 * button + SLIDER_W + 2.0 * spacing.item_spacing.x + 2.0;
    if ui.available_size_before_wrap().x < wanted && ui.cursor().left() > ui.max_rect().left() + 1.0
    {
        ui.end_row();
    }
    let smaller = kit::icon_only(ui, h.size > 0, Glyph::Minus, "Smaller thumbnails");
    note_button(ui, &smaller);
    if smaller.clicked() {
        size = size.saturating_sub(1);
    }
    let slider = ui
        .scope(|ui| {
            ui.spacing_mut().slider_width = SLIDER_W;
            // The default rail has nearly the colour of the header.
            ui.visuals_mut().widgets.inactive.bg_fill = tokens.text_muted;
            let slider = egui::Slider::new(&mut size, 0..=last)
                .show_value(false)
                .step_by(1.0);
            ui.add(slider)
        })
        .inner;
    let name = SIZE_NAMES.get(size).copied().unwrap_or("small");
    slider.widget_info(|| WidgetInfo::slider(true, size as f64, format!("Thumbnail size: {name}")));
    note_button(ui, &slider);
    if slider.has_focus() {
        // Its arrow keys are the slider's, not the pane's.
        let arrows = egui::EventFilter {
            horizontal_arrows: true,
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(slider.id, arrows));
    }
    slider.on_hover_text(format!("Thumbnail size: {name}"));
    let larger = kit::icon_only(ui, h.size < last, Glyph::Plus, "Larger thumbnails");
    note_button(ui, &larger);
    if larger.clicked() {
        size = (size + 1).min(last);
    }
    if size != h.size
        && let Some(name) = SIZE_NAMES.get(size)
    {
        actions.push(("content.thumbs.size", json!({ "size": name })));
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum RowKind {
    Header(usize),
    Cells(usize, usize),
}

#[derive(Debug)]
struct PlanRow {
    top: f32,
    h: f32,
    kind: RowKind,
}

/// Vertical layout of the grid: tile rows, plus a heading row per folder when grouped.
#[derive(Debug, Default)]
struct GridPlan {
    rows: Vec<PlanRow>,
    total: f32,
    /// Indices into `rows` of the tile rows, in order.
    cell_rows: Vec<usize>,
    /// For every tile, its position in `cell_rows`.
    pos_of: Vec<usize>,
}

impl GridPlan {
    fn new(
        len: usize,
        groups: &[Group],
        cols: usize,
        row_h: &dyn Fn(usize, usize) -> f32,
        head_h: f32,
    ) -> Self {
        let mut plan = Self {
            pos_of: vec![0; len],
            ..Self::default()
        };
        if groups.is_empty() {
            plan.cells(0, len, cols, row_h);
        }
        for (i, group) in groups.iter().enumerate() {
            plan.push(head_h, RowKind::Header(i));
            let end = groups.get(i + 1).map_or(len, |next| next.start);
            plan.cells(group.start, end, cols, row_h);
        }
        plan
    }

    fn cells(
        &mut self,
        start: usize,
        end: usize,
        cols: usize,
        row_h: &dyn Fn(usize, usize) -> f32,
    ) {
        let mut at = start;
        while at < end {
            let next = (at + cols.max(1)).min(end);
            self.cell_rows.push(self.rows.len());
            for slot in self.pos_of.iter_mut().take(next).skip(at) {
                *slot = self.cell_rows.len() - 1;
            }
            self.push(row_h(at, next), RowKind::Cells(at, next));
            at = next;
        }
    }

    fn push(&mut self, h: f32, kind: RowKind) {
        self.rows.push(PlanRow {
            top: self.total,
            h,
            kind,
        });
        self.total += h;
    }

    fn cell_row(&self, index: usize) -> Option<&PlanRow> {
        self.rows
            .get(*self.cell_rows.get(*self.pos_of.get(index)?)?)
    }

    /// Move `rows` tile rows up or down, keeping the column where the target row is long
    /// enough. A page past either end lands on the first or last tile.
    fn step_rows(&self, from: usize, rows: isize) -> usize {
        let Some(RowKind::Cells(start, _)) = self.cell_row(from).map(|r| r.kind) else {
            return from;
        };
        let pos = self.pos_of.get(from).copied().unwrap_or(0) as isize;
        let last = self.cell_rows.len().saturating_sub(1) as isize;
        let want = pos.saturating_add(rows);
        if rows.abs() > 1 && !(0..=last).contains(&want) {
            return if want < 0 {
                0
            } else {
                self.pos_of.len().saturating_sub(1)
            };
        }
        let to = want.clamp(0, last) as usize;
        let target = self.cell_rows.get(to).and_then(|r| self.rows.get(*r));
        match target.map(|r| r.kind) {
            Some(RowKind::Cells(s, e)) => (s + (from - start)).min(e.saturating_sub(1)),
            _ => from,
        }
    }

    fn visible(&self, y0: f32, y1: f32) -> std::ops::Range<usize> {
        let first = self.rows.partition_point(|r| r.top + r.h <= y0);
        let end = self.rows.partition_point(|r| r.top < y1);
        first..end.max(first)
    }

    /// `(first, count)` of the tiles on the visible rows.
    fn window(&self, visible: &std::ops::Range<usize>) -> Option<(usize, usize)> {
        let rows = self.rows.get(visible.clone())?.iter();
        let mut cells = rows.filter_map(|r| match r.kind {
            RowKind::Cells(s, e) => Some((s, e)),
            RowKind::Header(_) => None,
        });
        let (first, mut last) = cells.next()?;
        for (_, e) in cells {
            last = e;
        }
        Some((first, last - first))
    }
}

/// What a plan was made for.
#[derive(Clone, PartialEq)]
struct PlanKey {
    revision: u64,
    cols: usize,
    cell: f32,
    line_h: f32,
    per_row: usize,
}

/// Where the grid was scrolled to: the tile at its top, so the picture under the eye stays
/// put when tiles arrive, leave or change size.
#[derive(Clone)]
struct Anchor {
    key: PlanKey,
    tile: VfsUri,
    /// How far that tile's row is scrolled out above.
    above: f32,
}

type Textures = HashMap<usize, (Arc<Thumb>, egui::TextureHandle)>;

/// The window of tiles pictures were last asked for.
#[derive(Clone, PartialEq)]
struct Asked {
    window: (usize, usize),
    revision: u64,
    size: usize,
}

/// A click or drop start the grid reports after drawing.
enum Event {
    Pick(usize, Pick),
    /// The only selected tile again: let go of it.
    Release,
    Menu(usize, bool),
    Fold(String, bool),
}

/// Draw the grid of `pane` and handle its keys. Returns the uri to open, if any.
pub(crate) fn show(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
) -> Option<VfsUri> {
    let whole = ui.available_rect_before_wrap();
    let status = s
        .gallery_status(pane)
        .and_then(|status| status_text(&status).map(|text| (status, text)));
    let status_h = if status.is_some() {
        tokens.row_height.max(MIN_TARGET) + 6.0
    } else {
        0.0
    };
    let split = (whole.bottom() - status_h).max(whole.top());
    let open = ui
        .scope_builder(
            egui::UiBuilder::new()
                .id_salt(("gallery-grid", pane))
                .max_rect(whole.with_max_y(split)),
            |ui| grid(ui, s, pane, tokens, pane_focused),
        )
        .inner;
    if let Some((status, text)) = status {
        status_line(ui, s, pane, whole.with_min_y(split), tokens, &status, &text);
    }
    open
}

/// How the search of a gallery with subfolders goes, and its button.
fn status_line(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    rect: Rect,
    tokens: &Tokens,
    status: &fm_engine::gallery::GalleryStatus,
    text: &str,
) {
    ui.painter().rect_filled(rect, 0.0, tokens.panel);
    ui.painter().hline(
        rect.x_range(),
        rect.top(),
        Stroke::new(tokens.border_width, tokens.border),
    );
    let mut command = None;
    ui.scope_builder(
        egui::UiBuilder::new()
            .id_salt(("gallery-status", pane))
            .max_rect(rect.shrink2(vec2(tokens.padding, 3.0)))
            .layout(egui::Layout::right_to_left(Align::Center)),
        |ui| {
            if status.phase == Phase::Scanning && s.gallery_scanning(pane) {
                let tip = "Stop searching subfolders and keep what was found";
                let stop = kit::button(ui, Glyph::Cross, "Stop", tip);
                note_button(ui, &stop);
                if stop.clicked() {
                    command = Some(("content.thumbs.stop", json!({ "pane": pane })));
                }
            } else if matches!(status.phase, Phase::Stopped | Phase::Failed(_)) {
                let tip = "Search every subfolder again from the start";
                let again = kit::button(ui, Glyph::Refresh, "Search again", tip);
                note_button(ui, &again);
                if again.clicked()
                    && let Some(st) = s.layout.state(pane)
                {
                    command = Some(("nav.refresh", json!({ "uri": st.location.as_str() })));
                }
            }
            ui.with_layout(egui::Layout::left_to_right(Align::Center), |ui| {
                let label = ui.add(
                    egui::Label::new(tokens.muted(text))
                        .truncate()
                        .selectable(false),
                );
                label.widget_info(|| WidgetInfo::labeled(Role::Status, true, text));
                let mut tip = text.to_string();
                if let Some(error) = &status.error {
                    tip = format!("{tip}\nFirst problem: {error}");
                }
                if status.skipped > 0 {
                    tip = format!("{tip}\nFolders on other drives or too deep are left out.");
                }
                label.on_hover_text(tip);
            });
        },
    );
    if let Some((id, params)) = command {
        s.dispatch_or_notice(id, &params);
        ui.ctx().request_repaint();
    }
}

fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// What there is to say about the search; nothing once it found everything. The pane's own
/// line below has the numbers of files and of what is selected.
fn status_text(status: &fm_engine::gallery::GalleryStatus) -> Option<String> {
    let mut parts = Vec::new();
    match &status.phase {
        Phase::Waiting | Phase::Scanning => parts.push("Searching…".into()),
        Phase::Complete => {}
        Phase::Stopped => parts.push("Stopped, not every folder was searched".into()),
        Phase::Limited => parts.push(format!(
            "Not everything is shown: a gallery holds {} files",
            fm_engine::gallery::MAX_TILES
        )),
        Phase::Failed(why) => parts.push(format!("Failed: {why}")),
    }
    if status.unreadable > 0 {
        let n = count(status.unreadable, "folder", "folders");
        parts.push(format!("{n} could not be read"));
    }
    if status.skipped > 0 {
        parts.push(format!(
            "{} left out",
            count(status.skipped, "folder", "folders")
        ));
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// Short type label for the tile of a file without a picture.
fn type_label(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.chars().count() <= 5 => ext.to_uppercase(),
        _ => "File".into(),
    }
}

/// Sizes that follow from the pane's width, zoom and font.
struct Measure {
    cell: f32,
    gap: f32,
    line_h: f32,
    head_h: f32,
    cols: usize,
    /// Characters per name line; `usize::MAX` keeps names on one line.
    per_row: usize,
    name_rows: usize,
}

impl Measure {
    fn new(ui: &Ui, s: &Session, tokens: &Tokens, edge: u32) -> Self {
        let gap = tokens.padding.max(4.0);
        let line_h = ui.fonts_mut(|f| f.row_height(&tokens.font()));
        let width = ui.available_width() - ui.spacing().scroll.allocated_width();
        let cell = (edge as f32 * tokens.zoom).min((width - 2.0 * gap).max(32.0));
        // The interface font is monospace, so the wrapped height of every name follows from
        // its length; each tile row is as tall as its own longest name.
        let full = !s.prefs.compact_thumb_names;
        let char_w = ui
            .fonts_mut(|f| f.glyph_width(&tokens.font(), 'M'))
            .max(1.0);
        Self {
            cell,
            gap,
            line_h,
            head_h: line_h.max(MIN_TARGET) + gap * 2.0,
            cols: (((width - gap) / (cell + gap)).floor().max(1.0)) as usize,
            per_row: if full {
                (((cell - 2.0 * gap) / char_w).floor().max(1.0)) as usize
            } else {
                usize::MAX
            },
            name_rows: if full { NAME_ROWS } else { 1 },
        }
    }

    fn row_height(&self, tiles: &[Arc<Tile>]) -> f32 {
        let lines = |t: &Arc<Tile>| {
            let chars = t.entry.display_name().chars().count();
            chars.div_ceil(self.per_row).clamp(1, self.name_rows)
        };
        let rows = tiles.iter().map(lines).max().unwrap_or(1);
        self.cell + self.line_h * rows as f32 + self.gap * 2.0
    }
}

/// The plan for this frame, made again only when something it depends on changed.
fn plan_for(ui: &Ui, pane: PaneId, view: &GalleryView, m: &Measure) -> (PlanKey, Arc<GridPlan>) {
    let key = PlanKey {
        revision: view.revision,
        cols: m.cols,
        cell: m.cell,
        line_h: m.line_h,
        per_row: m.per_row,
    };
    let id = Id::NULL.with(("gallery-plan", pane));
    type Cached = (PlanKey, Arc<GridPlan>);
    crate::frame_cache::touch::<Cached>(ui.ctx(), id);
    if let Some((k, plan)) = ui.data(|d| d.get_temp::<Cached>(id))
        && k == key
    {
        return (key, plan);
    }
    let row_h = |a: usize, b: usize| m.row_height(view.tiles.get(a..b).unwrap_or_default());
    let plan = Arc::new(GridPlan::new(
        view.tiles.len(),
        &view.groups,
        m.cols,
        &row_h,
        m.head_h,
    ));
    ui.data_mut(|d| d.insert_temp(id, (key.clone(), plan.clone())));
    (key, plan)
}

/// Keys that work on the tiles. Returns whether the cursor moved and whether Enter was hit.
fn keys(ui: &Ui, s: &mut Session, pane: PaneId, plan: &GridPlan, page: isize) -> (bool, bool) {
    let pressed: Vec<(Key, egui::Modifiers)> = ui.input(|i| {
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
    let (mut moved, mut open) = (false, false);
    for (key, m) in pressed {
        if m.alt || (m.command && key != Key::A) {
            continue;
        }
        let at = s.gallery_cursor(pane);
        // From the folder itself every movement goes to the first tile.
        let rows = |n: isize| Step::To(at.map_or(0, |at| plan.step_rows(at, n)));
        let step = match key {
            Key::ArrowLeft => Step::By(-1),
            Key::ArrowRight => Step::By(1),
            Key::ArrowUp => rows(-1),
            Key::ArrowDown => rows(1),
            Key::PageUp => rows(-page.max(2)),
            Key::PageDown => rows(page.max(2)),
            Key::Home => Step::To(0),
            Key::End => Step::To(usize::MAX),
            Key::Enter => {
                open = at.is_some();
                continue;
            }
            Key::A if m.command && !m.shift => {
                s.dispatch_or_notice("edit.select_all", &serde_json::Value::Null);
                continue;
            }
            _ => continue,
        };
        s.gallery_move(pane, step, m.shift);
        moved = true;
    }
    (moved, open)
}

fn grid(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    pane_focused: bool,
) -> Option<VfsUri> {
    let mut open: Option<VfsUri> = None;
    let mut moved = false;
    let mut revealed = false;
    // Show in Files: select the asked item once its folder is listed.
    if s.gallery_view(pane).is_some()
        && let Some(state) = s.layout.state_mut(pane)
        && let Some(name) = state.listing.reveal.take()
        && let Ok(uri) = state.location.join(&name)
    {
        revealed = s.gallery_select_uri(pane, &uri);
        moved = revealed;
    }
    if let Some(state) = s.layout.state_mut(pane) {
        moved |= std::mem::take(&mut state.listing.reveal_cursor);
    }
    let Some(view) = s.gallery_view(pane) else {
        ui.label(tokens.muted("Loading…"));
        return None;
    };
    let (size, saved_scroll, tree_active) = s
        .layout
        .state(pane)
        .map(|st| (st.gallery.size, st.listing.scroll, st.tree.active))?;
    let edge = EDGES.get(size).copied().unwrap_or(EDGES[0]);
    let m = Measure::new(ui, s, tokens, edge);
    let (key, plan) = plan_for(ui, pane, &view, &m);
    let view_h = ui.available_height();

    // A dialog such as Preferences owns the keyboard even while this pane stays focused.
    let has_keys = pane_focused
        && !tree_active
        && !crate::dialog_style::dialog_open(ui.ctx())
        && !egui::Popup::is_any_open(ui.ctx())
        && !ui.ctx().text_edit_focused()
        && !crate::find_bar::owns_keyboard(ui.ctx());
    if has_keys {
        crate::listing::esc_clears_filter(ui, s, pane);
        crate::listing::type_to_filter(ui, s, pane);
        let row_h = m.cell + m.line_h + m.gap * 2.0;
        let page = ((view_h / row_h).floor() as isize - 1).max(1);
        let (went, enter) = keys(ui, s, pane, &plan, page);
        moved |= went;
        if enter && let Some(tile) = s.gallery_cursor(pane).and_then(|row| view.tiles.get(row)) {
            open = crate::listing::open_target(s, &tile.entry);
        }
    }

    let anchor_id = Id::NULL.with(("gallery-anchor", pane));
    let anchor: Option<Anchor> = ui.data(|d| d.get_temp(anchor_id));
    let mut offset = saved_scroll;
    // Tiles came, went or changed size: the one at the top stays there.
    if let Some(a) = anchor.filter(|a| a.key != key)
        && let Some(row) = view.position(&a.tile).and_then(|ix| plan.cell_row(ix))
        && saved_scroll > 0.0
    {
        offset = row.top + a.above.min(row.h);
    }
    if moved && let Some(row) = s.gallery_cursor(pane).and_then(|at| plan.cell_row(at)) {
        let (top, bottom) = (row.top, row.top + row.h);
        if revealed {
            offset = top + row.h / 2.0 - view_h / 2.0;
        } else if top < offset {
            // The first row takes its heading along.
            offset = if row.top <= m.head_h { 0.0 } else { top };
        } else if bottom > offset + view_h {
            offset = bottom - view_h;
        }
    }

    if view.tiles.is_empty() && view.groups.is_empty() {
        nothing(ui, s, pane, tokens);
        return open;
    }
    let mut painter = Tiles {
        pane,
        edge,
        m: &m,
        tokens,
        cursor: s.gallery_cursor(pane),
        selected: s.gallery_selected_count(pane),
        focused: pane_focused && !tree_active,
        marks: match s.layout.state(pane).map(|st| st.location.clone()) {
            Some(loc) if !view.recursive => crate::git_marks::Marks::for_folder(s, &loc),
            _ => crate::git_marks::Marks::none(),
        },
        events: Vec::new(),
        cache: ui
            .data_mut(|d| d.get_temp(Id::NULL.with(("gallery-textures", pane))))
            .unwrap_or_default(),
        used: Textures::new(),
        waiting: false,
        missing: false,
    };
    let mut window = None;
    let out = egui::ScrollArea::vertical()
        .id_salt(format!("fm-gallery-{pane}"))
        .min_scrolled_height(0.0)
        .auto_shrink(false)
        .vertical_scroll_offset(offset.max(0.0))
        .show_viewport(ui, |ui, viewport| {
            let origin = ui.cursor().min;
            let width = ui.available_width();
            let (area, _) = ui.allocate_exact_size(vec2(width, plan.total), Sense::hover());
            // Behind the tiles: the folder itself.
            let shown = area.intersect(ui.clip_rect());
            let blank = ui.interact(
                shown,
                Id::NULL.with(("gallery-blank", pane)),
                Sense::click(),
            );
            if blank.clicked() {
                s.gallery_clear(pane);
                let _ = s.layout.focus_pane(pane);
            }
            crate::context_menu::attach_folder(&blank, s, pane, None);
            let visible = plan.visible(viewport.min.y, viewport.max.y);
            window = plan.window(&visible);
            for row in plan.rows.get(visible).unwrap_or_default() {
                let at = origin + vec2(0.0, row.top);
                match row.kind {
                    RowKind::Header(ix) => {
                        if let Some(group) = view.groups.get(ix) {
                            let rect = Rect::from_min_size(at, vec2(width, row.h));
                            painter.heading(ui, group, rect);
                        }
                    }
                    RowKind::Cells(first, last) => {
                        for index in first..last {
                            let Some(tile) = view.tiles.get(index) else {
                                break;
                            };
                            let x = m.gap + (index - first) as f32 * (m.cell + m.gap);
                            let rect =
                                Rect::from_min_size(at + vec2(x, 0.0), vec2(m.cell, row.h - m.gap));
                            painter.tile(ui, s, tile, index, rect, &mut open);
                        }
                    }
                }
            }
        });
    let Tiles {
        events,
        used,
        waiting,
        missing,
        ..
    } = painter;
    let ctx = ui.ctx().clone();
    let textures = Id::NULL.with(("gallery-textures", pane));
    ctx.data_mut(|d| d.insert_temp(textures, used));
    crate::frame_cache::touch::<Textures>(&ctx, textures);

    let scrolled = out.state.clamped_offset().y;
    if let Some(state) = s.layout.state_mut(pane) {
        state.listing.scroll = scrolled;
    }
    let top = plan
        .rows
        .iter()
        .skip(plan.rows.partition_point(|r| r.top + r.h <= scrolled))
        .find_map(|r| match r.kind {
            RowKind::Cells(first, _) => Some((first, scrolled - r.top)),
            RowKind::Header(_) => None,
        });
    if let Some((tile, above)) = top.and_then(|(ix, above)| Some((view.tiles.get(ix)?, above))) {
        let anchor = Anchor {
            key,
            tile: tile.entry.uri.clone(),
            above: above.max(0.0),
        };
        ctx.data_mut(|d| d.insert_temp(anchor_id, anchor));
    }
    if waiting {
        ctx.request_repaint_after(Duration::from_millis(100));
    }
    if let Some(window) = window {
        let asked = Asked {
            window,
            revision: view.revision,
            size,
        };
        ask_pictures(&ctx, s, pane, asked, missing);
    }
    for event in events {
        apply(&ctx, s, pane, event);
    }
    open
}

/// Tell the engine which tiles are on screen: when that changed, and a few times more while
/// one of them has no picture coming (another pane can take a request over and drop it).
fn ask_pictures(ctx: &egui::Context, s: &mut Session, pane: PaneId, asked: Asked, missing: bool) {
    let id = Id::NULL.with(("gallery-asked", pane));
    let before: Option<(Asked, u8, Instant)> = ctx.data(|d| d.get_temp(id));
    let tries = match before {
        Some((b, tries, at)) if b == asked => {
            if !missing || tries >= 3 {
                return;
            }
            if at.elapsed() < Duration::from_millis(250) {
                ctx.request_repaint_after(Duration::from_millis(250));
                return;
            }
            tries + 1
        }
        _ => 0,
    };
    let (first, count) = asked.window;
    s.dispatch_or_notice(
        "content.thumbs.visible",
        &json!({ "first": first, "count": count, "pane": pane }),
    );
    ctx.data_mut(|d| d.insert_temp(id, (asked, tries, Instant::now())));
    ctx.request_repaint();
}

fn apply(ctx: &egui::Context, s: &mut Session, pane: PaneId, event: Event) {
    // A widget left holding egui's focus would turn the arrows into focus moves.
    let let_go = || {
        ctx.memory_mut(|m| {
            if let Some(id) = m.focused() {
                m.surrender_focus(id);
            }
        });
    };
    match event {
        Event::Pick(row, pick) => {
            let_go();
            s.gallery_pick(pane, row, pick);
        }
        Event::Release => {
            let_go();
            s.gallery_clear(pane);
        }
        Event::Menu(row, selected) => {
            let_go();
            if let Err(err) = s.layout.focus_pane(pane) {
                s.notice = Some(err.to_string());
            }
            if let Some(state) = s.layout.state_mut(pane) {
                state.tree.active = false;
            }
            if !selected {
                s.gallery_pick(pane, row, Pick::Only);
            }
        }
        Event::Fold(folder, on) => {
            s.dispatch_or_notice(
                "content.thumbs.collapse",
                &json!({ "folder": folder, "on": on, "pane": pane }),
            );
        }
    }
    ctx.request_repaint();
}

/// No tile to show: why, with the folder's own menu.
fn nothing(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let filtered = s
        .layout
        .state(pane)
        .and_then(|st| st.listing.filter.as_deref())
        .is_some_and(|f| !f.trim().is_empty());
    let text = if filtered {
        "No name matches the filter."
    } else if s.gallery_scanning(pane) {
        "Searching subfolders…"
    } else if s.gallery_status(pane).is_some() {
        "No files in this folder or below it."
    } else {
        "This folder is empty."
    };
    let rect = ui.available_rect_before_wrap();
    let blank = ui.interact(rect, Id::NULL.with(("gallery-blank", pane)), Sense::click());
    crate::context_menu::attach_folder(&blank, s, pane, None);
    ui.centered_and_justified(|ui| ui.label(tokens.muted(text)));
}

/// Draws headings and tiles, and gathers what happened to them.
struct Tiles<'a> {
    pane: PaneId,
    edge: u32,
    m: &'a Measure,
    tokens: &'a Tokens,
    cursor: Option<usize>,
    selected: usize,
    /// The pane has the keyboard and it goes to the tiles.
    focused: bool,
    marks: crate::git_marks::Marks,
    events: Vec<Event>,
    cache: Textures,
    used: Textures,
    waiting: bool,
    /// A visible tile that can have a picture has none coming.
    missing: bool,
}

impl Tiles<'_> {
    /// A folder's heading: a line above, a triangle, the path and how many files.
    fn heading(&mut self, ui: &Ui, group: &Group, rect: Rect) {
        let (tokens, gap) = (self.tokens, self.m.gap);
        let path = &group.folder.path;
        let id = Id::NULL.with(("gallery-group", self.pane, path.as_str()));
        let response = ui.interact(rect.shrink2(vec2(0.0, 2.0)), id, Sense::click());
        note_button(ui, &response);
        let painter = ui.painter();
        painter.hline(
            rect.x_range(),
            rect.top() + 1.0,
            Stroke::new(tokens.border_width, tokens.border),
        );
        if response.hovered() {
            painter.rect_filled(response.rect, tokens.corner_radius, tokens.hover_bg);
        }
        if response.has_focus() {
            painter.rect_stroke(
                response.rect.shrink(1.0),
                tokens.corner_radius,
                Stroke::new(tokens.border_width.max(1.5), tokens.accent),
                StrokeKind::Inside,
            );
        }
        let c = pos2(rect.left() + gap + 6.0, rect.center().y);
        let points = if group.collapsed {
            vec![
                c + vec2(-3.0, -5.0),
                c + vec2(4.0, 0.0),
                c + vec2(-3.0, 5.0),
            ]
        } else {
            vec![
                c + vec2(-5.0, -3.0),
                c + vec2(5.0, -3.0),
                c + vec2(0.0, 4.0),
            ]
        };
        painter.add(egui::Shape::convex_polygon(
            points,
            tokens.text_muted,
            Stroke::NONE,
        ));
        let title = if path.is_empty() {
            "This folder".to_string()
        } else {
            path.replace('/', " / ")
        };
        let files = count(group.count, "file", "files");
        let left = c.x + 6.0 + gap;
        let count_w = painter
            .layout_no_wrap(files.clone(), tokens.font(), tokens.text_muted)
            .size()
            .x;
        let title_rect = Rect::from_min_max(
            pos2(left, rect.top()),
            pos2(
                (rect.right() - count_w - 3.0 * gap).max(left),
                rect.bottom(),
            ),
        );
        let font = tokens.font();
        let natural = painter
            .layout_no_wrap(title.clone(), font.clone(), tokens.text)
            .size()
            .x;
        crate::listing::paint_cell(
            painter,
            title_rect,
            &title,
            font.clone(),
            tokens.text,
            false,
        );
        painter.text(
            pos2(
                left + natural.min(title_rect.width()) + 2.0 * gap,
                rect.center().y,
            ),
            egui::Align2::LEFT_CENTER,
            &files,
            font,
            tokens.text_muted,
        );
        let (name, open) = (format!("{title}, {files}"), !group.collapsed);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &name));
        ui.ctx()
            .accesskit_node_builder(id, |node| node.set_expanded(open));
        if response.clicked() {
            self.events.push(Event::Fold(path.clone(), open));
        }
        let tip = if open { "Fold away" } else { "Show" };
        response.on_hover_text(format!("{title}\n{tip} these files"));
    }

    fn tile(
        &mut self,
        ui: &Ui,
        s: &mut Session,
        tile: &Arc<Tile>,
        index: usize,
        rect: Rect,
        open: &mut Option<VfsUri>,
    ) {
        let entry = &tile.entry;
        let id = Id::NULL.with(("gallery-tile", self.pane, entry.uri.as_str(), &entry.name));
        let response = ui.interact(rect, id, Sense::click_and_drag());
        let selected = s.gallery_is_selected(self.pane, tile);
        let usable = tile.usable();
        if response.drag_started() && usable {
            let picked = selected.then(|| fm_engine::file_cmds::selection_uris(s, self.pane));
            response.dnd_set_drag_payload(crate::dnd::DragPayload {
                sources: picked
                    .filter(|all| !all.is_empty())
                    .unwrap_or_else(|| vec![entry.uri.clone()]),
                origin: self.pane,
            });
        }
        // A folder takes the drop into it; a writable archive file has the items added to it.
        if usable && (entry.is_dir() || (entry.is_file() && s.is_archive_drop_target(&entry.uri))) {
            crate::dnd::register_zone(ui.ctx(), rect, entry.uri.clone(), crate::dnd::ZONE_ROW);
        }
        let modifiers = ui.input(|i| i.modifiers);
        if response.clicked() {
            self.events.push(if modifiers.shift {
                Event::Pick(index, Pick::Extend)
            } else if modifiers.command {
                Event::Pick(index, Pick::Toggle)
            } else if selected && self.selected == 1 && !response.double_clicked() {
                Event::Release
            } else {
                Event::Pick(index, Pick::Only)
            });
        }
        if response.secondary_clicked() {
            self.events.push(Event::Menu(index, selected));
        }
        let single = s.prefs.single_click_open && response.clicked() && modifiers.is_none();
        if response.double_clicked() || single {
            *open = crate::listing::open_target(s, entry);
        }
        let servers = |st: &fm_layout::PaneState| st.location.scheme() == fm_vfs::Scheme::Servers;
        if !usable {
            // No menu: every item in it would act on a path that is not this file.
            if response.secondary_clicked() {
                let _ = crate::listing::open_target(s, entry);
            }
        } else if s.layout.state(self.pane).is_some_and(servers) {
            crate::context_menu::attach_server(&response, s, &entry.name, &entry.uri, open);
        } else {
            crate::context_menu::attach(&response, s, &entry.uri, open);
        }
        self.paint(ui, s, tile, index, selected, &response);

        let mut relative = tile.relative();
        if entry.is_dir_like() {
            relative.push('/');
        }
        response.widget_info(|| WidgetInfo::selected(Role::ListItem, true, selected, &relative));
        let mut hover = match entry.meta.unusable {
            None => format!(
                "{relative}\n{}",
                fm_engine::item_cmds::display_path(&entry.uri)
            ),
            Some(reason) => format!(
                "{relative}\nCannot be opened, copied or changed here: {}.\nRename it from a \
                 terminal.",
                reason.explain()
            ),
        };
        if let Some(mark) = self.marks.mark(&entry.uri) {
            hover = format!("{hover}\nGit: {}", crate::git_marks::describe(mark));
        }
        response.on_hover_text(hover);
    }

    fn paint(
        &mut self,
        ui: &Ui,
        s: &Session,
        tile: &Tile,
        index: usize,
        selected: bool,
        response: &egui::Response,
    ) {
        let (tokens, m, entry, rect) = (self.tokens, self.m, &tile.entry, response.rect);
        let painter = ui.painter();
        if selected {
            painter.rect_filled(rect, tokens.corner_radius, tokens.selection_bg);
        } else if response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        }
        let cursor = self.focused && self.cursor == Some(index);
        if selected || cursor {
            let width = if cursor { 2.0 } else { 1.0 };
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                Stroke::new(tokens.border_width.max(width), tokens.accent),
                StrokeKind::Inside,
            );
        }
        let art = Rect::from_min_size(rect.min, vec2(m.cell, m.cell)).shrink(m.gap * 0.5);
        let pictures = shows_pictures(&entry.uri);
        let picture = if pictures {
            s.thumbs.get(entry, self.edge)
        } else {
            ThumbState::None
        };
        match picture {
            ThumbState::Ready(thumb) => self.picture(ui, s, entry, art, thumb),
            state => {
                let pending = matches!(state, ThumbState::Pending);
                self.waiting |= pending;
                self.missing |=
                    matches!(state, ThumbState::None) && pictures && ThumbService::candidate(entry);
                self.name_tile(ui, entry, art, pending);
            }
        }
        let color = if selected {
            tokens.selection_text
        } else if !tile.usable() {
            tokens.text_muted
        } else if let Some(tint) = self.marks.tint_of(self.marks.mark(&entry.uri), tokens) {
            tint
        } else if entry.is_dir_like() {
            tokens.accent_text
        } else {
            tokens.text
        };
        let mut job = egui::text::LayoutJob::simple(
            entry.display_name().to_string(),
            tokens.font(),
            color,
            (m.cell - 2.0 * m.gap).max(16.0),
        );
        job.wrap.max_rows = m.name_rows;
        job.wrap.break_anywhere = true;
        job.halign = Align::Center;
        let galley = painter.layout_job(job);
        let pos = pos2(
            rect.center().x - galley.rect.center().x,
            rect.min.y + m.cell + 1.0,
        );
        painter.galley(pos, galley, color);
    }

    fn picture(
        &mut self,
        ui: &Ui,
        s: &Session,
        entry: &fm_vfs::Entry,
        art: Rect,
        thumb: Arc<Thumb>,
    ) {
        let key = Arc::as_ptr(&thumb) as usize;
        let (_, texture) = self.cache.remove(&key).unwrap_or_else(|| {
            let image = egui::ColorImage::from_rgba_unmultiplied(
                [thumb.width as usize, thumb.height as usize],
                &thumb.rgba,
            );
            let name = format!("gallery-{}-{key}", self.pane);
            let texture = ui
                .ctx()
                .load_texture(name, image, egui::TextureOptions::LINEAR);
            (thumb.clone(), texture)
        });
        let size = vec2(thumb.width as f32, thumb.height as f32) * (art.width() / self.edge as f32);
        let at = Rect::from_center_size(art.center(), size);
        if classify(&entry.name) == ThumbKind::Svg {
            crate::content::svg_backdrop(ui, self.tokens, at, s.prefs.svg_background);
        }
        egui::Image::new((texture.id(), size)).paint_at(ui, at);
        self.used.insert(key, (thumb, texture));
    }

    /// A tile without a picture: the file type's symbol and extension.
    fn name_tile(&self, ui: &Ui, entry: &fm_vfs::Entry, art: Rect, pending: bool) {
        let tokens = self.tokens;
        let painter = ui.painter();
        let inner = art.shrink(self.m.gap * 0.5);
        let folder = entry.is_dir_like();
        if !folder {
            painter.rect_stroke(
                inner,
                tokens.corner_radius,
                Stroke::new(tokens.border_width, tokens.border),
                StrokeKind::Inside,
            );
        }
        if pending {
            painter.text(
                inner.center(),
                egui::Align2::CENTER_CENTER,
                "…",
                tokens.font(),
                tokens.text_muted,
            );
            return;
        }
        let kind = if folder {
            crate::filetype::Kind::Folder
        } else {
            crate::filetype::kind_of_name(&entry.name)
        };
        let size = (inner.width().min(inner.height()) * 0.6).max(12.0);
        let up = if folder { 0.0 } else { size * 0.14 };
        crate::filetype::paint(
            painter,
            kind,
            inner.center() - vec2(0.0, up),
            size,
            tokens.kind.of(kind),
        );
        if !folder && inner.height() >= 56.0 {
            painter.text(
                pos2(inner.center().x, inner.bottom() - 6.0),
                egui::Align2::CENTER_BOTTOM,
                type_label(&entry.name),
                tokens.font(),
                tokens.text_muted,
            );
        }
    }
}

#[cfg(test)]
mod tests;
