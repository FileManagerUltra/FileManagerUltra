//! Diff pane body: aligned side-by-side columns (or a unified list) over the engine's model.
//! The UI only draws; actions dispatch `diff.*` commands.

use egui::text::{CCursor, LayoutJob};
use egui::{Color32, FontId, ScrollArea, TextFormat, Ui, vec2};
use fm_engine::Session;
use fm_engine::diff_cmds::{DiffStatus, Outcome, Row, Tag};
use fm_layout::{DiffMode, PaneId};
use serde_json::json;

use crate::diff_wrap::{self, Measure, WrapLayout};
use crate::kit::{self, Glyph};
use crate::theme::Tokens;

/// Below this width the split view falls back to the unified list.
const MIN_SPLIT: f32 = 480.0;
const NUM_W: f32 = 44.0;

/// Draw the diff of a Content pane. The pane toolbar (Preview/Diff toggle) is the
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
                        s.dispatch_or_notice("content.diff.picker", &json!({"pane": pane}));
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
    // The Find bar draws its own rule below it.
    let find_shown = find_bar(ui, s, pane, tokens);
    patch_bar(ui, s, pane, &diff);
    if !find_shown {
        ui.separator();
    }

    if let Some(mode) = picked_mode {
        let mode = match mode {
            fm_layout::ImageCompare::Side => "side",
            fm_layout::ImageCompare::Swipe => "swipe",
            fm_layout::ImageCompare::Difference => "difference",
        };
        s.dispatch_or_notice("content.diff.image", &json!({"pane": pane, "mode": mode}));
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
                s.dispatch_or_notice("content.diff.source", &json!({"pane": pane}));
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
                // The change overview takes a narrow strip at the right of the headers and
                // rows; a diff without changes has nothing to show there.
                let full = ui.available_rect_before_wrap();
                let strip = if model.identical() {
                    0.0
                } else {
                    crate::diff_overview::WIDTH + crate::diff_overview::GAP
                };
                let body = egui::Rect::from_min_max(
                    full.min,
                    egui::pos2((full.right() - strip).max(full.left()), full.bottom()),
                );
                let find = s.diffs_find(pane).filter(|f| f.can_step());
                let wrap = s
                    .content_slot(pane)
                    .is_some_and(|slot| slot.wraps(s.prefs.content_wrap));
                let (swap, overview) = ui
                    .scope_builder(egui::UiBuilder::new().max_rect(body), |ui| {
                        let swap = column_headers(ui, &diff, unified, tokens);
                        let overview = rows(
                            ui,
                            pane,
                            outcome.clone(),
                            (unified, wrap),
                            (target, block),
                            (state.jumps, find),
                            tokens,
                        );
                        (swap, overview)
                    })
                    .inner;
                let (mut current, jumps) = (state.current, state.jumps);
                if let Some(o) = &overview
                    && let Some(next) =
                        crate::diff_overview::followed(ui, pane, &outcome, o, current)
                {
                    // Scrolled by hand past the current change: the one in view becomes
                    // current. The diff must not jump to it: it is already where it should be.
                    s.dispatch_or_notice(
                        "content.diff.current",
                        &json!({"pane": pane, "index": next}),
                    );
                    current = next;
                    ui.ctx().data_mut(|d| d.insert_temp(o.seen, (next, jumps)));
                    ui.ctx().request_repaint();
                }
                if let Some(o) = overview.filter(|_| strip > 0.0) {
                    let x = full.right() - crate::diff_overview::WIDTH;
                    let finds = s.diffs_find(pane).filter(|f| f.can_step());
                    crate::diff_overview::show(ui, pane, &outcome, &o, (x, current), finds, tokens);
                }
                if swap {
                    s.dispatch_or_notice("content.diff.swap", &json!({"pane": pane}));
                }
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

/// Find row under the diff bar (Ctrl+F): the shared Find bar. All
/// changes go through the `content.find.*` commands.
fn find_bar(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) -> bool {
    let Some(find) = s.diffs_find(pane).filter(|f| f.open) else {
        return false;
    };
    let mut options = find.options.clone();
    let (count, focus) = (find.total(), find.focus);
    let word = find.current_word().to_owned();
    let status = if let Some(error) = &find.error {
        egui::RichText::new(error).color(tokens.error)
    } else if options.query.is_empty() {
        tokens.muted("")
    } else if find.matches.is_none() {
        tokens.muted("Searching…")
    } else if count == 0 {
        crate::find_bar::none(tokens)
    } else {
        crate::find_bar::count(tokens, Some(find.current_index()), count, false)
    };
    if find.busy {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(30));
    }
    let focus_id = egui::Id::NULL.with(("diff-find-focus", pane));
    let take_focus = ui.data(|d| d.get_temp::<u64>(focus_id)) != Some(focus);
    if take_focus {
        ui.data_mut(|d| d.insert_temp(focus_id, focus));
    }
    let out = crate::find_bar::show(
        ui,
        tokens,
        crate::find_bar::Spec {
            id: egui::Id::NULL.with(("diff-find-query", pane)),
            name: "Find in diff",
            max_chars: fm_engine::find::MAX_QUERY,
            status,
            word: &word,
            can_step: count > 0,
            focus: take_focus,
            replace: None,
            // Esc is the `content.find.close` shortcut already.
            escape_closes: false,
        },
        crate::find_bar::Options {
            query: &mut options.query,
            case: &mut options.case_sensitive,
            word: Some(&mut options.whole_word),
            regex: Some(&mut options.regex),
        },
        |_| {},
    );
    let mut actions: Vec<(&str, serde_json::Value)> = Vec::new();
    if s.diffs_find(pane).is_some_and(|f| f.options != options) {
        actions.push((
            "content.find.set",
            json!({
                "pane": pane, "query": options.query,
                "case_sensitive": options.case_sensitive,
                "whole_word": options.whole_word, "regex": options.regex,
            }),
        ));
    }
    for (hit, id) in [
        (out.previous, "content.find.previous"),
        (out.next, "content.find.next"),
        (out.close, "content.find.close"),
    ] {
        if hit {
            actions.push((id, json!({"pane": pane})));
        }
    }
    for (id, params) in actions {
        s.dispatch_or_notice(id, &params);
    }
    true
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
        s.dispatch_or_notice("content.diff.reload", &json!({"pane": pane}));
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
        s.dispatch_or_notice("content.diff.eol", &json!({"pane": pane}));
    }
    let unified = diff.state.mode == DiffMode::Unified;
    let (glyph, tip) = if unified {
        (Glyph::Rows, "Unified - one column (click for side by side)")
    } else {
        (Glyph::Columns, "Side by side (click for one column)")
    };
    if kit::icon_outlined(ui, unified, glyph, tip).clicked() {
        s.dispatch_or_notice("content.diff.mode", &json!({"pane": pane}));
    }
    if diff.is_pair() && kit::icon_only(ui, true, Glyph::Swap, SWAP_TIP).clicked() {
        s.dispatch_or_notice("content.diff.swap", &json!({"pane": pane}));
    }
    ui.add_space(6.0);
    for (glyph, id, tip) in [
        (Glyph::Down, "content.diff.next", "Next change"),
        (Glyph::Up, "content.diff.prev", "Previous change"),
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
                "content.diff.prev" => "Jump to the previous changed block",
                "content.diff.next" => "Jump to the next changed block",
                "content.diff.mode" => "Switch between one-column and side-by-side layout",
                "content.diff.eol" => "Treat CRLF and LF line endings as equal",
                "content.diff.reload" => "Recompute the diff from the files on disk",
                "content.diff.swap" => SWAP_TIP,
                _ => "Change how the diff is shown",
            };
            if ui.add(button).on_hover_text(tip).clicked() {
                s.dispatch_or_notice(id, &json!({"pane": pane}));
                ui.close();
            }
        };
        run(ui, "Previous change".into(), "content.diff.prev");
        run(ui, "Next change".into(), "content.diff.next");
        ui.separator();
        let unified = diff.state.mode == DiffMode::Unified;
        run(
            ui,
            format!(
                "{} Unified (one column)",
                if unified { "[x]" } else { "[ ]" }
            ),
            "content.diff.mode",
        );
        run(
            ui,
            format!(
                "{} Ignore line endings",
                if diff.state.ignore_eol { "[x]" } else { "[ ]" }
            ),
            "content.diff.eol",
        );
        if diff.is_pair() {
            run(ui, "Swap sides".into(), "content.diff.swap");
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
        run(ui, "Reload".into(), "content.diff.reload");
    });
    if ask {
        ask_patch_name(ui, pane, diff);
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Diff options"));
    // The bundled fonts have no hamburger glyph: draw it.
    let stroke = egui::Stroke::new(1.5, ui.visuals().text_color());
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
                "content.diff.save_patch",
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

/// Branch and tag picker under the revision button (`ref_picker`): HEAD, Recent, Local,
/// Remote and Tags. Enter applies the typed text as a revision, so `HEAD~3` or a commit id
/// works too.
fn picker(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    diff: &fm_engine::diff_cmds::PaneDiff,
    below: egui::Rect,
    tokens: &Tokens,
) {
    let shown = crate::ref_picker::Picker {
        salt: egui::Id::NULL.with(("diff-picker", pane)),
        below,
        hint: "Search branches, tags or type a revision",
        refs: diff.refs.as_deref(),
        error: None,
        selected: diff.rev(),
        head: true,
        tags: true,
        new_branch: false,
        row_tip: "Compare with this revision",
        from: None,
    }
    .show(ui, tokens);
    use crate::ref_picker::Picked;
    let rev = match shown.picked {
        Some(Picked::Head) => Some("HEAD".to_string()),
        Some(Picked::Name(n) | Picked::Typed(n) | Picked::NewBranch(n)) => Some(n),
        None => None,
    };
    if let Some(rev) = rev {
        s.dispatch_or_notice("content.diff.rev", &json!({"pane": pane, "rev": rev}));
    }
    if shown.close && s.pane_diff(pane).is_some_and(|d| d.picker) {
        s.dispatch_or_notice("content.diff.picker", &json!({"pane": pane, "open": false}));
    }
}

#[derive(Clone)]
struct HorizontalExtent {
    document: std::sync::Arc<Outcome>,
    font: FontId,
    width: f32,
}

/// The wrap layout of a diff, kept between frames: recomputed only when the diff, the layout,
/// the font or the column width changes.
#[derive(Clone)]
struct WrapCache {
    document: std::sync::Arc<Outcome>,
    unified: bool,
    font: FontId,
    /// Column width wrapped at, or `None` with wrapping off.
    width: Option<u32>,
    layout: std::sync::Arc<WrapLayout>,
}

/// The shown line at the top of the view and how far into it the view starts, so toggling
/// wrapping, resizing or another line spacing keeps the reading position.
#[derive(Clone)]
struct Anchor {
    document: std::sync::Arc<Outcome>,
    unified: bool,
    width: Option<u32>,
    row_h: f32,
    line: usize,
    fraction: f32,
    /// Restored this frame: restore again on the next, when the scroll area knows the new
    /// content height (an offset past the old height would spring back).
    pending: bool,
    /// Content height when stored: the scroll area's limit on the next frame.
    height: f32,
}

/// Room kept free right of wrapped text, so the last character never touches the edge.
const WRAP_PAD: f32 = 6.0;

fn wrap_layout(
    ui: &Ui,
    pane: PaneId,
    document: &std::sync::Arc<Outcome>,
    unified: bool,
    font: &FontId,
    measure: Option<(&Measure, f32)>,
) -> std::sync::Arc<WrapLayout> {
    let Outcome::Text(model) = document.as_ref() else {
        return std::sync::Arc::new(WrapLayout::identity(0));
    };
    let rows = &model.rows;
    let width = measure.map(|(_, w)| w.round().max(1.0) as u32);
    let id = ui.make_persistent_id(egui::IdSalt::new(("diff-wrap", pane)));
    let cached: Option<WrapCache> = ui.ctx().data(|d| d.get_temp(id));
    if let Some(c) = cached.filter(|c| {
        std::sync::Arc::ptr_eq(&c.document, document)
            && c.unified == unified
            && c.font == *font
            && c.width == width
    }) {
        return c.layout;
    }
    let layout = std::sync::Arc::new(match measure {
        Some((m, _)) => m.layout(ui, rows, unified),
        None if unified => WrapLayout::identity(unified_index(rows, rows.len())),
        None => WrapLayout::identity(rows.len()),
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            WrapCache {
                document: document.clone(),
                unified,
                font: font.clone(),
                width,
                layout: layout.clone(),
            },
        );
    });
    layout
}

#[allow(clippy::too_many_arguments)]
fn rows(
    ui: &mut Ui,
    pane: PaneId,
    document: std::sync::Arc<Outcome>,
    (unified, wrap): (bool, bool),
    (target, block): (Option<(usize, usize)>, Option<std::ops::Range<usize>>),
    (jumps, find): (u64, Option<&fm_engine::diff_find_cmds::DiffFind>),
    tokens: &Tokens,
) -> Option<crate::diff_overview::Overview> {
    let Outcome::Text(model) = document.as_ref() else {
        return None;
    };
    let rows = &model.rows;
    let font = FontId::monospace(tokens.font_size);
    let row_h = tokens.text_row(ui, &font);
    // The scroll bars float over the text, so the view is as wide as the room here.
    let room = ui.available_width();
    let gutter = if unified { NUM_W + 16.0 } else { NUM_W };
    let column = if unified {
        room
    } else {
        ((room - 4.0) / 2.0).max(0.0)
    };
    let wrap_width = (column - gutter - WRAP_PAD).max(1.0);
    let measure = wrap.then(|| Measure::new(ui, &font, wrap_width));
    let layout = wrap_layout(
        ui,
        pane,
        &document,
        unified,
        &font,
        measure.as_ref().map(|m| (m, wrap_width)),
    );
    let width_key = wrap.then(|| wrap_width.round().max(1.0) as u32);
    let y_of = |line: usize| layout.start(line) as f32 * row_h;
    let height_of = |line: usize| layout.count(line) as f32 * row_h;
    let breaks_of = |ui: &Ui, text: &str| {
        measure
            .as_ref()
            .map_or_else(Vec::new, |m| m.breaks(ui, text))
    };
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
    let mut area = if wrap {
        // Wrapped lines fit the view: nothing to scroll sideways.
        ScrollArea::vertical().horizontal_scroll_offset(0.0)
    } else {
        ScrollArea::both()
    }
    .id_salt(("diff-scroll", pane))
    .auto_shrink(false);
    let visual_of = |row: usize| {
        if unified {
            unified_index(rows, row)
        } else {
            row
        }
    };
    let mut jumped = false;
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
        let top = y_of(start);
        let height = y_of(end) - top;
        let offset = if height <= view {
            top + height / 2.0 - view / 2.0
        } else {
            top - CHANGE_CONTEXT_ROWS * row_h
        };
        area = area.vertical_scroll_offset(offset.max(0.0));
        jumped = true;
    }
    let find_seen = ui.make_persistent_id(egui::IdSalt::new(("diff-find-seen", pane)));
    if let Some(f) = find {
        let last: Option<u64> = ui.ctx().data(|d| d.get_temp(find_seen));
        if last != Some(f.reveal) {
            if let Some(hit) = f.current_hit() {
                let row = rows.get(hit.row);
                let visual = if unified {
                    unified_index(rows, hit.row)
                        + usize::from(hit.right && row.is_some_and(|r| r.tag == Tag::Replace))
                } else {
                    hit.row
                };
                // The visual line of a wrapped line that holds the match.
                let text = row
                    .and_then(|r| if hit.right { &r.right } else { &r.left }.as_ref())
                    .map(|l| l.text.as_str());
                let k = text.map_or(0, |text| {
                    let col = text.get(..hit.bytes.start).map_or(0, |s| s.chars().count());
                    diff_wrap::segment_of(&breaks_of(ui, text), col)
                });
                // The match's line is centred in the view when the content allows it.
                let centre = (ui.available_height() - row_h) / 2.0;
                let y = y_of(visual) + k as f32 * row_h;
                area = area.vertical_scroll_offset((y - centre).max(0.0));
                jumped = true;
            }
            ui.ctx().data_mut(|d| d.insert_temp(find_seen, f.reveal));
        }
    }
    // A click or drag on the change overview: the user moves the view, like the wheel.
    let auto_jump = jumped;
    if let Some(offset) = crate::diff_overview::take_jump(ui, pane) {
        area = area.vertical_scroll_offset(offset.max(0.0));
        jumped = true;
    }
    ui.ctx().data_mut(|d| match target {
        Some((i, _)) => {
            d.insert_temp(seen, (i, jumps));
        }
        None => d.remove::<(usize, u64)>(seen),
    });
    // Wrapping toggled, or the width or line height changed: keep the line that was at the top in place.
    let anchor_id = ui.make_persistent_id(egui::IdSalt::new(("diff-anchor", pane)));
    let anchor: Option<Anchor> = ui.ctx().data(|d| d.get_temp(anchor_id));
    let relaid = |a: &Anchor| a.width != width_key || (a.row_h - row_h).abs() > f32::EPSILON;
    let restore = anchor.filter(|a| {
        !jumped
            && std::sync::Arc::ptr_eq(&a.document, &document)
            && a.unified == unified
            && (relaid(a) || a.pending)
    });
    let content_height = layout.total() as f32 * row_h;
    if let Some(a) = &restore {
        let line = a.line.min(layout.lines().saturating_sub(1));
        let mut offset = y_of(line) + a.fraction * height_of(line);
        if !a.pending {
            // The scroll area still has the old height this frame: stay inside both, so it
            // does not spring back; the exact offset follows on the next frame.
            let view = ui.available_height();
            offset = offset.min(a.height.min(content_height) - view);
        }
        area = area.vertical_scroll_offset(offset.max(0.0));
    }

    let total = layout.lines();
    let out = area.show_viewport(ui, |ui, viewport| {
        let origin = ui.min_rect().min;
        let width = viewport.width();
        let half = ((width - 4.0) / 2.0).max(0.0);
        let text_width = (if unified { width } else { half } - gutter).max(0.0);
        let first_sub = (viewport.top() / row_h).floor().max(0.0) as usize;
        let last_sub = (viewport.bottom() / row_h).ceil().max(0.0) as usize;
        let first = layout.line_at(first_sub).0.min(total);
        let end = (layout.line_at(last_sub).0 + 1).min(total);
        let line_rect = |index: usize| {
            egui::Rect::from_min_size(
                origin + vec2(viewport.left(), y_of(index)),
                vec2(width, height_of(index)),
            )
        };
        let mut measured = extent.width;
        // The current change (outlined as one block) and the current Find match's line.
        let mut change_rect: Option<egui::Rect> = None;
        let mut grow = |rect: egui::Rect| {
            change_rect = Some(change_rect.map_or(rect, |r| r.union(rect)));
        };
        let hit = find.and_then(|f| f.current_hit());
        let look = Look {
            font: &font,
            tokens,
            row_h,
            x: viewport.left(),
            measure: measure.as_ref(),
        };
        if unified {
            let mut at = 0;
            for (index, row) in rows.iter().enumerate() {
                let n = unified_len(row);
                if at + n > first && at < end {
                    let current = block.as_ref().is_some_and(|b| b.contains(&index));
                    measured = measured.max(unified_row(
                        ui,
                        row,
                        [line_rect(at), line_rect(at + 1)],
                        &look,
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
                let left = egui::Rect::from_min_size(line.min, vec2(half, line.height()));
                let right = egui::Rect::from_min_size(
                    line.min + vec2(half + 4.0, 0.0),
                    vec2(half, line.height()),
                );
                for (right, rect) in [(false, left), (true, right)] {
                    measured =
                        measured.max(side(ui, row, right, rect, &look, (find, first + offset)));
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
        let content_width = if wrap {
            width
        } else {
            width + (measured - text_width).max(0.0)
        };
        ui.set_min_size(vec2(content_width, content_height));
        let anchor = match &restore {
            Some(a) if relaid(a) => Anchor {
                width: width_key,
                row_h,
                pending: true,
                height: content_height,
                ..a.clone()
            },
            _ => {
                let (top, _) = layout.line_at(first_sub);
                Anchor {
                    document: document.clone(),
                    unified,
                    width: width_key,
                    row_h,
                    line: top,
                    fraction: ((viewport.top() - y_of(top)) / height_of(top)).clamp(0.0, 1.0),
                    pending: false,
                    height: content_height,
                }
            }
        };
        ui.ctx().data_mut(|d| d.insert_temp(anchor_id, anchor));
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
            layout: &layout,
            measure: measure.as_ref(),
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
    // Did the user move the view (not Next/Previous, Find or a wrap toggle)?
    let offset = out.state.clamped_offset().y;
    let moved_id = ui.make_persistent_id(egui::IdSalt::new(("diff-moved", pane, unified)));
    let before: Option<(usize, f32)> = ui.ctx().data(|d| d.get_temp(moved_id));
    let key = std::sync::Arc::as_ptr(&document) as usize;
    let scrolled = !auto_jump
        && restore.is_none()
        && before.is_some_and(|(doc, y)| doc == key && (y - offset).abs() > 0.5);
    ui.ctx()
        .data_mut(|d| d.insert_temp(moved_id, (key, offset)));
    Some(crate::diff_overview::Overview {
        layout,
        unified,
        row_h,
        view: out.inner_rect,
        offset,
        scrolled,
        seen,
    })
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
struct Grid<'a> {
    origin: egui::Pos2,
    viewport: egui::Rect,
    row_h: f32,
    half: f32,
    total: usize,
    unified: bool,
    first: usize,
    end: usize,
    font: FontId,
    layout: &'a WrapLayout,
    /// Present while lines wrap.
    measure: Option<&'a Measure>,
}

impl Grid<'_> {
    /// Visual-line breaks of `text` (none while lines do not wrap).
    fn breaks(&self, ui: &Ui, text: &str) -> Vec<usize> {
        self.measure.map_or_else(Vec::new, |m| m.breaks(ui, text))
    }
}

/// How rows are painted: font, colours, line height, the horizontal scroll and the wrapping.
struct Look<'a> {
    font: &'a FontId,
    tokens: &'a Tokens,
    row_h: f32,
    /// Horizontal scroll offset (always 0 while wrapping).
    x: f32,
    measure: Option<&'a Measure>,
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
    g: &Grid<'_>,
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
        let sub = ((pos.y - g.origin.y) / g.row_h).floor().max(0.0) as usize;
        let (line, k) = g.layout.line_at(sub);
        let line = line.min(g.total.saturating_sub(1));
        let chosen = side.unwrap_or(pos.x - side_left(false) >= g.half + 2.0);
        let query = (!g.unified).then_some(chosen);
        match line_text(line, query) {
            None => (Caret { line, col: 0 }, false, chosen),
            Some((text, right)) => {
                // The visual line under the pointer; below the end of a shorter side's
                // wrapped text is the end of that text.
                let breaks = g.breaks(ui, text);
                let chars: Vec<char> = text.chars().collect();
                let col = if k > breaks.len() {
                    chars.len()
                } else {
                    let seg = diff_wrap::segment(&breaks, chars.len(), k);
                    let piece: String = chars.get(seg.clone()).unwrap_or_default().iter().collect();
                    let index: usize = plain(ui, &piece)
                        .cursor_from_pos(vec2(pos.x - text_left(right), 0.0))
                        .index
                        .into();
                    seg.start + index
                };
                let over_numbers = pos.x < side_left(right) + gutter;
                (Caret { line, col }, over_numbers, right)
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
            let dy = if over > 0.0 {
                let sign = if above { 1.0 } else { -1.0 };
                sign * (over * 0.3).clamp(4.0, 40.0)
            } else {
                0.0
            };
            // Sideways past the selected side's text (unwrapped lines scroll sideways too).
            let dx = if g.measure.is_none() {
                let right = s.side.unwrap_or(false);
                let start = side_left(right) + gutter;
                let end = side_left(right) + side_width;
                let before = (start - pos.x).max(0.0);
                let after = (pos.x - end).max(0.0);
                let step = |over: f32| (over * 0.3).clamp(4.0, 40.0);
                if after > 0.0 {
                    -step(after)
                } else if before > 0.0 && g.viewport.left() > 0.0 {
                    step(before)
                } else {
                    0.0
                }
            } else {
                0.0
            };
            if dx != 0.0 || dy != 0.0 {
                ui.scroll_with_delta(vec2(dx, dy));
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
                    let area = egui::Rect::from_min_max(
                        egui::pos2(side_left(right) + gutter, visible.top()),
                        egui::pos2(side_left(right) + side_width, visible.bottom()),
                    );
                    // One band per visual line the selection covers.
                    let breaks = g.breaks(ui, text);
                    let chars: Vec<char> = text.chars().collect();
                    let last = breaks.len();
                    let (k0, k1) = (
                        diff_wrap::segment_of(&breaks, from).min(last),
                        diff_wrap::segment_of(&breaks, to).min(last),
                    );
                    for k in k0..=k1 {
                        let seg = diff_wrap::segment(&breaks, count, k);
                        let piece: String =
                            chars.get(seg.clone()).unwrap_or_default().iter().collect();
                        let galley = plain(ui, &piece);
                        let at = |col: usize| {
                            let col = col.clamp(seg.start, seg.end) - seg.start;
                            text_left(right) + galley.pos_from_cursor(CCursor::new(col)).min.x
                        };
                        let x0 = at(from);
                        let x1 = if k == last && (line < hi.line || hi.col >= count) {
                            side_left(right) + side_width
                        } else {
                            at(to)
                        };
                        let y = g.origin.y + (g.layout.start(line) + k) as f32 * g.row_h;
                        let rect = egui::Rect::from_min_max(
                            egui::pos2(x0, y),
                            egui::pos2(x1, y + g.row_h),
                        );
                        if rect.width() > 0.0 {
                            ui.painter_at(area).rect_filled(rect, 0.0, tint);
                        }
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

pub(crate) fn unified_len(row: &Row) -> usize {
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
    let hits = find.hits();
    let start = hits.partition_point(|h| h.row < index);
    hits.iter()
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
    range: std::ops::Range<usize>,
    marks: &[(u32, u32)],
    finds: &[Found],
    word_bg: Color32,
    (font, row_h): (&FontId, f32),
    tokens: &Tokens,
) -> LayoutJob {
    let mut job = LayoutJob::default();
    let len = text.len();
    let (from, to) = (range.start.min(len), range.end.min(len));
    let mut cuts = vec![from, to];
    for &(a, b) in marks {
        cuts.extend([a as usize, b as usize]);
    }
    for &(a, b, _) in finds {
        cuts.extend([a, b]);
    }
    cuts.retain(|c| (from..=to).contains(c) && text.is_char_boundary(*c));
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
            Some((_, _, true)) => (tokens.accent, tokens.on_accent()),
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
                line_height: Some(row_h),
                ..Default::default()
            },
        );
    }
    job
}

/// Byte offset of every character of `text`, and the length at the end.
fn char_bytes(text: &str) -> Vec<usize> {
    text.char_indices()
        .map(|(b, _)| b)
        .chain(std::iter::once(text.len()))
        .collect()
}

/// Paints one line's text from `left_top` (its first visual line), wrapped when `look` wraps,
/// and only the visual lines inside `painter`'s clip. Returns the unwrapped width (0 while
/// wrapping: nothing scrolls sideways). Continuation lines get a wrap mark in the gutter, at
/// `mark_x` through `mark_painter` (the text painter clips the gutter away).
#[allow(clippy::too_many_arguments)]
fn paint_text(
    ui: &Ui,
    painter: &egui::Painter,
    left_top: egui::Pos2,
    (mark_painter, mark_x): (&egui::Painter, f32),
    l: &fm_engine::diff_cmds::Line,
    finds: &[Found],
    word: Color32,
    look: &Look<'_>,
) -> f32 {
    let Some(measure) = look.measure else {
        let galley = ui.fonts_mut(|f| {
            f.layout_job(line_job(
                &l.text,
                0..l.text.len(),
                &l.marks,
                finds,
                word,
                (look.font, look.row_h),
                look.tokens,
            ))
        });
        let width = galley.size().x;
        painter.galley(left_top, galley, look.tokens.text);
        return width;
    };
    let breaks = measure.breaks(ui, &l.text);
    let bytes = char_bytes(&l.text);
    let chars = bytes.len() - 1;
    let clip = painter.clip_rect();
    let first = ((clip.top() - left_top.y) / look.row_h).floor().max(0.0) as usize;
    let last = ((clip.bottom() - left_top.y) / look.row_h).ceil().max(0.0) as usize;
    for k in first..=last.min(breaks.len()) {
        let seg = diff_wrap::segment(&breaks, chars, k);
        let range = bytes.get(seg.start).copied().unwrap_or(l.text.len())
            ..bytes.get(seg.end).copied().unwrap_or(l.text.len());
        let job = line_job(
            &l.text,
            range,
            &l.marks,
            finds,
            word,
            (look.font, look.row_h),
            look.tokens,
        );
        let galley = ui.fonts_mut(|f| f.layout_job(job));
        let top = left_top.y + k as f32 * look.row_h;
        painter.galley(egui::pos2(left_top.x, top), galley, look.tokens.text);
        if k > 0 {
            wrap_mark(
                mark_painter,
                egui::pos2(mark_x, top),
                look.row_h,
                look.tokens,
            );
        }
    }
    0.0
}

/// A small hooked arrow in the gutter: this visual line continues the line above.
fn wrap_mark(painter: &egui::Painter, left_top: egui::Pos2, row_h: f32, tokens: &Tokens) {
    let stroke = egui::Stroke::new(1.0, tokens.text_muted);
    let mid = left_top.y + row_h / 2.0;
    let (x0, x1) = (left_top.x, left_top.x + 7.0);
    painter.line_segment([egui::pos2(x0, mid - 4.0), egui::pos2(x0, mid)], stroke);
    painter.line_segment([egui::pos2(x0, mid), egui::pos2(x1, mid)], stroke);
    painter.line_segment(
        [egui::pos2(x1 - 3.0, mid - 3.0), egui::pos2(x1, mid)],
        stroke,
    );
    painter.line_segment(
        [egui::pos2(x1 - 3.0, mid + 3.0), egui::pos2(x1, mid)],
        stroke,
    );
}

fn side(
    ui: &Ui,
    row: &Row,
    right: bool,
    rect: egui::Rect,
    look: &Look<'_>,
    (find, index): (Option<&fm_engine::diff_find_cmds::DiffFind>, usize),
) -> f32 {
    let tokens = look.tokens;
    let finds = &finds_for(find, index, row, right);
    let line = if right { &row.right } else { &row.left };
    let (bg, word) = backgrounds(row.tag, right, tokens);
    let painter = ui.painter_at(rect);
    match line {
        Some(l) => {
            // A wrapped line fills its whole row; the shorter side keeps its background.
            painter.rect_filled(rect, 0.0, bg);
            let band = egui::Rect::from_min_size(rect.min, vec2(rect.width(), look.row_h));
            painter.text(
                band.left_center(),
                egui::Align2::LEFT_CENTER,
                l.no.to_string(),
                FontId::monospace(tokens.font_size * 0.85),
                tokens.text_muted,
            );
            let text_rect =
                egui::Rect::from_min_max(rect.min + vec2(NUM_W.min(rect.width()), 0.0), rect.max);
            let clipped = painter.with_clip_rect(painter.clip_rect().intersect(text_rect));
            paint_text(
                ui,
                &clipped,
                rect.left_top() + vec2(NUM_W - look.x, 0.0),
                (&painter, rect.left() + NUM_W - 12.0),
                l,
                finds,
                word,
                look,
            )
        }
        None => {
            painter.rect_filled(rect, 0.0, tokens.hover_bg.gamma_multiply(0.5));
            0.0
        }
    }
}

/// One unified row: one list line, or two (old then new) for a replaced line, in `rects`.
fn unified_row(
    ui: &Ui,
    row: &Row,
    rects: [egui::Rect; 2],
    look: &Look<'_>,
    (find, index): (Option<&fm_engine::diff_find_cmds::DiffFind>, usize),
) -> f32 {
    let tokens = look.tokens;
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
        let band = egui::Rect::from_min_size(rect.min, vec2(rect.width(), look.row_h));
        painter.text(
            band.left_center(),
            egui::Align2::LEFT_CENTER,
            format!("{:>5} {sign}", l.no),
            FontId::monospace(tokens.font_size * 0.85),
            tokens.text_muted,
        );
        let text_rect = egui::Rect::from_min_max(
            rect.min + vec2((NUM_W + 16.0).min(rect.width()), 0.0),
            rect.max,
        );
        let clipped = painter.with_clip_rect(painter.clip_rect().intersect(text_rect));
        paint_text(
            ui,
            &clipped,
            rect.left_top() + vec2(NUM_W + 16.0 - look.x, 0.0),
            (&painter, rect.left() + NUM_W + 4.0),
            l,
            finds,
            word,
            look,
        )
    };
    let [first, second] = rects;
    match row.tag {
        Tag::Equal | Tag::Insert => one(row.tag == Tag::Insert, first),
        Tag::Delete => one(false, first),
        Tag::Replace => one(false, first).max(one(true, second)),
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
        s.dispatch("content.open", &serde_json::json!({"uri": uri.to_string()}))
            .expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| s.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
            .expect("content");
        // Pictures open as pictures; the diff is one toggle away.
        while s.pane_diff(pane).is_none() {
            assert!(Instant::now() < deadline, "no diff target");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        if !s.pane_diff(pane).is_some_and(|d| d.active) {
            s.dispatch("content.diff.toggle", &serde_json::json!({}))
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
            "content.diff.compare",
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

    /// Capability `theming`: another line spacing leaves the line at the top of the view there.
    #[test]
    fn another_line_spacing_keeps_the_top_line_in_place() {
        let (_dir, s, pane) = rig(&[0]);
        let spacing = std::rc::Rc::new(std::cell::Cell::new(1.3));
        let shared = spacing.clone();
        let mut h = Harness::builder()
            .with_size(vec2(800.0, 400.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    let mut tokens = Tokens::dark();
                    tokens.line_spacing = shared.get();
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    show(ui, s, pane, &tokens);
                },
                s,
            );
        h.run();
        h.hover_at(egui::pos2(200.0, 200.0));
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -900.0),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
            modifiers: egui::Modifiers::NONE,
        });
        h.run();
        let glyph = h
            .ctx
            .fonts_mut(|f| f.row_height(&FontId::monospace(Tokens::dark().font_size)));
        let rows = |h: &Harness<Session>, spacing: f32| {
            offset(h) / crate::theme::spaced_row(glyph, spacing, h.ctx.pixels_per_point())
        };
        let before = rows(&h, 1.3);
        assert!(before > 5.0, "scrolled: {before}");
        for next in [2.0, 1.0, 1.3] {
            spacing.set(next);
            h.run_steps(4);
            let now = rows(&h, next);
            assert!((now - before).abs() < 0.1, "{next}: {before} -> {now}");
        }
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
        step(&mut harness, "content.diff.next");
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
        step(&mut harness, "content.diff.prev");
        assert!(offset(&harness) >= 0.0);
        assert!(!positions(&harness, "CHANGED 10").is_empty());
    }

    /// The line of the current Find match carries a clear marker (a 2 px accent outline).
    #[test]
    fn the_current_find_match_is_outlined() {
        let (_dir, mut s, pane) = rig(&[150]);
        s.dispatch("content.find.open", &serde_json::json!({"pane": pane}))
            .expect("open find");
        s.dispatch(
            "content.find.set",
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
        step(&mut harness, "content.diff.next");
        let second = offset(&harness);
        assert!(second > start + 500.0, "Next: {start} -> {second}");
        step(&mut harness, "content.diff.next");
        let third = offset(&harness);
        assert!(third > second + 500.0, "Next: {second} -> {third}");
        step(&mut harness, "content.diff.prev");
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

    /// A diff whose line 4 (row 3) is replaced by a line far wider than the view.
    fn rig_long() -> (tempfile::TempDir, Session, PaneId, String) {
        let old: Vec<String> = (1..=40).map(|i| format!("line {i}")).collect();
        let mut new = old.clone();
        let long = format!("CHANGED {}", "word ".repeat(80));
        new[3] = long.clone();
        let (dir, s, pane) = rig_file(
            "a.txt",
            old.join("\n").as_bytes(),
            new.join("\n").as_bytes(),
        );
        (dir, s, pane, long)
    }

    fn wrap_on(h: &mut Harness<Session>, pane: PaneId) {
        h.state_mut()
            .dispatch("content.toggle_wrap", &serde_json::json!({"pane": pane}))
            .expect("wrap");
        h.run();
        h.run();
    }

    /// The y of line number `no` on each side, left first.
    fn number_ys(h: &Harness<Session>, no: usize) -> Vec<f32> {
        let mut at = positions(h, &no.to_string());
        at.sort_by(|a, b| a.x.total_cmp(&b.x));
        at.into_iter().map(|p| p.y).collect()
    }

    #[test]
    fn wrapping_grows_long_rows_and_keeps_both_sides_level() {
        let (_dir, s, pane, _) = rig_long();
        assert!(s.diff_shows_text(pane));
        let mut h = harness(s, pane);
        // Room for the whole wrapped row and the line after it.
        h.set_size(vec2(800.0, 600.0));
        h.run();
        let row = number_ys(&h, 3)[0] - number_ys(&h, 2)[0];
        assert!(row > 0.0);
        let unwrapped = number_ys(&h, 5)[0] - number_ys(&h, 4)[0];
        assert!((unwrapped - row).abs() < 0.5, "one line per row unwrapped");
        wrap_on(&mut h, pane);
        let four = number_ys(&h, 4);
        let five = number_ys(&h, 5);
        assert_eq!(five.len(), 2, "line 5 on both sides");
        assert!((five[0] - five[1]).abs() < 0.5, "rows stay level: {five:?}");
        assert!((four[0] - four[1]).abs() < 0.5, "rows stay level: {four:?}");
        // Some 400 characters in a ~350 px column: several visual lines.
        assert!(
            five[0] - four[0] > 3.0 * row,
            "row did not grow: {four:?} {five:?}"
        );
        // Nothing scrolls sideways while wrapping.
        assert_eq!(horizontal(&h).0.x, 0.0);
    }

    #[test]
    fn unified_wrapping_grows_each_list_line() {
        let (_dir, s, pane, long) = rig_long();
        let mut h = harness(s, pane);
        h.run();
        h.state_mut()
            .dispatch("content.diff.mode", &serde_json::json!({"pane": pane}))
            .expect("unified");
        h.run();
        wrap_on(&mut h, pane);
        // Unified numbers read "    4 -": find the old and new line 4 and line 5.
        let ys = |label: &str| positions(&h, label).first().map(|p| p.y).expect(label);
        let row = ys("    3  ") - ys("    2  ");
        let old = ys("    4 -");
        let new = ys("    4 +");
        let next = ys("    5  ");
        assert!(
            (new - old - row).abs() < 0.5,
            "the short old line stays one line"
        );
        assert!(next - new > 3.0 * row, "the long new line wraps");
        assert!(!long.is_empty());
        assert_eq!(horizontal(&h).0.x, 0.0);
    }

    /// A Find match deep inside a wrapped line: the visual line holding it is centred.
    #[test]
    fn find_centres_a_match_on_a_continuation_line() {
        let mut base: Vec<_> = (0..300).map(|i| format!("line {i}")).collect();
        base[200] = format!("line 200 {}NEEDLE end", "pad ".repeat(120));
        let (_dir, mut s, pane) = rig_with_base(&[10], base);
        s.dispatch("content.toggle_wrap", &serde_json::json!({"pane": pane}))
            .expect("wrap");
        let mut h = harness(s, pane);
        h.run();
        h.state_mut()
            .dispatch("content.find.open", &serde_json::json!({"pane": pane}))
            .expect("open find");
        h.state_mut()
            .dispatch(
                "content.find.set",
                &serde_json::json!({"pane": pane, "query": "NEEDLE"}),
            )
            .expect("query");
        let deadline = Instant::now() + Duration::from_secs(10);
        let y = loop {
            h.state_mut().poll();
            h.run();
            // The Find field above the diff shows the word too, before the search is done.
            let view = horizontal(&h).1;
            let mut found = None;
            for clipped in &h.output().shapes {
                if let egui::Shape::Text(t) = &clipped.shape
                    && view.contains(t.pos)
                    && t.galley.text().contains("NEEDLE")
                {
                    found = Some(t.pos.y);
                }
            }
            if let Some(y) = found {
                break y;
            }
            assert!(Instant::now() < deadline, "the match never came into view");
            std::thread::sleep(Duration::from_millis(10));
        };
        let (_, view) = horizontal(&h);
        assert!(
            (y + 9.0 - view.center().y).abs() < 30.0,
            "match line at {y}, view centre {}",
            view.center().y
        );
    }

    #[test]
    fn copying_across_a_wrap_gives_the_original_text() {
        let (_dir, s, pane, long) = rig_long();
        let mut h = harness(s, pane);
        h.run();
        wrap_on(&mut h, pane);
        let row = number_ys(&h, 3)[0] - number_ys(&h, 2)[0];
        let area = horizontal(&h).1;
        let half = ((area.width() - 4.0) / 2.0).max(0.0);
        let x = area.left() + half + 4.0 + NUM_W;
        let y = number_ys(&h, 4)[1];
        let copied = copied_after_drag(
            &mut h,
            egui::pos2(x + 20.0, y + 2.0),
            egui::pos2(x + 60.0, y + row + 2.0),
        );
        assert!(!copied.contains('\n'), "{copied:?}");
        assert!(copied.len() > 20, "{copied:?}");
        assert!(long.contains(&copied), "{copied:?}");
    }

    #[test]
    fn next_change_is_centred_with_wrapped_rows_above_it() {
        // Long lines everywhere except the two changed ones, which stay one line tall.
        let mut base: Vec<_> = (0..200)
            .map(|i| format!("line {i} {}", "wide text ".repeat(40)))
            .collect();
        base[20] = "line 20".into();
        base[150] = "line 150".into();
        let (_dir, s, pane) = rig_with_base(&[20, 150], base);
        let mut h = harness(s, pane);
        h.run();
        wrap_on(&mut h, pane);
        step(&mut h, "content.diff.next");
        let (_, view) = horizontal(&h);
        let at = positions(&h, "CHANGED 150");
        let y = at.first().expect("change on screen").y;
        assert!(
            (y - view.center().y).abs() < 30.0,
            "change at {y}, view centre {}",
            view.center().y
        );
    }

    #[test]
    fn toggling_wrap_keeps_the_top_line_in_place() {
        let base: Vec<_> = (0..200)
            .map(|i| format!("line {i} {}", "wide text ".repeat(40)))
            .collect();
        let (_dir, s, pane) = rig_with_base(&[20, 150], base);
        let mut h = harness(s, pane);
        h.run();
        step(&mut h, "content.diff.next");
        let (_, view) = horizontal(&h);
        let top = |h: &Harness<Session>| {
            (1..=200)
                .filter_map(|no| number_ys(h, no).first().map(|y| (no, *y)))
                .filter(|(_, y)| *y >= view.top() - 1.0)
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .expect("a line in view")
        };
        let (before, _) = top(&h);
        h.state_mut()
            .dispatch("content.toggle_wrap", &serde_json::json!({"pane": pane}))
            .expect("wrap");
        h.run_steps(30);
        // The line at the top was partly scrolled out; it stays there, so the first line
        // fully in view is the same one or the line after it was.
        let (after, _) = top(&h);
        assert!(
            (before.saturating_sub(2)..=before).contains(&after),
            "top line {before} before, {after} after"
        );
        // And back: unwrapping keeps the reading position too.
        h.state_mut()
            .dispatch("content.toggle_wrap", &serde_json::json!({"pane": pane}))
            .expect("unwrap");
        h.run_steps(30);
        let (back, _) = top(&h);
        assert!(
            (after.saturating_sub(2)..=after + 1).contains(&back),
            "top line {after} wrapped, {back} unwrapped"
        );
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
            .dispatch("content.diff.mode", &serde_json::json!({}))
            .expect("unified");
        h.run();
        assert_eq!(positions(&h, &text).len(), 1);
        step(&mut h, "content.diff.next");
        assert!(offset(&h) >= 0.0);
    }

    /// Dragging a selection past the right edge of its side scrolls sideways, and the
    /// selection follows; dragging back over the line numbers scrolls back.
    #[test]
    fn dragging_past_the_side_scrolls_sideways() {
        let base: Vec<_> = (0..40)
            .map(|i| format!("line {i} {}", "wide text ".repeat(60)))
            .collect();
        let (_dir, s, pane) = rig_with_base(&[10], base);
        let mut h = harness(s, pane);
        h.run();
        let (start, viewport) = horizontal(&h);
        assert!(start.x.abs() < 0.5);
        let half = (viewport.width() - 4.0) / 2.0;
        let y = viewport.top() + 9.0;
        for right in [false, true] {
            let left = viewport.left() + if right { half + 4.0 } else { 0.0 };
            let before = horizontal(&h).0.x;
            h.drag_at(egui::pos2(left + NUM_W + 20.0, y));
            h.run();
            // Past the side's right edge: the left side's edge is the middle of the view.
            let past = egui::pos2(left + half + 30.0, y);
            for _ in 0..10 {
                h.hover_at(past);
                h.step();
            }
            let scrolled = horizontal(&h).0.x;
            assert!(
                scrolled > before + 40.0,
                "right={right}: {before} -> {scrolled}"
            );
            // Back over the line numbers: it scrolls back towards the start.
            let back = egui::pos2(left + 5.0, y);
            for _ in 0..10 {
                h.hover_at(back);
                h.step();
            }
            h.drop_at(back);
            h.run();
            let returned = horizontal(&h).0.x;
            assert!(returned < scrolled - 40.0, "right={right}: {returned}");
        }
    }

    /// The change overview stands for the whole file: a click near its bottom shows the
    /// end, near its top the start; identical files show none.
    #[test]
    fn clicking_the_change_overview_scrolls_there() {
        let base: Vec<_> = (0..300).map(|i| format!("line {i}")).collect();
        let (_dir, s, pane) = rig_with_base(&[5, 290], base);
        let mut h = harness(s, pane);
        h.run();
        assert!(offset(&h) < 1.0);
        let strip = h.get_by_label_contains("Change overview: 2 changes").rect();
        let (_, view) = horizontal(&h);
        assert!(strip.left() >= view.right(), "beside the rows");
        assert!(
            (strip.height() - view.height()).abs() < 1.0,
            "as tall as the rows"
        );
        let at = egui::pos2(strip.center().x, strip.bottom() - 2.0);
        h.drag_at(at);
        h.run();
        h.drop_at(at);
        h.run();
        h.run();
        let bottom = offset(&h);
        assert!(bottom > 300.0 * 10.0, "scrolled near the end: {bottom}");
        let at = egui::pos2(strip.center().x, strip.top() + 1.0);
        h.drag_at(at);
        h.run();
        h.drop_at(at);
        h.run();
        h.run();
        assert!(offset(&h) < 1.0, "back at the start: {}", offset(&h));

        let same: Vec<_> = (0..50).map(|i| format!("line {i}")).collect();
        let (_dir, s, pane) = rig_file(
            "b.txt",
            same.join("\n").as_bytes(),
            same.join("\n").as_bytes(),
        );
        let mut h = harness(s, pane);
        h.run();
        assert!(h.query_by_label_contains("Change overview").is_none());
    }

    /// With Find open the strip also carries a tick for each match and names their count.
    #[test]
    fn find_matches_show_on_the_change_overview() {
        let mut base: Vec<_> = (0..300).map(|i| format!("line {i}")).collect();
        for i in [40, 120, 260] {
            base[i] = format!("NEEDLE {i}");
        }
        let (_dir, s, pane) = rig_with_base(&[10], base);
        let mut h = harness(s, pane);
        h.run();
        assert!(h.query_by_label_contains("Find match").is_none());
        h.state_mut()
            .dispatch("content.find.open", &serde_json::json!({"pane": pane}))
            .expect("open find");
        h.state_mut()
            .dispatch(
                "content.find.set",
                &serde_json::json!({"pane": pane, "query": "NEEDLE"}),
            )
            .expect("query");
        let deadline = Instant::now() + Duration::from_secs(10);
        while h.query_by_label_contains("change and").is_none() {
            assert!(Instant::now() < deadline, "matches never reached the strip");
            h.state_mut().poll();
            h.run();
        }
        // An unchanged line is one match, though both sides show it.
        let strip = h.get_by_label_contains("Change overview: 1 change and 3 Find matches");
        let rect = strip.rect();
        // The ticks are drawn in the text colour inside the strip, the current one in the
        // accent colour.
        let tokens = Tokens::dark();
        let ticks: Vec<f32> = h
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r)
                    if r.fill == tokens.text
                        && rect.contains(r.rect.center())
                        && r.rect.height() <= 1.5 =>
                {
                    Some(r.rect.center().y)
                }
                _ => None,
            })
            .collect();
        assert_eq!(ticks.len(), 3, "one tick per line: {ticks:?}");
        let fraction = |y: f32| (y - rect.top()) / rect.height();
        for (y, line) in ticks.iter().zip([40.0, 120.0, 260.0]) {
            assert!(
                (fraction(*y) - line / 300.0).abs() < 0.03,
                "tick for line {line} at {}",
                fraction(*y)
            );
        }
    }

    /// Scrolling by hand past the current change makes the change in view current without
    /// moving the view; Next goes on from there.
    #[test]
    fn the_current_change_follows_a_hand_scroll() {
        let base: Vec<_> = (0..300).map(|i| format!("line {i}")).collect();
        let (_dir, s, pane) = rig_with_base(&[5, 150, 290], base);
        let mut h = harness(s, pane);
        h.run();
        let current = |h: &Harness<Session>| h.state().pane_diff(pane).map(|d| d.state.current);
        assert_eq!(current(&h), Some(0));
        let (_, view) = horizontal(&h);
        h.hover_at(view.center());
        // Wheel down until change 2 (line 150) is in view.
        for _ in 0..200 {
            h.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -40.0),
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
                modifiers: egui::Modifiers::NONE,
            });
            h.run();
            if current(&h) != Some(0) {
                break;
            }
        }
        assert_eq!(current(&h), Some(1), "the change scrolled into view");
        let at = offset(&h);
        h.run();
        h.run();
        assert!(
            (offset(&h) - at).abs() < 0.5,
            "no jump: {at} -> {}",
            offset(&h)
        );
        assert!(h.query_by_label_contains("Change 2 of 3").is_some());
        step(&mut h, "content.diff.next");
        assert_eq!(current(&h), Some(2));
        // Next and Previous themselves never count as a hand scroll.
        step(&mut h, "content.diff.prev");
        assert_eq!(current(&h), Some(1));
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
            "content.diff.image",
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
            "content.open",
            &serde_json::json!({"uri": file.to_string()}),
        )
        .expect("open");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| s.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
            .expect("content");
        pump(&mut s, 500);
        // From a Files pane the preview comes first: choose Diff, as the user would.
        s.dispatch(
            "content.diff.toggle",
            &serde_json::json!({"pane": pane, "show": true}),
        )
        .expect("diff");
        pump(&mut s, 100);
        assert!(s.pane_diff(pane).is_some_and(|d| d.active));
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(vec2(800.0, 400.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    crate::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run();
        let sub = fm_vfs::VfsUri::parse(&d.join("sub").to_string_lossy()).expect("uri");
        harness
            .state_mut()
            .dispatch("content.open", &serde_json::json!({"uri": sub.to_string()}))
            .expect("open folder");
        for _ in 0..30 {
            harness.state_mut().poll();
            harness.run();
            std::thread::sleep(Duration::from_millis(10));
        }
        let s = harness.state();
        assert!(s.pane_diff(pane).is_none());
        assert!(
            s.content_slot(pane)
                .is_some_and(|sl| matches!(sl.body(), fm_engine::content_cmds::Body::Static(_))),
            "folder preview stuck"
        );
    }
}
