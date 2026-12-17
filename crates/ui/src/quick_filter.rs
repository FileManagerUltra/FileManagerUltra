//! The quick-filter bar shared by the Files listing and the Git pane: a labelled field, the
//! number of rows shown and a clear button. The caller owns the state and dispatches the
//! `view.filter` / `view.filter.clear` commands from what the bar reports.

use egui::{Key, Ui};

use crate::theme::Tokens;

/// What the user did in the bar this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// The text was edited.
    pub changed: bool,
    /// Esc in the field or the clear button: close the bar.
    pub clear: bool,
    /// Enter or Down: back to the rows, the filter kept.
    pub back: bool,
}

/// The printable text typed this frame (control characters dropped).
pub fn typed(ui: &Ui) -> String {
    ui.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Text(text) => Some(text.as_str()),
                _ => None,
            })
            .collect::<String>()
            .chars()
            .filter(|c| !c.is_control())
            .collect()
    })
}

/// How a bar describes itself.
pub struct Labels<'a> {
    /// Placeholder text in the empty field.
    pub hint: &'a str,
    /// Tooltip and accessible description of the field.
    pub tip: &'a str,
}

/// Draw the bar with `text`. `focus` puts the cursor in the field at the end of the text
/// (typing into the rows opened the bar). `shown` is the number of rows left, announced to
/// screen readers as it changes.
pub fn bar(
    ui: &mut Ui,
    tokens: &Tokens,
    id: egui::Id,
    text: &mut String,
    focus: bool,
    shown: Option<usize>,
    labels: &Labels<'_>,
) -> Outcome {
    let mut out = Outcome::default();
    ui.horizontal(|ui| {
        let caption = ui.label(tokens.muted("Filter"));
        let edit = egui::TextEdit::singleline(text)
            .id(id)
            .hint_text(labels.hint)
            .desired_width((ui.available_width() - 120.0).max(80.0));
        let response = ui
            .add(edit)
            .labelled_by(caption.id)
            .on_hover_text(labels.tip);
        if focus {
            response.request_focus();
            // Typing into the rows opened the filter: keep typing after that text.
            let mut state =
                egui::text_edit::TextEditState::load(ui.ctx(), response.id).unwrap_or_default();
            let end = egui::text::CCursor::new(text.chars().count());
            state
                .cursor
                .set_char_range(Some(egui::text::CCursorRange::one(end)));
            state.store(ui.ctx(), response.id);
        }
        out.changed = response.changed();
        let (esc, enter, down) = ui.input(|i| {
            (
                i.key_pressed(Key::Escape),
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::ArrowDown),
            )
        });
        if (response.has_focus() || response.lost_focus()) && esc {
            out.clear = true;
        } else if (response.lost_focus() && enter) || (response.has_focus() && down) {
            out.back = true;
            response.surrender_focus();
        }
        if let Some(n) = shown {
            let count = ui.label(tokens.muted(format!("{n} shown")));
            // A polite live region: screen readers say the new count while the user types.
            let _ = ui.ctx().accesskit_node_builder(count.id, |node| {
                node.set_live(egui::accesskit::Live::Polite);
            });
        }
        if crate::kit::icon_only(ui, true, crate::kit::Glyph::Cross, "Clear the filter (Esc)")
            .clicked()
        {
            out.clear = true;
        }
    });
    out
}
