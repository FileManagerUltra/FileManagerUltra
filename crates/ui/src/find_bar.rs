//! The one Find bar of the editor, the Preview, the Diff view and the terminal: a query field, option chips
//! (`Aa`, `W`, `.*`), the match count, previous/next arrows, an optional Replace toggle and a
//! close button at the right, on the panel colour with a rule below. Each caller keeps its own
//! state and commands; this only draws and reports what was asked for.

use egui::{Id, Key, Modifiers, RichText, Stroke, Ui, vec2};

use crate::theme::Tokens;
use crate::tool_icons::{self as icons, Icon};

/// The options a bar offers; `None` leaves the chip out.
pub(crate) struct Options<'a> {
    pub query: &'a mut String,
    pub case: &'a mut bool,
    pub word: Option<&'a mut bool>,
    pub regex: Option<&'a mut bool>,
}

/// What the bar shows besides the options.
pub(crate) struct Spec<'a> {
    /// The query field's id (keyboard focus is checked against it).
    pub id: Id,
    /// Hint in the empty field and its accessible name, e.g. "Find in content".
    pub name: &'a str,
    /// Longest query in characters.
    pub max_chars: usize,
    /// The count ("2 of 6"), "No matches", "Searching…" or an error, already coloured.
    pub status: RichText,
    /// There are matches to step through.
    pub can_step: bool,
    /// Put the keyboard in the field this frame.
    pub focus: bool,
    /// `Some(on)`: show the Replace toggle.
    pub replace: Option<bool>,
    /// Esc in the field closes the bar (where no shortcut elsewhere does already).
    pub escape_closes: bool,
}

/// What the user asked for this frame.
#[derive(Default)]
pub(crate) struct Out {
    /// The query or an option changed.
    pub changed: bool,
    pub next: bool,
    pub previous: bool,
    pub close: bool,
    pub toggle_replace: bool,
}

/// Width of the query field (and of a replace field below it).
pub(crate) fn field_width(ui: &Ui) -> f32 {
    (ui.available_width() * 0.35).clamp(140.0, 280.0)
}

/// The status text for `current` (0-based) of `total` matches.
pub(crate) fn count(tokens: &Tokens, current: Option<usize>, total: usize, more: bool) -> RichText {
    let more = if more { "+" } else { "" };
    match current {
        Some(i) => tokens.muted(format!("{} of {total}{more}", i + 1)),
        None => tokens.muted(format!(
            "{total}{more} {}",
            if total == 1 { "match" } else { "matches" }
        )),
    }
}

/// "No matches", in the warning colour.
pub(crate) fn none(tokens: &Tokens) -> RichText {
    RichText::new("No matches").color(tokens.warning)
}

/// Draw the bar; `below` adds rows under it inside the same panel (the editor's Replace row).
pub(crate) fn show(
    ui: &mut Ui,
    tokens: &Tokens,
    spec: Spec<'_>,
    options: Options<'_>,
    below: impl FnOnce(&mut Ui),
) -> Out {
    let mut out = Out::default();
    let Options {
        query,
        case,
        word,
        regex,
    } = options;
    // Enter / Shift+Enter step while the field has the keyboard; taken before the field sees it.
    if ui.memory(|m| m.has_focus(spec.id)) {
        ui.input_mut(|i| {
            if i.consume_key(Modifiers::SHIFT, Key::Enter) {
                out.previous = true;
            }
            if i.consume_key(Modifiers::NONE, Key::Enter) {
                out.next = true;
            }
            if spec.escape_closes && i.consume_key(Modifiers::NONE, Key::Escape) {
                out.close = true;
            }
        });
    }
    let field_w = field_width(ui);
    egui::Frame::new()
        .fill(tokens.panel)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 5.0);
            ui.horizontal(|ui| {
                let edit = ui.add(
                    egui::TextEdit::singleline(query)
                        .id(spec.id)
                        .hint_text(spec.name)
                        .desired_width(field_w)
                        .char_limit(spec.max_chars),
                );
                edit.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, spec.name)
                });
                if spec.focus {
                    edit.request_focus();
                }
                out.changed |= edit.changed();
                let chips: [(&str, &str, Option<&mut bool>); 3] = [
                    ("Aa", "Match case", Some(case)),
                    ("W", "Whole words", word),
                    (".*", "Regular expression", regex),
                ];
                for (label, hint, on) in chips {
                    let Some(on) = on else {
                        continue;
                    };
                    let chip = egui::Button::selectable(
                        *on,
                        RichText::new(label).font(egui::FontId::monospace(tokens.font_size)),
                    )
                    .min_size(icons::BUTTON * tokens.zoom);
                    let r = ui.add(chip).on_hover_text(hint);
                    r.widget_info(|| {
                        egui::WidgetInfo::selected(egui::Role::Button, true, *on, hint)
                    });
                    if r.clicked() {
                        *on = !*on;
                        out.changed = true;
                    }
                }
                ui.add_space(6.0);
                let status = ui.label(spec.status);
                // Screen readers say the count, and which match is current, as it changes.
                let _ = ui.ctx().accesskit_node_builder(status.id, |node| {
                    node.set_live(egui::accesskit::Live::Polite);
                });
                out.previous |= icons::button(
                    ui,
                    tokens,
                    Icon::Up,
                    "Previous match (Shift+Enter, Shift+F3)",
                    spec.can_step,
                    false,
                )
                .clicked();
                out.next |= icons::button(
                    ui,
                    tokens,
                    Icon::Down,
                    "Next match (Enter, F3)",
                    spec.can_step,
                    false,
                )
                .clicked();
                if let Some(on) = spec.replace
                    && ui
                        .add(
                            egui::Button::selectable(on, "Replace")
                                .min_size(vec2(0.0, icons::BUTTON.y * tokens.zoom)),
                        )
                        .on_hover_text("Show the replace field")
                        .clicked()
                {
                    out.toggle_replace = true;
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if icons::button(ui, tokens, Icon::Close, "Close (Esc)", true, false).clicked()
                    {
                        out.close = true;
                    }
                });
            });
            below(ui);
        });
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(tokens.border_width.max(1.0), tokens.border),
    );
    out
}
