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

/// The row of workspace tabs: click to switch, `×` or middle-click to close, drag to
/// reorder, right-click for rename, save and the per-workspace options.
pub fn tab_bar(ui: &mut Ui, s: &mut Session, tokens: &Tokens, dialogs: &mut Dialogs) {
    let mut actions: Vec<Action> = Vec::new();
    let mut rename: Option<usize> = None;
    // Each tab's label and close button together: where a dragged tab can land.
    let mut slots: Vec<Rect> = Vec::new();
    let mut dragging: Option<usize> = None;
    let mut released: Option<usize> = None;
    let count = s.workspaces.tabs.len();
    egui::ScrollArea::horizontal()
        .id_salt("workspace-tabs")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = tokens.padding;
                for ix in 0..count {
                    let Some(tab) = s.workspaces.tabs.get(ix) else {
                        continue;
                    };
                    let active = ix == s.workspaces.active;
                    let mut label = if ix < 10 {
                        format!("{} {}", (ix + 1) % 10, tab.name)
                    } else {
                        tab.name.clone()
                    };
                    if tab.dirty || s.tab_shows_unsaved_archive(ix) {
                        label.push_str(" •");
                    }
                    let hint = flags_hint(s, tab.uid);
                    let uid = tab.uid;
                    let resp = ui
                        .add(egui::Button::selectable(active, label).sense(Sense::click_and_drag()))
                        .on_hover_text(hint);
                    let tab_rect = resp.rect;
                    if resp.dragged() {
                        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                        dragging = Some(ix);
                    }
                    if resp.drag_stopped() {
                        released = Some(ix);
                    } else if resp.clicked() && !active {
                        actions.push(("workspace.switch", json!({ "n": ix + 1 })));
                    }
                    if resp.middle_clicked() {
                        actions.push(("workspace.close", json!({ "tab": ix })));
                    }
                    resp.context_menu(|ui| {
                        let saved = s.workspaces.saved_for(uid);
                        if ui
                            .button("Rename…")
                            .on_hover_text("Give this workspace another name")
                            .clicked()
                        {
                            rename = Some(ix);
                            ui.close();
                        }
                        if ui
                            .button("Save")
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
                            if ui
                                .checkbox(&mut on, text)
                                .on_hover_text(match id {
                                    "workspace.autosave" => {
                                        "Save this workspace automatically when it changes"
                                    }
                                    "workspace.startup" => {
                                        "Open this workspace when the app starts"
                                    }
                                    _ => "Open this workspace when no other is set for startup",
                                })
                                .changed()
                            {
                                actions.push((id, json!({ "tab": ix, "on": on })));
                            }
                        }
                        ui.separator();
                        if ui
                            .button("Close")
                            .on_hover_text("Close this workspace tab")
                            .clicked()
                        {
                            actions.push(("workspace.close", json!({ "tab": ix })));
                            ui.close();
                        }
                        reopen_item(ui, s, &mut actions);
                    });
                    let close = ui
                        .add(egui::Button::new(tokens.muted("×")).frame(false))
                        .on_hover_text("Close workspace");
                    if close.clicked() {
                        actions.push(("workspace.close", json!({ "tab": ix })));
                    }
                    slots.push(tab_rect.union(close.rect));
                }
                let plus = ui
                    .add(egui::Button::new("+"))
                    .on_hover_text("New workspace (Ctrl+T)");
                if plus.clicked() {
                    actions.push(("workspace.new", json!({})));
                }
                plus.context_menu(|ui| reopen_item(ui, s, &mut actions));
            });
        });
    let pointer_x = ui.input(|i| i.pointer.latest_pos()).map(|p| p.x);
    // While a tab is dragged, a bar in the gap shows where it will land.
    if let Some(from) = dragging
        && let Some(x) = pointer_x
        && let Some((gap, to)) = drop_slot(&slots, from, x)
        && to != from
        && let Some(line_x) = gap_x(&slots, gap, tokens.padding)
        && let Some(first) = slots.first()
    {
        let layer = egui::LayerId::new(egui::Order::Foreground, egui::Id::NULL.with("fm-tab-drop"));
        let w = tokens.border_width.max(2.0) + 1.0;
        let bar = Rect::from_center_size(
            egui::pos2(line_x, first.center().y),
            egui::vec2(w, first.height() + 4.0),
        );
        ui.ctx()
            .layer_painter(layer)
            .rect_filled(bar, w / 2.0, tokens.accent);
    }
    if let Some(from) = released
        && let Some(x) = pointer_x
        && let Some((_, to)) = drop_slot(&slots, from, x)
        && to != from
    {
        actions.push(("workspace.move", json!({ "from": from, "to": to })));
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
    if ui
        .add_enabled(any, egui::Button::new("Reopen closed tab"))
        .on_hover_text("Bring back the workspace tab closed last (Ctrl+Alt+W)")
        .clicked()
    {
        actions.push(("workspace.reopen", json!({})));
        ui.close();
    }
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
    fn many_tabs_do_not_panic() {
        let mut s = Session::new().expect("session");
        for _ in 0..25 {
            s.dispatch("workspace.new", &json!({})).expect("new");
        }
        frame(&mut s, &Tokens::dark());
    }
}
