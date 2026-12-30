//! Workspace tab bar and the saved-workspaces section of Preferences. Pure view over
//! `Session::workspaces`: every action is a `workspace.*` command.

use egui::{Rect, Sense, Ui};
use serde_json::{Value, json};

use fm_engine::Session;
use fm_engine::workspace::MAX_SAVED;

use crate::dialogs::{Dialog, Dialogs};
use crate::theme::Tokens;

type Action = (&'static str, Value);

fn flags_hint(s: &Session, uid: u64) -> String {
    match s.workspaces.saved_for(uid) {
        None => "Not saved".to_string(),
        Some(w) => {
            let mut parts = vec!["Saved"];
            if w.auto_save {
                parts.push("auto-save");
            }
            if w.open_at_startup {
                parts.push("opens at startup");
            }
            if w.default {
                parts.push("default");
            }
            parts.join(", ")
        }
    }
}

/// Space between tabs.
const TAB_GAP: f32 = 2.0;
/// Room for a tab's close button, kept free while it is not drawn so labels never move.
const CLOSE_W: f32 = crate::theme::MIN_TARGET;

/// A tab's text as shown: its shortcut digit, its name and a dot for unsaved changes.
fn tab_label(s: &Session, ix: usize) -> String {
    let Some(tab) = s.workspaces.tabs.get(ix) else {
        return String::new();
    };
    let digit = if ix < 10 {
        format!("{} ", (ix + 1) % 10)
    } else {
        String::new()
    };
    let dot = if unsaved(s, ix) { " •" } else { "" };
    format!("{digit}{}{dot}", tab.name)
}

fn unsaved(s: &Session, ix: usize) -> bool {
    s.workspaces.tabs.get(ix).is_some_and(|t| t.dirty) || s.tab_shows_unsaved_archive(ix)
}

/// The tabs to show in `room`: a run in tab order that contains `active` and moves from
/// `start` (the run shown before) no further than needed. When not all fit, `more` is kept
/// free for the overflow button. A tab wider than the room still shows alone (unit-tested).
fn visible_run(
    widths: &[f32],
    room: f32,
    more: f32,
    active: usize,
    start: usize,
) -> std::ops::Range<usize> {
    let count = widths.len();
    let needs = |from: usize, to: usize| {
        let tabs = widths.get(from..to).unwrap_or_default();
        tabs.iter().sum::<f32>() + TAB_GAP * tabs.len().saturating_sub(1) as f32
    };
    if needs(0, count) <= room {
        return 0..count;
    }
    let room = room - more - TAB_GAP;
    let active = active.min(count.saturating_sub(1));
    let mut from = start.min(active);
    let mut to = from + 1;
    while to < count && needs(from, to + 1) <= room {
        to += 1;
    }
    if active >= to {
        to = active + 1;
        while from < active && needs(from, to) > room {
            from += 1;
        }
    }
    // Room left over (tabs closed, a wider window): show more of what is before.
    while from > 0 && needs(from - 1, to) <= room {
        from -= 1;
    }
    from..to
}

/// One flat tab: its label, an underline when active, and a close button that shows while the
/// pointer is over the tab or either has the keyboard. A pinned tab shows its pin in that place
/// at rest. Returns the tab and its close button.
fn tab(
    ui: &mut Ui,
    tokens: &Tokens,
    uid: u64,
    label: &str,
    width: f32,
    active: bool,
    pinned: bool,
) -> (egui::Response, egui::Response) {
    let height = ui.spacing().interact_size.y.max(crate::theme::MIN_TARGET) + 4.0;
    let (_, rect) = ui.allocate_space(egui::vec2(width, height));
    let id = egui::Id::NULL.with(("fm-workspace-tab", uid));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    // After the tab, so a press on it is the button's.
    let close_rect = rect.with_min_x(rect.right() - CLOSE_W);
    let close = ui.interact(close_rect, id.with("close"), Sense::click());
    for r in [&response, &close] {
        crate::find_bar::note_button(ui, r);
    }
    if !ui.is_rect_visible(rect) {
        return (response, close);
    }
    let over = ui.rect_contains_pointer(rect);
    let painter = ui.painter();
    if over {
        painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
    }
    let color = if active || over {
        tokens.text
    } else {
        tokens.text_muted
    };
    crate::listing::paint_cell(
        painter,
        Rect::from_min_max(
            egui::pos2(rect.left() + tokens.padding, rect.top()),
            egui::pos2(close_rect.left() + 1.0, rect.bottom()),
        ),
        label,
        tokens.font(),
        color,
        false,
    );
    if active {
        let line = rect.with_min_y(rect.bottom() - tokens.border_width.max(2.0));
        painter.rect_filled(line, 0.0, tokens.accent);
    }
    if over || response.has_focus() || close.has_focus() {
        let lit = close.hovered() || close.has_focus();
        let color = if lit { tokens.text } else { tokens.text_muted };
        crate::kit::paint(
            painter,
            crate::kit::Glyph::Cross,
            close_rect.center(),
            10.0,
            color,
        );
    } else if pinned {
        crate::kit::paint(
            painter,
            crate::kit::Glyph::Pin,
            close_rect.center(),
            12.0,
            tokens.text_muted,
        );
    }
    for (r, area) in [(&response, rect), (&close, close_rect)] {
        if r.has_focus() {
            painter.rect_stroke(
                area,
                tokens.corner_radius,
                egui::Stroke::new(2.0, tokens.accent_text),
                egui::StrokeKind::Inside,
            );
        }
    }
    (response, close)
}

/// The row of workspace tabs: click to switch, `×` or middle-click to close, double-click to
/// rename, drag to reorder, right-click (or the menu key) for everything else. Tabs that do not fit
/// are behind "N more"; the active one always shows.
pub fn tab_bar(ui: &mut Ui, s: &mut Session, tokens: &Tokens, dialogs: &mut Dialogs) {
    let mut actions: Vec<Action> = Vec::new();
    let mut rename: Option<usize> = None;
    // Where a dragged tab can land: the tabs shown, `first` being the first one's index.
    let mut slots: Vec<Rect> = Vec::new();
    let mut dragging: Option<usize> = None;
    let mut released: Option<usize> = None;
    let count = s.workspaces.tabs.len();
    let active = s.workspaces.active;
    let labels: Vec<String> = (0..count).map(|ix| tab_label(s, ix)).collect();
    let measure = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), tokens.font(), tokens.text)
            .size()
            .x
    };
    let pad = ui.spacing().button_padding.x * 2.0;
    let more_w = measure(&more_label(count)) + pad + 2.0;
    let plus_w = (measure("+") + pad).max(crate::theme::MIN_TARGET);
    let room = (ui.available_width() - plus_w - TAB_GAP * 2.0).max(0.0);
    let widest = (tokens.font_size * 20.0)
        .min(room - more_w - TAB_GAP)
        .max(CLOSE_W * 2.0);
    let widths: Vec<f32> = labels
        .iter()
        .map(|l| {
            (measure(l) + tokens.padding + CLOSE_W + 2.0)
                .ceil()
                .min(widest)
        })
        .collect();
    let run_id = egui::Id::NULL.with("fm-workspace-tabs-first");
    let before = ui.data(|d| d.get_temp::<usize>(run_id)).unwrap_or(0);
    let run = visible_run(&widths, room, more_w, active, before);
    let first = run.start;
    ui.data_mut(|d| d.insert_temp(run_id, first));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = TAB_GAP;
        for ix in run.clone() {
            let Some((uid, name, pinned)) = s
                .workspaces
                .tabs
                .get(ix)
                .map(|t| (t.uid, t.name.clone(), t.pinned))
            else {
                continue;
            };
            let label = labels.get(ix).map_or("", String::as_str);
            let width = widths.get(ix).copied().unwrap_or(widest);
            let (resp, close) = tab(ui, tokens, uid, label, width, ix == active, pinned);
            let spoken = spoken_label(s, ix);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, &spoken));
            ui.ctx()
                .accesskit_node_builder(resp.id, |node| node.set_selected(ix == active));
            close.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Button,
                    true,
                    format!("Close workspace {name}"),
                )
            });
            slots.push(resp.rect);
            let resp = resp.on_hover_text(format!("{name}\n{}", flags_hint(s, uid)));
            if resp.dragged() {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                dragging = Some(ix);
            }
            if resp.drag_stopped() {
                released = Some(ix);
            } else if resp.double_clicked() {
                rename = Some(ix);
            } else if resp.clicked() && ix != active {
                actions.push(("workspace.switch", json!({ "n": ix + 1 })));
            }
            if resp.middle_clicked() || close.middle_clicked() {
                actions.push(("workspace.close", json!({ "tab": ix })));
            }
            // Shift+F10 opens it from the keyboard, on its first entry.
            let keys = resp.has_focus()
                && ui.input_mut(|i| i.consume_key(egui::Modifiers::SHIFT, egui::Key::F10));
            let menu = egui::Popup::menu(&resp)
                .id(resp.id.with("menu"))
                .open_memory(menu_state(&resp, keys))
                .show(|ui| tab_menu(ui, s, ix, uid, keys, &mut actions, &mut rename));
            // egui has dropped the focus by the time Escape gets there: remember who opened it.
            let by_keys = egui::Id::NULL.with("fm-workspace-menu-keys");
            if keys || resp.secondary_clicked() {
                ui.data_mut(|d| d.insert_temp(by_keys, keys));
            }
            if menu.is_some_and(|m| m.inner) && ui.data(|d| d.get_temp(by_keys)).unwrap_or(false) {
                resp.request_focus();
            }
            if close.on_hover_text("Close workspace").clicked() {
                actions.push(("workspace.close", json!({ "tab": ix })));
            }
        }
        if run.len() < count {
            overflow(ui, s, &run, &labels, &mut actions);
        }
        let plus = ui
            .add(egui::Button::new("+").min_size(egui::vec2(plus_w, 0.0)))
            .on_hover_text("New workspace (Ctrl+T)");
        plus.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "New workspace"));
        crate::find_bar::note_button(ui, &plus);
        if plus.clicked() {
            actions.push(("workspace.new", json!({})));
        }
        plus.context_menu(|ui| reopen_item(ui, s, &mut actions));
    });
    let pointer_x = ui.input(|i| i.pointer.latest_pos()).map(|p| p.x);
    // While a tab is dragged, a bar in the gap shows where it will land.
    if let Some(from) = dragging
        && let Some(x) = pointer_x
        && let Some((gap, to)) = drop_slot(&slots, from - first, x)
        && to + first != from
        && same_group(s, from, to + first)
        && let Some(line_x) = gap_x(&slots, gap, TAB_GAP)
        && let Some(slot) = slots.first()
    {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL.with("fm-tab-drop"));
        let w = tokens.border_width.max(2.0) + 1.0;
        let bar = Rect::from_center_size(
            egui::pos2(line_x, slot.center().y),
            egui::vec2(w, slot.height()),
        );
        ui.ctx()
            .layer_painter(layer)
            .rect_filled(bar, w / 2.0, tokens.accent);
    }
    if let Some(from) = released
        && let Some(x) = pointer_x
        && let Some((_, to)) = drop_slot(&slots, from - first, x)
        && to + first != from
        && same_group(s, from, to + first)
    {
        actions.push(("workspace.move", json!({ "from": from, "to": to + first })));
    }
    for (id, params) in actions {
        s.dispatch_or_notice(id, &params);
    }
    if let Some(ix) = rename
        && let Some(tab) = s.workspaces.tabs.get(ix)
    {
        dialogs.request(Dialog::RenameWorkspace {
            tab: ix,
            name: tab.name.clone(),
        });
    }
}

/// The overflow button's text; the trailing spaces hold the painted triangle.
fn more_label(hidden: usize) -> String {
    format!("{hidden} more   ")
}

/// What a tab's context menu does this frame: a right click or its key opens it.
fn menu_state(tab: &egui::Response, keys: bool) -> Option<egui::SetOpenCommand> {
    if tab.secondary_clicked() || keys {
        Some(egui::SetOpenCommand::Bool(true))
    } else {
        // A click on the tab itself closes it again.
        tab.clicked().then_some(egui::SetOpenCommand::Bool(false))
    }
}

/// The open list of workspaces: what is typed, the row the arrows chose, and what had the
/// keyboard before it opened.
#[derive(Clone, Default)]
struct Finder {
    search: String,
    row: usize,
    before: Option<egui::Id>,
    /// Just opened: the field takes the keyboard.
    fresh: bool,
}

/// The tabs whose name contains `search`, any case: those out of sight first, each group in
/// tab order (unit-tested).
fn found(names: &[&str], run: &std::ops::Range<usize>, search: &str) -> Vec<usize> {
    let wanted = search.trim().to_lowercase();
    let (shown, mut hidden): (Vec<usize>, Vec<usize>) = names
        .iter()
        .enumerate()
        .filter(|(_, name)| name.to_lowercase().contains(&wanted))
        .map(|(ix, _)| ix)
        .partition(|ix| run.contains(ix));
    hidden.extend(shown);
    hidden
}

/// "2 more": a searchable list of all workspaces, the tabs that do not fit first.
fn overflow(
    ui: &mut Ui,
    s: &Session,
    run: &std::ops::Range<usize>,
    labels: &[String],
    actions: &mut Vec<Action>,
) {
    let hidden = labels.len().saturating_sub(run.len());
    let button = ui.button(more_label(hidden));
    crate::pane::paint_dropdown_triangle(ui, &button);
    crate::find_bar::note_button(ui, &button);
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button));
    let noun = if hidden == 1 {
        "workspace"
    } else {
        "workspaces"
    };
    button.widget_info(|| {
        egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{hidden} more {noun}"))
    });
    ui.ctx()
        .accesskit_node_builder(button.id, |node| node.set_expanded(open));
    let button = button.on_hover_text("Workspaces that do not fit in this row");
    let state = egui::Id::NULL.with("fm-workspace-finder");
    if button.clicked() && !open {
        let before = ui.memory(|m| m.focused());
        ui.data_mut(|d| {
            d.insert_temp(
                state,
                Finder {
                    before,
                    fresh: true,
                    ..Default::default()
                },
            );
        });
    }
    let shown = egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| finder(ui, s, run, labels, state, actions));
    let Some(shown) = shown else { return };
    if shown.inner {
        // Escape: the keyboard goes back to where it was, on the same workspace.
        let before = ui
            .data(|d| d.get_temp::<Finder>(state))
            .and_then(|f| f.before);
        ui.memory_mut(|m| match (before, m.focused()) {
            (Some(id), _) => m.request_focus(id),
            (None, Some(id)) => m.surrender_focus(id),
            (None, None) => {}
        });
        egui::Popup::close_id(ui.ctx(), egui::Popup::default_response_id(&button));
        ui.ctx().request_repaint();
    }
}

/// The list's contents. True when Escape leaves it.
fn finder(
    ui: &mut Ui,
    s: &Session,
    run: &std::ops::Range<usize>,
    labels: &[String],
    state: egui::Id,
    actions: &mut Vec<Action>,
) -> bool {
    let mut f = ui.data(|d| d.get_temp::<Finder>(state)).unwrap_or_default();
    // Before egui sees it, which only drops the focus of the field.
    let escape = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    let id = state.with("search");
    let lock = crate::focus_nav::Lock {
        arrows: true,
        ..Default::default()
    };
    let arrow = crate::focus_nav::keys(ui, id, lock).arrow;
    ui.set_width(280.0_f32.min(ui.ctx().content_rect().width() - 24.0));
    let field = ui.add(
        egui::TextEdit::singleline(&mut f.search)
            .id(id)
            .hint_text("Search workspaces")
            .char_limit(fm_engine::workspace::NAME_MAX)
            .margin(egui::vec2(6.0, 5.0))
            .desired_width(f32::INFINITY),
    );
    ui.ctx()
        .accesskit_node_builder(field.id, |node| node.set_label("Search workspaces"));
    if std::mem::take(&mut f.fresh) {
        field.request_focus();
    }
    if field.changed() {
        f.row = 0;
    }
    let names: Vec<&str> = s.workspaces.tabs.iter().map(|t| t.name.as_str()).collect();
    let rows = found(&names, run, &f.search);
    let last = rows.len().saturating_sub(1);
    f.row = match arrow {
        Some(egui::Key::ArrowDown) => f.row + 1,
        Some(egui::Key::ArrowUp) => f.row.saturating_sub(1),
        _ => f.row,
    }
    .min(last);
    let typing = field.has_focus() || field.lost_focus();
    let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
    let mut chosen = rows.get(f.row).copied().filter(|_| enter);
    if rows.is_empty() {
        let none = ui.label(egui::RichText::new("No matching workspaces").weak());
        ui.ctx().accesskit_node_builder(none.id, |node| {
            node.set_live(egui::accesskit::Live::Polite);
        });
    }
    egui::ScrollArea::vertical()
        .max_height(360.0)
        .show(ui, |ui| {
            let mut out_of_sight = rows.first().is_some_and(|ix| !run.contains(ix));
            for (row, ix) in rows.iter().copied().enumerate() {
                if out_of_sight && run.contains(&ix) {
                    ui.separator();
                    out_of_sight = false;
                }
                let label = labels.get(ix).map_or("", String::as_str);
                let marked = typing && row == f.row;
                let mut item = egui::Button::selectable(marked, label)
                    .min_size(egui::vec2(0.0, crate::theme::MIN_TARGET));
                if ix == s.workspaces.active {
                    item = item.shortcut_text("Current");
                }
                let item = ui.add(item);
                if marked && arrow.is_some() {
                    item.scroll_to_me(None);
                }
                let mut spoken = spoken_label(s, ix);
                if ix == s.workspaces.active {
                    spoken.push_str(", current");
                }
                item.widget_info(|| {
                    egui::WidgetInfo::selected(egui::Role::MenuItem, true, marked, &spoken)
                });
                crate::find_bar::note_button(ui, &item);
                if item.clicked() {
                    chosen = Some(ix);
                }
            }
        });
    if let Some(ix) = chosen {
        if ix != s.workspaces.active {
            actions.push(("workspace.switch", json!({ "n": ix + 1 })));
        }
        ui.close();
    }
    ui.data_mut(|d| d.insert_temp(state, f));
    escape
}

/// [`tab_label`] for screen readers: the dot in words.
fn spoken_label(s: &Session, ix: usize) -> String {
    let label = tab_label(s, ix);
    let mut spoken = match label.strip_suffix(" •") {
        Some(name) if unsaved(s, ix) => format!("{name}, unsaved changes"),
        _ => label,
    };
    if s.workspaces.tabs.get(ix).is_some_and(|t| t.pinned) {
        spoken.push_str(", pinned");
    }
    spoken
}

/// A tab's menu; `keys`: opened from the keyboard. True when Escape leaves it.
fn tab_menu(
    ui: &mut Ui,
    s: &Session,
    ix: usize,
    uid: u64,
    keys: bool,
    actions: &mut Vec<Action>,
    rename: &mut Option<usize>,
) -> bool {
    let entry = |ui: &mut Ui, text: &str| {
        let item = ui.button(text);
        crate::find_bar::note_button(ui, &item);
        item
    };
    let escape = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if escape {
        ui.close();
    }
    let saved = s.workspaces.saved_for(uid);
    let first = entry(ui, "Rename…").on_hover_text("Give this workspace another name");
    if keys {
        first.request_focus();
    }
    if first.clicked() {
        *rename = Some(ix);
        ui.close();
    }
    if entry(ui, "Duplicate")
        .on_hover_text("Open a copy of this workspace's panes; running programs are not copied")
        .clicked()
    {
        actions.push(("workspace.duplicate", json!({ "tab": ix })));
        ui.close();
    }
    let pinned = s.workspaces.tabs.get(ix).is_some_and(|t| t.pinned);
    let (text, hint) = if pinned {
        ("Unpin tab", "Put this tab back among the others")
    } else {
        ("Pin tab", "Keep this tab at the front of the row")
    };
    if entry(ui, text).on_hover_text(hint).clicked() {
        actions.push(("workspace.pin", json!({ "tab": ix, "on": !pinned })));
        ui.close();
    }
    if entry(ui, "Save")
        .on_hover_text("Save this workspace so it can be restored later")
        .clicked()
    {
        actions.push(("workspace.save", json!({ "tab": ix })));
        ui.close();
    }
    ui.separator();
    let flags = [
        (
            "Auto-save",
            "workspace.autosave",
            saved.is_some_and(|w| w.auto_save),
        ),
        (
            "Open at startup",
            "workspace.startup",
            saved.is_some_and(|w| w.open_at_startup),
        ),
        (
            "Default workspace",
            "workspace.default",
            saved.is_some_and(|w| w.default),
        ),
    ];
    for (text, id, mut on) in flags {
        let item = ui.checkbox(&mut on, text);
        crate::find_bar::note_button(ui, &item);
        if item
            .on_hover_text(match id {
                "workspace.autosave" => "Save this workspace automatically when it changes",
                "workspace.startup" => "Open this workspace when the app starts",
                _ => "Open this workspace when no other is set for startup",
            })
            .changed()
        {
            actions.push((id, json!({ "tab": ix, "on": on })));
        }
    }
    ui.separator();
    if entry(ui, "Close")
        .on_hover_text("Close this workspace tab")
        .clicked()
    {
        actions.push(("workspace.close", json!({ "tab": ix })));
        ui.close();
    }
    let others = ui.add_enabled(
        s.workspace_others(ix) > 0,
        egui::Button::new("Close other tabs"),
    );
    crate::find_bar::note_button(ui, &others);
    if others
        .on_hover_text("Close every tab but this one and the pinned ones")
        .clicked()
    {
        actions.push(("workspace.close_others", json!({ "tab": ix })));
        ui.close();
    }
    reopen_item(ui, s, actions);
    escape
}

/// Preferences: the saved workspaces and their startup behaviour.
pub fn prefs_section(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    if s.workspaces.saved.is_empty() {
        ui.label(
            egui::RichText::new("No saved workspaces (Workspace > Save).").color(tokens.text_muted),
        );
        return;
    }
    let mut actions: Vec<Action> = Vec::new();
    egui::Grid::new("fm-prefs-workspaces")
        .num_columns(5)
        .spacing([tokens.padding * 2.0, tokens.padding])
        .show(ui, |ui| {
            for h in ["Name", "Auto-save", "At startup", "Default", ""] {
                ui.label(egui::RichText::new(h).color(tokens.text_muted));
            }
            ui.end_row();
            for w in &s.workspaces.saved {
                ui.label(&w.name);
                for (id, label, mut on) in [
                    ("workspace.autosave", "Auto-save", w.auto_save),
                    ("workspace.startup", "At startup", w.open_at_startup),
                    ("workspace.default", "Default", w.default),
                ] {
                    let response = ui.checkbox(&mut on, "");
                    response.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::CheckBox,
                            response.enabled(),
                            format!("{} {label}", w.name),
                        )
                    });
                    if response.changed() {
                        actions.push((id, json!({ "name": w.name, "on": on })));
                    }
                }
                if crate::kit::danger(
                    ui,
                    true,
                    crate::kit::Glyph::Trash,
                    "Delete",
                    "Delete this saved workspace",
                )
                .clicked()
                {
                    actions.push(("workspace.delete", json!({ "name": w.name })));
                }
                ui.end_row();
            }
        });
    ui.label(
        egui::RichText::new(format!(
            "{} of {MAX_SAVED} saved. With none marked for startup, the default workspace opens.",
            s.workspaces.saved.len()
        ))
        .color(tokens.text_muted),
    );
    for (id, params) in actions {
        s.dispatch_or_notice(id, &params);
    }
}
/// "Reopen closed tab", greyed out when none was closed.
fn reopen_item(ui: &mut Ui, s: &Session, actions: &mut Vec<Action>) {
    let any = s.workspace_closed_count() > 0;
    let item = ui.add_enabled(any, egui::Button::new("Reopen closed tab"));
    crate::find_bar::note_button(ui, &item);
    if item
        .on_hover_text("Bring back the workspace tab closed last (Ctrl+Alt+W)")
        .clicked()
    {
        actions.push(("workspace.reopen", json!({})));
        ui.close();
    }
}

/// Whether tab `from` can land on place `to`: pinned tabs and the others keep to themselves.
fn same_group(s: &Session, from: usize, to: usize) -> bool {
    let pinned = |ix: usize| s.workspaces.tabs.get(ix).is_some_and(|t| t.pinned);
    pinned(from) == pinned(to)
}

/// Where tab `from`, dragged to `x`, lands: the gap (0 = before the first tab, n = after the
/// last) and the index it gets once moved (what `workspace.move` takes as `to`). The gap is
/// the one nearest to `x`: past the middle of a tab means after it.
fn drop_slot(slots: &[Rect], from: usize, x: f32) -> Option<(usize, usize)> {
    if from >= slots.len() {
        return None;
    }
    let gap = slots.iter().filter(|r| r.center().x < x).count();
    let to = if gap > from { gap - 1 } else { gap };
    Some((gap, to))
}

/// The x of the bar for `gap`, half the spacing outside the neighbouring tab.
fn gap_x(slots: &[Rect], gap: usize, spacing: f32) -> Option<f32> {
    match gap.checked_sub(1) {
        None => slots.first().map(|r| r.left() - spacing / 2.0),
        Some(before) => slots.get(before).map(|r| r.right() + spacing / 2.0),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    fn frame(s: &mut Session, tokens: &Tokens) {
        let ctx = egui::Context::default();
        crate::theme::apply_to(&ctx, tokens);
        let mut dialogs = Dialogs::default();
        let mut out = ctx.run_ui(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                tab_bar(ui, s, tokens, &mut dialogs);
                prefs_section(ui, s, tokens);
            });
        });
        out.textures_delta.clear();
    }

    #[test]
    fn the_tab_bar_and_preferences_render_in_both_palettes() {
        let mut s = Session::new().expect("session");
        for name in ["Work", "Media"] {
            s.dispatch("workspace.new", &json!({ "name": name }))
                .expect("new");
            s.dispatch("workspace.save", &json!({})).expect("save");
        }
        s.dispatch("workspace.autosave", &json!({})).expect("auto");
        for tokens in [Tokens::dark(), Tokens::light()] {
            frame(&mut s, &tokens);
        }
        assert_eq!(s.workspaces.tabs.len(), 3);
    }

    /// Three tabs 100 px wide with 10 px between them.
    fn three_slots() -> Vec<Rect> {
        (0..3)
            .map(|i| {
                let left = i as f32 * 110.0;
                Rect::from_min_max(egui::pos2(left, 0.0), egui::pos2(left + 100.0, 20.0))
            })
            .collect()
    }

    #[test]
    fn a_dragged_tab_lands_in_the_nearest_gap() {
        let slots = three_slots();
        // Tab 0 past the middle of tab 2: after it, the last place.
        assert_eq!(drop_slot(&slots, 0, 280.0), Some((3, 2)));
        // Tab 0 over the first half of tab 2 (or over tab 1's close button): between 1 and 2.
        assert_eq!(drop_slot(&slots, 0, 230.0), Some((2, 1)));
        // Tab 2 to the very front.
        assert_eq!(drop_slot(&slots, 2, -40.0), Some((0, 0)));
        // Around its own place: no move.
        assert_eq!(drop_slot(&slots, 1, 120.0).map(|(_, to)| to), Some(1));
        assert_eq!(drop_slot(&slots, 1, 200.0).map(|(_, to)| to), Some(1));
        assert_eq!(drop_slot(&slots, 5, 10.0), None);
        assert_eq!(gap_x(&slots, 0, 10.0), Some(-5.0));
        assert_eq!(gap_x(&slots, 2, 10.0), Some(215.0));
        assert_eq!(gap_x(&slots, 3, 10.0), Some(325.0));
    }

    #[test]
    fn the_active_tab_always_shows_and_the_run_moves_only_when_needed() {
        let w = vec![98.0; 9];
        // Nine tabs of 98 and a 2 px gap: 898 px.
        assert_eq!(visible_run(&w, 898.0, 60.0, 0, 0), 0..9);
        // Seven fit beside "2 more".
        let room = 7.0 * 100.0 + 60.0;
        assert_eq!(visible_run(&w, room, 60.0, 0, 0), 0..7);
        assert_eq!(visible_run(&w, room, 60.0, 6, 0), 0..7);
        assert_eq!(visible_run(&w, room, 60.0, 8, 0), 2..9);
        assert_eq!(visible_run(&w, room, 60.0, 4, 2), 2..9, "stays put");
        assert_eq!(visible_run(&w, room, 60.0, 1, 2), 1..8);
        // Tabs were closed: no empty room while tabs before are hidden.
        assert_eq!(visible_run(&w, room, 60.0, 8, 8), 2..9);
        assert_eq!(visible_run(&w, 10.0, 60.0, 5, 0), 5..6);
        assert_eq!(visible_run(&[], 10.0, 60.0, 0, 3), 0..0);
        for active in 0..9 {
            for start in 0..12 {
                for room in [0.0, 130.0, 300.0, 640.0, 2000.0] {
                    assert!(visible_run(&w, room, 60.0, active, start).contains(&active));
                }
            }
        }
    }

    fn strip(names: &[&str], width: f32) -> egui_kittest::Harness<'static, Session> {
        let mut s = Session::new().expect("session");
        for name in names {
            s.dispatch("workspace.new", &json!({ "name": name }))
                .expect("new");
        }
        s.dispatch("workspace.switch", &json!({ "n": 1 }))
            .expect("first");
        let tokens = Tokens::dark();
        let mut dialogs = Dialogs::default();
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(width, 200.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    tab_bar(ui, s, &tokens, &mut dialogs);
                },
                s,
            );
        h.run_steps(3);
        h
    }

    const EIGHT: [&str; 8] = [
        "Files", "Code", "Server", "Media", "Sync", "Photos", "Music", "Notes",
    ];

    #[test]
    fn a_hidden_workspace_is_a_click_away_and_keeps_its_place() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut h = strip(&EIGHT, 640.0);
        let names = |h: &egui_kittest::Harness<'_, Session>| -> Vec<String> {
            let tabs = &h.state().workspaces.tabs;
            tabs.iter().map(|t| t.name.clone()).collect()
        };
        let before = names(&h);
        assert!(h.query_by_label_contains("9 Notes").is_none());
        let more = h.get_by_label_contains("more workspaces");
        assert_eq!(more.accesskit_node().data().is_expanded(), Some(false));
        assert!(more.rect().right() <= 640.0);
        more.click();
        h.run_steps(3);
        h.get_by_label_contains("Search workspaces");
        h.get_by_label("9 Notes").click();
        h.run_steps(3);
        assert_eq!(h.state().workspaces.active, 8);
        assert!(h.query_by_label_contains("Search workspaces").is_none());
        assert_eq!(names(&h), before);
        let tab = h.get_by_label("9 Notes");
        assert_eq!(tab.accesskit_node().role(), egui::accesskit::Role::Tab);
        assert_eq!(tab.accesskit_node().is_selected(), Some(true));
        assert!(h.get_by_label("New workspace").rect().right() <= 640.0);
        // The first ones are hidden now; a wider window shows all again.
        assert!(h.query_by_label_contains("2 Files").is_none());
        h.set_size(egui::vec2(1600.0, 200.0));
        h.run_steps(3);
        h.get_by_label("2 Files");
        assert!(h.query_by_label_contains("more workspace").is_none());
    }

    #[test]
    fn the_close_button_works_from_the_keyboard_and_moves_nothing() {
        use egui_kittest::kittest::Queryable;
        let mut h = strip(&["Files", "Code"], 800.0);
        let at = h.get_by_label("3 Code").rect();
        h.get_by_label("2 Files").focus();
        h.run_steps(2);
        assert!(crate::find_bar::owns_keyboard(&h.ctx));
        assert_eq!(h.get_by_label("3 Code").rect(), at);
        let close = h.get_by_label("Close workspace Files").rect();
        assert!(close.width() >= 24.0 && close.height() >= 24.0);
        h.get_by_label("2 Files").hover();
        h.run_steps(2);
        assert_eq!(h.get_by_label("3 Code").rect(), at);
        // Tab goes from the tab to its close button; Space presses it.
        h.get_by_label("2 Files").focus();
        h.run_steps(2);
        h.key_press(egui::Key::Tab);
        h.run_steps(2);
        h.key_press(egui::Key::Space);
        h.run_steps(2);
        assert_eq!(h.state().workspaces.tabs.len(), 2);
        assert!(h.query_by_label_contains("Files").is_none());
    }

    #[test]
    fn dragging_in_a_scrolled_strip_moves_the_right_tab() {
        use egui_kittest::kittest::Queryable;
        let mut h = strip(&EIGHT, 640.0);
        h.state_mut()
            .dispatch("workspace.switch", &json!({ "n": 9 }))
            .expect("last");
        h.run_steps(3);
        let from = h.get_by_label("9 Notes").rect().center();
        let to = h.get_by_label("8 Music").rect().left_center() + egui::vec2(6.0, 0.0);
        h.drag_at(from);
        h.run_steps(2);
        h.hover_at(to);
        h.run_steps(2);
        h.drop_at(to);
        h.run_steps(3);
        let tabs = &h.state().workspaces.tabs;
        assert_eq!(tabs.get(7).map(|t| t.name.as_str()), Some("Notes"));
        assert_eq!(tabs.get(8).map(|t| t.name.as_str()), Some("Music"));
    }

    #[test]
    fn hidden_tabs_come_first_in_the_list() {
        let names = ["Files", "Code", "Server", "Media", "Music"];
        assert_eq!(found(&names, &(0..3), ""), [3, 4, 0, 1, 2]);
        assert_eq!(found(&names, &(2..5), " E"), [0, 1, 2, 3]);
        assert_eq!(found(&names, &(0..3), "mus"), [4]);
        assert!(found(&names, &(0..3), "zz").is_empty());
    }

    #[test]
    fn the_list_is_searched_and_left_with_the_keyboard() {
        use egui_kittest::kittest::Queryable;
        let mut h = strip(&EIGHT, 640.0);
        let order: Vec<u64> = h.state().workspaces.tabs.iter().map(|t| t.uid).collect();
        let more = h.get_by_label_contains("more workspaces");
        more.focus();
        h.run_steps(2);
        let button = h.ctx.memory(|m| m.focused());
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
        assert!(h.ctx.text_edit_focused(), "the field has the keyboard");
        h.event(egui::Event::Text("m".into()));
        h.run_steps(2);
        // Escape: nothing switched, and the keyboard is where it was.
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert_eq!(h.state().workspaces.active, 0);
        assert!(h.query_by_label_contains("Search workspaces").is_none());
        assert_eq!(h.ctx.memory(|m| m.focused()), button);
        // Media and Music match; the second one is picked with the arrow.
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
        h.event(egui::Event::Text("m".into()));
        h.run_steps(2);
        assert!(h.query_by_label("9 Notes").is_none());
        let rows = found(
            &[
                "Workspace 1",
                "Files",
                "Code",
                "Server",
                "Media",
                "Sync",
                "Photos",
                "Music",
            ],
            &(0..0),
            "m",
        );
        assert_eq!(rows, [4, 7]);
        h.key_press(egui::Key::ArrowDown);
        h.run_steps(2);
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
        assert!(h.query_by_label_contains("Search workspaces").is_none());
        let active = h.state().workspaces.active;
        assert!([4, 7].contains(&active), "{active}");
        let after: Vec<u64> = h.state().workspaces.tabs.iter().map(|t| t.uid).collect();
        assert_eq!(after, order);
    }

    #[test]
    fn the_tab_menu_opens_from_the_keyboard_and_pins() {
        use egui_kittest::kittest::Queryable;
        let mut h = strip(&["Files", "Code"], 800.0);
        let before = h.get_by_label("3 Code").rect().width();
        h.get_by_label("3 Code").focus();
        h.run_steps(2);
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
        h.run_steps(3);
        assert!(
            crate::find_bar::owns_keyboard(&h.ctx),
            "Tab stays in the menu"
        );
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(h.query_by_label("Pin tab").is_none());
        h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F10);
        h.run_steps(3);
        h.get_by_label("Pin tab").click();
        h.run_steps(3);
        let after = h.get_by_label_contains(", pinned").rect().width();
        assert_eq!(after, before, "the pin takes the close button's place");
        let tabs = &h.state().workspaces.tabs;
        assert!(tabs.first().is_some_and(|t| t.pinned && t.name == "Code"));
        assert_eq!(h.state().workspaces.active, 1);
        h.get_by_label_contains(", pinned").click_secondary();
        h.run_steps(3);
        h.state_mut().prefs.unsaved_workspaces = fm_engine::prefs::UnsavedWorkspaces::Discard;
        // Below the edge of this small window.
        h.get_by_label("Close other tabs").click_accesskit();
        h.run_steps(3);
        assert_eq!(h.state().workspaces.tabs.len(), 1);
    }

    #[test]
    fn middle_click_closes_and_double_click_renames() {
        use egui_kittest::kittest::Queryable;
        let mut s = Session::new().expect("session");
        for name in ["Files", "Code"] {
            s.dispatch("workspace.new", &json!({ "name": name }))
                .expect("new");
        }
        let tokens = Tokens::dark();
        let mut h = egui_kittest::Harness::builder()
            .with_size(egui::vec2(800.0, 400.0))
            .with_step_dt(0.05)
            .build_ui_state(
                move |ui, (s, dialogs): &mut (Session, Dialogs)| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    tab_bar(ui, s, &tokens, dialogs);
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                (s, Dialogs::default()),
            );
        h.run_steps(3);
        let at = h.get_by_label("2 Files").rect().center();
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Middle,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run_steps(1);
        }
        // Long enough that the next click starts a new count.
        h.run_steps(12);
        assert!(h.query_by_label_contains("Files").is_none());
        let at = h.get_by_label("2 Code").rect().center();
        for pressed in [true, false, true, false] {
            h.event(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run_steps(1);
        }
        h.run_steps(3);
        assert!(h.ctx.text_edit_focused(), "the rename dialog is open");
        assert_eq!(h.state().0.workspaces.tabs.len(), 2);
    }

    #[test]
    fn many_tabs_do_not_panic() {
        let mut s = Session::new().expect("session");
        for _ in 0..25 {
            s.dispatch("workspace.new", &json!({})).expect("new");
        }
        frame(&mut s, &Tokens::dark());
    }
}
