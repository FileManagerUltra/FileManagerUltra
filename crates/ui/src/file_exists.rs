//! The question about a file that exists already in the destination (capability
//! `conflict-resolution`), also when it changed while its job waited for the answer.

use egui::{Color32, Context, FontId, Id, RichText, Ui};
use fm_engine::{ConflictSide, Session};
use serde_json::json;

use crate::dialog_style as style;
use crate::filetype;
use crate::kit::{self, Glyph};
use crate::theme::{Tokens, blend};

pub(crate) fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(job) = s.fileops.conflict_to_show() else {
        return;
    };
    let Some(conflict) = job.conflict.clone() else {
        return;
    };
    let window = Id::NULL.with("fm-conflict-dialog");
    let Some(order) = crate::dialogs::question_layer(ctx, s, window) else {
        return;
    };
    let id = job.id;
    // Set aside until the rest was done: then there is a count, and nothing left to stop.
    let position = job.question_position();
    let more = position.is_none_or(|(n, total)| n < total);
    let before = conflict.changed_from.as_deref();
    let title = if before.is_some() {
        "File changed"
    } else {
        "File exists"
    };
    let all_id = Id::NULL.with("fm-conflict-all");
    let mut all = ctx.data_mut(|d| d.get_temp::<bool>(all_id).unwrap_or(false));
    let mut answer = None;
    let mut open = true;
    // Room for the buttons in one row; on a narrower screen they wrap.
    let wanted = tokens.font_size * 48.0;
    let width = wanted.min(ctx.content_rect().width() - 60.0);
    style::window(ctx, tokens, window, title, &mut open)
        .order(order)
        .show(ctx, |ui| {
            style::apply(ui, tokens);
            ui.set_width(width);
            header(ui, tokens, position, before.is_some());
            if before.is_some() {
                changed_notice(ui, tokens);
            }
            sides(ui, tokens, &conflict.incoming, &conflict.existing, before);
            if more {
                ui.checkbox(&mut all, "Apply to all");
            }
            ui.separator();
            answer = buttons(
                ui,
                before.is_some(),
                position.is_some(),
                more,
                width < wanted,
            );
        });
    if !open || style::escape(ctx, window) {
        answer = Some(if position.is_some() {
            Answer::Later
        } else {
            Answer::Choice("cancel")
        });
    }
    // Out of sight, a ticked box could be forgotten.
    all &= answer != Some(Answer::Later);
    ctx.data_mut(|d| d.insert_temp(all_id, all));
    match answer {
        Some(Answer::Choice(choice)) => {
            let params = json!({"job": id, "choice": choice, "apply_to_all": all && more});
            s.dispatch_or_notice("job.resolve_conflict", &params);
        }
        Some(Answer::Later) => {
            s.dispatch_or_notice("job.question.later", &json!({"job": id}));
        }
        None => {}
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Answer {
    Choice(&'static str),
    Later,
}

fn muted(tokens: &Tokens, text: impl Into<String>) -> RichText {
    RichText::new(text)
        .font(FontId::proportional(tokens.font_size - 1.0))
        .color(tokens.text_muted)
}

/// How many files need an answer, and which of them this is.
fn header(ui: &mut Ui, tokens: &Tokens, position: Option<(usize, usize)>, changed: bool) {
    let heading = match (position, changed) {
        (Some((_, 1)), true) => "1 file changed while waiting".to_string(),
        (Some((_, total)), true) => format!("{total} files changed while waiting"),
        (Some((_, total)), false) if total > 1 => format!("{total} files already exist"),
        // A job that asks on the spot does not know how many will follow.
        _ => "This file already exists".to_string(),
    };
    ui.horizontal(|ui| {
        let heading = RichText::new(heading)
            .font(FontId::proportional(tokens.font_size + 6.0))
            .color(tokens.text)
            .strong();
        ui.label(heading);
        if let Some((n, total)) = position.filter(|(_, total)| *total > 1) {
            boxed(tokens, tokens.accent, 0.10)
                .inner_margin(egui::Margin::symmetric(10, 3))
                .show(ui, |ui| {
                    let text = format!("{n} of {total}");
                    ui.label(RichText::new(text).color(tokens.accent_text));
                });
        }
    });
}

/// Why the user is asked a second time.
fn changed_notice(ui: &mut Ui, tokens: &Tokens) {
    boxed(tokens, tokens.warning, 0.10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let size = tokens.font_size * 1.5;
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
            kit::paint(
                ui.painter(),
                Glyph::Warning,
                rect.center(),
                size,
                tokens.warning,
            );
            let text = "You or another program changed this file while the job waited, so it was \
                        not overwritten.";
            ui.add(egui::Label::new(RichText::new(text).color(tokens.text)).wrap());
        });
    });
}

fn boxed(tokens: &Tokens, color: Color32, tint: f32) -> egui::Frame {
    egui::Frame::new()
        .fill(blend(tokens.panel, color, tint))
        .stroke(egui::Stroke::new(
            tokens.border_width.max(1.0),
            blend(tokens.border, color, 0.45),
        ))
        .corner_radius(tokens.corner_radius)
        .inner_margin(egui::Margin::symmetric(14, 10))
}

/// Both files side by side, with an arrow from the incoming one to the one it would replace.
fn sides(
    ui: &mut Ui,
    tokens: &Tokens,
    incoming: &ConflictSide,
    existing: &ConflictSide,
    before: Option<&ConflictSide>,
) {
    let arrow = tokens.font_size * 1.4;
    let folder = |file: &ConflictSide| {
        let parent = file.uri.parent();
        parent.map_or_else(String::new, |p| fm_engine::item_cmds::display_path(&p))
    };
    // Something being saved comes from no folder.
    let from = if incoming.uri == existing.uri {
        "Being saved now".to_string()
    } else {
        folder(incoming)
    };
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 12.0;
        let card = (ui.available_width() - arrow - 24.0) / 2.0;
        let newer = |a: &ConflictSide, b: &ConflictSide| {
            matches!((a.modified, b.modified), (Some(a), Some(b)) if a > b)
        };
        let first = side(ui, tokens, card, Card { caption: "Incoming", file: incoming, folder: from, newer: newer(incoming, existing) }, |ui| {
            // As tall as its neighbour.
            if before.is_some() {
                ui.allocate_space(egui::vec2(0.0, detail_height(ui, tokens)));
            }
        });
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(arrow, first.height()), egui::Sense::hover());
        kit::paint(ui.painter(), Glyph::Forward, rect.center(), arrow, tokens.accent);
        side(ui, tokens, card, Card { caption: "In the destination", file: existing, folder: folder(existing), newer: newer(existing, incoming) }, |ui| {
            if let Some(before) = before {
                // Times are shown to the minute: two equal lines would deny the change.
                let text = if facts(before) == facts(existing) {
                    "Saved again within the same minute".to_string()
                } else {
                    let (size, when) = facts(before);
                    format!("Was {size}, {when}")
                };
                let text = RichText::new(text)
                    .font(FontId::proportional(tokens.font_size - 1.0))
                    .color(tokens.warning);
                ui.add(egui::Label::new(text).truncate());
            }
        });
    });
}

fn detail_height(ui: &Ui, tokens: &Tokens) -> f32 {
    let font = FontId::proportional(tokens.font_size - 1.0);
    ui.ctx().fonts_mut(|f| f.row_height(&font))
}

fn facts(side: &ConflictSide) -> (String, String) {
    let size = side.size.map(crate::listing::human_size);
    let when = side.modified.map(crate::listing::format_mtime);
    (
        size.unwrap_or_else(|| "Unknown size".to_string()),
        when.unwrap_or_else(|| "unknown date".to_string()),
    )
}

fn name_and_folder(ui: &mut Ui, tokens: &Tokens, file: &ConflictSide, folder: String) {
    let name = file.uri.file_name().unwrap_or("item");
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let size = tokens.font_size * 1.4;
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), egui::Sense::hover());
        let kind = filetype::kind_of_name(name);
        let color = tokens.kind.of(kind);
        filetype::paint(ui.painter(), kind, rect.center(), size, color);
        let name = RichText::new(name).color(tokens.text).strong();
        ui.add(egui::Label::new(name).truncate());
    });
    let font = FontId::proportional(tokens.font_size - 1.0);
    let room = ui.available_width();
    let short = keep_end(&folder, |text| {
        let galley = ui
            .painter()
            .layout_no_wrap(text.to_string(), font.clone(), tokens.text_muted);
        galley.size().x <= room
    });
    let label = ui.add(egui::Label::new(muted(tokens, short.as_str())).truncate());
    if short != folder {
        label.on_hover_text(folder);
    }
}

/// `path` without its first folders if it does not fit: the last ones tell two apart.
fn keep_end(path: &str, fits: impl Fn(&str) -> bool) -> String {
    if fits(path) {
        return path.to_string();
    }
    let mut rest = path;
    while let Some((_, tail)) = rest.split_once(['/', '\\']) {
        rest = tail;
        let short = format!("…/{rest}");
        if !rest.is_empty() && fits(&short) {
            return short;
        }
    }
    // Even the last folder is too long: its end is cut off.
    format!("…/{rest}")
}

/// What one of the two cards says.
struct Card<'a> {
    caption: &'a str,
    file: &'a ConflictSide,
    folder: String,
    newer: bool,
}

/// One file: its name and folder, its size and its date.
fn side(
    ui: &mut Ui,
    tokens: &Tokens,
    width: f32,
    card: Card<'_>,
    more: impl FnOnce(&mut Ui),
) -> egui::Rect {
    let Card {
        caption,
        file,
        folder,
        newer,
    } = card;
    let (size, when) = facts(file);
    let frame = boxed(tokens, tokens.text, 0.04);
    let inner = width - frame.total_margin().sum().x;
    let shown = frame.show(ui, |ui| {
        ui.vertical(|ui| {
            ui.set_width(inner);
            ui.spacing_mut().item_spacing.y = 6.0;
            egui::Sides::new().height(detail_height(ui, tokens)).show(
                ui,
                |ui| ui.label(muted(tokens, caption)),
                |ui| {
                    if newer {
                        let tag = RichText::new("Newer")
                            .font(FontId::proportional(tokens.font_size - 1.0))
                            .color(tokens.accent_text);
                        ui.label(tag);
                    }
                },
            );
            name_and_folder(ui, tokens, file, folder);
            let size = RichText::new(size)
                .font(FontId::proportional(tokens.font_size + 3.0))
                .color(tokens.text)
                .strong();
            ui.label(size);
            ui.label(RichText::new(when).color(tokens.text));
            more(ui);
        });
    });
    shown.response.rect
}

/// The choices, with Later apart at the right end: it decides nothing.
fn buttons(ui: &mut Ui, changed: bool, at_end: bool, more: bool, wrap: bool) -> Option<Answer> {
    let mut answer = None;
    let choices = |ui: &mut Ui, answer: &mut Option<Answer>| {
        let overwrite = if changed {
            let tip = "Replace the changed file with the incoming one; the changes made to it \
                       are lost";
            kit::danger(ui, true, Glyph::Restore, "Overwrite anyway", tip)
        } else {
            let tip = "Replace the existing file with the incoming one";
            kit::button(ui, Glyph::Restore, "Overwrite", tip)
        };
        if overwrite.clicked() {
            *answer = Some(Answer::Choice("overwrite"));
        }
        let tip = "Keep both files; the incoming one gets a new name";
        if kit::button(ui, Glyph::Copy, "Keep both", tip).clicked() {
            *answer = Some(Answer::Choice("keep_both"));
        }
        let tip = "Leave the existing file and skip the incoming one";
        if kit::button(ui, Glyph::Forward, "Skip", tip).clicked() {
            *answer = Some(Answer::Choice("skip"));
        }
        // For the last file that is what Skip does.
        let cancel = if !at_end {
            Some(("Cancel", "Stop the whole operation (Esc)"))
        } else if more {
            Some((
                "Leave the rest",
                "Leave this file and the ones after it as they are; everything else is done",
            ))
        } else {
            None
        };
        if let Some((label, tip)) = cancel
            && kit::button(ui, Glyph::Cross, label, tip).clicked()
        {
            *answer = Some(Answer::Choice("cancel"));
        }
    };
    let later = |ui: &mut Ui| {
        let tip = "Close this question and keep working. Your answers so far are kept and \
                   nothing is overwritten. Click \"Waiting for your answer\" in the status bar \
                   or in Activity to come back to it (Esc)";
        at_end && kit::button(ui, Glyph::Down, "Later", tip).clicked()
    };
    let mut put_off = false;
    if wrap {
        ui.horizontal_wrapped(|ui| {
            choices(ui, &mut answer);
            put_off = later(ui);
        });
    } else {
        ui.horizontal(|ui| {
            choices(ui, &mut answer);
            let right = egui::Layout::right_to_left(egui::Align::Center);
            ui.with_layout(right, |ui| put_off = later(ui));
        });
    }
    if put_off {
        answer = Some(Answer::Later);
    }
    answer
}

#[cfg(test)]
mod tests {
    use super::keep_end;

    #[test]
    fn a_long_folder_keeps_its_end() {
        let fits = |max: usize| move |s: &str| s.chars().count() <= max;
        let path = "/home/me/code/tests/text (2)";
        assert_eq!(keep_end(path, fits(40)), path);
        assert_eq!(keep_end(path, fits(20)), "…/tests/text (2)");
        assert_eq!(keep_end(path, fits(3)), "…/text (2)");
        assert_eq!(keep_end("C:\\Users\\me", fits(5)), "…/me");
        assert_eq!(keep_end("", fits(0)), "");
    }
}
