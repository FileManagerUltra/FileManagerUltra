//! A tinted strip with a message and optional action buttons: "this connection is offline",
//! "discard these changes?", the result of the last Git command. The tone colour is passed in
//! from the semantic tokens, so both palettes work.

use egui::{
    Color32, Frame, Label, Margin, Response, RichText, Role, Sense, Stroke, Ui, WidgetInfo,
};

use crate::theme::Tokens;

pub struct NoticeBanner<'a> {
    tokens: &'a Tokens,
    tone: Color32,
    text: &'a str,
    tooltip: Option<String>,
    one_line: bool,
    clickable: bool,
}

impl<'a> NoticeBanner<'a> {
    /// `tone` is the colour of the message and of the tinted frame around it.
    pub fn new(tokens: &'a Tokens, tone: Color32, text: &'a str) -> Self {
        Self {
            tokens,
            tone,
            text,
            tooltip: None,
            one_line: false,
            clickable: false,
        }
    }

    pub fn tooltip(mut self, tooltip: impl Into<String>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    /// Cut the message to a single line instead of wrapping it.
    pub fn one_line(mut self) -> Self {
        self.one_line = true;
        self
    }

    /// Make the whole strip clickable; `Response::clicked` then reports it. Meant for banners
    /// without buttons of their own.
    pub fn clickable(mut self) -> Self {
        self.clickable = true;
        self
    }

    /// Show the strip; `actions` adds buttons after the message.
    pub fn show(self, ui: &mut Ui, actions: impl FnOnce(&mut Ui)) -> Response {
        let Self {
            tokens,
            tone,
            text,
            tooltip,
            one_line,
            clickable,
        } = self;
        let frame = Frame::NONE
            .fill(tone.gamma_multiply(0.18))
            .stroke(Stroke::new(tokens.border_width, tone.gamma_multiply(0.6)))
            .corner_radius(tokens.corner_radius)
            .inner_margin(Margin::symmetric(tokens.padding as i8, 2));
        let shown = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            let body = |ui: &mut Ui| {
                let message = Label::new(RichText::new(text).color(tone).font(tokens.font()));
                let message = if one_line {
                    message.truncate()
                } else {
                    message
                };
                let label = ui.add(message);
                if let Some(tooltip) = &tooltip {
                    label.on_hover_text(tooltip);
                }
                actions(ui);
            };
            if one_line {
                ui.horizontal(body);
            } else {
                ui.horizontal_wrapped(body);
            }
        });
        let response = shown.response;
        if clickable {
            let click = ui.interact(response.rect, response.id.with("click"), Sense::click());
            click.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Hide message"));
            return match &tooltip {
                Some(tooltip) => click.on_hover_text(tooltip),
                None => click,
            };
        }
        response
    }
}
