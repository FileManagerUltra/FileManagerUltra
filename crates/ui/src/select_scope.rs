//! Keeps a text selection inside the area it started in.
//!
//! egui lets one label selection run on into every selectable label of the window layer, so
//! dragging a preview selection past its top also selected the location bars and the pane
//! headers. Each area (a pane's header, a pane's body) calls [`limit`] with its rect: when
//! the selection's press landed elsewhere, its labels stop being selectable for that area.
//! Code that runs egui's label selection by hand checks [`selectable`].

use egui::{Id, Pos2, Rect, Ui};

fn key() -> Id {
    Id::NULL.with("fm-select-origin")
}

/// Where the latest primary press landed (kept after the button is released, so a finished
/// selection stays where it was made).
fn origin(ui: &Ui) -> Option<Pos2> {
    let pressed = ui.input(|i| {
        i.pointer
            .button_pressed(egui::PointerButton::Primary)
            .then(|| i.pointer.press_origin())
            .flatten()
    });
    match pressed {
        Some(p) => {
            ui.data_mut(|d| d.insert_temp(key(), p));
            Some(p)
        }
        None => ui.data(|d| d.get_temp::<Pos2>(key())),
    }
}

/// Whether a selection made from a press at `origin` may take in labels of the area `rect`.
fn allows(origin: Option<Pos2>, rect: Rect) -> bool {
    origin.is_none_or(|o| rect.contains(o))
}

/// Makes the labels `ui` adds from here on unselectable unless the latest press landed in
/// `rect`, the area they belong to.
pub fn limit(ui: &mut Ui, rect: Rect) {
    if !allows(origin(ui), rect) {
        ui.style_mut().interaction.selectable_labels = false;
    }
}

/// Whether labels in `ui` may take part in a selection (for code that runs egui's label
/// selection itself instead of adding an `egui::Label`).
pub fn selectable(ui: &Ui) -> bool {
    ui.style().interaction.selectable_labels
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::pos2;

    #[test]
    fn a_selection_stays_in_the_area_its_press_landed_in() {
        let header = Rect::from_min_max(pos2(0.0, 0.0), pos2(400.0, 30.0));
        let body = Rect::from_min_max(pos2(0.0, 30.0), pos2(400.0, 600.0));
        let press = Some(pos2(100.0, 300.0));
        assert!(allows(press, body));
        assert!(!allows(press, header));
        // Before any press, nothing is limited.
        assert!(allows(None, header));
    }
}
