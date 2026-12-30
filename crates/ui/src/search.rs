//! The Find Files window: a form (folder, name pattern, text inside files, hidden files), the
//! live status of the background walk, its virtualized results and, in a search for text, the
//! selected file with its matches. Every action is a command: `search.start`/`stop`/`close`,
//! `search.preview.*`, `file.open`, `file.reveal`, `file.copy_path`.

use egui::{Context, Id, RichText};
use fm_engine::Session;
use fm_engine::goto_cmds::{Suggestion, SuggestionKind};
use fm_engine::item_cmds::display_path;
use fm_engine::search_cmds::Hits;
use fm_engine::search_preview::{self, View};
use fm_vfs::{EntryKind, VfsUri};
use serde_json::json;

use crate::listing::human_size;
use crate::theme::Tokens;

/// The form as typed; the engine only sees it when a search starts.
#[derive(Clone, Default)]
struct Draft {
    root: String,
    name: String,
    content: String,
    hidden: bool,
    /// The engine root this draft last copied, so `search.open` on another folder refreshes it.
    synced_root: Option<String>,
    /// The result last clicked, by address: it stays selected when the list is re-sorted.
    selected: Option<VfsUri>,
    /// The search `selected` was found by: another one clears it.
    run: u64,
    /// A row had the keyboard when it was last drawn.
    row_focused: bool,
    /// The window was high enough for the file view when last drawn.
    view_fits: bool,
    /// Give this result's row the keyboard, and scroll to this one, when they are drawn.
    focus_row: Option<VfsUri>,
    scroll_to: Option<usize>,
    focus: bool,
    /// Folder suggestions under Look in, as in a Files pane's location bar: shown once the
    /// user types there (or presses Down), hidden by Esc, Enter on a recent place, or
    /// leaving the field.
    hints: Vec<Suggestion>,
    hints_for: Option<String>,
    hints_complete: bool,
    hints_active: bool,
    hint_selected: Option<usize>,
    /// Put the caret at the end of Look in (after a suggestion filled it) and keep focus there.
    folder_caret_end: bool,
    folder_focus: bool,
}

fn folder_id() -> Id {
    Id::NULL.with("fm-search-folder")
}

impl Draft {
    /// Select the result that many rows further on; the first one when none was selected.
    fn move_selection(&mut self, search: &fm_engine::search_cmds::Search, step: Step) {
        let Some(last) = search.shown().checked_sub(1) else {
            return;
        };
        let now = self.selected.as_ref().and_then(|uri| search.position(uri));
        let row = match (step, now) {
            (Step::First, _) => 0,
            (Step::Last, _) => last,
            (Step::By(_), None) => 0,
            (Step::By(by), Some(now)) => now.saturating_add_signed(by).min(last),
        };
        if let Some(entry) = search.result(row) {
            if self.row_focused {
                self.focus_row = Some(entry.uri.clone());
            }
            self.selected = Some(entry.uri);
            self.scroll_to = Some(row);
        }
    }

    /// Take suggestion `i` into Look in. A folder keeps the list open on its sub-folders;
    /// a recent place closes it.
    fn accept_hint(&mut self, i: usize) {
        let Some(hint) = self.hints.get(i).cloned() else {
            return;
        };
        self.set_folder(hint.text);
        self.hints_active = hint.kind == SuggestionKind::Dir;
    }

    fn set_folder(&mut self, text: String) {
        self.root = text;
        self.hint_selected = None;
        self.folder_caret_end = true;
        self.folder_focus = true;
    }

    /// Keys for the open suggestion list while Look in has the keyboard: arrows move the
    /// highlight, Tab completes, Enter takes the highlighted one, Esc closes the list. Taken
    /// before the field and the window see them.
    fn hint_keys(&mut self, ctx: &Context) {
        use egui::{Key, Modifiers};
        if !ctx.memory(|m| m.has_focus(folder_id())) {
            return;
        }
        if !self.hints_active {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
                self.hints_active = true;
            }
            return;
        }
        if self.hints.is_empty() {
            return;
        }
        let highlighted = self.hint_selected.is_some();
        let (esc, enter, tab, up, down) = ctx.input_mut(|i| {
            (
                i.consume_key(Modifiers::NONE, Key::Escape),
                highlighted && i.consume_key(Modifiers::NONE, Key::Enter),
                i.consume_key(Modifiers::NONE, Key::Tab),
                i.consume_key(Modifiers::NONE, Key::ArrowUp),
                i.consume_key(Modifiers::NONE, Key::ArrowDown),
            )
        });
        let len = self.hints.len();
        if esc {
            self.hints_active = false;
            self.hint_selected = None;
        }
        if down {
            self.hint_selected = crate::locationbar::step_highlight(self.hint_selected, len, 1);
        }
        if up {
            self.hint_selected = crate::locationbar::step_highlight(self.hint_selected, len, -1);
        }
        if tab {
            match crate::locationbar::tab_completion(&self.root, &self.hints, self.hint_selected) {
                Some(text) => self.set_folder(text),
                None => {
                    self.hint_selected =
                        crate::locationbar::step_highlight(self.hint_selected, len, 1);
                }
            }
        }
        if enter && let Some(i) = self.hint_selected {
            self.accept_hint(i);
        }
    }
}

fn draft_id() -> Id {
    Id::NULL.with("fm-search-draft")
}

/// Render the window while `s.search` is open. Call once per frame.
pub fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    if let Some(search) = s.search.as_mut() {
        search.refresh_view(std::time::Instant::now());
    }
    let Some(search) = s.search.as_ref() else {
        ctx.data_mut(|d| d.remove_temp::<Draft>(draft_id()));
        return;
    };
    // Minimised: the Activity panel shows it; the form and its draft stay as they were.
    if search.minimized {
        return;
    }
    let status = search.status();
    let engine_root = search.query.root.as_ref().map(display_path);
    let mut draft = ctx
        .data_mut(|d| d.get_temp::<Draft>(draft_id()))
        .unwrap_or_else(|| Draft {
            name: search.query.name.clone(),
            content: search.query.content.clone(),
            hidden: search.query.hidden,
            focus: true,
            ..Draft::default()
        });
    if draft.synced_root != engine_root {
        draft.root = engine_root.clone().unwrap_or_default();
        draft.synced_root = engine_root;
        draft.focus = true;
    }
    if status.running {
        ctx.request_repaint_after(std::time::Duration::from_millis(100));
    }
    if draft.run != search.run_number() {
        draft.run = search.run_number();
        draft.selected = None;
    }
    // What the buttons below the list act on: only a result that is listed now.
    let target = draft
        .selected
        .as_ref()
        .and_then(|uri| Some((uri.clone(), search.listed(uri)? == EntryKind::Dir)));
    let for_text = search.for_text();
    let by_matches = search.by_matches;
    let recent = s.recent_searches();
    let shown = search.shown();
    let sort = search.sort.clone();
    let mut filter = search.filter.clone();
    let mut open = true;
    let mut command: Option<(&'static str, serde_json::Value)> = None;
    let mut start = false;
    if draft.hints_active
        && (draft.hints_for.as_deref() != Some(draft.root.as_str()) || !draft.hints_complete)
    {
        let (hints, complete) = s.folder_suggestions(&draft.root);
        draft.hints = hints;
        draft.hints_complete = complete;
        draft.hints_for = Some(draft.root.clone());
        if draft.hint_selected.is_some_and(|i| i >= draft.hints.len()) {
            draft.hint_selected = None;
        }
        if !complete {
            ctx.request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
    draft.hint_keys(ctx);
    let mut close_requested = false;
    let mut filter_change: Option<String> = None;
    let id = Id::NULL.with("fm-search");
    if crate::dialog_style::close_on_escape(ctx, id, &mut open) {
        close_requested = true;
    }
    let keys = list_keys(ctx, id, &draft, for_text);
    if let Some(key) = keys {
        match key {
            ListKey::Open => command = target.as_ref().map(|(uri, dir)| open_command(uri, *dir)),
            ListKey::Next => command = Some(("search.preview.next", serde_json::Value::Null)),
            ListKey::Previous => {
                command = Some(("search.preview.previous", serde_json::Value::Null));
            }
            ListKey::Move(by) => {
                if let Some(search) = &s.search {
                    draft.move_selection(search, by);
                }
            }
        }
    }
    let mut view_shown = false;
    crate::dialog_style::window(ctx, tokens, id, "Find Files", &mut open)
        .resizable(true)
        .default_size([780.0, 660.0])
        .title_bar(false)
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            // Own title bar so it can carry Minimize next to Close; dragging the window works anywhere.
            ui.horizontal(|ui| {
                let width = ui.available_width();
                let (minimize, close) = ui
                    .allocate_ui_with_layout(
                        egui::vec2(width, 24.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            let close = title_button(ui, tokens, "Close window", true);
                            let minimize = title_button(ui, tokens, "Minimize window", false);
                            (minimize, close)
                        },
                    )
                    .inner;
                let bar =
                    egui::Rect::from_min_size(ui.min_rect().left_top(), egui::vec2(width, 24.0));
                ui.painter().text(
                    bar.center(),
                    egui::Align2::CENTER_CENTER,
                    "Find Files",
                    egui::FontId::proportional(tokens.font_size + 2.0),
                    tokens.text,
                );
                if minimize.clicked() {
                    command = Some(("search.minimize", serde_json::Value::Null));
                }
                if close.clicked() {
                    close_requested = true;
                }
            });
            ui.separator();
            ui.spacing_mut().item_spacing.y = 8.0;
            // In a small window or on a small screen the form scrolls, so the list and its buttons
            // stay in view.
            let screen = ui.ctx().content_rect().height();
            let others_id = Id::NULL.with("fm-search-besides-form");
            let others = ui
                .data(|d| d.get_temp::<f32>(others_id))
                .unwrap_or(0.0);
            let rest_id = Id::NULL.with("fm-search-below-form");
            let rest = ui
                .data(|d| d.get_temp::<f32>(rest_id))
                .unwrap_or(140.0);
            let form_room = (screen - others).min(ui.available_height() - rest - 1.0) - LIST_MIN;
            let form_top = ui.cursor().top();
            let form_area = egui::ScrollArea::vertical()
                .id_salt("fm-search-form")
                .auto_shrink([false, true])
                .max_height(form_room.max(LIST_MIN))
                .show(ui, |ui| form(ui, tokens, &mut draft, &recent, status.running));
            // From the cursor: the area itself reports the height it could have had.
            let form_bottom = ui.cursor().top() - ui.spacing().item_spacing.y;
            let form_height = form_bottom - form_top;
            match form_area.inner {
                Some(FormAction::Start) => start = true,
                Some(FormAction::Run(id, params)) => command = Some((id, params)),
                None => {}
            }
            ui.separator();
            ui.horizontal(|ui| {
                let field = ui
                    .allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 28.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            if for_text && view_button(ui, s.prefs.search_view, draft.view_fits) {
                                command = Some(("search.preview.show", serde_json::Value::Null));
                            }
                            let field = ui
                                .add(
                                    egui::TextEdit::singleline(&mut filter)
                                        .hint_text("Filter results")
                                        .margin(egui::vec2(8.0, 6.0))
                                        .desired_width(200.0),
                                )
                                .on_hover_text(
                                    "Show only results whose name matches: text, or * ? [a-z]; separate alternatives with ;",
                                );
                            field.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::TextInput,
                                    true,
                                    "Filter results",
                                )
                            });
                            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                                if status.running {
                                    ui.add(crate::spinner::Spinner::new());
                                }
                                let mut line = status_line(&status, for_text);
                                if !filter.trim().is_empty() && status.found > 0 {
                                    line = format!("{shown} of {line}");
                                }
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(line)
                                            .font(egui::FontId::proportional(tokens.font_size - 1.0))
                                            .color(tokens.text_muted),
                                    )
                                    .truncate(),
                                );
                            });
                            field
                        },
                    )
                    .inner;
                if field.changed() {
                    filter_change = Some(filter.clone());
                }
            });
            if let Some(err) = &status.error {
                ui.label(RichText::new(err).color(tokens.error));
            }
            // The list and the file view take what the window leaves them, so dragging its edge
            // makes them higher or lower. Never so high that the buttons leave the screen.
            let around_id = Id::NULL.with("fm-search-around-list");
            let around = ui
                .data(|d| d.get_temp::<f32>(around_id))
                .unwrap_or(440.0);
            let below_id = Id::NULL.with("fm-search-below-list");
            let below = ui
                .data(|d| d.get_temp::<f32>(below_id))
                .unwrap_or(80.0);
            let area_top = ui.cursor().top();
            // Half a point free: the window must not grow by a rounding.
            let area_height = (ui.available_height() - below - 0.5)
                .min(screen - around)
                .max(LIST_MIN);
            // The file view gives way before the list does.
            let view_fits =
                area_height >= LIST_WITH_VIEW + SPLIT + f32::from(search_preview::MIN_HEIGHT);
            let view_height = (for_text && s.prefs.search_view && view_fits).then(|| {
                f32::from(s.prefs.search_view_height).clamp(
                    f32::from(search_preview::MIN_HEIGHT),
                    area_height - LIST_WITH_VIEW - SPLIT,
                )
            });
            view_shown = view_height.is_some();
            draft.view_fits = view_fits;
            let list_height = area_height - view_height.map_or(0.0, |h| h + SPLIT);
            let row_height = tokens.row_height + 6.0;
            egui::Frame::new()
                .fill(tokens.bg)
                .stroke(egui::Stroke::new(tokens.border_width, tokens.border))
                .corner_radius(tokens.corner_radius)
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(ui.available_width(), list_height));
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let widths = Widths::measure(ui, tokens, for_text);
                    let (head, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), row_height),
                        egui::Sense::hover(),
                    );
                    if let Some(key) = header(ui, tokens, head, widths, sort.as_ref(), by_matches) {
                        command = Some(("search.sort", json!({ "key": key })));
                    }
                    let list_height = list_height - row_height;
                    if shown == 0 {
                        ui.allocate_ui(egui::vec2(ui.available_width(), list_height), |ui| {
                            ui.centered_and_justified(|ui| {
                                crate::dialog_style::hint(
                                    ui,
                                    tokens,
                                    if status.found > 0 {
                                        "No results match the filter"
                                    } else if status.running {
                                        "Searching…"
                                    } else {
                                        "No results"
                                    },
                                );
                            });
                        });
                        return;
                    }
                    let place = Id::NULL.with("search-top-row");
                    let pitch = row_height + ui.spacing().item_spacing.y;
                    let area = egui::ScrollArea::vertical()
                        .id_salt("fm-search-results")
                        .auto_shrink([false, false])
                        .max_height(list_height);
                    let area = crate::scrollkit::keep_top_row(ui, area, place, pitch);
                    let offset_id = Id::NULL.with("fm-search-offset");
                    let area = match draft.scroll_to.take() {
                        Some(row) => {
                            let old = ui
                                .data(|d| d.get_temp::<f32>(offset_id))
                                .unwrap_or(0.0);
                            let top = row as f32 * pitch;
                            let least = (top + pitch - list_height).max(0.0);
                            area.vertical_scroll_offset(old.clamp(least, top.max(least)))
                        }
                        None => area,
                    };
                    draft.row_focused = false;
                    let output = area
                        .show_rows(ui, row_height, shown, |ui, range| {
                            for i in range {
                                let Some((entry, hits)) = search_result(s, i) else {
                                    continue;
                                };
                                let dir = entry.kind == EntryKind::Dir;
                                let uri = entry.uri.to_string();
                                let response = result_row(
                                    ui,
                                    tokens,
                                    (&entry, hits),
                                    row_height,
                                    widths,
                                    draft.selected.as_ref() == Some(&entry.uri),
                                );
                                if draft.focus_row.as_ref() == Some(&entry.uri) {
                                    draft.focus_row = None;
                                    response.request_focus();
                                }
                                if response.has_focus() {
                                    draft.row_focused = true;
                                    // Up and Down move the selection, not the focus.
                                    let keep = egui::EventFilter {
                                        vertical_arrows: true,
                                        ..Default::default()
                                    };
                                    ui.memory_mut(|m| m.set_focus_lock_filter(response.id, keep));
                                }
                                if response.clicked()
                                    || response.secondary_clicked()
                                    || response.gained_focus()
                                {
                                    draft.selected = Some(entry.uri.clone());
                                }
                                response.context_menu(|ui| {
                                    let sources = json!({ "sources": [&uri] });
                                    let items: [(&str, &str, serde_json::Value); 7] = [
                                        ("Open", "file.open", json!({ "uri": &uri })),
                                        (
                                            "Open With…",
                                            "file.open_with.dialog",
                                            json!({ "uri": &uri }),
                                        ),
                                        (
                                            "Open in Content",
                                            "search.preview.open",
                                            json!({ "uri": &uri }),
                                        ),
                                        ("Show in Files", "file.reveal", json!({ "uri": &uri })),
                                        ("Copy Path", "file.copy_path", sources.clone()),
                                        ("Copy Name", "file.copy_name", sources.clone()),
                                        ("Properties", "file.properties", sources),
                                    ];
                                    for (label, id, params) in items {
                                        if dir && id == "search.preview.open" {
                                            continue;
                                        }
                                        if matches!(label, "Copy Path" | "Properties") {
                                            ui.separator();
                                        }
                                        if ui
                                            .button(label)
                                            .on_hover_text(format!("{label} for this result"))
                                            .clicked()
                                        {
                                            command = Some((id, params));
                                            ui.close();
                                        }
                                    }
                                });
                                if response.double_clicked() {
                                    command = Some(open_command(&entry.uri, dir));
                                }
                            }
                        });
                    crate::scrollkit::remember_top_row(ui, place, pitch, &output);
                    ui.data_mut(|d| d.insert_temp(offset_id, output.state.clamped_offset().y));
                });
            if let Some(height) = view_height {
                if let Some(height) = split_line(ui, tokens, height) {
                    command = Some(("search.preview.resize", json!({ "height": height })));
                }
                let size = egui::vec2(ui.available_width(), height);
                let layout = egui::Layout::top_down(egui::Align::Min);
                // In a place of its own: long lines and names never widen the window.
                let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                let mut place = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("fm-search-file-view")
                        .max_rect(rect)
                        .layout(layout),
                );
                if let Some(id) = file_view(&mut place, tokens, s) {
                    command = Some((id, serde_json::Value::Null));
                }
            }
            ui.separator();
            if let Some(chosen) = actions(ui, target.as_ref()) {
                command = Some(chosen);
            }
            // From the cursor: the content of a resizable window spans all of it.
            let bottom = ui.cursor().top() - ui.spacing().item_spacing.y;
            let after = bottom - area_top - area_height;
            // The window's own margin and a little air above and below it.
            let used = bottom - ui.min_rect().top() - area_height + 48.0;
            let besides = area_top - form_bottom + after;
            if (used - around).abs() > 0.5
                || (after - below).abs() > 0.5
                || (besides - rest).abs() > 0.5
            {
                ui.data_mut(|d| {
                    d.insert_temp(around_id, used);
                    d.insert_temp(below_id, after);
                    d.insert_temp(rest_id, besides);
                    d.insert_temp(others_id, used - form_height);
                });
                ui.ctx().request_repaint();
            }
        });
    if close_requested {
        open = false;
    }
    if start && open {
        draft.selected = None;
        let mut params = json!({
            "name": draft.name.trim(),
            "content": draft.content,
            "hidden": draft.hidden,
        });
        if !draft.root.trim().is_empty()
            && let Some(obj) = params.as_object_mut()
        {
            obj.insert("root".into(), json!(draft.root.trim()));
        }
        s.dispatch_or_notice("search.start", &params);
        draft.synced_root = s
            .search
            .as_ref()
            .and_then(|x| x.query.root.as_ref())
            .map(display_path);
    }
    if let Some(text) = filter_change.filter(|_| open) {
        s.dispatch_or_notice("search.filter", &json!({ "text": text }));
    }
    if let Some((id, params)) = command.filter(|_| open) {
        s.dispatch_or_notice(id, &params);
    }
    // The file view follows the selection; hidden, it reads nothing.
    let wanted = draft.selected.as_ref().filter(|_| view_shown);
    let differs = s.search.as_ref().is_some_and(|x| {
        let wanted = wanted.filter(|uri| x.listed(uri).is_some());
        x.for_text() && x.run_number() == draft.run && x.preview.selected() != wanted
    });
    if differs {
        let listed = wanted
            .filter(|uri| s.search.as_ref().is_some_and(|x| x.listed(uri).is_some()))
            .map(ToString::to_string);
        s.dispatch_or_notice("search.preview.select", &json!({ "uri": listed }));
        ctx.request_repaint();
    }
    ctx.data_mut(|d| d.insert_temp(draft_id(), draft));
    if !open {
        s.dispatch_or_notice("search.close", &serde_json::Value::Null);
    }
}

/// The least the list, and the form above it, take on a very small screen.
const LIST_MIN: f32 = 72.0;
/// The least the list keeps when the file view is below it.
const LIST_WITH_VIEW: f32 = 110.0;
/// The line between them, which can be dragged.
const SPLIT: f32 = 12.0;

/// A key for the results, when no field or button has the keyboard.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ListKey {
    Open,
    Next,
    Previous,
    Move(Step),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    By(isize),
    First,
    Last,
}

fn list_keys(ctx: &Context, window: Id, draft: &Draft, for_text: bool) -> Option<ListKey> {
    use egui::{Key, Modifiers};
    if !crate::dialog_style::is_top(ctx, window) || egui::Popup::is_any_open(ctx) {
        return None;
    }
    let mut keys = Vec::new();
    if for_text {
        // Shift first: the plain key would match it as well.
        keys.push((Modifiers::SHIFT, Key::F3, ListKey::Previous));
        keys.push((Modifiers::NONE, Key::F3, ListKey::Next));
    }
    if draft.row_focused || ctx.memory(|m| m.focused()).is_none() {
        for (key, act) in [
            (Key::ArrowUp, ListKey::Move(Step::By(-1))),
            (Key::ArrowDown, ListKey::Move(Step::By(1))),
            (Key::PageUp, ListKey::Move(Step::By(-10))),
            (Key::PageDown, ListKey::Move(Step::By(10))),
            (Key::Home, ListKey::Move(Step::First)),
            (Key::End, ListKey::Move(Step::Last)),
            (Key::Enter, ListKey::Open),
        ] {
            keys.push((Modifiers::NONE, key, act));
        }
    }
    ctx.input_mut(|i| {
        keys.into_iter()
            .find(|(modifiers, key, _)| i.consume_key(*modifiers, *key))
            .map(|(_, _, act)| act)
    })
}

/// Shows or hides the file view; true when it was pressed.
fn view_button(ui: &mut egui::Ui, on: bool, fits: bool) -> bool {
    let tip = match (on, fits) {
        (true, true) => "Hide the file view",
        (true, false) => "The file view needs a higher window",
        (false, _) => "Show the selected file below the list",
    };
    // As high as the fields beside it.
    let side = crate::kit::button_height(ui);
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 4.0;
        ui.spacing_mut().interact_size.y = side;
        crate::kit::icon_toggle(ui, on, crate::kit::Glyph::Eye, tip).clicked()
    })
    .inner
}

/// The line between the list and the file view: drag it, or press Up and Down on it, to give
/// the view another height, which is returned.
fn split_line(ui: &mut egui::Ui, tokens: &Tokens, height: f32) -> Option<u16> {
    let gap = ui.spacing().item_spacing.y;
    ui.add_space(-gap);
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), SPLIT),
        egui::Sense::click_and_drag(),
    );
    ui.add_space(-gap);
    let hot = response.hovered() || response.dragged() || response.has_focus();
    ui.painter().hline(
        rect.center().x - 24.0..=rect.center().x + 24.0,
        rect.center().y,
        egui::Stroke::new(3.0, if hot { tokens.accent } else { tokens.border }),
    );
    response.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Splitter, true, "Resize the file view")
    });
    let mut wanted = response
        .dragged()
        .then(|| response.interact_pointer_pos())
        .flatten()
        .map(|at| rect.center().y + height - at.y);
    if response.has_focus() {
        let keep = egui::EventFilter {
            vertical_arrows: true,
            ..Default::default()
        };
        ui.memory_mut(|m| m.set_focus_lock_filter(response.id, keep));
        let (up, down) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
            )
        });
        if up || down {
            wanted = Some(height + if up { 20.0 } else { -20.0 });
        }
    }
    response
        .on_hover_cursor(egui::CursorIcon::ResizeVertical)
        .on_hover_text("Drag to make the file view higher or lower");
    let wanted = wanted?.clamp(
        f32::from(search_preview::MIN_HEIGHT),
        f32::from(search_preview::MAX_HEIGHT),
    );
    ((wanted - height).abs() >= 1.0).then_some(wanted.round() as u16)
}

/// The selected file with its matches. Returns the command of a button that was pressed.
fn file_view(ui: &mut egui::Ui, tokens: &Tokens, s: &Session) -> Option<&'static str> {
    use crate::kit::Glyph;
    let search = s.search.as_ref()?;
    let preview = &search.preview;
    let view = preview.view();
    let mut command = None;
    let page = match &view {
        View::Page(page) => Some(*page),
        _ => None,
    };
    let count = page.map_or(0, |p| p.matches.hits.len());
    ui.spacing_mut().item_spacing.y = 4.0;
    let row = crate::theme::MIN_TARGET.max(tokens.font_size * 1.7);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), row),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            ui.set_min_height(row);
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.add_enabled_ui(count > 1, |ui| {
                for (glyph, name, id) in [
                    (Glyph::Down, "Next match (F3)", "search.preview.next"),
                    (
                        Glyph::Up,
                        "Previous match (Shift+F3)",
                        "search.preview.previous",
                    ),
                ] {
                    if crate::tab_strip::quiet_icon(ui, tokens, glyph, name).clicked() {
                        command = Some(id);
                    }
                }
            });
            if let Some(page) = page {
                let text = place_text(page, preview.current());
                let label = ui.label(tokens.muted(text));
                // Said when stepping, not the whole file.
                ui.ctx().accesskit_node_builder(label.id, |node| {
                    node.set_live(egui::accesskit::Live::Polite);
                });
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                if let Some(uri) = preview.selected() {
                    let name = uri.file_name().unwrap_or_default();
                    let text = RichText::new(name).strong().color(tokens.text);
                    ui.add(egui::Label::new(text).truncate())
                        .on_hover_text(name);
                    let folder = uri.parent().map(|p| display_path(&p)).unwrap_or_default();
                    ui.add(egui::Label::new(tokens.muted(folder.clone())).truncate())
                        .on_hover_text(folder);
                }
            });
        },
    );
    let name = preview.selected().map(|uri| {
        let place = page
            .filter(|_| count > 0)
            .map(|p| place_text(p, preview.current()));
        format!(
            "Preview of {}{}",
            uri.file_name().unwrap_or_default(),
            place.map(|p| format!(", match {p}")).unwrap_or_default()
        )
    });
    let frame = egui::Frame::new()
        .fill(tokens.bg)
        .stroke(egui::Stroke::new(tokens.border_width, tokens.border))
        .corner_radius(tokens.corner_radius)
        .inner_margin(egui::Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.set_clip_rect(ui.clip_rect().intersect(ui.max_rect()));
            let say = |ui: &mut egui::Ui, text: &str| {
                ui.centered_and_justified(|ui| ui.label(tokens.muted(text)));
            };
            match view {
                View::Nothing => say(ui, "Select a file to see its matches"),
                View::Loading => {
                    say(ui, "Loading…");
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(30));
                }
                View::Failed(why) => say(ui, why),
                View::Page(page) => {
                    let reveal = (search.run_number() << 32) | preview.reveal();
                    crate::content::marked_text(
                        ui,
                        tokens,
                        &page.doc,
                        &page.matches,
                        preview.current(),
                        reveal,
                    );
                }
            }
        });
    if let Some(name) = name {
        ui.ctx().accesskit_node_builder(frame.response.id, |node| {
            node.set_role(egui::accesskit::Role::Group);
            node.set_label(name);
            node.set_read_only();
        });
    }
    command
}

/// "2 of 14, line 11", and whether the end of the file is missing.
fn place_text(page: &search_preview::Page, current: usize) -> String {
    let part = if page.cut {
        " · only the first part of the file"
    } else {
        ""
    };
    match page.matches.hits.get(current) {
        Some(hit) => format!(
            "{} of {}, line {}{part}",
            current + 1,
            page.matches.total,
            page.doc.file_line_of(hit.segment) + 1
        ),
        None => format!("No matches any more{part}"),
    }
}

/// Open a result: a folder is shown in the Files pane.
fn open_command(uri: &VfsUri, dir: bool) -> (&'static str, serde_json::Value) {
    let id = if dir { "file.reveal" } else { "file.open" };
    (id, json!({ "uri": uri.to_string() }))
}

/// The buttons below the list, for the selected result (`target`: its address, and whether it
/// is a folder). Without one they are off.
fn actions(
    ui: &mut egui::Ui,
    target: Option<&(VfsUri, bool)>,
) -> Option<(&'static str, serde_json::Value)> {
    use crate::kit::{self, Glyph};
    let on = target.is_some();
    let tip = |text: &'static str| if on { text } else { "Select a result first" };
    let (mut open, mut content, mut reveal, mut copy) = (false, false, false, false);
    let file = target.is_some_and(|(_, dir)| !dir);
    ui.horizontal_wrapped(|ui| {
        open = kit::primary(
            ui,
            on,
            Glyph::External,
            "Open",
            tip("Open the selected result"),
        )
        .clicked();
        content = kit::button_enabled(
            ui,
            file,
            Glyph::Eye,
            "Open in Content",
            if on && !file {
                "Select a file first"
            } else {
                tip("Show it in a Content pane, at the match shown here")
            },
        )
        .clicked();
        reveal = kit::button_enabled(
            ui,
            on,
            Glyph::Target,
            "Show in Files",
            tip("Select it in the Files pane, in its folder"),
        )
        .clicked();
        copy = kit::button_enabled(
            ui,
            on,
            Glyph::Copy,
            "Copy Path",
            tip("Copy the full path of the selected result"),
        )
        .clicked();
    });
    let (uri, dir) = target?;
    if open {
        Some(open_command(uri, *dir))
    } else if content && !dir {
        Some(("search.preview.open", json!({ "uri": uri.to_string() })))
    } else if reveal {
        Some(("file.reveal", json!({ "uri": uri.to_string() })))
    } else if copy {
        Some(("file.copy_path", json!({ "sources": [uri.to_string()] })))
    } else {
        None
    }
}

/// What the form asks for.
enum FormAction {
    Start,
    Run(&'static str, serde_json::Value),
}

fn caption_font(tokens: &Tokens) -> egui::FontId {
    egui::FontId::proportional(tokens.font_size - 1.0)
}

/// The room `labels` need beside their fields, so the fields below each other line up.
fn caption_width(ui: &egui::Ui, tokens: &Tokens, labels: &[&str]) -> f32 {
    let width = |text: &&str| {
        ui.painter()
            .layout_no_wrap(text.to_string(), caption_font(tokens), tokens.text_muted)
            .size()
            .x
    };
    labels.iter().map(width).fold(0.0, f32::max).ceil()
}

/// `label` in a space `width` wide, then its field on the same line.
fn beside_caption<R>(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    width: f32,
    add: impl FnOnce(&mut egui::Ui, Id) -> R,
) -> R {
    let height = crate::kit::button_height(ui);
    let row = egui::vec2(ui.available_width(), height);
    let layout = egui::Layout::left_to_right(egui::Align::Center);
    ui.allocate_ui_with_layout(row, layout, |ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let caption = ui
            .allocate_ui_with_layout(egui::vec2(width, height), layout, |ui| {
                ui.set_min_width(width);
                ui.label(
                    RichText::new(label)
                        .font(caption_font(tokens))
                        .color(tokens.text_muted),
                )
            })
            .inner;
        add(ui, caption.id)
    })
    .inner
}

/// A labelled text field; true when Enter was pressed in it.
fn field(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    (label, width): (&str, f32),
    text: &mut String,
    hint: &str,
    tip: &str,
    focus: bool,
) -> bool {
    beside_caption(ui, tokens, label, width, |ui, caption| {
        let r = ui
            .add(
                egui::TextEdit::singleline(text)
                    .hint_text(hint)
                    .margin(egui::vec2(8.0, 6.0))
                    .desired_width(f32::INFINITY),
            )
            .labelled_by(caption)
            .on_hover_text(tip);
        if focus {
            r.request_focus();
        }
        r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))
    })
}

/// Name beside Look in, then Containing beside the options and Search; one below the other
/// where that does not fit.
fn form(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    draft: &mut Draft,
    recent: &[fm_engine::search_cmds::SavedSearch],
    running: bool,
) -> Option<FormAction> {
    // As wide as the options and buttons were last drawn.
    let options_id = Id::NULL.with("fm-search-options-width");
    let options_w = ui
        .data(|d| d.get_temp::<f32>(options_id))
        .unwrap_or(tokens.font_size * 25.0);
    let wide = (ui.available_width() - ui.spacing().item_spacing.x) / 2.0 >= options_w;
    let labels: &[&str] = if wide {
        &["Name", "Containing"]
    } else {
        &["Name", "Look in", "Containing"]
    };
    let caption = caption_width(ui, tokens, labels);
    let name = |ui: &mut egui::Ui, draft: &mut Draft| {
        let focus = std::mem::take(&mut draft.focus);
        field(
            ui,
            tokens,
            ("Name", caption),
            &mut draft.name,
            "*.txt; report*",
            "Names containing this text, or matching * ? [a-z]; separate alternatives with ;",
            focus,
        )
    };
    let containing = |ui: &mut egui::Ui, draft: &mut Draft| {
        field(
            ui,
            tokens,
            ("Containing", caption),
            &mut draft.content,
            "text inside files",
            "Only files containing this text (case-insensitive; binary files are skipped)",
            false,
        )
    };
    let mut submit = false;
    let mut action = None;
    if wide {
        ui.columns(2, |cols| {
            if let [left, right] = cols {
                submit |= name(left, draft);
                let caption = caption_width(right, tokens, &["Look in"]);
                submit |= look_in(right, tokens, draft, caption);
            }
        });
        ui.columns(2, |cols| {
            if let [left, right] = cols {
                submit |= containing(left, draft);
                action = options(right, tokens, draft, recent, running, submit, options_id);
            }
        });
    } else {
        submit |= name(ui, draft);
        submit |= look_in(ui, tokens, draft, caption);
        submit |= containing(ui, draft);
        action = options(ui, tokens, draft, recent, running, submit, options_id);
    }
    action
}

/// Include hidden, Recent and Search or Stop, at the right end where there is room.
fn options(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    draft: &mut Draft,
    recent: &[fm_engine::search_cmds::SavedSearch],
    running: bool,
    submit: bool,
    width_id: Id,
) -> Option<FormAction> {
    let mut action = None;
    let known = ui.data(|d| d.get_temp::<f32>(width_id));
    let spare = ui.available_width() - known.unwrap_or(tokens.font_size * 25.0);
    let gap = ui.spacing().item_spacing.x;
    ui.horizontal_wrapped(|ui| {
        let hidden = ui
            .checkbox(&mut draft.hidden, "Include hidden")
            .on_hover_text("Also search hidden files and folders");
        if spare > 0.5 {
            // The checkbox stays at the left, the buttons go right.
            ui.add_space(spare);
        }
        let mut width = hidden.rect.width() + gap;
        let recent_button = ui
            .add_enabled_ui(!recent.is_empty() && !running, |ui| {
                ui.menu_button("Recent", |ui| {
                    for (index, saved) in recent.iter().enumerate() {
                        if ui
                            .button(saved.label())
                            .on_hover_text("Run this search again")
                            .clicked()
                        {
                            draft.root = saved.root.clone();
                            draft.synced_root = Some(saved.root.clone());
                            draft.name = saved.name.clone();
                            draft.content = saved.content.clone();
                            draft.hidden = saved.hidden;
                            action = Some(FormAction::Run(
                                "search.history.run",
                                json!({ "index": index }),
                            ));
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui
                        .button("Clear recent searches")
                        .on_hover_text("Forget all saved recent searches")
                        .clicked()
                    {
                        action = Some(FormAction::Run(
                            "search.history.clear",
                            serde_json::Value::Null,
                        ));
                        ui.close();
                    }
                })
                .response
                .on_hover_text("Run one of your last 20 searches again")
            })
            .inner;
        width += recent_button.rect.width() + gap;
        let ready = !draft.name.trim().is_empty() || !draft.content.is_empty();
        let button = if running {
            let stop = crate::kit::button(ui, crate::kit::Glyph::Cross, "Stop", "Stop searching");
            if stop.clicked() {
                action = Some(FormAction::Run("search.stop", serde_json::Value::Null));
            }
            stop
        } else {
            let search = crate::kit::primary(
                ui,
                ready,
                crate::kit::Glyph::Search,
                "Search",
                "Start searching with these criteria (Enter)",
            );
            if search.clicked() || (submit && ready) {
                action = Some(FormAction::Start);
            }
            search
        };
        width += button.rect.width();
        if known.is_none_or(|w| (w - width).abs() > 0.5) {
            ui.data_mut(|d| d.insert_temp(width_id, width));
            ui.ctx().request_repaint();
        }
    });
    action
}

/// The folder to search in, with the location bar's suggestions; true when Enter was pressed.
fn look_in(ui: &mut egui::Ui, tokens: &Tokens, draft: &mut Draft, width: f32) -> bool {
    let tip =
        "The folder to search below. Type to see its sub-folders and recent places; Tab completes";
    let r = beside_caption(ui, tokens, "Look in", width, |ui, caption| {
        ui.add(
            egui::TextEdit::singleline(&mut draft.root)
                .id(folder_id())
                .hint_text("folder")
                .margin(egui::vec2(8.0, 6.0))
                .desired_width(f32::INFINITY),
        )
        .labelled_by(caption)
        .on_hover_text(tip)
    });
    let submit = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    if r.changed() {
        draft.hints_active = true;
        draft.hint_selected = None;
    }
    let listing = draft.hints_active && !draft.hints.is_empty();
    if listing && r.has_focus() {
        ui.memory_mut(|m| {
            m.set_focus_lock_filter(
                folder_id(),
                egui::EventFilter {
                    tab: true,
                    vertical_arrows: true,
                    escape: true,
                    ..Default::default()
                },
            );
        });
    }
    if std::mem::take(&mut draft.folder_focus) {
        r.request_focus();
    }
    if std::mem::take(&mut draft.folder_caret_end) {
        let mut state = egui::TextEdit::load_state(ui.ctx(), folder_id()).unwrap_or_default();
        let end = egui::text::CCursor::new(draft.root.chars().count());
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(end)));
        state.store(ui.ctx(), folder_id());
    }
    let mut over_list = false;
    if listing {
        let (clicked, list) = crate::locationbar::suggestion_list(
            ui.ctx(),
            folder_id().with("hints"),
            tokens,
            r.rect,
            &draft.hints,
            draft.hint_selected,
            "Search in this folder",
        );
        over_list = ui.input(|i| i.pointer.interact_pos().is_some_and(|p| list.contains(p)));
        if let Some(i) = clicked {
            draft.accept_hint(i);
        }
    }
    if !r.has_focus() && !over_list && !draft.folder_focus {
        draft.hints_active = false;
        draft.hint_selected = None;
    }
    submit
}

/// A borderless glyph button for the title bar: a cross (`close`) or a dash.
pub(crate) fn title_button(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    close: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(egui::vec2(24.0, 24.0), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
    }
    let stroke = egui::Stroke::new(1.5, tokens.text);
    let c = rect.center();
    let r = 5.0;
    if close {
        ui.painter()
            .line_segment([c + egui::vec2(-r, -r), c + egui::vec2(r, r)], stroke);
        ui.painter()
            .line_segment([c + egui::vec2(-r, r), c + egui::vec2(r, -r)], stroke);
    } else {
        ui.painter()
            .line_segment([c + egui::vec2(-r, 0.0), c + egui::vec2(r, 0.0)], stroke);
    }
    response.on_hover_text(label)
}

/// Widths of the right-hand columns, fitted to the font and the date style.
#[derive(Clone, Copy)]
struct Widths {
    /// 0 in a search by name, which has no numbers.
    matches: f32,
    size: f32,
    modified: f32,
    /// Kept free at the right for the floating scroll bar.
    bar: f32,
}

impl Widths {
    fn measure(ui: &egui::Ui, tokens: &Tokens, for_text: bool) -> Self {
        let width = |text: String| {
            ui.painter()
                .layout_no_wrap(
                    text,
                    egui::FontId::proportional(tokens.font_size - 1.0),
                    tokens.text,
                )
                .size()
                .x
        };
        let scroll = &ui.style().spacing.scroll;
        Self {
            // Room for the arrow beside the label too.
            matches: if for_text {
                width("Matches".into()) + tokens.font_size + 16.0
            } else {
                0.0
            },
            size: width("1023.9 MiB".into()).max(width("Size".into())) + 24.0,
            modified: width(crate::listing::format_mtime(std::time::SystemTime::now()))
                .max(width("Modified".into()))
                + 24.0,
            bar: scroll.bar_width + scroll.bar_outer_margin + 6.0,
        }
    }
}

/// Where each column of a row, or of the header, sits.
struct Cols {
    name: egui::Rect,
    folder: egui::Rect,
    matches: egui::Rect,
    size: egui::Rect,
    modified: egui::Rect,
}

fn columns(rect: egui::Rect, w: Widths) -> Cols {
    let at = |left: f32, right: f32| {
        egui::Rect::from_min_max(
            egui::pos2(left, rect.top()),
            egui::pos2(right.max(left), rect.bottom()),
        )
    };
    let right = rect.right() - w.bar;
    let modified = at(right - w.modified, right);
    let size = at(modified.left() - w.size, modified.left());
    let matches = at(size.left() - w.matches, size.left());
    let left = rect.left() + 8.0;
    let split = left + (matches.left() - left).max(0.0) * 0.45;
    Cols {
        name: at(left, split),
        folder: at(split, matches.left()),
        matches,
        size,
        modified,
    }
}

/// One line of text in a cell, clipped to it; numbers and dates sit at its right edge.
fn cell_text(
    painter: &egui::Painter,
    cell: egui::Rect,
    text: String,
    font: egui::FontId,
    color: egui::Color32,
    right: bool,
) {
    let inner = cell.shrink2(egui::vec2(6.0, 0.0));
    let (pos, align) = if right {
        (inner.right_center(), egui::Align2::RIGHT_CENTER)
    } else {
        (inner.left_center(), egui::Align2::LEFT_CENTER)
    };
    painter
        .with_clip_rect(inner.intersect(painter.clip_rect()))
        .text(pos, align, text, font, color);
}

/// The column header: Name, Size and Modified sort the results when clicked (again: the
/// other way round); Folder is shown but not sortable. Returns the key to sort by.
fn header(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    rect: egui::Rect,
    widths: Widths,
    sort: Option<&fm_layout::SortSpec>,
    by_matches: Option<fm_layout::SortDir>,
) -> Option<&'static str> {
    use fm_layout::{SortDir, SortKey};
    let cols = columns(rect, widths);
    let painter = ui.painter_at(rect);
    painter.line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        egui::Stroke::new(tokens.border_width, tokens.border),
    );
    let font = egui::FontId::proportional(tokens.font_size - 1.0);
    let mut clicked = None;
    for (key, label, cell, sort_key) in [
        ("name", "Name", cols.name, Some(SortKey::Name)),
        ("folder", "Folder", cols.folder, None),
        ("matches", "Matches", cols.matches, None),
        ("size", "Size", cols.size, Some(SortKey::Size)),
        ("modified", "Modified", cols.modified, Some(SortKey::Mtime)),
    ] {
        let counts = key == "matches";
        if counts && widths.matches == 0.0 {
            continue;
        }
        let right = matches!(key, "matches" | "size" | "modified");
        let dir = if counts {
            by_matches
        } else {
            sort.filter(|s| Some(s.key) == sort_key).map(|s| s.dir)
        };
        let arrow = tokens.font_size * 0.35;
        let mut text_cell = cell;
        if counts || sort_key.is_some() {
            let r = ui.interact(
                cell,
                Id::NULL.with(("fm-search-sort", key)),
                egui::Sense::click(),
            );
            if r.hovered() {
                painter.rect_filled(
                    cell.shrink2(egui::vec2(1.0, 3.0)),
                    tokens.corner_radius,
                    tokens.hover_bg,
                );
            }
            r.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Sort by {label}"))
            });
            let state = match dir {
                Some(SortDir::Asc) => "Sorted ascending; click to sort descending",
                Some(SortDir::Desc) => "Sorted descending; click to sort ascending",
                None => "Click to sort",
            };
            ui.ctx()
                .accesskit_node_builder(r.id, |node| node.set_description(state));
            if r.clicked() {
                clicked = Some(key);
            }
            r.on_hover_text(format!("Sort by {}", label.to_lowercase()));
        }
        if let Some(dir) = dir {
            let galley = painter.layout_no_wrap(label.to_string(), font.clone(), tokens.text_muted);
            let x = if right {
                text_cell.max.x -= arrow * 2.0 + 4.0;
                cell.right() - 6.0 - arrow
            } else {
                (cell.left() + 6.0 + galley.size().x + 6.0 + arrow).min(cell.right() - 6.0 - arrow)
            };
            crate::listing::paint_sort_arrow(
                &painter,
                egui::pos2(x, cell.center().y),
                arrow,
                dir,
                tokens,
            );
        }
        cell_text(
            &painter,
            text_cell,
            label.to_string(),
            font.clone(),
            tokens.text_muted,
            right,
        );
    }
    clicked
}

/// One line per hit, as in a Files pane: name, folder, size and date in columns. Long text is
/// clipped.
fn result_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    (entry, hits): (&fm_vfs::Entry, Option<Hits>),
    height: f32,
    widths: Widths,
    selected: bool,
) -> egui::Response {
    let dir = entry.kind == EntryKind::Dir;
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), height),
        egui::Sense::click(),
    );
    let name = if dir {
        format!("{}/", entry.name)
    } else {
        entry.name.clone()
    };
    let folder = entry
        .uri
        .parent()
        .map(|p| display_path(&p))
        .unwrap_or_default();
    let size = (!dir).then_some(entry.size).flatten().map(human_size);
    let modified = entry.modified.map(crate::listing::format_mtime);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name.clone()));
    let description = [
        hits.map(|h| match (h.count, h.more) {
            (1, false) => "1 match".to_string(),
            _ => format!("{h} matches"),
        }),
        Some(format!("in {folder}")),
        size.clone(),
        modified.as_ref().map(|m| format!("modified {m}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_description(description);
        node.set_selected(selected);
    });
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let fill = if selected {
        Some(tokens.selection_bg)
    } else if response.hovered() {
        Some(tokens.hover_bg)
    } else {
        None
    };
    let painter = ui.painter_at(rect);
    if let Some(fill) = fill {
        painter.rect_filled(
            rect.shrink2(egui::vec2(3.0, 1.0)),
            tokens.corner_radius,
            fill,
        );
    }
    let (name_color, muted) = if selected {
        (tokens.selection_text, tokens.selection_text)
    } else {
        (tokens.text, tokens.text_muted)
    };
    if selected {
        // Not by its colour alone.
        let bar = egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(3.0, 1.0),
            egui::vec2(3.0, rect.height() - 2.0),
        );
        painter.rect_filled(bar, 1.0, tokens.accent);
    }
    if response.has_focus() {
        crate::kit::cursor_outline(&painter, rect.shrink2(egui::vec2(3.0, 1.0)), tokens);
    }
    let cols = columns(rect, widths);
    let font = egui::FontId::proportional(tokens.font_size);
    let small = egui::FontId::proportional(tokens.font_size - 1.0);
    cell_text(&painter, cols.name, name, font, name_color, false);
    cell_text(&painter, cols.folder, folder, small.clone(), muted, false);
    if let Some(hits) = hits {
        cell_text(
            &painter,
            cols.matches,
            hits.to_string(),
            small.clone(),
            muted,
            true,
        );
    }
    if let Some(size) = size {
        cell_text(&painter, cols.size, size, small.clone(), muted, true);
    }
    if let Some(modified) = modified {
        cell_text(&painter, cols.modified, modified, small, muted, true);
    }
    response
}

fn search_result(s: &Session, i: usize) -> Option<(fm_vfs::Entry, Option<Hits>)> {
    s.search.as_ref().and_then(|x| x.row(i))
}

pub(crate) fn status_line(status: &fm_engine::search_cmds::SearchStatus, for_text: bool) -> String {
    let found = match status.found {
        // The list says how many matches each file has.
        1 if for_text => "1 file with matches".to_string(),
        n if for_text => format!("{n} files with matches"),
        1 => "1 match".to_string(),
        n => format!("{n} matches"),
    };
    let scanned = format!("{} folders, {} files searched", status.dirs, status.files);
    if status.running {
        format!("{found} · {scanned} · {}", status.current)
    } else if status.truncated {
        format!("{found} · stopped at the result limit")
    } else if status.stopped {
        format!("{found} · stopped · {scanned}")
    } else if status.dirs == 0 && status.files == 0 {
        "Enter a name pattern and/or text, then Search.".to_string()
    } else {
        format!("{found} · {scanned}")
    }
}
