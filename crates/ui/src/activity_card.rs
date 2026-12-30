//! One look for everything under Jobs (file jobs, syncs, searches, messages, tips, update
//! notices): a row over the full width with a state mark, what it is and how it went on one
//! line, and its progress and buttons at the right end. In a narrow place, such as the pop-up
//! window, the progress and buttons go below. Colours come from theme tokens only.

use egui::{Align, Color32, FontId, Layout, Response, RichText, Ui, vec2};

use crate::progress_meter::ProgressMeter;
use crate::theme::Tokens;

/// How an entry stands; picks its mark. The words always say it too.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Busy,
    /// Keeps two folders in sync; `true` while it compares or copies.
    Syncing(bool),
    Done,
    /// Tips, updates, and searches that ended.
    Info,
    /// Waits for the user.
    Waiting,
    Stopped,
    Error,
}

/// The one line of an entry.
#[derive(Clone, Copy, Debug)]
pub struct Row<'a> {
    pub state: State,
    pub heading: &'a str,
    /// How it goes or went. Below the heading, in full, where it does not fit beside it.
    pub note: &'a str,
    /// The note changes all the time (a path, a count): it is cut off rather than moved.
    pub live: bool,
    pub progress: Option<f32>,
    /// A speed or an age, before the buttons.
    pub meta: &'a str,
    /// Whether there are buttons and lines below to draw.
    pub actions: bool,
    pub body: bool,
}

impl<'a> Row<'a> {
    pub fn new(state: State, heading: &'a str, note: &'a str) -> Self {
        Self {
            state,
            heading,
            note,
            live: false,
            progress: None,
            meta: "",
            actions: false,
            body: false,
        }
    }
}

/// The narrowest row that holds everything on one line, in multiples of the font size.
const WIDE_EMS: f32 = 44.0;
/// Longer lines than this read badly.
const TEXT_EMS: f32 = 64.0;
const BAR_WIDTH: f32 = 160.0;
const GAP: f32 = 8.0;

/// An entry. Clicking its cross, always last in the row, sets `dismissed`.
pub fn row(
    ui: &mut Ui,
    tokens: &Tokens,
    row: &Row<'_>,
    dismissed: Option<&mut bool>,
    actions: impl FnOnce(&mut Ui),
    body: impl FnOnce(&mut Ui),
) {
    let mark = tokens.font_size + 4.0;
    let wide = ui.available_width() >= tokens.font_size * WIDE_EMS;
    let note_color = match row.state {
        State::Error => tokens.error,
        State::Waiting => tokens.warning,
        _ => tokens.text_muted,
    };
    let note = || egui::Label::new(RichText::new(row.note).color(note_color));
    let mut actions = Some(actions);
    let out = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(2, 5))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(GAP, 4.0);
            let height = ui.spacing().interact_size.y.max(crate::theme::MIN_TARGET);
            let line = vec2(ui.available_width(), height);
            let mut beside = row.note.is_empty();
            ui.allocate_ui_with_layout(line, Layout::right_to_left(Align::Center), |ui| {
                if let Some(flag) = dismissed
                    && cross(ui, tokens).clicked()
                {
                    *flag = true;
                }
                if wide
                    && row.actions
                    && let Some(actions) = actions.take()
                {
                    actions(ui);
                }
                if !row.meta.is_empty() {
                    ui.label(RichText::new(row.meta).color(tokens.text_muted));
                }
                if wide && let Some(f) = row.progress {
                    // As wide as "100%", so that the bar does not move while it fills.
                    let widest = text_width(ui, tokens, "100%");
                    ui.allocate_ui_with_layout(
                        vec2(widest, height),
                        Layout::right_to_left(Align::Center),
                        |ui| {
                            ui.set_min_width(widest);
                            ui.label(RichText::new(percent(f)).color(tokens.text));
                        },
                    );
                    ui.add(ProgressMeter::new(f).fill(tokens.accent).width(BAR_WIDTH));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    paint_mark(ui, tokens, row.state, mark);
                    let room = ui.available_width();
                    let fits = !row.note.contains('\n')
                        && text_width(ui, tokens, row.heading)
                            + text_width(ui, tokens, row.note)
                            + GAP * 2.0
                            <= room;
                    beside = beside || fits || (row.live && wide);
                    ui.scope(|ui| {
                        if beside && !fits && !row.note.is_empty() {
                            ui.set_max_width(room * 0.6);
                        }
                        let heading = RichText::new(row.heading).strong().color(tokens.text);
                        ui.add(egui::Label::new(heading).truncate());
                    });
                    if beside && !row.note.is_empty() {
                        ui.add(note().truncate());
                    }
                });
            });
            let actions = actions.filter(|_| row.actions);
            let bar = row.progress.filter(|_| !wide);
            if beside && bar.is_none() && actions.is_none() && !row.body {
                return;
            }
            let indent = egui::Margin {
                left: (mark + GAP) as i8,
                ..Default::default()
            };
            egui::Frame::new().inner_margin(indent).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(tokens.font_size * TEXT_EMS));
                if let Some(f) = bar {
                    ui.add(ProgressMeter::new(f).fill(tokens.accent));
                }
                if !beside {
                    ui.add(if row.live {
                        note().truncate()
                    } else {
                        note().wrap()
                    });
                }
                if row.body {
                    body(ui);
                }
                if let Some(actions) = actions {
                    buttons(ui, actions);
                }
            });
        });
    // A line between the entries, not a box around each.
    let rect = out.response.rect;
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        egui::Stroke::new(tokens.border_width, tokens.border),
    );
}

fn percent(fraction: f32) -> String {
    format!("{:.0}%", fraction.clamp(0.0, 1.0) * 100.0)
}

fn text_width(ui: &Ui, tokens: &Tokens, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), tokens.font(), tokens.text)
        .size()
        .x
}

fn paint_mark(ui: &mut Ui, tokens: &Tokens, state: State, size: f32) {
    use crate::kit::Glyph;
    let (glyph, color) = match state {
        State::Busy => {
            ui.add(crate::spinner::Spinner::new().size(size));
            return;
        }
        State::Syncing(working) => {
            crate::spinner::syncing(ui, size, working, tokens.accent_text);
            return;
        }
        State::Done => (Glyph::Check, tokens.success),
        State::Info => (Glyph::Info, tokens.accent_text),
        State::Waiting => (Glyph::Warning, tokens.warning),
        State::Stopped => (Glyph::Minus, tokens.text_muted),
        State::Error => (Glyph::Warning, tokens.error),
    };
    let (rect, _) = ui.allocate_exact_size(vec2(size, size), egui::Sense::hover());
    crate::kit::paint(ui.painter(), glyph, rect.center(), size, color);
}

/// The quiet cross that removes an entry.
fn cross(ui: &mut Ui, tokens: &Tokens) -> Response {
    let size = vec2(crate::theme::MIN_TARGET, crate::theme::MIN_TARGET);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    let name = "Dismiss this entry";
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let lit = response.hovered() || response.has_focus();
    if response.hovered() {
        ui.painter()
            .rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
    }
    if response.has_focus() {
        ui.painter().rect_stroke(
            rect,
            tokens.corner_radius,
            egui::Stroke::new(2.0, tokens.accent_text),
            egui::StrokeKind::Inside,
        );
    }
    let color = if lit { tokens.text } else { tokens.text_muted };
    crate::kit::paint(
        ui.painter(),
        crate::kit::Glyph::Cross,
        rect.center(),
        tokens.font_size,
        color,
    );
    response.on_hover_text(name)
}

/// An entry that is mostly text: `heading`, then `body` below it.
pub fn card(ui: &mut Ui, tokens: &Tokens, heading: &str, body: impl FnOnce(&mut Ui)) {
    let entry = Row {
        body: true,
        ..Row::new(State::Info, heading, "")
    };
    row(ui, tokens, &entry, None, |_| {}, body);
}

/// The main text of a card.
pub fn text(ui: &mut Ui, tokens: &Tokens, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).color(tokens.text)).wrap());
}

/// Secondary lines (details, progress text, per-item errors).
pub fn detail(ui: &mut Ui, tokens: &Tokens, text: &str, color: Option<Color32>) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(FontId::proportional(tokens.font_size - 1.0))
                .color(color.unwrap_or(tokens.text_muted)),
        )
        .wrap(),
    );
}

/// The card's main action: filled with the accent colour.
pub fn primary(ui: &mut Ui, tokens: &Tokens, label: &str, enabled: bool) -> Response {
    // Text that stays readable on whatever accent is set (the light theme's light blue
    // needs dark text). Set on the text itself, as strong text ignores overrides.
    let ink = tokens.ink_on(tokens.accent);
    ui.add_enabled(
        enabled,
        egui::Button::new(RichText::new(label).strong().color(ink)).fill(tokens.accent),
    )
}

/// Other actions: a plain button.
pub fn secondary(ui: &mut Ui, label: &str) -> Response {
    ui.button(label)
}

/// Dismissing the card: quiet text after its buttons.
pub fn quiet(ui: &mut Ui, tokens: &Tokens, label: &str) -> Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .font(FontId::proportional(tokens.font_size - 1.0))
                .color(tokens.text_muted),
        )
        .frame(false),
    )
}

/// A row of buttons.
pub fn buttons(ui: &mut Ui, row: impl FnOnce(&mut Ui)) {
    ui.add_space(2.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        row(ui);
    });
}
