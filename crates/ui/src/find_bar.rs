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
    /// The current match with the word around it, said before the count; empty if none.
    pub word: &'a str,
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

/// Whether a button or option of a Find bar, the column chooser or the workspace tabs has the
/// keyboard. Its keys are then the bar's, as
/// they are in the field: Tab moves on, Enter and Space press it, and nothing reaches the pane
/// below or the shell.
pub fn owns_keyboard(ctx: &egui::Context) -> bool {
    let Some(focused) = ctx.memory(|m| m.focused()) else {
        return false;
    };
    // Ids are reused once a bar is gone, so only what was just drawn counts.
    let now = ctx.cumulative_pass_nr();
    ctx.data(|d| d.get_temp::<u64>(button_key(focused)))
        .is_some_and(|drawn| now.saturating_sub(drawn) <= 1)
}

fn button_key(id: Id) -> Id {
    id.with("find-bar-button")
}

pub(crate) fn note_button(ui: &Ui, button: &egui::Response) {
    let now = ui.ctx().cumulative_pass_nr();
    ui.data_mut(|d| d.insert_temp(button_key(button.id), now));
}

/// Around the row of buttons; egui gives a click this close to a button to the button.
const MARGIN: f32 = 5.0;

/// How to step, for screen readers.
const KEYS: &str = "Enter for the next match, Shift+Enter for the previous one";

/// How long (seconds) a status stays the same before screen readers get it.
const SETTLE: f64 = 0.25;

/// What was asked for (query and chips) and the status shown for it.
type Shown = ((String, [bool; 3]), String);

/// Whether `shown` has stayed the same for [`SETTLE`]. Orca drops an announcement that comes
/// within 0.1 s of the app's previous one, so "Searching…" would swallow the count right
/// after it. The text is empty until then, so the same count for another query is said again.
fn settled(ui: &Ui, id: Id, shown: Shown) -> bool {
    let key = id.with("spoken-status");
    let now = ui.input(|i| i.time);
    let since = match ui.data(|d| d.get_temp::<(Shown, f64)>(key)) {
        Some((before, since)) if before == shown => since,
        _ => {
            ui.data_mut(|d| d.insert_temp(key, (shown, now)));
            now
        }
    };
    let left = SETTLE - (now - since);
    if left > 0.0 {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_secs_f64(left));
    }
    left <= 0.0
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
    let held = ui.memory(|m| m.focused());
    egui::Frame::new()
        .fill(tokens.panel)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing = vec2(4.0, 5.0);
            let row_key = spec.id.with("bar-row");
            let row = ui.horizontal(|ui| {
                // Clicking an arrow or a chip leaves (or puts) the keyboard in the field, so that
                // Enter goes on stepping (the terminal would take it, and Enter with it).
                let on_bar = ui
                    .data(|d| d.get_temp::<egui::Rect>(row_key))
                    .is_some_and(|row| ui.rect_contains_pointer(row.expand(MARGIN)));
                let surrender = ui.ctx().options(|o| o.input_options.surrender_focus_on);
                if on_bar {
                    ui.ctx().options_mut(|o| {
                        o.input_options.surrender_focus_on = egui::SurrenderFocusOn::Never;
                    });
                }
                let edit = ui.add(
                    egui::TextEdit::singleline(query)
                        .id(spec.id)
                        .hint_text(spec.name)
                        .desired_width(field_w)
                        .char_limit(spec.max_chars),
                );
                ui.ctx()
                    .options_mut(|o| o.input_options.surrender_focus_on = surrender);
                edit.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::TextInput, true, spec.name)
                });
                // Said once, on entering the field, not after every result.
                let _ = ui.ctx().accesskit_node_builder(edit.id, |node| {
                    node.set_description(KEYS);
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
                let mut chips_on = [false; 3];
                let mut chip_clicked = false;
                for ((label, hint, on), kept) in chips.into_iter().zip(&mut chips_on) {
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
                    note_button(ui, &r);
                    if r.clicked() {
                        *on = !*on;
                        out.changed = true;
                        // From the keyboard it stays on the option.
                        chip_clicked |= r.clicked_by(egui::PointerButton::Primary);
                    }
                    *kept = *on;
                }
                ui.add_space(6.0);
                let mut text = spec.status.text().to_owned();
                if spec.can_step && !spec.word.is_empty() && !query.is_empty() {
                    text = format!("{}, {text}", spec.word);
                }
                let status = ui.label(spec.status);
                let spoken = settled(ui, spec.id, ((query.clone(), chips_on), text.clone()));
                // Screen readers say the match and its place in the count once they settle.
                let _ = ui.ctx().accesskit_node_builder(status.id, |node| {
                    node.set_live(egui::accesskit::Live::Polite);
                    node.set_value(if spoken { text.as_str() } else { "" });
                });
                let previous = icons::button(
                    ui,
                    tokens,
                    Icon::Up,
                    "Previous match (Shift+Enter, Shift+F3)",
                    spec.can_step,
                    None,
                );
                let next = icons::button(
                    ui,
                    tokens,
                    Icon::Down,
                    "Next match (Enter, F3)",
                    spec.can_step,
                    None,
                );
                out.previous |= previous.clicked();
                out.next |= next.clicked();
                let mut to_field = chip_clicked;
                for arrow in [&previous, &next] {
                    note_button(ui, arrow);
                    // An arrow that has nothing to step to any more loses the keyboard.
                    to_field |= arrow.clicked_by(egui::PointerButton::Primary)
                        || (!spec.can_step && held == Some(arrow.id));
                }
                if to_field {
                    edit.request_focus();
                }
                if let Some(on) = spec.replace {
                    let replace = ui
                        .add(
                            egui::Button::selectable(on, "Replace")
                                .min_size(vec2(0.0, icons::BUTTON.y * tokens.zoom)),
                        )
                        .on_hover_text("Show the replace field");
                    note_button(ui, &replace);
                    out.toggle_replace = replace.clicked();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close = icons::button(ui, tokens, Icon::Close, "Close (Esc)", true, None);
                    note_button(ui, &close);
                    out.close |= close.clicked();
                });
            });
            ui.data_mut(|d| d.insert_temp(row_key, row.response.rect));
            below(ui);
        });
    ui.painter().hline(
        ui.max_rect().x_range(),
        ui.cursor().top(),
        Stroke::new(tokens.border_width.max(1.0), tokens.border),
    );
    out
}
