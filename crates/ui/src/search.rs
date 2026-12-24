//! The Find Files window: a form (folder, name pattern, text inside files, hidden files), the
//! live status of the background walk and its virtualized results. Every action is a command:
//! `search.start`/`stop`/`close`, `file.open`, `file.reveal`, `file.copy_path`.

use egui::{Context, Id, RichText};
use fm_engine::Session;
use fm_engine::goto_cmds::{Suggestion, SuggestionKind};
use fm_engine::item_cmds::display_path;
use fm_vfs::EntryKind;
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
    selected: Option<String>,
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
    crate::dialog_style::window(ctx, tokens, id, "Find Files", &mut open)
                .resizable(true)
        .default_width(680.0)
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
            let mut submit = false;
            let field =
                |ui: &mut egui::Ui, label: &str, text: &mut String, hint: &str, tip: &str| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let caption = ui.label(
                            RichText::new(label)
                                .font(egui::FontId::proportional(tokens.font_size - 1.0))
                                .color(tokens.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::singleline(text)
                                .hint_text(hint)
                                .margin(egui::vec2(8.0, 6.0))
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(caption.id)
                        .on_hover_text(tip)
                    })
                    .inner
                };
            ui.spacing_mut().item_spacing.y = 8.0;
            let r = field(
                ui,
                "Name",
                &mut draft.name,
                "*.txt; report*",
                "Names containing this text, or matching * ? [a-z]; separate alternatives with ;",
            );
            if draft.focus {
                r.request_focus();
                draft.focus = false;
            }
            submit |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            ui.columns(2, |cols| {
                let [left, right] = cols else {
                    return;
                };
                let r = field(
                    left,
                    "Containing",
                    &mut draft.content,
                    "text inside files",
                    "Only files containing this text (case-insensitive; binary files are skipped)",
                );
                submit |= r.lost_focus() && left.input(|i| i.key_pressed(egui::Key::Enter));
                let r = right
                    .vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 4.0;
                        let caption = ui.label(
                            RichText::new("Look in")
                                .font(egui::FontId::proportional(tokens.font_size - 1.0))
                                .color(tokens.text_muted),
                        );
                        ui.add(
                            egui::TextEdit::singleline(&mut draft.root)
                                .id(folder_id())
                                .hint_text("folder")
                                .margin(egui::vec2(8.0, 6.0))
                                .desired_width(f32::INFINITY),
                        )
                        .labelled_by(caption.id)
                        .on_hover_text(
                            "The folder to search below. Type to see its sub-folders and recent places; Tab completes",
                        )
                    })
                    .inner;
                submit |= r.lost_focus() && right.input(|i| i.key_pressed(egui::Key::Enter));
                if r.changed() {
                    draft.hints_active = true;
                    draft.hint_selected = None;
                }
                let listing = draft.hints_active && !draft.hints.is_empty();
                if listing && r.has_focus() {
                    right.memory_mut(|m| {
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
                    let mut state =
                        egui::TextEdit::load_state(right.ctx(), folder_id()).unwrap_or_default();
                    let end = egui::text::CCursor::new(draft.root.chars().count());
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::one(end)));
                    state.store(right.ctx(), folder_id());
                }
                let mut over_list = false;
                if listing {
                    let (clicked, list) = crate::locationbar::suggestion_list(
                        right.ctx(),
                        folder_id().with("hints"),
                        tokens,
                        r.rect,
                        &draft.hints,
                        draft.hint_selected,
                        "Search in this folder",
                    );
                    over_list = right
                        .input(|i| i.pointer.interact_pos().is_some_and(|p| list.contains(p)));
                    if let Some(i) = clicked {
                        draft.accept_hint(i);
                    }
                }
                if !r.has_focus() && !over_list && !draft.folder_focus {
                    draft.hints_active = false;
                    draft.hint_selected = None;
                }
            });
            ui.horizontal(|ui| {
                ui.checkbox(&mut draft.hidden, "Include hidden")
                    .on_hover_text("Also search hidden files and folders");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let ready = !draft.name.trim().is_empty() || !draft.content.is_empty();
                    if status.running {
                        if crate::kit::button(
                            ui,
                            crate::kit::Glyph::Cross,
                            "Stop",
                            "Stop searching",
                        )
                        .clicked()
                        {
                            command = Some(("search.stop", serde_json::Value::Null));
                        }
                    } else if crate::kit::primary(
                        ui,
                        ready,
                        crate::kit::Glyph::Search,
                        "Search",
                        "Start searching with these criteria (Enter)",
                    )
                    .clicked()
                        || (submit && ready)
                    {
                        start = true;
                    }
                    if crate::kit::button(
                        ui,
                        crate::kit::Glyph::Minus,
                        "Minimize",
                        "Hide this window; a running search continues in the Activity panel",
                    )
                    .clicked()
                    {
                        command = Some(("search.minimize", serde_json::Value::Null));
                    }
                    let recent = s.recent_searches();
                    ui.add_enabled_ui(!recent.is_empty() && !status.running, |ui| {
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
                                    draft.selected = None;
                                    command = Some(("search.history.run", json!({"index": index})));
                                    ui.close();
                                }
                            }
                            ui.separator();
                            if ui
                                .button("Clear recent searches")
                                .on_hover_text("Forget all saved recent searches")
                                .clicked()
                            {
                                command = Some(("search.history.clear", serde_json::Value::Null));
                                ui.close();
                            }
                        })
                        .response
                        .on_hover_text("Run one of your last 20 searches again");
                    });
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let field = ui
                    .allocate_ui_with_layout(
                        egui::vec2(ui.available_width(), 28.0),
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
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
                                let mut line = status_line(&status);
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
            // Sized from the screen, not the free space: a window that fills its free space grows forever.
            let list_height = (ui.ctx().content_rect().height() - 460.0).clamp(160.0, 480.0);
            let row_height = tokens.row_height + 6.0;
            egui::Frame::new()
                .fill(tokens.bg)
                .stroke(egui::Stroke::new(tokens.border_width, tokens.border))
                .corner_radius(tokens.corner_radius)
                .show(ui, |ui| {
                    ui.set_min_size(egui::vec2(ui.available_width(), list_height));
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let widths = Widths::measure(ui, tokens);
                    let (head, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width(), row_height),
                        egui::Sense::hover(),
                    );
                    if let Some(key) = header(ui, tokens, head, widths, sort.as_ref()) {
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
                    let output = crate::scrollkit::keep_top_row(ui, area, place, pitch)
                        .show_rows(ui, row_height, shown, |ui, range| {
                            for i in range {
                                let Some(entry) = search_result(s, i) else {
                                    continue;
                                };
                                let dir = entry.kind == EntryKind::Dir;
                                let uri = entry.uri.to_string();
                                let (response, action) = result_row(
                                    ui,
                                    tokens,
                                    &entry,
                                    row_height,
                                    widths,
                                    draft.selected.as_deref() == Some(uri.as_str()),
                                );
                                match action {
                                    Some(RowAction::Open) => {
                                        command = Some(if dir {
                                            ("file.reveal", json!({ "uri": uri }))
                                        } else {
                                            ("file.open", json!({ "uri": uri }))
                                        });
                                    }
                                    Some(RowAction::Reveal) => {
                                        command = Some(("file.reveal", json!({ "uri": uri })));
                                    }
                                    Some(RowAction::CopyPath) => {
                                        command =
                                            Some(("file.copy_path", json!({ "sources": [uri] })));
                                    }
                                    None => {}
                                }
                                if response.clicked() || response.secondary_clicked() {
                                    draft.selected = Some(uri.clone());
                                }
                                response.context_menu(|ui| {
                                    let sources = json!({ "sources": [&uri] });
                                    let items: [(&str, &str, serde_json::Value); 6] = [
                                        ("Open", "file.open", json!({ "uri": &uri })),
                                        (
                                            "Open With…",
                                            "file.open_with.dialog",
                                            json!({ "uri": &uri }),
                                        ),
                                        ("Show in Folder", "file.reveal", json!({ "uri": &uri })),
                                        ("Copy Path", "file.copy_path", sources.clone()),
                                        ("Copy Name", "file.copy_name", sources.clone()),
                                        ("Properties", "file.properties", sources),
                                    ];
                                    for (n, (label, id, params)) in items.into_iter().enumerate() {
                                        if matches!(n, 3 | 5) {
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
                                    command = Some(if dir {
                                        ("file.reveal", json!({ "uri": &uri }))
                                    } else {
                                        ("file.open", json!({ "uri": &uri }))
                                    });
                                }
                            }
                        });
                    crate::scrollkit::remember_top_row(ui, place, pitch, &output);
                });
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
    ctx.data_mut(|d| d.insert_temp(draft_id(), draft));
    if !open {
        s.dispatch_or_notice("search.close", &serde_json::Value::Null);
    }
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

#[derive(Clone, Copy)]
enum RowAction {
    Open,
    Reveal,
    CopyPath,
}

fn paint_row_icon(painter: &egui::Painter, c: egui::Pos2, action: RowAction, stroke: egui::Stroke) {
    use egui::{Rect, Shape, Vec2, pos2, vec2};
    let r = 6.0;
    match action {
        // Box with an arrow leaving its top-right corner.
        RowAction::Open => {
            let line = |a: egui::Pos2, b: egui::Pos2| painter.line_segment([a, b], stroke);
            line(c + vec2(-r, -r), c + vec2(-r, r));
            line(c + vec2(-r, r), c + vec2(r, r));
            line(c + vec2(r, r), c + vec2(r, 1.0));
            line(c + vec2(-r, -r), c + vec2(-1.0, -r));
            line(c + vec2(-1.0, 1.0), c + vec2(r, -r));
            line(c + vec2(1.0, -r), c + vec2(r, -r));
            line(c + vec2(r, -r), c + vec2(r, -1.0));
        }
        // Folder: tab plus body.
        RowAction::Reveal => {
            painter.add(Shape::closed_line(
                vec![
                    c + vec2(-r, -r + 1.0),
                    c + vec2(-1.5, -r + 1.0),
                    c + vec2(0.0, -r + 3.0),
                    c + vec2(r, -r + 3.0),
                    c + vec2(r, r - 1.0),
                    c + vec2(-r, r - 1.0),
                ],
                stroke,
            ));
        }
        // Two overlapping sheets.
        RowAction::CopyPath => {
            let size = Vec2::splat(8.0);
            painter.rect_stroke(
                Rect::from_min_size(pos2(c.x - r, c.y - r), size),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect_stroke(
                Rect::from_min_size(pos2(c.x - r + 4.0, c.y - r + 4.0), size),
                1.5,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
    }
}

/// Width of the three action buttons before the name.
const ACTIONS_W: f32 = 3.0 * 24.0 + 12.0;

/// Widths of the right-hand columns, fitted to the font and the date style.
#[derive(Clone, Copy)]
struct Widths {
    size: f32,
    modified: f32,
    /// Kept free at the right for the floating scroll bar.
    bar: f32,
}

impl Widths {
    fn measure(ui: &egui::Ui, tokens: &Tokens) -> Self {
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
    let left = rect.left() + ACTIONS_W;
    let split = left + (size.left() - left).max(0.0) * 0.45;
    Cols {
        name: at(left, split),
        folder: at(split, size.left()),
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
        ("size", "Size", cols.size, Some(SortKey::Size)),
        ("modified", "Modified", cols.modified, Some(SortKey::Mtime)),
    ] {
        let right = matches!(key, "size" | "modified");
        let dir = sort.filter(|s| Some(s.key) == sort_key).map(|s| s.dir);
        let arrow = tokens.font_size * 0.35;
        let mut text_cell = cell;
        if sort_key.is_some() {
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

/// One line per hit, as in a Files pane: the action buttons, then name, folder, size and
/// date in columns. Long text is clipped.
fn result_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    entry: &fm_vfs::Entry,
    height: f32,
    widths: Widths,
    selected: bool,
) -> (egui::Response, Option<RowAction>) {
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
        Some(format!("in {folder}")),
        size.clone(),
        modified.as_ref().map(|m| format!("modified {m}")),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_description(description));
    if !ui.is_rect_visible(rect) {
        return (response, None);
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
    let mut action = None;
    let mut left = rect.left() + 6.0;
    for (act, label) in [
        (RowAction::Open, "Open"),
        (RowAction::Reveal, "Show in Folder"),
        (RowAction::CopyPath, "Copy Path"),
    ] {
        let slot = egui::Rect::from_center_size(
            egui::pos2(left + 11.0, rect.center().y),
            egui::vec2(22.0, 22.0),
        );
        let r = ui.interact(slot, response.id.with(label), egui::Sense::click());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        if r.hovered() {
            painter.rect_filled(slot, tokens.corner_radius, tokens.border);
        }
        paint_row_icon(&painter, slot.center(), act, egui::Stroke::new(1.3, muted));
        if r.clicked() {
            action = Some(act);
        }
        r.on_hover_text(label);
        left += 24.0;
    }
    let cols = columns(rect, widths);
    let font = egui::FontId::proportional(tokens.font_size);
    let small = egui::FontId::proportional(tokens.font_size - 1.0);
    cell_text(&painter, cols.name, name, font, name_color, false);
    cell_text(&painter, cols.folder, folder, small.clone(), muted, false);
    if let Some(size) = size {
        cell_text(&painter, cols.size, size, small.clone(), muted, true);
    }
    if let Some(modified) = modified {
        cell_text(&painter, cols.modified, modified, small, muted, true);
    }
    (response, action)
}

fn search_result(s: &Session, i: usize) -> Option<fm_vfs::Entry> {
    s.search.as_ref().and_then(|x| x.result(i))
}

pub(crate) fn status_line(status: &fm_engine::search_cmds::SearchStatus) -> String {
    let found = match status.found {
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
