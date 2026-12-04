//! A row of icon buttons of which exactly one is on, such as the picture compare modes.

use egui::Ui;

use crate::kit::{self, Glyph};

pub struct Segmented<'a, T> {
    current: T,
    options: &'a [(T, Glyph, &'a str)],
}

impl<'a, T: Copy + PartialEq> Segmented<'a, T> {
    /// `options` lists each value with its icon and the tooltip (also its accessible name).
    pub fn new(current: T, options: &'a [(T, Glyph, &'a str)]) -> Self {
        Self { current, options }
    }

    /// Draw the buttons; returns the value the user clicked, if it is not the current one.
    pub fn show(self, ui: &mut Ui) -> Option<T> {
        let mut picked = None;
        ui.horizontal(|ui| {
            for &(value, glyph, tip) in self.options {
                let on = value == self.current;
                if kit::icon_toggle(ui, on, glyph, tip).clicked() && !on {
                    picked = Some(value);
                }
            }
        });
        picked
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn clicking_another_option_picks_it_and_the_current_one_does_not() {
        let picked = std::cell::Cell::new(None);
        let options = [(1, Glyph::Columns, "One"), (2, Glyph::Swipe, "Two")];
        let mut h = egui_kittest::Harness::new_ui(|ui| {
            if let Some(v) = Segmented::new(1, &options).show(ui) {
                picked.set(Some(v));
            }
        });
        h.get_by_label("One").click();
        h.run();
        assert_eq!(picked.get(), None);
        h.get_by_label("Two").click();
        h.run();
        assert_eq!(picked.get(), Some(2));
    }
}
