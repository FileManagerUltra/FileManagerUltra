//! A small filled pill with an optional painted icon and a word, such as the "Editing" badge
//! in the editor header.

use egui::{Color32, FontId, Response, Role, Sense, Ui, Widget, WidgetInfo, pos2, vec2};

use crate::theme::Tokens;
use crate::tool_icons::{self, Icon};

pub struct Badge<'a> {
    tokens: &'a Tokens,
    text: &'a str,
    icon: Option<Icon>,
    fill: Color32,
    ink: Color32,
}

impl<'a> Badge<'a> {
    /// `fill` is the pill, `ink` the colour of its text and icon.
    pub fn new(tokens: &'a Tokens, text: &'a str, fill: Color32, ink: Color32) -> Self {
        Self {
            tokens,
            text,
            icon: None,
            fill,
            ink,
        }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }
}

impl Widget for Badge<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let Self {
            tokens,
            text,
            icon,
            fill,
            ink,
        } = self;
        let galley = ui.painter().layout_no_wrap(
            text.to_owned(),
            FontId::proportional(tokens.font_size),
            ink,
        );
        let icon_size = tokens.font_size;
        let lead = if icon.is_some() { icon_size + 6.0 } else { 0.0 };
        let size = vec2(
            8.0 + lead + galley.size().x + 10.0,
            (galley.size().y + 6.0).max(icon_size + 6.0),
        );
        let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
        response.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
        let painter = ui.painter();
        painter.rect_filled(rect, rect.height() / 2.0, fill);
        if let Some(icon) = icon {
            let centre = pos2(rect.min.x + 8.0 + icon_size / 2.0, rect.center().y);
            tool_icons::paint(painter, icon, centre, icon_size, ink);
        }
        painter.galley(
            pos2(
                rect.min.x + 8.0 + lead,
                rect.center().y - galley.size().y / 2.0,
            ),
            galley,
            ink,
        );
        response
    }
}
