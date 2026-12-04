//! Diff pane body: aligned side-by-side columns (or a unified list) over the engine's model.
//! The UI only draws; actions dispatch `diff.*` commands.

use egui::text::{CCursor, LayoutJob};
use egui::{Color32, FontId, ScrollArea, TextFormat, Ui, vec2};
use fm_engine::Session;
use fm_engine::diff_cmds::{DiffStatus, Outcome, Row, Tag};
use fm_layout::{DiffMode, PaneId};
use serde_json::json;

use crate::kit::{self, Glyph};
use crate::theme::Tokens;

/// Below this width the split view falls back to the unified list.
const MIN_SPLIT: f32 = 480.0;
const NUM_W: f32 = 44.0;

/// Draw the diff of a Preview pane. The pane toolbar (Preview/Diff toggle) is the
/// preview's; this draws the revision line, the status and the rows.
pub fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let Some(diff) = s.pane_diff(pane).cloned() else {
        ui.label("Select one file inside a git repository, or two files to compare.");
        return;
    };
    let state = diff.state.clone();
    let status = s.diff_view(pane).map(|v| v.status.clone());
    fm_engine::diff_find_cmds::prepare(s, pane);

    let pictures = matches!(status, Some(DiffStatus::Ready(_)))
        .then(|| s.diff_images(pane).cloned())
        .flatten();
    let picture_id = egui::Id::NULL.with(("diff-pictures", pane));
    let mut picked_mode = None;
    let can_patch = diff.patch_dir().is_some();
    let anchor = ui
        .horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Options sit inline when the bar is wide enough, else in a hamburger menu.
                let inline = inline_width(ui, diff.is_pair(), can_patch);
                if ui.available_width() >= inline + MIN_LEAD {
                    inline_controls(ui, s, pane, &diff, can_patch);
                } else {
                    controls(ui, s, pane, &diff, can_patch);
                }
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let bar = pictures
                        .as_ref()
                        .filter(|p| !(p.svg && state.source))
                        .map(|pair| {
                            crate::diff_image::PictureCompare::new(
                                pair,
                                state.image,
                                picture_id,
                                tokens,
                            )
                        });
                    if diff.is_pair() {
                        // The file names sit above their columns, not in this bar.
                        if let Some(bar) = &bar {
                            picked_mode = bar.mode_bar(ui);
                        }
                        return ui.label("");
                    }
                    let tail = if bar.is_some() { 320.0 } else { 150.0 };
                    let text = egui::WidgetText::from(diff.rev())
                        .into_galley(
                            ui,
                            Some(egui::TextWrapMode::Extend),
                            f32::INFINITY,
                            egui::TextStyle::Button,
                        )
                        .size()
                        .x;
                    let wanted = text + ui.spacing().button_padding.x * 2.0 + 40.0;
                    let width = wanted.min(ui.available_width() - tail).max(60.0);
                    let button = ui
                        .allocate_ui(vec2(width, ui.spacing().interact_size.y), |ui| {
                            ui.add(
                                egui::Button::new(diff.rev())
                                    .truncate()
                                    .right_text("   ")
                                    .min_size(vec2(width, 0.0)),
                            )
                        })
                        .inner
                        .on_hover_text(format!(
                            "{} - choose the branch, tag or commit to compare with",
                            diff.rev()
                        ));
                    crate::pane::paint_dropdown_triangle(ui, &button);
                    if button.clicked() {
                        s.dispatch_or_notice("preview.diff.picker", &json!({"pane": pane}));
                    }
                    if let Some(bar) = &bar {
                        picked_mode = bar.mode_bar(ui);
                    }
                    button
                })
                .inner
            })
            .inner
        })
        .inner;
    if diff.picker {
        picker(ui, s, pane, &diff, anchor.rect, tokens);
    }
    find_bar(ui, s, pane);
    patch_bar(ui, s, pane, &diff);
    ui.separator();

    if let Some(mode) = picked_mode {
        let mode = match mode {
            fm_layout::ImageCompare::Side => "side",
            fm_layout::ImageCompare::Swipe => "swipe",
            fm_layout::ImageCompare::Difference => "difference",
        };
        s.dispatch_or_notice("preview.diff.image", &json!({"pane": pane, "mode": mode}));
    }
    if let Some(pair) = pictures {
        if pair.svg {
            let label = if state.source {
                "Show picture"
            } else {
                "Show source"
            };
            let tip = "Switch between the rendered SVGs and the text diff of their source";
            if kit::button(ui, Glyph::Swap, label, tip).clicked() {
                s.dispatch_or_notice("preview.diff.source", &json!({"pane": pane}));
            }
        }
        if !(pair.svg && state.source) {
            crate::diff_image::PictureCompare::new(&pair, state.image, picture_id, tokens).show(ui);
            return;
        }
    }

    match status {
        None | Some(DiffStatus::Loading) => {
            ui.label("Comparing…");
        }
        Some(DiffStatus::Failed(e)) => {
            ui.colored_label(tokens.error, e);
        }
        Some(DiffStatus::Ready(outcome)) => match outcome.as_ref() {
            Outcome::Binary { same } => {
                ui.label(if *same {
                    "Binary files are identical"
                } else {
                    "Binary files differ"
                });
            }
            Outcome::Text(model) => {
                let summary = if model.identical() {
                    if diff.is_pair() {
                        "The files are identical".to_string()
                    } else {
                        format!("No changes against {}", diff.rev())
                    }
                } else {
                    format!(
                        "Change {} of {} · +{} -{}",
                        state.current.min(model.changes.len().saturating_sub(1)) + 1,
                        model.changes.len(),
                        model.added,
                        model.removed
                    )
                };
                ui.label(egui::RichText::new(summary).color(tokens.text_muted));
                let unified = state.mode == DiffMode::Unified || ui.available_width() < MIN_SPLIT;
                let target = model
                    .changes
                    .get(state.current)
                    .copied()
                    .map(|row| (state.current, row));
                let block = target.map(|(_, start)| {
                    let len = model
                        .rows
                        .iter()
                        .skip(start)
                        .take_while(|r| r.tag != Tag::Equal)
                        .count();
                    start..start + len
                });
                if column_headers(ui, &diff, unified, tokens) {
                    s.dispatch_or_notice("preview.diff.swap", &json!({"pane": pane}));
                }
                let find = s.diffs_find(pane).filter(|f| f.open && !f.hits.is_empty());
                rows(
                    ui,
                    pane,
                    outcome.clone(),
                    unified,
                    (target, block),
                    (state.jumps, find),
                    tokens,
                );
            }
        },
    }
}

/// A side as a bold file name plus a muted line saying where it comes from.
fn side_parts(side: &fm_layout::DiffSide) -> (String, String) {
    use fm_layout::DiffSide;
    let split = |path: &str| match path.trim_end_matches(['/', '\\']).rsplit_once(['/', '\\']) {
        Some((dir, name)) => (name.to_string(), dir.to_string()),
        None => (path.to_string(), String::new()),
    };
    match side {
        DiffSide::File(p) | DiffSide::Uri(p) => split(p),
        DiffSide::Rev { rel, rev, .. } => (split(rel).0, format!("at {rev}")),
        DiffSide::Index { rel, .. } => (split(rel).0, "staged".to_string()),
    }
}

/// What each side of the comparison is called above its column: (name, detail, full text).
fn side_titles(diff: &fm_engine::diff_cmds::PaneDiff) -> [(String, String, String); 2] {
    let (left, right) = (&diff.state.left, &diff.state.right);
    let part = |side: &fm_layout::DiffSide| {
        let (name, detail) = side_parts(side);
        (name, detail, side.label())
    };
    let mut titles = [part(left), part(right)];
    if !diff.is_pair() {
        titles[1].1 = "Working copy".to_string();
    }
    titles
}

/// One header per column, exactly as wide as the column below it: red for the old (left)
/// side, green for the new (right) one, so it is clear where additions will show. Each shows
/// the file name in bold, where it lives underneath, and an OLD / NEW badge.
fn column_headers(
    ui: &mut Ui,
    diff: &fm_engine::diff_cmds::PaneDiff,
    unified: bool,
    tokens: &Tokens,
) -> bool {
    let width = (ui.available_width() - ui.spacing().scroll.allocated_width()).max(0.0);
    let height = ui.spacing().interact_size.y * 1.9;
    // Air above and below keeps the cards visibly apart from the diff rows.
    let (outer, _) = ui.allocate_exact_size(vec2(width, height + 16.0), egui::Sense::hover());
    let rect = egui::Rect::from_min_size(outer.min + vec2(0.0, 6.0), vec2(width, height));
    let half = ((width - 4.0) / 2.0).max(0.0);
    let columns = [
        (rect.min, tokens.hover_bg),
        (rect.min + vec2(half + 4.0, 0.0), tokens.hover_bg),
    ];
    for ((((name, detail, full), (min, fill)), sign), role) in side_titles(diff)
        .into_iter()
        .zip(columns)
        .zip(['-', '+'])
        .zip(["OLD", "NEW"])
    {
        let column = egui::Rect::from_min_size(min, vec2(half, height));
        let painter = ui.painter();
        painter.rect_filled(column, 0.0, fill);
        let accent = if sign == '-' {
            tokens.error
        } else {
            tokens.success
        };
        painter.rect_filled(
            egui::Rect::from_min_size(column.min, vec2(3.0, height)),
            0.0,
            accent,
        );
        // The badge keeps its width; the text gets the rest.
        let badge = painter.layout_no_wrap(
            role.to_string(),
            FontId::proportional(tokens.font_size * 0.8),
            accent,
        );
        let pill = egui::Rect::from_center_size(
            column.right_center() - vec2(badge.size().x / 2.0 + 24.0, 0.0),
            badge.size() + vec2(12.0, 6.0),
        );
        painter.rect_stroke(
            pill,
            pill.height() / 2.0,
            egui::Stroke::new(1.0, accent),
            egui::StrokeKind::Inside,
        );
        painter.galley(pill.center() - badge.size() / 2.0, badge, accent);
        let room = (pill.left() - column.left() - NUM_W - 8.0).max(0.0);
        let line = |text: String, size: f32, color: Color32, bold: bool| {
            let text = if unified && bold {
                format!("{sign} {text}")
            } else {
                text
            };
            let family = if bold {
                egui::FontFamily::Name("bold".into())
            } else {
                egui::FontFamily::Proportional
            };
            let family = if ui.fonts(|f| f.families().contains(&family)) {
                family
            } else {
                egui::FontFamily::Proportional
            };
            let mut job = LayoutJob::simple_singleline(text, FontId::new(size, family), color);
            job.wrap.max_width = room;
            job.wrap.max_rows = 1;
            job.wrap.break_anywhere = true;
            ui.fonts_mut(|f| f.layout_job(job))
        };
        let top = line(name, tokens.font_size * 1.1, tokens.text, true);
        let sub = line(detail, tokens.font_size * 0.85, tokens.text_muted, false);
        let gap = 1.0;
        let y = column.center().y - (top.size().y + sub.size().y + gap) / 2.0;
        let x = column.left() + NUM_W;
        let sub_y = y + top.size().y + gap;
        ui.painter().galley(egui::pos2(x, y), top, tokens.text);
        ui.painter()
            .galley(egui::pos2(x, sub_y), sub, tokens.text_muted);
        ui.interact(
            column,
            ui.make_persistent_id(("diff-title", min.x as i32)),
            egui::Sense::hover(),
        )
        .on_hover_text(full);
    }
    // The swap button straddles the seam between the two cards.
    if !diff.is_pair() {
        return false;
    }
    let size = ui.spacing().interact_size.y.max(26.0);
    let at = egui::Rect::from_center_size(
        egui::pos2(rect.min.x + half + 2.0, rect.center().y),
        vec2(size, size),
    );
    ui.scope_builder(egui::UiBuilder::new().max_rect(at), |ui| {
        kit::icon_only(ui, true, Glyph::Swap, SWAP_TIP).clicked()
    })
    .inner
}

/// Find row under the diff bar (Ctrl+F). All changes go through the `preview.find.*` commands.
fn find_bar(ui: &mut Ui, s: &mut Session, pane: PaneId) {
    let Some(find) = s.diffs_find(pane).filter(|f| f.open) else {
        return;
    };
    let (mut query, mut case) = (find.query.clone(), find.case_sensitive);
    let (count, current, capped, focus) = (find.hits.len(), find.current, find.capped, find.focus);
    let mut actions: Vec<(&str, serde_json::Value)> = Vec::new();
    let row = vec2(ui.available_width(), ui.spacing().interact_size.y);
    ui.allocate_ui_with_layout(
        row,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            if kit::cancel(ui, "Close", "Close find in the diff (Escape)").clicked() {
                actions.push(("preview.find.close", json!({"pane": pane})));
            }
            // Laid out right to left: Previous ends up before Next, as in the Preview's Find
            // bar. Words, not arrows: the arrow glyphs are not in every UI font.
            for (label, id, glyph, tip) in [
                (
                    "Next",
                    "preview.find.next",
                    Glyph::Down,
                    "Next match (Enter, F3)",
                ),
                (
                    "Previous",
                    "preview.find.previous",
                    Glyph::Up,
                    "Previous match (Shift+Enter, Shift+F3)",
                ),
            ] {
                if kit::button_enabled(ui, count > 0, glyph, label, tip).clicked() {
                    actions.push((id, json!({"pane": pane})));
                }
            }
            if ui
                .add(egui::Button::selectable(case, "Aa"))
                .on_hover_text("Match case")
                .clicked()
            {
                case = !case;
            }
            let status = if query.is_empty() {
                String::new()
            } else if count == 0 {
                "No matches".into()
            } else {
                format!(
                    "{} / {}{}",
                    current + 1,
                    count,
                    if capped { "+" } else { "" }
                )
            };
            ui.label(status);
            let query_id = egui::Id::NULL.with(("diff-find-query", pane));
            if ui.memory(|m| m.has_focus(query_id)) {
                for (modifiers, id) in [
                    (egui::Modifiers::SHIFT, "preview.find.previous"),
                    (egui::Modifiers::NONE, "preview.find.next"),
                ] {
                    if ui.input_mut(|i| i.consume_key(modifiers, egui::Key::Enter)) {
                        actions.push((id, json!({"pane": pane})));
                    }
                }
            }
            let response = ui.add(
                egui::TextEdit::singleline(&mut query)
                    .id(query_id)
                    .hint_text("Find in diff")
                    .desired_width(ui.available_width().max(40.0))
                    .char_limit(fm_engine::preview_find_cmds::MAX_QUERY),
            );
            response.widget_info(|| {
                egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Find in diff")
            });
            let focus_id = egui::Id::NULL.with(("diff-find-focus", pane));
            if ui.data(|d| d.get_temp::<u64>(focus_id)) != Some(focus) {
                response.request_focus();
                ui.data_mut(|d| d.insert_temp(focus_id, focus));
            }
        },
    );
    if query
        != s.diffs_find(pane)
            .map(|f| f.query.clone())
            .unwrap_or_default()
        || case != s.diffs_find(pane).is_some_and(|f| f.case_sensitive)
    {
        actions.insert(
            0,
            (
                "preview.find.set",
                json!({"pane": pane, "query": query, "case_sensitive": case}),
            ),
        );
    }
    for (id, params) in actions {
        s.dispatch_or_notice(id, &params);
    }
}

/// Room the revision button and "vs Working copy" need before the options go inline.
const MIN_LEAD: f32 = 200.0;
const SWAP_TIP: &str = "Swap the two files: the left side is the old one, the right side the new one (additions are green)";
const PATCH_TIP: &str = "Save this diff as a .patch file (unified diff)";

/// Width of the inline icon buttons: one square per button plus the gaps.
fn inline_width(ui: &Ui, pair: bool, can_patch: bool) -> f32 {
    let count = 5 + usize::from(pair) + usize::from(can_patch);
    let size = ui.spacing().interact_size.y.max(26.0);
    count as f32 * (size + ui.spacing().item_spacing.x) + 8.0
}

fn nav_tip(s: &Session, id: &str, tip: &str) -> String {
    match s.registry.get(id).and_then(|spec| spec.shortcut) {
        Some(key) => format!("{tip} ({key})"),
        None => tip.to_string(),
    }
}

/// Ask for the patch name: the diff bar shows a name row next to the file.
fn ask_patch_name(ui: &Ui, pane: PaneId, diff: &fm_engine::diff_cmds::PaneDiff) {
    let id = egui::Id::NULL.with(("diff-patch-name", pane));
    ui.data_mut(|d| d.insert_temp(id, diff.patch_name()));
}

/// The options as icon buttons, laid out right to left (Reload ends up rightmost).
fn inline_controls(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    diff: &fm_engine::diff_cmds::PaneDiff,
    can_patch: bool,
) {
    if kit::icon_only(
        ui,
        true,
        Glyph::Refresh,
        "Reload - recompute the diff from the files on disk",
    )
    .clicked()
    {
        s.dispatch_or_notice("preview.diff.reload", &json!({"pane": pane}));
    }
    if can_patch && kit::icon_only(ui, true, Glyph::Save, PATCH_TIP).clicked() {
        ask_patch_name(ui, pane, diff);
    }
    ui.add_space(6.0);
    if kit::icon_toggle(
        ui,
        diff.state.ignore_eol,
        Glyph::LineEnd,
        "Ignore line endings - treat CRLF and LF as equal",
    )
    .clicked()
    {
        s.dispatch_or_notice("preview.diff.eol", &json!({"pane": pane}));
    }
    let unified = diff.state.mode == DiffMode::Unified;
    let (glyph, tip) = if unified {
        (Glyph::Rows, "Unified - one column (click for side by side)")
    } else {
        (Glyph::Columns, "Side by side (click for one column)")
    };
    if kit::icon_toggle(ui, unified, glyph, tip).clicked() {
        s.dispatch_or_notice("preview.diff.mode", &json!({"pane": pane}));
    }
    if diff.is_pair() && kit::icon_only(ui, true, Glyph::Swap, SWAP_TIP).clicked() {
        s.dispatch_or_notice("preview.diff.swap", &json!({"pane": pane}));
    }
    ui.add_space(6.0);
    for (glyph, id, tip) in [
        (Glyph::Down, "preview.diff.next", "Next change"),
        (Glyph::Up, "preview.diff.prev", "Previous change"),
    ] {
        let hover = nav_tip(s, id, tip);
        if kit::icon_only(ui, true, glyph, &hover).clicked() {
            s.dispatch_or_notice(id, &json!({"pane": pane}));
        }
    }
}

/// Diff options in a hamburger menu so the bar never forces the pane wider: change
/// navigation, layout, line endings, patch export and reload.
fn controls(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    diff: &fm_engine::diff_cmds::PaneDiff,
    can_patch: bool,
) {
    let button = egui::Button::new("").min_size(vec2(28.0, 0.0));
    let mut ask = false;
    let (response, _) = egui::containers::menu::MenuButton::from_button(button).ui(ui, |ui| {
        let mut run = |ui: &mut Ui, label: String, id: &str| {
            let mut button = egui::Button::new(label);
            if let Some(key) = s.registry.get(id).and_then(|spec| spec.shortcut) {
                button = button.shortcut_text(key);
            }
            let tip = match id {
                "preview.diff.prev" => "Jump to the previous changed block",
                "preview.diff.next" => "Jump to the next changed block",
                "preview.diff.mode" => "Switch between one-column and side-by-side layout",
                "preview.diff.eol" => "Treat CRLF and LF line endings as equal",
                "preview.diff.reload" => "Recompute the diff from the files on disk",
                "preview.diff.swap" => SWAP_TIP,
                _ => "Change how the diff is shown",
            };
            if ui.add(button).on_hover_text(tip).clicked() {
                s.dispatch_or_notice(id, &json!({"pane": pane}));
                ui.close();
            }
        };
        run(ui, "Previous change".into(), "preview.diff.prev");
        run(ui, "Next change".into(), "preview.diff.next");
        ui.separator();
        let unified = diff.state.mode == DiffMode::Unified;
        run(
            ui,
            format!(
                "{} Unified (one column)",
                if unified { "[x]" } else { "[ ]" }
            ),
            "preview.diff.mode",
        );
        run(
            ui,
            format!(
                "{} Ignore line endings",
                if diff.state.ignore_eol { "[x]" } else { "[ ]" }
            ),
            "preview.diff.eol",
        );
        if diff.is_pair() {
            run(ui, "Swap sides".into(), "preview.diff.swap");
        }
        ui.separator();
        if can_patch
            && ui
                .button("Save as patch…")
                .on_hover_text(PATCH_TIP)
                .clicked()
        {
            ask = true;
            ui.close();
        }
        run(ui, "Reload".into(), "preview.diff.reload");
    });
    if ask {
        ask_patch_name(ui, pane, diff);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Diff options"));
    // The bundled fonts have no hamburger glyph: draw it.
    let stroke = ui.style().interact(&response).fg_stroke;
    let c = response.rect.center();
    for dy in [-4.0, 0.0, 4.0] {
        ui.painter().hline(c.x - 7.0..=c.x + 7.0, c.y + dy, stroke);
    }
    response.on_hover_text("Diff options");
}

/// Name row for "Save as patch": the patch lands in the folder of the compared file.
fn patch_bar(ui: &mut Ui, s: &mut Session, pane: PaneId, diff: &fm_engine::diff_cmds::PaneDiff) {
    let id = egui::Id::NULL.with(("diff-patch-name", pane));
    let Some(mut name) = ui.data(|d| d.get_temp::<String>(id)) else {
        return;
    };
    let dir = diff.patch_dir();
    let mut close = false;
    ui.horizontal(|ui| {
        ui.label("Save patch as");
        let edit = ui.add(egui::TextEdit::singleline(&mut name).desired_width(220.0));
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        let go = kit::primary(ui, true, Glyph::Save, "Save", "Write the patch file").clicked();
        if (go || enter)
            && let Some(target) = dir.as_ref().and_then(|d| d.join(name.trim()).ok())
        {
            s.dispatch_or_notice(
                "preview.diff.save_patch",
                &json!({"uri": target.to_string(), "pane": pane}),
            );
            close = true;
        }
        if kit::cancel(ui, "Cancel", "Close this bar without saving a patch").clicked() {
            close = true;
        }
    });
    if close {
        ui.data_mut(|d| d.remove_temp::<String>(id));
    } else {
        ui.data_mut(|d| d.insert_temp(id, name));
    }
}

/// Branch and tag picker under the revision button: a search box, then Recent, Local, Remote and
/// Tags, with `feature/x` style names nested into folders. Enter applies the typed text as a
/// revision, so `HEAD~3` or a commit id works too.
fn picker(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    diff: &fm_engine::diff_cmds::PaneDiff,
    below: egui::Rect,
    tokens: &Tokens,
) {
    let search_id = ui.make_persistent_id(egui::IdSalt::new(("diff-picker-q", pane)));
    let mut query: String = ui.data(|d| d.get_temp(search_id)).unwrap_or_default();
    let mut chosen: Option<String> = None;
    let mut close = ui.input(|i| i.key_pressed(egui::Key::Escape));
    let area = egui::Area::new(egui::Id::NULL.with(("diff-picker", pane)))
        .order(egui::Order::Foreground)
        .fixed_pos(below.left_bottom() + vec2(0.0, 2.0))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                // Drag the bottom-right corner to resize; the size is remembered.
                let screen = ui.ctx().content_rect();
                let max = vec2(
                    (screen.right() - below.left() - 8.0).max(320.0),
                    (screen.bottom() - below.bottom() - 12.0).max(200.0),
                );
                egui::Resize::default()
                    .id_salt(("diff-picker-size", pane))
                    .default_size(vec2(520.0_f32.min(max.x), 460.0_f32.min(max.y)))
                    .min_size(vec2(300.0, 180.0))
                    .max_size(max)
                    .with_stroke(false)
                    .show(ui, |ui| {
                        let search = ui.add(
                            egui::TextEdit::singleline(&mut query)
                                .hint_text("Search branches, tags or type a revision")
                                .desired_width(f32::INFINITY),
                        );
                        if !search.has_focus()
                            && !ui.data(|d| {
                                d.get_temp::<bool>(search_id.with("seen")).unwrap_or(false)
                            })
                        {
                            search.request_focus();
                        }
                        ui.data_mut(|d| d.insert_temp(search_id.with("seen"), true));
                        if search.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                            let typed = query.trim();
                            if !typed.is_empty() {
                                chosen = Some(typed.to_string());
                            }
                        }
                        ui.add_space(4.0);
                        let q = query.trim().to_lowercase();
                        match &diff.refs {
                            None => {
                                ui.label(
                                    egui::RichText::new("Loading...").color(tokens.text_muted),
                                );
                            }
                            Some(refs) => {
                                ScrollArea::vertical()
                                    .auto_shrink([false, false])
                                    .show(ui, |ui| {
                                        if (q.is_empty() || "head".contains(&q))
                                            && ui
                                                .selectable_label(
                                                    diff.rev() == "HEAD",
                                                    "HEAD (last commit)",
                                                )
                                                .on_hover_text("Compare with the last commit")
                                                .clicked()
                                        {
                                            chosen = Some("HEAD".to_string());
                                        }
                                        let sections: [(&str, &[String]); 4] = [
                                            ("Recent", &refs.recent),
                                            ("Local", &refs.local),
                                            ("Remote", &refs.remote),
                                            ("Tags", &refs.tags),
                                        ];
                                        for (title, names) in sections {
                                            let shown: Vec<&str> = names
                                                .iter()
                                                .map(String::as_str)
                                                .filter(|n| {
                                                    q.is_empty() || n.to_lowercase().contains(&q)
                                                })
                                                .collect();
                                            if shown.is_empty() {
                                                continue;
                                            }
                                            let open = (!q.is_empty() || title == "Recent")
                                                .then_some(true);
                                            egui::CollapsingHeader::new(
                                                egui::RichText::new(title).strong(),
                                            )
                                            .id_salt(("diff-picker-sec", pane, title))
                                            .default_open(title == "Recent" || title == "Local")
                                            .open(open)
                                            .show(
                                                ui,
                                                |ui| {
                                                    names_tree(
                                                        ui,
                                                        pane,
                                                        title,
                                                        &shown,
                                                        refs.current.as_deref(),
                                                        diff.rev(),
                                                        tokens,
                                                        &mut chosen,
                                                    );
                                                },
                                            );
                                        }
                                        if refs.truncated {
                                            ui.label(
                                                egui::RichText::new(
                                                    "List truncated; type a name and press Enter.",
                                                )
                                                .color(tokens.text_muted),
                                            );
                                        }
                                    });
                            }
                        }
                    });
            });
        });
    ui.data_mut(|d| d.insert_temp(search_id, query));
    let outside = ui.input(|i| i.pointer.any_pressed())
        && ui
            .input(|i| i.pointer.interact_pos())
            .is_some_and(|p| !area.response.rect.contains(p) && !below.contains(p));
    close |= outside;
    if let Some(rev) = chosen {
        s.dispatch_or_notice("preview.diff.rev", &json!({"pane": pane, "rev": rev}));
        close = true;
    }
    if close {
        ui.data_mut(|d| {
            d.remove::<bool>(search_id.with("seen"));
            d.remove::<String>(search_id);
        });
        if s.pane_diff(pane).is_some_and(|d| d.picker) {
            s.dispatch_or_notice("preview.diff.picker", &json!({"pane": pane, "open": false}));
        }
    }
}

/// Names grouped by their first `/` segment into collapsible folders (one level, like branch
/// prefixes `feature/` and `bugfix/`); the rest are leaves.
#[allow(clippy::too_many_arguments)]
fn names_tree(
    ui: &mut Ui,
    pane: PaneId,
    section: &str,
    names: &[&str],
    current: Option<&str>,
    selected: &str,
    tokens: &Tokens,
    chosen: &mut Option<String>,
) {
    let mut folders: std::collections::BTreeMap<&str, Vec<&str>> =
        std::collections::BTreeMap::new();
    let mut leaves: Vec<&str> = Vec::new();
    for name in names {
        match name.split_once('/') {
            Some((head, _)) if section != "Remote" || name.matches('/').count() > 1 => {
                folders.entry(head).or_default().push(name);
            }
            _ => leaves.push(name),
        }
    }
    let leaf = |ui: &mut Ui, name: &str, chosen: &mut Option<String>| {
        let star = current == Some(name);
        let text = if star {
            format!("* {name}")
        } else {
            name.to_string()
        };
        let label = if star {
            egui::RichText::new(text).color(tokens.accent)
        } else {
            egui::RichText::new(text)
        };
        if ui
            .selectable_label(selected == name, label)
            .on_hover_text("Compare with this revision")
            .clicked()
        {
            *chosen = Some(name.to_string());
        }
    };
    for name in &leaves {
        leaf(ui, name, chosen);
    }
    for (folder, members) in folders {
        egui::CollapsingHeader::new(folder)
            .id_salt(("diff-picker-folder", pane, section, folder))
            .default_open(false)
            .show(ui, |ui| {
                for name in members {
                    leaf(ui, name, chosen);
                }
            });
    }
}

#[derive(Clone)]
struct HorizontalExtent {
    document: std::sync::Arc<Outcome>,
    font: FontId,
    width: f32,
}

fn rows(
    ui: &mut Ui,
    pane: PaneId,
    document: std::sync::Arc<Outcome>,
    unified: bool,
    (target, block): (Option<(usize, usize)>, Option<std::ops::Range<usize>>),
    (jumps, find): (u64, Option<&fm_engine::diff_find_cmds::DiffFind>),
    tokens: &Tokens,
) {
    let Outcome::Text(model) = document.as_ref() else {
        return;
    };
    let rows = &model.rows;
    let font = FontId::monospace(tokens.font_size);
    let row_h = ui.fonts_mut(|f| f.row_height(&font)) + 2.0;
    let extent_id = ui.make_persistent_id(egui::IdSalt::new(("diff-width", pane, unified)));
    let mut extent: HorizontalExtent = ui
        .ctx()
        .data(|d| d.get_temp(extent_id))
        .filter(|extent: &HorizontalExtent| {
            std::sync::Arc::ptr_eq(&extent.document, &document) && extent.font == font
        })
        .unwrap_or_else(|| HorizontalExtent {
            document: document.clone(),
            font: font.clone(),
            width: 0.0,
        });
    let seen = ui.make_persistent_id(egui::IdSalt::new(("diff-current", pane)));
    let last: Option<(usize, u64)> = ui.ctx().data(|d| d.get_temp(seen));
    let mut area = ScrollArea::both()
        .id_salt(("diff-scroll", pane))
        .auto_shrink(false);
    let visual_of = |row: usize| {
        if unified {
            unified_index(rows, row)
        } else {
            row
        }
    };
    if let Some((index, row)) = target
        && last != Some((index, jumps))
    {
        // The change is centred when the content allows it; a change taller than the view
        // starts a few lines from the top so its context stays visible.
        let start = visual_of(row);
        let end = block
            .as_ref()
            .map_or(start + 1, |b| visual_of(b.end).max(start + 1));
        let view = ui.available_height().max(row_h);
        let height = (end - start) as f32 * row_h;
        let top = start as f32 * row_h;
        let offset = if height <= view {
            top + height / 2.0 - view / 2.0
        } else {
            top - CHANGE_CONTEXT_ROWS * row_h
        };
        area = area.vertical_scroll_offset(offset.max(0.0));
    }
    let find_seen = ui.make_persistent_id(egui::IdSalt::new(("diff-find-seen", pane)));
    if let Some(f) = find {
        let last: Option<u64> = ui.ctx().data(|d| d.get_temp(find_seen));
        if last != Some(f.reveal) {
            if let Some(hit) = f.hits.get(f.current) {
                let visual = if unified {
                    unified_index(rows, hit.row)
                        + usize::from(
                            hit.right && rows.get(hit.row).is_some_and(|r| r.tag == Tag::Replace),
                        )
                } else {
                    hit.row
                };
                // The match's line is centred in the view when the content allows it.
                let centre = (ui.available_height() - row_h) / 2.0;
                area = area.vertical_scroll_offset((visual as f32 * row_h - centre).max(0.0));
            }
            ui.ctx().data_mut(|d| d.insert_temp(find_seen, f.reveal));
        }
    }
    ui.ctx().data_mut(|d| match target {
        Some((i, _)) => {
            d.insert_temp(seen, (i, jumps));
        }
        None => d.remove::<(usize, u64)>(seen),
    });

    let total = if unified {
        unified_index(rows, rows.len())
    } else {
        rows.len()
    };
    let out = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.min_rect().min;
        let width = viewport.width();
        let half = ((width - 4.0) / 2.0).max(0.0);
        let gutter = if unified { NUM_W + 16.0 } else { NUM_W };
        let text_width = (if unified { width } else { half } - gutter).max(0.0);
        let first = ((viewport.top() / row_h).floor().max(0.0) as usize).min(total);
        let end = ((viewport.bottom() / row_h).ceil().max(0.0) as usize + 1).min(total);
        let line_rect = |index: usize| {
            egui::Rect::from_min_size(
                origin + vec2(viewport.left(), index as f32 * row_h),
                vec2(width, row_h),
            )
        };
        let mut measured = extent.width;
        // The current change (outlined as one block) and the current Find match's line.
        let mut change_rect: Option<egui::Rect> = None;
        let mut grow = |rect: egui::Rect| {
            change_rect = Some(change_rect.map_or(rect, |r| r.union(rect)));
        };
        let hit = find.and_then(|f| f.hits.get(f.current));
        if unified {
            let mut at = 0;
            for (index, row) in rows.iter().enumerate() {
                let n = unified_len(row);
                if at + n > first && at < end {
                    let current = block.as_ref().is_some_and(|b| b.contains(&index));
                    measured = measured.max(unified_row(
                        ui,
                        row,
                        line_rect(at),
                        viewport.left(),
                        (&font, tokens),
                        (find, index),
                    ));
                    if current {
                        grow(line_rect(at).union(line_rect(at + n - 1)));
                    }
                    if let Some(hit) = hit.filter(|h| h.row == index) {
                        let line = at + usize::from(hit.right && row.tag == Tag::Replace);
                        match_marker(ui, line_rect(line), tokens);
                    }
                }
                at += n;
                if at >= end {
                    break;
                }
            }
        } else {
            for (offset, row) in rows.get(first..end).unwrap_or_default().iter().enumerate() {
                let line = line_rect(first + offset);
                let left = egui::Rect::from_min_size(line.min, vec2(half, row_h));
                let right =
                    egui::Rect::from_min_size(line.min + vec2(half + 4.0, 0.0), vec2(half, row_h));
                for (right, rect) in [(false, left), (true, right)] {
                    measured = measured.max(side(
                        ui,
                        row,
                        right,
                        rect,
                        viewport.left(),
                        (&font, tokens),
                        (find, first + offset),
                    ));
                }
                if block
                    .as_ref()
                    .is_some_and(|b| b.contains(&(first + offset)))
                {
                    grow(line);
                }
                if let Some(hit) = hit.filter(|h| h.row == first + offset) {
                    // Identical rows show the match on both sides; mark the side it is on.
                    match_marker(ui, if hit.right { right } else { left }, tokens);
                }
            }
        }
        if let Some(rect) = change_rect {
            change_marker(ui, rect, tokens);
        }
        extent.width = measured;
        ui.set_min_size(vec2(
            width + (measured - text_width).max(0.0),
            total as f32 * row_h,
        ));
        let grid = Grid {
            origin,
            viewport,
            row_h,
            half,
            total,
            unified,
            first,
            end,
            font: font.clone(),
        };
        select_text(ui, pane, &document, &grid, tokens);
    });
    ui.ctx().data_mut(|d| d.insert_temp(extent_id, extent));
    #[cfg(test)]
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            egui::Id::NULL.with("diff-offset-test"),
            out.state.unclamped_offset().y,
        );
        d.insert_temp(
            egui::Id::NULL.with("diff-scroll-test"),
            (out.state.unclamped_offset(), out.inner_rect),
        );
    });
    let _ = &out;
}

/// Lines of context kept above a change that is taller than the view.
const CHANGE_CONTEXT_ROWS: f32 = 3.0;

/// The change that Next/Previous landed on: an accent bar down its left edge and a soft
/// outline around the whole block.
fn change_marker(ui: &Ui, rect: egui::Rect, tokens: &Tokens) {
    let bar = egui::Rect::from_min_size(rect.min, vec2(4.0, rect.height()));
    ui.painter().rect_filled(bar, 0.0, tokens.accent);
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(1.0, tokens.accent.gamma_multiply(0.6)),
        egui::StrokeKind::Inside,
    );
}

/// The line holding the current Find match: a solid accent outline and bar, visible over
/// the diff colours without covering any text, so the search position is easy to follow.
fn match_marker(ui: &Ui, rect: egui::Rect, tokens: &Tokens) {
    let bar = egui::Rect::from_min_size(rect.min, vec2(4.0, rect.height()));
    ui.painter().rect_filled(bar, 0.0, tokens.accent);
    ui.painter().rect_stroke(
        rect,
        2.0,
        egui::Stroke::new(2.0, tokens.accent),
        egui::StrokeKind::Inside,
    );
}

/// Where the rows sit on screen, for turning the pointer into a line and back.
struct Grid {
    origin: egui::Pos2,
    viewport: egui::Rect,
    row_h: f32,
    half: f32,
    total: usize,
    unified: bool,
    first: usize,
    end: usize,
    font: FontId,
}

/// A position in the text: a shown line (the row in a split view, the list line in the unified
/// one) and a character index in it.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Caret {
    line: usize,
    col: usize,
}

/// A text selection that works like in a text file. In a split view it stays on one side
/// (`side`, true = right); the unified list is one continuous text.
#[derive(Clone)]
struct Sel {
    document: std::sync::Arc<Outcome>,
    unified: bool,
    side: Option<bool>,
    anchor: Caret,
    head: Caret,
    /// Selected from the line numbers: whole lines, kept whole while dragging.
    whole: bool,
}

impl Sel {
    fn ordered(&self) -> (Caret, Caret) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }
}

/// Calls `f(line, text, right)` for every shown line from `lo` to `hi` (inclusive) that exists.
fn each_line<'a>(
    rows: &'a [Row],
    (unified, side): (bool, Option<bool>),
    (lo, hi): (usize, usize),
    mut f: impl FnMut(usize, &'a str, bool),
) {
    if !unified {
        let right = side.unwrap_or(false);
        for (index, row) in rows.iter().enumerate().take(hi.saturating_add(1)).skip(lo) {
            let line = if right { &row.right } else { &row.left };
            if let Some(line) = line {
                f(index, &line.text, right);
            }
        }
        return;
    }
    let mut at = 0;
    for row in rows {
        let n = unified_len(row);
        if at > hi {
            break;
        }
        if at + n > lo {
            let left = row.left.as_ref().map(|l| l.text.as_str());
            let right = row.right.as_ref().map(|l| l.text.as_str());
            let parts: [(Option<&'a str>, bool); 2] = match row.tag {
                Tag::Equal | Tag::Delete => [(left, false), (None, false)],
                Tag::Insert => [(right, true), (None, false)],
                Tag::Replace => [(left, false), (right, true)],
            };
            for (line, (part, right)) in (at..).zip(parts.into_iter().take(n)) {
                if let Some(part) = part
                    && (lo..=hi).contains(&line)
                {
                    f(line, part, right);
                }
            }
        }
        at += n;
    }
}

/// The selected text; lines are separated by a newline.
fn selected_text(rows: &[Row], sel: &Sel) -> String {
    let (lo, hi) = sel.ordered();
    if lo == hi {
        return String::new();
    }
    let mut out: Vec<String> = Vec::new();
    each_line(
        rows,
        (sel.unified, sel.side),
        (lo.line, hi.line),
        |line, text, _| {
            let from = if line == lo.line { lo.col } else { 0 };
            let to = if line == hi.line { hi.col } else { usize::MAX };
            out.push(
                text.chars()
                    .skip(from)
                    .take(to.saturating_sub(from))
                    .collect(),
            );
        },
    );
    out.join("\n")
}

/// Word under `col`: a run of letters and digits, of blanks, or of punctuation.
fn word_at(text: &str, col: usize) -> Option<(usize, usize)> {
    let chars: Vec<char> = text.chars().collect();
    let class = |c: char| match c {
        c if c.is_alphanumeric() || c == '_' => 0,
        c if c.is_whitespace() => 1,
        _ => 2,
    };
    let at = col.min(chars.len().checked_sub(1)?);
    let kind = class(*chars.get(at)?);
    let mut from = at;
    while from > 0 && chars.get(from - 1).is_some_and(|c| class(*c) == kind) {
        from -= 1;
    }
    let mut to = at + 1;
    while chars.get(to).is_some_and(|c| class(*c) == kind) {
        to += 1;
    }
    Some((from, to))
}

/// Select text by dragging like in a text file: a click puts the caret, a drag selects, a
/// double click takes a word, a triple click a line, Shift+click extends, the line numbers
/// select whole lines and Ctrl+A everything on the side under the pointer. Ctrl+C or the context
/// menu copies.
fn select_text(
    ui: &mut Ui,
    pane: PaneId,
    document: &std::sync::Arc<Outcome>,
    g: &Grid,
    tokens: &Tokens,
) {
    let Outcome::Text(model) = document.as_ref() else {
        return;
    };
    let rows = &model.rows;
    if rows.is_empty() || g.total == 0 {
        return;
    }
    let id = ui.make_persistent_id(egui::IdSalt::new(("diff-sel", pane)));
    let mut sel: Option<Sel> = ui
        .ctx()
        .data(|d| d.get_temp::<Sel>(id))
        .filter(|s| std::sync::Arc::ptr_eq(&s.document, document) && s.unified == g.unified);
    let visible = egui::Rect::from_min_size(g.origin + g.viewport.min.to_vec2(), g.viewport.size());
    let resp = ui
        .interact(visible, id.with("hit"), egui::Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::Text);
    let gutter = if g.unified { NUM_W + 16.0 } else { NUM_W };
    let side_width = if g.unified {
        g.viewport.width()
    } else {
        g.half
    };
    let side_left = |right: bool| {
        g.origin.x
            + g.viewport.left()
            + if !g.unified && right {
                g.half + 4.0
            } else {
                0.0
            }
    };
    // Where the text of a side starts on screen: it scrolls, the gutter does not.
    let text_left = |right: bool| side_left(right) + gutter - g.viewport.left();
    let plain = |ui: &Ui, text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), g.font.clone(), tokens.text)
    };
    let line_text = |line: usize, side: Option<bool>| {
        let mut found = None;
        each_line(rows, (g.unified, side), (line, line), |_, text, right| {
            found = Some((text, right));
        });
        found
    };
    // The line, character, whether the pointer is over the line numbers, and the side.
    let locate = |ui: &Ui, pos: egui::Pos2, side: Option<bool>| {
        let line = ((pos.y - g.origin.y) / g.row_h).floor().max(0.0) as usize;
        let line = line.min(g.total.saturating_sub(1));
        let chosen = side.unwrap_or(pos.x - side_left(false) >= g.half + 2.0);
        let query = (!g.unified).then_some(chosen);
        match line_text(line, query) {
            None => (Caret { line, col: 0 }, false, chosen),
            Some((text, right)) => {
                let galley = plain(ui, text);
                let col = galley
                    .cursor_from_pos(vec2(pos.x - text_left(right), 0.0))
                    .index;
                let over_numbers = pos.x < side_left(right) + gutter;
                (
                    Caret {
                        line,
                        col: col.into(),
                    },
                    over_numbers,
                    right,
                )
            }
        }
    };
    let (pressed, down, shift, select_all) = ui.input(|i| {
        (
            i.pointer.primary_pressed(),
            i.pointer.primary_down(),
            i.modifiers.shift,
            i.modifiers.command && i.key_pressed(egui::Key::A),
        )
    });
    if pressed && !resp.contains_pointer() {
        sel = None;
    }
    if down
        && resp.is_pointer_button_down_on()
        && let Some(pos) = resp.interact_pointer_pos()
    {
        if pressed {
            let (caret, numbers, right) = locate(ui, pos, None);
            let side = (!g.unified).then_some(right);
            sel = Some(match sel.take() {
                Some(mut s) if shift && !numbers && s.side == side => {
                    s.head = caret;
                    s
                }
                _ if numbers => Sel {
                    document: document.clone(),
                    unified: g.unified,
                    side,
                    anchor: Caret {
                        line: caret.line,
                        col: 0,
                    },
                    head: Caret {
                        line: caret.line,
                        col: usize::MAX,
                    },
                    whole: true,
                },
                _ => Sel {
                    document: document.clone(),
                    unified: g.unified,
                    side,
                    anchor: caret,
                    head: caret,
                    whole: false,
                },
            });
        } else if let Some(s) = sel.as_mut() {
            let (caret, _, _) = locate(ui, pos, s.side);
            if s.whole {
                if caret.line >= s.anchor.line.min(s.head.line) && caret.line >= s.anchor.line {
                    s.anchor.col = 0;
                    s.head = Caret {
                        line: caret.line,
                        col: usize::MAX,
                    };
                } else {
                    s.anchor.col = usize::MAX;
                    s.head = Caret {
                        line: caret.line,
                        col: 0,
                    };
                }
            } else {
                s.head = caret;
            }
            // Dragging past an edge keeps scrolling.
            let above = pos.y < visible.top();
            let over = if above {
                visible.top() - pos.y
            } else {
                (pos.y - visible.bottom()).max(0.0)
            };
            if over > 0.0 {
                let sign = if above { 1.0 } else { -1.0 };
                ui.scroll_with_delta(vec2(0.0, sign * (over * 0.3).clamp(4.0, 40.0)));
                ui.ctx().request_repaint();
            }
        }
    }
    if (resp.double_clicked() || resp.triple_clicked())
        && let Some(pos) = resp.interact_pointer_pos()
    {
        let (caret, numbers, right) = locate(ui, pos, None);
        let side = (!g.unified).then_some(right);
        if !numbers && let Some((text, _)) = line_text(caret.line, side) {
            let span = if resp.triple_clicked() {
                Some((0, usize::MAX))
            } else {
                word_at(text, caret.col)
            };
            if let Some((from, to)) = span {
                sel = Some(Sel {
                    document: document.clone(),
                    unified: g.unified,
                    side,
                    anchor: Caret {
                        line: caret.line,
                        col: from,
                    },
                    head: Caret {
                        line: caret.line,
                        col: to,
                    },
                    whole: false,
                });
            }
        }
    }
    if select_all
        && resp.contains_pointer()
        && let Some(pos) = resp.hover_pos()
    {
        let (_, _, right) = locate(ui, pos, None);
        sel = Some(Sel {
            document: document.clone(),
            unified: g.unified,
            side: (!g.unified).then_some(right),
            anchor: Caret { line: 0, col: 0 },
            head: Caret {
                line: g.total.saturating_sub(1),
                col: usize::MAX,
            },
            whole: false,
        });
    }
    if let Some(s) = &sel {
        let (lo, hi) = s.ordered();
        if lo != hi {
            let tint = tokens.selection_bg.gamma_multiply(0.6);
            each_line(
                rows,
                (g.unified, s.side),
                (lo.line.max(g.first), hi.line.min(g.end)),
                |line, text, right| {
                    let count = text.chars().count();
                    let from = if line == lo.line {
                        lo.col.min(count)
                    } else {
                        0
                    };
                    let to = if line == hi.line {
                        hi.col.min(count)
                    } else {
                        count
                    };
                    let galley = plain(ui, text);
                    let x0 = text_left(right) + galley.pos_from_cursor(CCursor::new(from)).min.x;
                    let x1 = if line < hi.line || hi.col >= count {
                        side_left(right) + side_width
                    } else {
                        text_left(right) + galley.pos_from_cursor(CCursor::new(to)).min.x
                    };
                    let area = egui::Rect::from_min_max(
                        egui::pos2(side_left(right) + gutter, visible.top()),
                        egui::pos2(side_left(right) + side_width, visible.bottom()),
                    );
                    let y = g.origin.y + line as f32 * g.row_h;
                    let rect =
                        egui::Rect::from_min_max(egui::pos2(x0, y), egui::pos2(x1, y + g.row_h));
                    if rect.width() > 0.0 {
                        ui.painter_at(area).rect_filled(rect, 0.0, tint);
                    }
                },
            );
        }
    }
    let selected = sel
        .as_ref()
        .map(|s| selected_text(rows, s))
        .filter(|text| !text.is_empty());
    let wants_copy = ui.input(|i| i.events.iter().any(|e| matches!(e, egui::Event::Copy)));
    if wants_copy && let Some(text) = &selected {
        ui.ctx().copy_text(text.clone());
    }
    resp.context_menu(|ui| {
        let copy = ui.add_enabled(selected.is_some(), egui::Button::new("Copy"));
        if copy.on_hover_text("Copy the selected text").clicked()
            && let Some(text) = &selected
        {
            ui.ctx().copy_text(text.clone());
            ui.close();
        }
    });
    ui.ctx().data_mut(|d| match sel {
        Some(s) => {
            d.insert_temp(id, s);
        }
        None => d.remove::<Sel>(id),
    });
}

fn unified_len(row: &Row) -> usize {
    match row.tag {
        Tag::Equal | Tag::Delete | Tag::Insert => 1,
        Tag::Replace => 2,
    }
}

/// Visual line index of row `row` in the unified list.
fn unified_index(rows: &[Row], row: usize) -> usize {
    rows.iter().take(row).map(unified_len).sum()
}

fn backgrounds(tag: Tag, right: bool, tokens: &Tokens) -> (Color32, Color32) {
    match (tag, right) {
        (Tag::Delete | Tag::Replace, false) => (tokens.diff_del_bg, tokens.diff_del_word),
        (Tag::Insert | Tag::Replace, true) => (tokens.diff_add_bg, tokens.diff_add_word),
        _ => (tokens.bg.gamma_multiply(0.0), tokens.bg.gamma_multiply(0.0)),
    }
}

/// A find match inside a line: byte range and whether it is the current match.
type Found = (usize, usize, bool);

fn finds_for(
    find: Option<&fm_engine::diff_find_cmds::DiffFind>,
    index: usize,
    row: &Row,
    right: bool,
) -> Vec<Found> {
    let Some(find) = find else {
        return Vec::new();
    };
    let start = find.hits.partition_point(|h| h.row < index);
    find.hits
        .iter()
        .enumerate()
        .skip(start)
        .take_while(|(_, h)| h.row == index)
        // Identical rows are matched once but shown on both sides.
        .filter(|(_, h)| h.right == right || row.tag == Tag::Equal)
        .map(|(n, h)| (h.bytes.start, h.bytes.end, n == find.current))
        .collect()
}

fn line_job(
    text: &str,
    marks: &[(u32, u32)],
    finds: &[Found],
    word_bg: Color32,
    font: &FontId,
    tokens: &Tokens,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let len = text.len();
    let mut cuts = vec![0, len];
    for &(a, b) in marks {
        cuts.extend([a as usize, b as usize]);
    }
    for &(a, b, _) in finds {
        cuts.extend([a, b]);
    }
    cuts.retain(|c| *c <= len && text.is_char_boundary(*c));
    cuts.sort_unstable();
    cuts.dedup();
    for w in cuts.windows(2) {
        let &[a, b] = w else {
            continue;
        };
        let Some(piece) = text.get(a..b) else {
            continue;
        };
        let found = finds.iter().find(|(x, y, _)| *x <= a && b <= *y);
        let marked = marks
            .iter()
            .any(|&(x, y)| x as usize <= a && b <= y as usize);
        let (bg, color) = match found {
            Some((_, _, true)) => (tokens.accent, tokens.bg),
            Some(_) => (tokens.selection_bg, tokens.selection_text),
            None if marked => (word_bg, tokens.text),
            None => (Default::default(), tokens.text),
        };
        job.append(
            piece,
            0.0,
            TextFormat {
                font_id: font.clone(),
                color,
                background: bg,
                ..Default::default()
            },
        );
    }
    job
}

fn side(
    ui: &Ui,
    row: &Row,
    right: bool,
    rect: egui::Rect,
    x: f32,
    (font, tokens): (&FontId, &Tokens),
    (find, index): (Option<&fm_engine::diff_find_cmds::DiffFind>, usize),
) -> f32 {
    let finds = &finds_for(find, index, row, right);
    let line = if right { &row.right } else { &row.left };
    let (bg, word) = backgrounds(row.tag, right, tokens);
    let painter = ui.painter_at(rect);
    match line {
        Some(l) => {
            painter.rect_filled(rect, 0.0, bg);
            painter.text(
                rect.left_center(),
                egui::Align2::LEFT_CENTER,
                l.no.to_string(),
                FontId::monospace(tokens.font_size * 0.85),
                tokens.text_muted,
            );
            let galley = ui.fonts_mut(|f| {
                f.layout_job(line_job(&l.text, &l.marks, finds, word, font, tokens))
            });
            let width = galley.size().x;
            let text_rect =
                egui::Rect::from_min_max(rect.min + vec2(NUM_W.min(rect.width()), 0.0), rect.max);
            painter
                .with_clip_rect(painter.clip_rect().intersect(text_rect))
                .galley(rect.left_top() + vec2(NUM_W - x, 1.0), galley, tokens.text);
            width
        }
        None => {
            painter.rect_filled(rect, 0.0, tokens.hover_bg.gamma_multiply(0.5));
            0.0
        }
    }
}

fn unified_row(
    ui: &Ui,
    row: &Row,
    rect: egui::Rect,
    x: f32,
    (font, tokens): (&FontId, &Tokens),
    (find, index): (Option<&fm_engine::diff_find_cmds::DiffFind>, usize),
) -> f32 {
    let one = |right: bool, rect: egui::Rect| {
        let finds = &finds_for(find, index, row, right);
        let line = if right { &row.right } else { &row.left };
        let Some(l) = line else { return 0.0 };
        let (bg, word) = backgrounds(row.tag, right, tokens);
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, bg);
        let sign = match (row.tag, right) {
            (Tag::Equal, _) => ' ',
            (_, false) => '-',
            (_, true) => '+',
        };
        painter.text(
            rect.left_center(),
            egui::Align2::LEFT_CENTER,
            format!("{:>5} {sign}", l.no),
            FontId::monospace(tokens.font_size * 0.85),
            tokens.text_muted,
        );
        let galley =
            ui.fonts_mut(|f| f.layout_job(line_job(&l.text, &l.marks, finds, word, font, tokens)));
        let width = galley.size().x;
        let text_rect = egui::Rect::from_min_max(
            rect.min + vec2((NUM_W + 16.0).min(rect.width()), 0.0),
            rect.max,
        );
        painter
            .with_clip_rect(painter.clip_rect().intersect(text_rect))
            .galley(
                rect.left_top() + vec2(NUM_W + 16.0 - x, 1.0),
                galley,
                tokens.text,
            );
        width
    };
    match row.tag {
        Tag::Equal | Tag::Insert => one(row.tag == Tag::Insert, rect),
        Tag::Delete => one(false, rect),
        Tag::Replace => one(false, rect).max(one(true, rect.translate(vec2(0.0, rect.height())))),
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;
    use std::time::{Duration, Instant};

    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    }

    fn rig(changes: &[usize]) -> (tempfile::TempDir, Session, PaneId) {
        let base: Vec<String> = (0..300).map(|i| format!("line {i}")).collect();
        rig_with_base(changes, base)
    }

    fn rig_with_base(changes: &[usize], base: Vec<String>) -> (tempfile::TempDir, Session, PaneId) {
        let mut changed = base.clone();
        for i in changes {
            changed[*i] = format!("CHANGED {i}");
        }
        rig_file(
            "a.txt",
            base.join("\n").as_bytes(),
            changed.join("\n").as_bytes(),
        )
    }

    /// A repository whose `name` was committed as `old` and now holds `new`, open in a diff.
    fn rig_file(name: &str, old: &[u8], new: &[u8]) -> (tempfile::TempDir, Session, PaneId) {
        let dir = tempfile::tempdir().expect("tmp");
        let file = dir.path().join(name);
        git(dir.path(), &["init", "-q", "-b", "main"]);
        std::fs::write(&file, old).expect("a");
        git(dir.path(), &["add", "."]);
        git(dir.path(), &["commit", "-q", "-m", "i"]);
        std::fs::write(&file, new).expect("b");
        let mut s = Session::new().expect("session");
        let folder = fm_vfs::VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        let files = s.layout.focused();
        s.layout
            .state_mut(files)
            .expect("pane")
            .navigate(folder.clone());
        s.ensure_read(folder).expect("read");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.pane_view_ready(files) {
            assert!(Instant::now() < deadline);
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        let uri = fm_vfs::VfsUri::parse(&file.to_string_lossy()).expect("uri");
        s.dispatch("preview.open", &serde_json::json!({"uri": uri.to_string()}))
            .expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| s.pane_kind(*p) == Some(fm_layout::PaneKind::Preview))
            .expect("preview");
        // Pictures open as pictures; the diff is one toggle away.
        while s.pane_diff(pane).is_none() {
            assert!(Instant::now() < deadline, "no diff target");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        if !s.pane_diff(pane).is_some_and(|d| d.active) {
            s.dispatch("preview.diff.toggle", &serde_json::json!({}))
                .expect("toggle");
        }
        while !(s.pane_diff(pane).is_some_and(|d| d.active)
            && matches!(
                s.diff_view(pane).map(|v| &v.status),
                Some(DiffStatus::Ready(_))
            ))
        {
            assert!(Instant::now() < deadline, "diff never became ready");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        (dir, s, pane)
    }

    fn harness(s: Session, pane: PaneId) -> Harness<'static, Session> {
        let tokens = Tokens::dark();
        Harness::builder()
            .with_size(vec2(800.0, 400.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    show(ui, s, pane, &tokens);
                },
                s,
            )
    }

    fn offset(h: &Harness<Session>) -> f32 {
        h.ctx
            .data(|d| d.get_temp::<f32>(egui::Id::NULL.with("diff-offset-test")))
            .unwrap_or(-1.0)
    }

    fn step(h: &mut Harness<Session>, id: &str) {
        h.state_mut()
            .dispatch(id, &serde_json::json!({}))
            .expect("dispatch");
        h.run();
        h.run();
    }

    /// The change Next/Previous lands on is centred in the view when the content allows it.
    #[test]
    fn the_header_swap_button_exchanges_the_two_files() {
        let (dir, mut s, pane) = rig(&[0]);
        std::fs::write(dir.path().join("b.txt"), "1\nX\n").expect("b");
        let folder = fm_vfs::VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        s.refresh_read(folder).expect("read");
        let files = s.layout.focused();
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s
            .pane_view(files)
            .is_some_and(|(e, _)| e.iter().any(|e| e.name == "b.txt"))
        {
            assert!(Instant::now() < deadline, "b.txt never listed");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        let uri = |n: &str| {
            fm_vfs::VfsUri::parse(&dir.path().join(n).to_string_lossy())
                .expect("uri")
                .to_string()
        };
        s.dispatch(
            "preview.diff.compare",
            &serde_json::json!({"a": uri("a.txt"), "b": uri("b.txt")}),
        )
        .expect("compare");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.pane_diff(pane).is_some_and(|d| d.is_pair() && d.active)
            || !matches!(
                s.diff_view(pane).map(|v| &v.status),
                Some(DiffStatus::Ready(_))
            )
        {
            assert!(Instant::now() < deadline, "pair never ready");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        let before = s.pane_diff(pane).map(|d| d.state.left.clone());
        let mut h = harness(s, pane);
        h.run();
        let buttons: Vec<_> = h.get_all_by_label(SWAP_TIP).collect();
        assert_eq!(buttons.len(), 2, "bar button and header button");
        buttons[1].click();
        h.run();
        let after = h.state().pane_diff(pane).map(|d| d.state.left.clone());
        assert_ne!(before, after);
    }

    fn copied_after_drag(h: &mut Harness<Session>, start: egui::Pos2, end: egui::Pos2) -> String {
        h.drag_at(start);
        h.run();
        h.hover_at(end);
        h.run();
        h.drop_at(end);
        h.run();
        h.input_mut().events.push(egui::Event::Copy);
        h.step();
        h.output()
            .platform_output
            .commands
            .iter()
            .find_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            })
            .unwrap_or_default()
    }

    #[test]
    fn dragging_over_the_line_numbers_copies_whole_lines() {
        let (_dir, s, pane) = rig(&[0]);
        let mut h = harness(s, pane);
        h.run();
        let area = horizontal(&h).1;
        let x = area.left() + 10.0;
        let copied = copied_after_drag(
            &mut h,
            egui::pos2(x, area.top() + 9.0),
            egui::pos2(x, area.top() + 45.0),
        );
        assert_eq!(copied, "line 0\nline 1\nline 2");
    }

    #[test]
    fn dragging_over_text_selects_characters_like_a_text_file() {
        let (_dir, s, pane) = rig(&[0]);
        let mut h = harness(s, pane);
        h.run();
        let area = horizontal(&h).1;
        let x = area.left() + NUM_W;
        // Within one line: a prefix, not the whole line.
        let part = copied_after_drag(
            &mut h,
            egui::pos2(x + 1.0, area.top() + 9.0),
            egui::pos2(x + 35.0, area.top() + 9.0),
        );
        assert!(!part.is_empty() && part.len() < "line 0".len(), "{part:?}");
        assert!("line 0".starts_with(&part), "{part:?}");
        // Across lines: the tail of the first, the head of the last.
        let across = copied_after_drag(
            &mut h,
            egui::pos2(x + 25.0, area.top() + 9.0),
            egui::pos2(x + 25.0, area.top() + 27.0),
        );
        let (first, last) = across.split_once('\n').expect("two lines");
        assert!(!first.is_empty() && "line 0".ends_with(first), "{across:?}");
        assert!(!last.is_empty() && "line 1".starts_with(last), "{across:?}");
    }

    #[test]
    fn words_are_found_by_class() {
        assert_eq!(word_at("let foo_1 = 2;", 5), Some((4, 9)));
        assert_eq!(word_at("let foo_1 = 2;", 3), Some((3, 4)));
        assert_eq!(word_at("a == b", 3), Some((2, 4)));
        assert_eq!(word_at("", 0), None);
    }

    #[test]
    fn next_change_is_shown_in_the_middle_of_the_view() {
        let (_dir, s, pane) = rig(&[10, 150, 280]);
        let mut harness = harness(s, pane);
        harness.run();
        // The first change (line 10) is current when the diff opens.
        step(&mut harness, "preview.diff.next");
        let (_, view): (egui::Vec2, egui::Rect) = harness
            .ctx
            .data(|d| d.get_temp(egui::Id::NULL.with("diff-scroll-test")))
            .expect("scroll state");
        let line = positions(&harness, "CHANGED 150");
        let y = line.first().expect("change on screen").y;
        assert!(
            (y - view.center().y).abs() < 30.0,
            "change at {y}, view centre {}",
            view.center().y
        );
        // Near the top the content does not allow centring: no scrolling above the start.
        step(&mut harness, "preview.diff.prev");
        assert!(offset(&harness) >= 0.0);
        assert!(!positions(&harness, "CHANGED 10").is_empty());
    }

    /// The line of the current Find match carries a clear marker (a 2 px accent outline).
    #[test]
    fn the_current_find_match_is_outlined() {
        let (_dir, mut s, pane) = rig(&[150]);
        s.dispatch("preview.find.open", &serde_json::json!({"pane": pane}))
            .expect("open find");
        s.dispatch(
            "preview.find.set",
            &serde_json::json!({"pane": pane, "query": "line 200"}),
        )
        .expect("query");
        let mut harness = harness(s, pane);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            harness.state_mut().poll();
            harness.run();
            let marked = harness.output().shapes.iter().any(|clipped| {
                matches!(&clipped.shape, egui::Shape::Rect(rect)
                    if rect.stroke.width == 2.0 && rect.stroke.color == Tokens::dark().accent)
            });
            if marked {
                break;
            }
            assert!(Instant::now() < deadline, "no current-match marker drawn");
            std::thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !positions(&harness, "line 200").is_empty(),
            "the match is revealed"
        );
    }

    #[test]
    fn next_and_previous_scroll_to_the_changed_blocks() {
        let (_dir, s, pane) = rig(&[10, 150, 280]);
        let mut harness = harness(s, pane);
        harness.run();
        let start = offset(&harness);
        step(&mut harness, "preview.diff.next");
        let second = offset(&harness);
        assert!(second > start + 500.0, "Next: {start} -> {second}");
        step(&mut harness, "preview.diff.next");
        let third = offset(&harness);
        assert!(third > second + 500.0, "Next: {second} -> {third}");
        step(&mut harness, "preview.diff.prev");
        assert!(offset(&harness) < third - 500.0, "Prev did not scroll back");
    }

    #[test]
    fn a_single_change_is_scrolled_back_to() {
        let (_dir, s, pane) = rig(&[200]);
        let mut harness = harness(s, pane);
        harness.run();
        let at_change = offset(&harness);
        assert!(at_change > 500.0, "first change not shown: {at_change}");
    }

    fn positions(h: &Harness<Session>, value: &str) -> Vec<egui::Pos2> {
        fn collect(shape: &egui::Shape, value: &str, out: &mut Vec<egui::Pos2>) {
            match shape {
                egui::Shape::Text(text) if text.galley.text() == value => out.push(text.pos),
                egui::Shape::Vec(shapes) => {
                    for shape in shapes {
                        collect(shape, value, out);
                    }
                }
                _ => {}
            }
        }
        let mut out = Vec::new();
        for shape in &h.output().shapes {
            collect(&shape.shape, value, &mut out);
        }
        out
    }

    fn horizontal(h: &Harness<Session>) -> (egui::Vec2, egui::Rect) {
        h.ctx
            .data(|d| d.get_temp(egui::Id::NULL.with("diff-scroll-test")))
            .expect("scroll")
    }

    #[test]
    fn split_horizontal_scroll_links_both_sides_and_keeps_gutters_fixed_on_resize() {
        let base: Vec<_> = (0..300)
            .map(|i| format!("line {i} {}", "wide text ".repeat(60)))
            .collect();
        let text = base[11].clone();
        let (_dir, s, pane) = rig_with_base(&[10], base);
        let mut h = harness(s, pane);
        h.run();
        let before = positions(&h, &text);
        let gutters = positions(&h, "12");
        assert_eq!(before.len(), 2);
        assert_eq!(gutters.len(), 2);
        let (_, viewport) = horizontal(&h);
        for fraction in [0.25, 0.75] {
            h.hover_at(egui::pos2(
                viewport.left() + viewport.width() * fraction,
                viewport.center().y,
            ));
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(-120.0, 0.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            h.run();
        }
        let after = positions(&h, &text);
        assert_eq!(after.len(), 2);
        assert!(horizontal(&h).0.x > 100.0);
        assert!((before[0].x - after[0].x - (before[1].x - after[1].x)).abs() < 0.1);
        assert!((before[0].x - after[0].x) > 100.0);
        for (before, after) in gutters.iter().zip(positions(&h, "12")) {
            assert!(before.distance(after) < 0.5, "{before:?} -> {after:?}");
        }
        h.set_size(vec2(620.0, 400.0));
        h.run();
        let (_, smaller) = horizontal(&h);
        assert!(
            smaller.width() < viewport.width() - 150.0,
            "{viewport:?} -> {smaller:?}"
        );
        assert!(
            horizontal(&h).0.x > 100.0,
            "resize retains the shared offset"
        );
        h.state_mut()
            .dispatch("preview.diff.mode", &serde_json::json!({}))
            .expect("unified");
        h.run();
        assert_eq!(positions(&h, &text).len(), 1);
        step(&mut h, "preview.diff.next");
        assert!(offset(&h) >= 0.0);
    }

    fn svg(fill: &str) -> Vec<u8> {
        format!(
            "<svg xmlns='http://www.w3.org/2000/svg' width='40' height='30'><rect width='40' height='30' fill='{fill}'/></svg>"
        )
        .into_bytes()
    }

    #[test]
    fn svgs_compare_as_pictures_with_the_source_diff_one_command_away() {
        let (_dir, s, pane) = rig_file("a.svg", &svg("red"), &svg("blue"));
        let mut h = harness(s, pane);
        h.run();
        let pair = h.state().diff_images(pane).cloned().expect("pictures");
        assert!(pair.svg);
        h.get_by_label_contains("Difference:").click();
        h.run();
        h.run();
        assert_eq!(
            h.state().pane_diff(pane).map(|d| d.state.image),
            Some(fm_layout::ImageCompare::Difference)
        );
        h.get_by_label("Show source").click();
        h.run();
        h.run();
        assert!(h.state().pane_diff(pane).is_some_and(|d| d.state.source));
        assert!(
            h.query_by_label_contains("Swipe:").is_none(),
            "the text diff replaces the pictures"
        );
        let bad = h.state_mut().dispatch(
            "preview.diff.image",
            &serde_json::json!({"mode": "sideways"}),
        );
        assert!(bad.is_err());
    }

    #[test]
    fn the_transparency_grid_toggle_is_named_and_clickable_in_every_mode() {
        let (_dir, s, pane) = rig_file("a.svg", &svg("red"), &svg("blue"));
        let mut h = harness(s, pane);
        h.run();
        for _ in 0..2 {
            h.get_by_label_contains("Transparency grid:").click();
            h.run();
        }
        h.get_by_label_contains("Swipe:").click();
        h.run();
        h.run();
        h.get_by_label_contains("Transparency grid:").click();
        h.run();
        assert!(h.query_by_label_contains("Difference:").is_some());
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod folder_tests {
    use super::*;
    use egui_kittest::Harness;
    use std::time::{Duration, Instant};

    fn git(dir: &std::path::Path, args: &[&str]) {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    }

    fn pump(s: &mut Session, ms: u64) {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            s.poll();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Switching from a file whose diff is showing to a folder must not leave the pane loading.
    #[test]
    fn a_folder_after_a_diffed_file_settles() {
        let tmp = tempfile::tempdir().expect("tmp");
        let d = tmp.path();
        git(d, &["init", "-q", "-b", "main"]);
        std::fs::create_dir(d.join("sub")).expect("dir");
        std::fs::write(d.join("sub/a.txt"), "x\n").expect("file");
        std::fs::write(d.join("f.txt"), "1\n").expect("f");
        git(d, &["add", "."]);
        git(d, &["commit", "-q", "-m", "i"]);
        std::fs::write(d.join("f.txt"), "2\n").expect("f");
        let mut s = Session::new().expect("session");
        let dir = fm_vfs::VfsUri::parse(&d.to_string_lossy()).expect("uri");
        let files = s.layout.focused();
        s.layout
            .state_mut(files)
            .expect("pane")
            .navigate(dir.clone());
        s.ensure_read(dir).expect("read");
        pump(&mut s, 300);
        let file = fm_vfs::VfsUri::parse(&d.join("f.txt").to_string_lossy()).expect("uri");
        s.dispatch(
            "preview.open",
            &serde_json::json!({"uri": file.to_string()}),
        )
        .expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| s.pane_kind(*p) == Some(fm_layout::PaneKind::Preview))
            .expect("preview");
        pump(&mut s, 500);
        assert!(s.pane_diff(pane).is_some_and(|d| d.active));
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(vec2(800.0, 400.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    crate::preview::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run();
        let sub = fm_vfs::VfsUri::parse(&d.join("sub").to_string_lossy()).expect("uri");
        harness
            .state_mut()
            .dispatch("preview.open", &serde_json::json!({"uri": sub.to_string()}))
            .expect("open folder");
        for _ in 0..30 {
            harness.state_mut().poll();
            harness.run();
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = harness.state();
        assert!(s.pane_diff(pane).is_none());
        assert!(
            s.preview_slot(pane)
                .is_some_and(|sl| matches!(sl.body, fm_engine::preview_cmds::Body::Static(_))),
            "folder preview stuck"
        );
    }
}
