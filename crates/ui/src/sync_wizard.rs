//! The guided sync workflow: one question per screen, then a review that compares and changes
//! nothing until the user presses the start button. Every answer is a `sync.profile.set` patch and
//! every move a `sync.wizard.go`; the window state lives in the engine.

use egui::RichText;
use fm_engine::sync_hub::{Arming, Phase, SyncState, WIZARD_REVIEW};
use fm_sync::{CompareMethod, DeletePolicy, Side, SyncMode};
use serde_json::{Value, json};

use crate::sync::{
    Command, Draft, browse_button, caption, caption_height, check_button, grid_reserving,
    set_profile, status_bar, swap_button,
};
use crate::sync_icons::{self, Icon};
use crate::theme::Tokens;

const TITLES: [&str; 7] = [
    "Folders",
    "Goal",
    "Deleting",
    "Compare by",
    "Leave out",
    "Keep in sync",
    "Review",
];

/// A choice shown as a card: a title, a sentence on what it means, and whether it is selected.
fn option(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    icon: Icon,
    selected: bool,
    title: &str,
    text: &str,
) -> bool {
    let stroke = if selected {
        egui::Stroke::new(2.0, tokens.accent)
    } else {
        egui::Stroke::new(1.0, tokens.text_muted.gamma_multiply(0.5))
    };
    let fill = if selected { tokens.hover_bg } else { tokens.bg };
    let inner = egui::Frame::new()
        .fill(fill)
        .stroke(stroke)
        .corner_radius(tokens.corner_radius)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                sync_icons::icon(ui, tokens, icon, 24.0);
                ui.vertical(|ui| {
                    ui.label(RichText::new(title).strong().color(tokens.text));
                    ui.label(RichText::new(text).color(tokens.text_muted));
                });
            });
        });
    let r = ui.interact(
        inner.response.rect,
        inner.response.id.with("pick"),
        egui::Sense::click(),
    );
    r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

pub(crate) fn show(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    draft: &mut Draft,
    commands: &mut Vec<Command>,
) {
    let step = state.step.min(WIZARD_REVIEW);
    let area = ui.available_rect_before_wrap();
    let rail = rail_width(ui, tokens);
    let numbered = area.width() - rail >= tokens.font_size * 33.0
        && area.height() >= rail_row(tokens) * TITLES.len() as f32 + footer_height(ui, tokens);
    // The steps first: that is the reading order.
    if numbered {
        let mut side = ui.new_child(
            egui::UiBuilder::new()
                .max_rect(area.with_max_x(area.left() + rail))
                .layout(egui::Layout::top_down(egui::Align::Min)),
        );
        steps_list(&mut side, tokens, state, step, commands);
    }
    let form = if numbered {
        area.with_min_x(area.left() + rail + 2.0 * RAIL_GAP)
    } else {
        area
    };
    let column = ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(form)
            .layout(egui::Layout::top_down(egui::Align::Min)),
        |ui| {
            let top = ui.cursor().top();
            if !numbered {
                caption(ui, tokens, &step_name(usize::from(step)));
            }
            heading(ui, tokens, state, step);
            let designed = FORM_HEIGHT - (ui.cursor().top() - top);
            if step == WIZARD_REVIEW {
                return review(ui, tokens, state, draft, commands, designed);
            }
            // A taller window gives every step the same extra room, so Back/Next stay put.
            // Never less than designed, unless the page does not fit on the screen.
            // A little less is fine: the window's size is what every step goes by.
            let min = body_min(ui, designed) - 4.0;
            let body = crate::sync::part_height(ui, "wizard", "step", designed, min);
            fixed_body(ui, body, |ui| {
                ui.add_enabled_ui(!state.busy(), |ui| match step {
                    0 => folders(ui, tokens, state, draft, commands),
                    1 => goal(ui, tokens, state, commands),
                    2 => deleting(ui, tokens, state, commands),
                    3 => compare_by(ui, tokens, state, commands),
                    4 => leave_out(ui, tokens, state, commands),
                    _ => keep_in_sync(ui, tokens, state, commands),
                });
            })
        },
    );
    if numbered {
        ui.painter().vline(
            area.left() + rail + RAIL_GAP,
            area.top()..=column.response.rect.bottom(),
            egui::Stroke::new(tokens.border_width, tokens.border),
        );
    }
    ui.separator();
    // Top of the row of buttons: the anchor that stays in place on every step.
    let anchor = ui.cursor().top();
    let height = footer_height(ui, tokens);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_height(height);
            if step == WIZARD_REVIEW {
                review_buttons(ui, tokens, state, commands);
            } else {
                setup_buttons(ui, tokens, step, state, commands);
            }
        },
    );
    let page = if step == WIZARD_REVIEW {
        "review"
    } else {
        "step"
    };
    crate::sync::measure_below(ui, "wizard", page, column.inner, anchor);
}

/// A body never shrinks below its designed height, unless the page does not fit in the app
/// window at all: then it gives that up so Back/Next and Start stay in view.
fn body_min(ui: &egui::Ui, designed: f32) -> f32 {
    if crate::sync::page_scrolls(ui) {
        SMALL_BODY_HEIGHT.min(designed)
    } else {
        designed
    }
}

/// The least a body takes on a screen too small for the designed page.
const SMALL_BODY_HEIGHT: f32 = 120.0;

/// The heading and the body of every step together, so the Back/Next buttons never move.
const FORM_HEIGHT: f32 = 500.0;
/// Between the list of steps, the line beside it and the form.
const RAIL_GAP: f32 = 12.0;
/// Review shows the save card below the body, so its body is that much shorter.
const SAVE_CARD_HEIGHT: f32 = 121.0;
/// The comparison result below the list in the review step.
pub(crate) const FOOTER_HEIGHT: f32 = 60.0;

/// Returns where the body ends: its own edge, so the spacing after it counts as page height
/// for [`crate::sync::measure_below`].
fn fixed_body(ui: &mut egui::Ui, height: f32, contents: impl FnOnce(&mut egui::Ui)) -> f32 {
    ui.scope(|ui| {
        egui::ScrollArea::vertical()
            .id_salt("fm-sync-wizard-body")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, contents);
    })
    .response
    .rect
    .bottom()
}

fn step_name(step: usize) -> String {
    let title = TITLES.get(step).copied().unwrap_or("");
    format!("Step {} of {}: {title}", step + 1, TITLES.len())
}

fn rail_row(tokens: &Tokens) -> f32 {
    (tokens.font_size * 2.5).max(crate::theme::MIN_TARGET)
}

/// The list of steps is as wide as its longest title needs.
fn rail_width(ui: &egui::Ui, tokens: &Tokens) -> f32 {
    let font = egui::FontId::proportional(tokens.font_size + 1.0);
    let widest = TITLES
        .iter()
        .map(|t| {
            ui.painter()
                .layout_no_wrap((*t).to_string(), font.clone(), tokens.text)
                .size()
                .x
        })
        .fold(0.0, f32::max);
    widest + rail_row(tokens) + 3.0 * tokens.padding + 8.0
}

/// The seven steps, numbered, with the current one marked. One that was answered goes back
/// to it, as Back does; nothing here goes forward.
fn steps_list(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    step: u8,
    commands: &mut Vec<Command>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let row = rail_row(tokens);
    let font = egui::FontId::proportional(tokens.font_size + 1.0);
    for (i, title) in (0_u8..).zip(TITLES) {
        let here = i == step;
        let back = i < step && !state.busy();
        let sense = if back {
            egui::Sense::click()
        } else {
            egui::Sense::hover()
        };
        let (rect, response) = ui.allocate_exact_size(egui::vec2(ui.available_width(), row), sense);
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, back, step_name(usize::from(i)))
        });
        ui.ctx().accesskit_node_builder(response.id, |node| {
            node.set_selected(here);
            if here {
                node.set_description("Current step");
            }
        });
        let painter = ui.painter();
        if here {
            painter.rect_filled(rect, tokens.corner_radius, tokens.selection_bg);
        } else if back && response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        }
        let radius = row * 0.36;
        let center = egui::pos2(rect.left() + tokens.padding + radius + 2.0, rect.center().y);
        let (fill, number) = if here {
            (tokens.accent, tokens.bg)
        } else {
            (tokens.panel.lerp_to_gamma(tokens.text, 0.16), tokens.text)
        };
        painter.circle_filled(center, radius, fill);
        painter.text(
            center,
            egui::Align2::CENTER_CENTER,
            i + 1,
            egui::FontId::proportional(tokens.font_size),
            number,
        );
        painter.text(
            egui::pos2(center.x + radius + 2.0 * tokens.padding, rect.center().y),
            egui::Align2::LEFT_CENTER,
            title,
            font.clone(),
            if here || i < step {
                tokens.text
            } else {
                tokens.text_muted
            },
        );
        if response.has_focus() {
            crate::kit::cursor_outline(painter, rect, tokens);
        }
        if back
            && response
                .on_hover_cursor(egui::CursorIcon::PointingHand)
                .on_hover_text("Go back to this question; your answers are kept")
                .clicked()
        {
            commands.push(("sync.wizard.go", json!({ "step": i })));
        }
    }
}

/// What a step asks, and a line of help where the choices do not say it all.
fn question(state: &SyncState, step: u8) -> (&'static str, &'static str) {
    match step {
        0 => ("Choose two folders", ""),
        1 => ("What should the sync do?", ""),
        2 if state.profile.mode == SyncMode::Update => (
            "Nothing to decide here",
            "Copying new and changed files never deletes anything.",
        ),
        2 => ("How should files that have to go be deleted?", ""),
        3 => ("When does a file count as different?", ""),
        4 => (
            "What should be left out?",
            "Leave the list empty to include everything.",
        ),
        5 => ("Should the folders stay in sync after the first run?", ""),
        _ if state.held().is_some() => ("Review the changes", ""),
        _ if state.watching() => (
            "Keeping in sync",
            "Changes are applied automatically, also when you hide this window.",
        ),
        _ => (
            "Review the changes",
            "Check the list, then press Start. Nothing has been changed yet.",
        ),
    }
}

fn heading(ui: &mut egui::Ui, tokens: &Tokens, state: &SyncState, step: u8) {
    let (title, help) = question(state, step);
    let title = ui.label(
        RichText::new(title)
            .strong()
            .size(tokens.font_size + 5.0)
            .color(tokens.text),
    );
    ui.ctx().accesskit_node_builder(title.id, |node| {
        node.set_role(egui::accesskit::Role::Heading);
    });
    if !help.is_empty() {
        ui.label(RichText::new(help).color(tokens.text_muted));
    }
    if step == WIZARD_REVIEW
        && let Some(why) = state.held()
    {
        action_required(ui, tokens, &why);
    }
    ui.add_space(6.0);
}

/// Keeping in sync has stopped for the user: said first and large, with what to do.
fn action_required(ui: &mut egui::Ui, tokens: &Tokens, why: &str) {
    let frame = egui::Frame::new()
        .fill(tokens.bg)
        .stroke(egui::Stroke::new(2.0, tokens.warning))
        .corner_radius(tokens.corner_radius)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                let size = tokens.font_size * 2.0;
                let (rect, _) =
                    ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::hover());
                crate::kit::paint(
                    ui.painter(),
                    crate::kit::Glyph::Warning,
                    rect.center(),
                    size,
                    tokens.warning,
                );
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 4.0;
                    ui.label(
                        RichText::new("Action required")
                            .strong()
                            .size(tokens.font_size + 2.0)
                            .color(tokens.text),
                    );
                    ui.label(RichText::new(format!("{why}.")).color(tokens.text));
                    ui.label(
                        RichText::new("Nothing is changed until you press Apply changes.")
                            .color(tokens.text_muted),
                    );
                });
            });
        });
    ui.ctx().accesskit_node_builder(frame.response.id, |node| {
        node.set_role(egui::accesskit::Role::Alert);
        node.set_label(format!("Action required. {why}"));
        node.set_live(egui::accesskit::Live::Assertive);
    });
}

/// One folder: its label, then the path with Browse beside it.
fn folder_line(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    label: &str,
    text: &mut String,
    field: &'static str,
    commands: &mut Vec<Command>,
) {
    let label_response = ui.label(RichText::new(label).color(tokens.text));
    ui.horizontal(|ui| {
        // As wide as it was last drawn; the path gets the rest.
        let id = egui::Id::NULL.with("fm-sync-browse-width");
        let known = ui.data(|d| d.get_temp::<f32>(id));
        let browse = known.unwrap_or(tokens.font_size * 8.0);
        // Two points for the outlines, or the window would grow by them.
        let width = ui.available_width() - browse - ui.spacing().item_spacing.x - 2.0;
        let path = ui
            .add(crate::sync::input(text).desired_width(width.max(80.0)))
            .labelled_by(label_response.id);
        if path.lost_focus() {
            set_profile(commands, json!({ field: text.trim() }));
        }
        let button = browse_button(ui, label, text, field, commands).rect.width();
        if known.is_none_or(|w| (w - button).abs() > 0.5) {
            ui.data_mut(|d| d.insert_temp(id, button));
            ui.ctx().request_repaint();
        }
    });
}

fn folders(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    draft: &mut Draft,
    commands: &mut Vec<Command>,
) {
    folder_line(
        ui,
        tokens,
        "First folder (left)",
        &mut draft.left,
        "left",
        commands,
    );
    ui.add_space(6.0);
    swap_button(ui, tokens, state, draft, "Swap folders", commands);
    ui.add_space(6.0);
    folder_line(
        ui,
        tokens,
        "Second folder (right)",
        &mut draft.right,
        "right",
        commands,
    );
    ui.add_space(6.0);
    crate::dialog_style::hint(
        ui,
        tokens,
        "A folder that does not exist yet is created when you start.",
    );
    if let Err(e) = state.profile.validate()
        && !state.profile.left.is_empty()
        && !state.profile.right.is_empty()
    {
        ui.label(RichText::new(e.to_string()).color(tokens.text_muted));
    }
}

fn goal(ui: &mut egui::Ui, tokens: &Tokens, state: &SyncState, commands: &mut Vec<Command>) {
    let p = &state.profile;
    if option(
        ui,
        tokens,
        Icon::Update,
        p.mode == SyncMode::Update,
        "Copy new and changed files",
        "Files that are new or newer in the source are copied to the other folder. \
         Nothing is ever deleted.",
    ) {
        set_profile(commands, json!({ "mode": "Update" }));
    }
    if option(
        ui,
        tokens,
        Icon::Mirror,
        p.mode == SyncMode::Mirror,
        "Make the target an exact copy",
        "The target ends up identical to the source. Files that exist only in the target \
         are deleted (the next question decides how).",
    ) {
        set_profile(commands, json!({ "mode": "Mirror" }));
    }
    if option(
        ui,
        tokens,
        Icon::TwoWay,
        p.mode == SyncMode::TwoWay,
        "Merge both ways",
        "Changes made in either folder are carried over to the other one. If a file changed \
         on both sides it is listed as a conflict and left alone.",
    ) {
        set_profile(commands, json!({ "mode": "TwoWay" }));
    }
    if p.mode != SyncMode::TwoWay {
        ui.add_space(4.0);
        ui.label(RichText::new("Copy from:").color(tokens.text));
        ui.horizontal(|ui| {
            for (side, label, key) in [
                (Side::Left, "Left folder to right folder", "Left"),
                (Side::Right, "Right folder to left folder", "Right"),
            ] {
                if ui
                    .selectable_label(p.source == side, label)
                    .on_hover_text("Copy changes in this direction")
                    .clicked()
                {
                    set_profile(commands, json!({ "source": key }));
                }
            }
        });
    }
}

fn deleting(ui: &mut egui::Ui, tokens: &Tokens, state: &SyncState, commands: &mut Vec<Command>) {
    let p = &state.profile;
    if p.mode == SyncMode::Update {
        return;
    }
    if option(
        ui,
        tokens,
        Icon::Trash,
        p.delete.is_none() || p.delete == Some(DeletePolicy::Trash),
        "Move them to the trash (recommended)",
        "You can restore them from the trash. Folders on another computer have no trash \
         and delete permanently.",
    ) {
        set_profile(commands, json!({ "delete": Value::Null }));
    }
    if option(
        ui,
        tokens,
        Icon::Permanent,
        p.delete == Some(DeletePolicy::Permanent),
        "Delete them permanently",
        "They cannot be restored. You are asked to confirm before this happens.",
    ) {
        set_profile(commands, json!({ "delete": "Permanent" }));
    }
}

fn compare_by(ui: &mut egui::Ui, tokens: &Tokens, state: &SyncState, commands: &mut Vec<Command>) {
    let p = &state.profile;
    for (m, key, title, text) in [
        (
            CompareMethod::SizeMtime,
            "SizeMtime",
            "Size and date (fast, recommended)",
            "A file differs when its size or modification time differs. No file content is read.",
        ),
        (
            CompareMethod::Checksum,
            "Checksum",
            "Also check the content when unsure",
            "When sizes match but dates differ, the content is compared. Slower on large files.",
        ),
        (
            CompareMethod::ChecksumAlways,
            "ChecksumAlways",
            "Always check the content (slow, exact)",
            "Every file of the same size is read and compared. Use when dates cannot be trusted.",
        ),
    ] {
        if option(ui, tokens, Icon::compare(m), p.compare == m, title, text) {
            set_profile(commands, json!({ "compare": key }));
        }
    }
}

fn leave_out(ui: &mut egui::Ui, tokens: &Tokens, state: &SyncState, commands: &mut Vec<Command>) {
    if let Some(list) = crate::content_filters::pattern_list(
        ui,
        tokens,
        "sync-exclude",
        "Ignore these files and folders",
        &state.profile.filters.exclude,
        5.0,
    ) {
        set_profile(commands, json!({ "filters": { "exclude": list } }));
    }
    crate::dialog_style::hint(
        ui,
        tokens,
        "Patterns match names: * is any text, ? one character. For example *.tmp, .git or node_modules.",
    );
}

fn keep_in_sync(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    commands: &mut Vec<Command>,
) {
    let p = &state.profile;
    if option(
        ui,
        tokens,
        Icon::Check,
        !(p.watch.enabled || state.watching()),
        "No, synchronize once",
        "The changes are applied one time when you press Start. Run it again whenever you like.",
    ) {
        set_profile(
            commands,
            json!({ "watch": { "enabled": false, "poll_secs": p.watch.poll_secs } }),
        );
    }
    if option(
        ui,
        tokens,
        Icon::Loop,
        p.watch.enabled || state.watching(),
        "Yes, keep in sync while the app is open",
        "After the first run, later changes are applied automatically. Conflicts and large \
         deletes still wait for you. You can stop it from the Activity panel.",
    ) {
        set_profile(
            commands,
            json!({ "watch": { "enabled": true, "poll_secs": p.watch.poll_secs } }),
        );
    }
}

/// The row of buttons is as tall as its tallest button on every step.
fn footer_height(ui: &egui::Ui, tokens: &Tokens) -> f32 {
    sync_icons::button_height(ui, tokens, true)
}

fn next_label(step: u8) -> String {
    let next = TITLES.get(usize::from(step) + 1).copied();
    format!("Next: {}", next.unwrap_or("Review"))
}

/// Back and Next at the right end.
fn setup_buttons(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    step: u8,
    state: &SyncState,
    commands: &mut Vec<Command>,
) {
    let review = step + 1 == WIZARD_REVIEW;
    // Every Next is as wide as the widest, so Back stays in its place.
    let widest = (0..WIZARD_REVIEW)
        .map(|s| sync_icons::button_width(ui, tokens, &next_label(s), true))
        .fold(0.0, f32::max);
    let back = sync_icons::button_width(ui, tokens, "Back", false);
    let buttons = widest + back + ui.spacing().item_spacing.x;
    let note = (ui.available_width() - buttons - ui.spacing().item_spacing.x).max(0.0);
    ui.allocate_ui_with_layout(
        egui::vec2(note, ui.available_height()),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.set_min_width(note);
            ui.add(
                egui::Label::new(
                    RichText::new("Nothing changes until you click Start.")
                        .font(egui::FontId::proportional(tokens.font_size - 1.0))
                        .color(tokens.text_muted),
                )
                .truncate(),
            );
        },
    );
    ui.add_enabled_ui(step > 0 && !state.busy(), |ui| {
        if sync_icons::button(ui, tokens, Icon::Back, "Back", false)
            .on_hover_text("Return to the previous question; your answers are kept")
            .on_disabled_hover_text("This is the first question")
            .clicked()
        {
            commands.push(("sync.wizard.go", json!({ "step": step.saturating_sub(1) })));
        }
    });
    let ready = state.profile.validate().is_ok();
    ui.add_enabled_ui(ready && !state.busy(), |ui| {
        let icon = if review { Icon::Compare } else { Icon::Next };
        if sync_icons::button_at_least(ui, tokens, icon, &next_label(step), true, widest)
            .on_hover_text(if review {
                "Compare the folders and show what would change. Nothing is changed yet."
            } else {
                "Go on to the next question"
            })
            .on_disabled_hover_text("Choose two different folders first")
            .clicked()
        {
            commands.push(("sync.wizard.go", json!({ "step": step + 1 })));
        }
    });
}

/// Name and save the profile: prominent, on the last step.
fn save_card(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    draft: &mut Draft,
    commands: &mut Vec<Command>,
) {
    egui::Frame::new()
        .fill(tokens.hover_bg)
        .stroke(egui::Stroke::new(1.0, tokens.accent))
        .corner_radius(tokens.corner_radius)
        .inner_margin(10.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                sync_icons::save_illustration(ui, tokens, 88.0, state.saved);
                ui.vertical(|ui| {
                    ui.label(
                        RichText::new("Name and save this sync")
                            .strong()
                            .color(tokens.text),
                    );
                    ui.label(
                        RichText::new(
                            "Saved syncs appear under Profiles so you can run them again. \
                             Saving changes nothing in your folders.",
                        )
                        .color(tokens.text_muted),
                    );
                    ui.horizontal(|ui| {
                        let r = ui.add(
                            crate::sync::input(&mut draft.name)
                                .hint_text("Name")
                                .desired_width(280.0),
                        );
                        if r.lost_focus() && draft.name != state.profile.name {
                            commands.push(("sync.profile.rename", json!({ "name": draft.name })));
                        }
                        let label = if state.saved { "Saved" } else { "Save profile" };
                        ui.add_enabled_ui(!state.busy(), |ui| {
                            if sync_icons::button(ui, tokens, Icon::Save, label, !state.saved)
                                .on_hover_text("Keep this sync in the list of saved syncs")
                                .clicked()
                            {
                                if draft.name != state.profile.name {
                                    commands.push((
                                        "sync.profile.rename",
                                        json!({ "name": draft.name }),
                                    ));
                                }
                                commands.push(("sync.profile.save", Value::Null));
                            }
                        });
                    });
                });
            });
        });
}

fn review(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    draft: &mut Draft,
    commands: &mut Vec<Command>,
    form: f32,
) -> f32 {
    // On the low side: the cards below grow with the font, and a first guess that is too high
    // would make the window taller and move the buttons. The list gets the rest right after.
    let designed =
        (form - SAVE_CARD_HEIGHT - FOOTER_HEIGHT - 60.0 - 3.0 * caption_height(ui, tokens))
            .max(100.0);
    let body = crate::sync::part_height(ui, "wizard", "review", designed, body_min(ui, designed));
    let body_end = fixed_body(ui, body, |ui| {
        grid_reserving(ui, tokens, state, commands, 0.0, true);
    });
    // Outside the scrolling body so the result of the comparison is always in view.
    egui::Frame::new()
        .fill(tokens.hover_bg)
        .corner_radius(tokens.corner_radius)
        .inner_margin(8.0)
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(FOOTER_HEIGHT - 16.0);
            ui.horizontal_top(|ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    crate::sync::expand_button(ui, tokens);
                    ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                        status_bar(ui, tokens, state, commands);
                    });
                });
            });
        });
    ui.separator();
    ui.add_space(8.0);
    save_card(ui, tokens, state, draft, commands);
    ui.add_space(4.0);
    let keep = state.profile.watch.enabled;
    // Their room stays while they do not apply: the window would grow when they come back.
    ui.scope(|ui| {
        if state.busy() {
            ui.set_invisible();
        }
        let start = if state.held().is_some() {
            "Apply changes: carries out the listed changes. Keeping in sync then goes on."
        } else if state.watching() {
            "Stop syncing: later changes are no longer applied. Files stay as they are."
        } else if keep {
            "Start and keep in sync: applies the listed changes now, then applies later ones automatically."
        } else {
            "Start: applies the listed changes once."
        };
        for text in [
            start,
            "Back: change an answer. Nothing is changed.",
            "Compare again: scan the folders once more. Nothing is changed.",
        ] {
            caption(ui, tokens, text);
        }
    });
    body_end
}

/// Whether Start was meant: the second click of a double click on Next, which was in the same
/// corner a moment before, must not start anything.
fn starts(button: &egui::Response) -> bool {
    button.clicked() && !button.double_clicked() && !button.triple_clicked()
}

fn review_buttons(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    state: &SyncState,
    commands: &mut Vec<Command>,
) {
    let keep = state.profile.watch.enabled;
    let working = state.busy();
    let has_work = state.plan.as_ref().is_some_and(|p| !p.is_empty_work());
    let comparing =
        matches!(state.phase, Phase::Comparing { .. }) || state.arming == Arming::Comparing;
    if working {
        if crate::kit::cancel(ui, "Cancel", "Stop the running scan or synchronization").clicked() {
            commands.push(("sync.cancel", Value::Null));
        }
        if state.watching() {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::sync::hide_button(ui).clicked() {
                    commands.push(("sync.minimize", Value::Null));
                }
            });
        }
    } else {
        if sync_icons::button(ui, tokens, Icon::Back, "Back", false)
            .on_hover_text("Return to the previous question")
            .clicked()
        {
            commands.push(("sync.wizard.go", json!({ "step": WIZARD_REVIEW - 1 })));
        }
        let compare = sync_icons::button(ui, tokens, Icon::Compare, "Compare again", false)
            .on_hover_text("Scan both folders again and refresh the list");
        if compare.clicked() {
            commands.push(("sync.wizard.go", json!({ "step": WIZARD_REVIEW })));
        }
        // The action that changes files sits alone in the far corner, away from Next/Back.
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if state.watching() {
                if state.held().is_some()
                    && starts(&check_button(
                        ui,
                        tokens,
                        "Apply changes",
                        "Carry out the listed changes and go on keeping the folders in sync",
                    ))
                {
                    commands.push(("sync.run", Value::Null));
                }
                // As high as the buttons at the left.
                ui.spacing_mut().interact_size.y = compare.rect.height();
                if crate::sync::hide_button(ui).clicked() {
                    commands.push(("sync.minimize", Value::Null));
                }
                if crate::kit::cancel(
                    ui,
                    "Stop syncing",
                    "Stop keeping the two folders in sync; files stay as they are",
                )
                .clicked()
                {
                    commands.push(("sync.watch.stop", Value::Null));
                }
            } else if keep && !comparing && state.plan.is_some() {
                // Also after Stop syncing or a switch of view, which end the wait for
                // Start but keep the list: Start picks it up again.
                if starts(&check_button(
                    ui,
                    tokens,
                    "Start and keep in sync",
                    "Apply the listed changes now, then apply later ones automatically",
                )) {
                    commands.push(("sync.watch.confirm", Value::Null));
                }
            } else if !keep && has_work && !comparing {
                if starts(&check_button(
                    ui,
                    tokens,
                    "Start: synchronize now",
                    "Carry out the listed actions once",
                )) {
                    commands.push(("sync.run", Value::Null));
                }
            } else if !comparing && state.plan.is_some() {
                ui.label(RichText::new("The folders already match.").color(tokens.text_muted));
            }
        });
    }
}
