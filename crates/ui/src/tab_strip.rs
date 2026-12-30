//! A row of underlined text tabs for one selection: the Properties pages and the Content
//! pane's Preview and Information.

use egui::{Response, Sense, Stroke, StrokeKind, Ui, vec2};

use crate::theme::{MIN_TARGET, Tokens};

/// One tab.
pub(crate) struct TabItem<'a, T> {
    pub value: T,
    pub label: &'a str,
    /// Something here waits for an answer, in words ("changes not applied"): shows a dot.
    pub note: Option<&'a str>,
}

impl<'a, T> TabItem<'a, T> {
    pub fn new(value: T, label: &'a str) -> Self {
        Self {
            value,
            label,
            note: None,
        }
    }
}

/// Draw the tabs; returns the one the user picked, if it is not the current one. Tabs that do
/// not fit go to a next line.
pub(crate) fn show<T: Copy + PartialEq>(
    ui: &mut Ui,
    tokens: &Tokens,
    current: T,
    tabs: &[TabItem<'_, T>],
) -> Option<T> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(4.0, 2.0);
        for item in tabs {
            let on = item.value == current;
            if tab(ui, tokens, item.label, item.note, on).clicked() && !on {
                picked = Some(item.value);
            }
        }
    });
    picked
}

fn tab(ui: &mut Ui, tokens: &Tokens, label: &str, note: Option<&str>, on: bool) -> Response {
    let color = if on { tokens.text } else { tokens.text_muted };
    let galley = ui.painter().layout_no_wrap(
        label.to_owned(),
        egui::FontId::proportional(tokens.font_size + 1.0),
        color,
    );
    let dot = if note.is_some() {
        tokens.font_size * 0.8
    } else {
        0.0
    };
    let pad = tokens.padding * 2.0;
    let height = (galley.size().y + tokens.padding * 1.5).max(MIN_TARGET);
    let size = vec2(
        (galley.size().x + pad * 2.0 + dot).max(MIN_TARGET),
        height + 3.0,
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    crate::find_bar::note_button(ui, &response);
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        if response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        }
        let at = egui::pos2(rect.left() + pad, rect.center().y - galley.size().y / 2.0);
        let end = at.x + galley.size().x;
        painter.galley(at, galley, color);
        if note.is_some() {
            painter.circle_filled(
                egui::pos2(end + dot * 0.75, rect.center().y),
                tokens.font_size * 0.2,
                tokens.warning,
            );
        }
        if on {
            let line = rect.with_min_y(rect.bottom() - 3.0);
            painter.rect_filled(line, 0.0, tokens.accent);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                Stroke::new(2.0, tokens.accent_text),
                StrokeKind::Inside,
            );
        }
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Tab, true, label));
    ui.ctx().accesskit_node_builder(response.id, |node| {
        node.set_selected(on);
        if let Some(note) = note {
            node.set_description(note);
        }
    });
    match note {
        Some(note) => response.on_hover_text(note),
        None => response,
    }
}

/// A small borderless icon button beside a text; `name` says what it does.
pub(crate) fn quiet_icon(
    ui: &mut Ui,
    tokens: &Tokens,
    glyph: crate::kit::Glyph,
    name: &str,
) -> Response {
    let side = MIN_TARGET.max(tokens.font_size * 1.7);
    let (rect, response) = ui.allocate_exact_size(vec2(side, side), Sense::click());
    crate::find_bar::note_button(ui, &response);
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
    }
    let color = if response.hovered() || response.has_focus() {
        tokens.text
    } else {
        tokens.text_muted
    };
    crate::kit::paint(painter, glyph, rect.center(), tokens.font_size * 1.1, color);
    if response.has_focus() {
        painter.rect_stroke(
            rect,
            tokens.corner_radius,
            Stroke::new(2.0, tokens.accent_text),
            StrokeKind::Inside,
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    response.on_hover_text(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::{NodeT, Queryable};

    #[test]
    fn a_tab_is_picked_by_mouse_and_by_keyboard_and_says_whether_it_is_on() {
        let tokens = Tokens::dark();
        let mut h = egui_kittest::Harness::new_ui_state(
            |ui, current: &mut usize| {
                let tabs = [
                    TabItem::new(0, "General"),
                    TabItem::new(1, "Storage"),
                    TabItem {
                        note: Some("Changes not applied"),
                        ..TabItem::new(2, "Permissions")
                    },
                ];
                if let Some(picked) = show(ui, &tokens, *current, &tabs) {
                    *current = picked;
                }
            },
            0usize,
        );
        h.get_by_label("Storage").click();
        h.run();
        assert_eq!(*h.state(), 1);
        let on = |h: &egui_kittest::Harness<'_, usize>, label: &str| {
            let node = h.get_by_label(label);
            assert_eq!(node.accesskit_node().role(), egui::accesskit::Role::Tab);
            assert!(node.rect().height() >= MIN_TARGET);
            node.accesskit_node().is_selected()
        };
        assert_eq!(on(&h, "Storage"), Some(true));
        assert_eq!(on(&h, "General"), Some(false));
        h.get_by_label("Permissions").focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(*h.state(), 2);
    }
}
