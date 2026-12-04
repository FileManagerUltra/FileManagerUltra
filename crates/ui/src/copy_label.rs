//! A label that copies its full text when clicked: long values (a branch name) are shortened to
//! fit, hovering shows the whole value, and a "Copied" balloon appears beside the pointer for a
//! moment after copying.

use std::time::Duration;

use egui::{Area, Frame, Label, Order, Pos2, Response, RichText, Sense, Ui, vec2};

const BALLOON_FOR: f64 = 1.2;

pub struct CopyLabel<'a> {
    text: RichText,
    value: &'a str,
    what: &'a str,
}

impl<'a> CopyLabel<'a> {
    /// `text` is what is drawn, `value` what is copied, `what` names it in the tooltip and menu.
    pub fn new(text: RichText, value: &'a str, what: &'a str) -> Self {
        Self { text, value, what }
    }

    pub fn show(self, ui: &mut Ui) -> Response {
        let Self { text, value, what } = self;
        let response = ui
            .add(Label::new(text).truncate().sense(Sense::click()))
            .on_hover_text(format!("{value}\nClick to copy the {what}"));
        let mut copied = response.clicked();
        response.context_menu(|ui| {
            if ui.button(format!("Copy {what}")).clicked() {
                copied = true;
                ui.close();
            }
        });
        let memo = response.id.with("copied");
        let now = ui.input(|i| i.time);
        if copied {
            ui.ctx().copy_text(value.to_owned());
            let at = ui
                .input(|i| i.pointer.latest_pos())
                .unwrap_or_else(|| response.rect.center());
            ui.data_mut(|d| d.insert_temp(memo, (at, now)));
        }
        if let Some((at, since)) = ui.data(|d| d.get_temp::<(Pos2, f64)>(memo))
            && (0.0..BALLOON_FOR).contains(&(now - since))
        {
            Area::new(response.id.with("balloon"))
                .order(Order::Tooltip)
                .fixed_pos(at + vec2(14.0, 18.0))
                .interactable(false)
                .show(ui.ctx(), |ui| {
                    Frame::popup(ui.style()).show(ui, |ui| ui.label("Copied"));
                });
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(BALLOON_FOR - (now - since)));
        }
        response
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn clicking_copies_the_full_text_and_shows_a_balloon() {
        let mut h = egui_kittest::Harness::new_ui(|ui| {
            ui.set_max_width(60.0);
            CopyLabel::new(
                RichText::new("a-very-long-branch-name"),
                "a-very-long-branch-name",
                "branch name",
            )
            .show(ui);
        });
        assert!(h.query_by_label("Copied").is_none());
        h.get_by_label_contains("a-very-long").click();
        h.step();
        let copied = h
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|c| match c {
                egui::OutputCommand::CopyText(t) => Some(t.clone()),
                _ => None,
            });
        assert_eq!(copied.as_deref(), Some("a-very-long-branch-name"));
        h.run();
        assert!(h.query_by_label("Copied").is_some());
    }
}
