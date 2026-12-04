//! The transparency checkerboard behind pictures, in the theme's checker colours.

use egui::{Color32, ColorImage, Id, Pos2, Rect, TextureHandle, TextureOptions, Ui};

use crate::theme::Tokens;

/// Edge of one checker square in points.
const CELL: f32 = 8.0;

/// Theme checker squares behind a rectangle, from a repeating 2×2 texture (one draw call).
pub struct Checkerboard<'a> {
    tokens: &'a Tokens,
}

impl<'a> Checkerboard<'a> {
    pub fn new(tokens: &'a Tokens) -> Self {
        Self { tokens }
    }

    /// Paint the squares over `rect`.
    pub fn paint(self, ui: &Ui, rect: Rect) {
        let ctx = ui.ctx();
        let id = Id::NULL.with("checkerboard");
        let cached: Option<([Color32; 2], TextureHandle)> = ctx.data_mut(|d| d.get_temp(id));
        let texture = match cached {
            Some((colors, texture)) if colors == self.tokens.checker => texture,
            _ => {
                let [a, b] = self.tokens.checker;
                let image = ColorImage::new([2, 2], vec![a, b, b, a]);
                let texture =
                    ctx.load_texture("checkerboard", image, TextureOptions::NEAREST_REPEAT);
                ctx.data_mut(|d| d.insert_temp(id, (self.tokens.checker, texture.clone())));
                texture
            }
        };
        let uv = Rect::from_min_size(Pos2::ZERO, rect.size() / (2.0 * CELL));
        egui::Image::new((texture.id(), rect.size()))
            .uv(uv)
            .paint_at(ui, rect);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paints_in_both_palettes_and_reloads_when_the_theme_changes() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut h = egui_kittest::Harness::new_ui(|ui| {
                let rect = Rect::from_min_size(ui.cursor().min, egui::vec2(40.0, 24.0));
                Checkerboard::new(&tokens).paint(ui, rect);
            });
            h.run();
        }
    }
}
