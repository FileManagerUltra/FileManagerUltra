//! Picture comparison inside the diff view: two pictures (or rendered SVGs) side by side, one
//! over the other with a draggable divider, or as a map of the changed pixels. The engine
//! decodes and diffs; this only draws.

use std::sync::Arc;

use egui::{
    Align2, ColorImage, Id, Rect, RichText, Sense, Stroke, TextureHandle, TextureOptions, Ui, pos2,
    vec2,
};
use fm_engine::diff_image_cmds::{ImagePair, Picture};
use fm_layout::ImageCompare;

use crate::checkerboard::Checkerboard;
use crate::kit::{self, Glyph};
use crate::segmented::Segmented;
use crate::theme::Tokens;

/// Largest enlargement of a small picture to fill the pane.
const MAX_ZOOM: f32 = 4.0;

#[derive(Clone)]
struct Textures {
    pair: Arc<ImagePair>,
    left: Option<TextureHandle>,
    right: Option<TextureHandle>,
    difference: Option<TextureHandle>,
}

fn upload(ui: &Ui, name: &str, p: &Picture) -> TextureHandle {
    ui.ctx().load_texture(
        name,
        ColorImage::from_rgba_unmultiplied([p.width as usize, p.height as usize], &p.rgba),
        TextureOptions::NEAREST,
    )
}

pub struct PictureCompare<'a> {
    pair: &'a Arc<ImagePair>,
    mode: ImageCompare,
    id: Id,
    tokens: &'a Tokens,
}

/// Memory key of the transparency grid toggle, shared by every picture compare.
const CHECKER: &str = "picture-compare-checker";

/// Height of the caption row above each picture.
const HEADER: f32 = 22.0;
/// Space between a picture and the edge of its column.
const GUTTER: f32 = 10.0;

impl<'a> PictureCompare<'a> {
    /// `id` must be unique per Preview pane: it keys the uploaded textures and the divider.
    pub fn new(pair: &'a Arc<ImagePair>, mode: ImageCompare, id: Id, tokens: &'a Tokens) -> Self {
        Self {
            pair,
            mode,
            id,
            tokens,
        }
    }

    /// Draw the pictures in the space left; the mode switch is [`Self::mode_bar`], which sits
    /// in the toolbar.
    pub fn show(self, ui: &mut Ui) {
        let checker: bool = ui
            .data(|d| d.get_temp(Id::NULL.with(CHECKER)))
            .unwrap_or(true);
        let mut textures = self.textures(ui);
        let size = ui.available_size().max(vec2(40.0, 40.0));
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        match self.mode {
            ImageCompare::Side => self.side_by_side(ui, area, &textures, checker),
            ImageCompare::Swipe => self.swipe(ui, area, &textures, checker),
            ImageCompare::Difference => self.difference(ui, area, &mut textures, checker),
        }
    }

    /// The mode switch, the transparency grid toggle and the summary, in one row; returns the
    /// mode the user picked, if any.
    pub fn mode_bar(&self, ui: &mut Ui) -> Option<ImageCompare> {
        let mut picked = None;
        let mut checker: bool = ui
            .data(|d| d.get_temp(Id::NULL.with(CHECKER)))
            .unwrap_or(true);
        ui.horizontal(|ui| {
            picked = Segmented::new(
                self.mode,
                &[
                    (
                        ImageCompare::Side,
                        Glyph::Columns,
                        "Side by side: old and new next to each other",
                    ),
                    (
                        ImageCompare::Swipe,
                        Glyph::Swipe,
                        "Swipe: drag a divider to reveal old or new",
                    ),
                    (
                        ImageCompare::Difference,
                        Glyph::Difference,
                        "Difference: highlight every changed pixel",
                    ),
                ],
            )
            .show(ui);
            ui.separator();
            let tip = "Transparency grid: show a checkerboard behind the pictures";
            if kit::icon_toggle(ui, checker, Glyph::Checker, tip).clicked() {
                checker = !checker;
            }
            ui.add_space(4.0);
            let summary = match (&self.pair.left, &self.pair.right) {
                (None, _) => "Picture added".to_string(),
                (_, None) => "Picture deleted".to_string(),
                _ => match self.pair.changes_if_ready() {
                    None => String::new(),
                    Some(c) if c.changed == 0 => "The pictures are identical".to_string(),
                    Some(c) => format!("{} px differ", c.changed),
                },
            };
            ui.label(RichText::new(summary).color(self.tokens.text_muted));
        });
        ui.data_mut(|d| d.insert_temp(Id::NULL.with(CHECKER), checker));
        picked
    }

    fn textures(&self, ui: &Ui) -> Textures {
        let key = self.id.with("textures");
        let cached = ui
            .data(|d| d.get_temp::<Textures>(key))
            .filter(|t| Arc::ptr_eq(&t.pair, self.pair));
        if let Some(t) = cached {
            return t;
        }
        let t = Textures {
            pair: self.pair.clone(),
            left: self.pair.left.as_ref().map(|p| upload(ui, "diff-left", p)),
            right: self
                .pair
                .right
                .as_ref()
                .map(|p| upload(ui, "diff-right", p)),
            difference: None,
        };
        ui.data_mut(|d| d.insert_temp(key, t.clone()));
        t
    }

    /// A small muted caption at the start (or end) of `row`.
    fn caption(&self, ui: &Ui, row: Rect, text: &str, align: Align2) {
        let anchor = match align {
            Align2::RIGHT_CENTER => row.right_center() - vec2(2.0, 0.0),
            _ => row.left_center() + vec2(2.0, 0.0),
        };
        ui.painter().text(
            anchor,
            align,
            text,
            self.tokens.font(),
            self.tokens.text_muted,
        );
    }

    /// The single subtle frame around a picture, with the checkerboard behind it if wanted.
    fn backdrop(&self, ui: &Ui, rect: Rect, checker: bool) {
        if checker {
            Checkerboard::new(self.tokens).paint(ui, rect);
        } else {
            ui.painter().rect_filled(rect, 0.0, self.tokens.hover_bg);
        }
    }

    fn frame(&self, ui: &Ui, rect: Rect) {
        ui.painter().rect_stroke(
            rect,
            0.0,
            Stroke::new(
                self.tokens.border_width,
                ui.visuals().widgets.noninteractive.bg_stroke.color,
            ),
            egui::StrokeKind::Outside,
        );
    }

    fn side_by_side(&self, ui: &mut Ui, area: Rect, t: &Textures, checker: bool) {
        let canvas = self.pair.canvas;
        let gap = 2.0 * GUTTER;
        let half = ((area.width() - gap) / 2.0).max(1.0);
        let body_h = (area.height() - HEADER - GUTTER).max(1.0);
        let scale = shared_scale(vec2(half, body_h), canvas.0, canvas.1);
        for (i, (texture, picture, name)) in [
            (&t.left, &self.pair.left, "Old"),
            (&t.right, &self.pair.right, "New"),
        ]
        .into_iter()
        .enumerate()
        {
            let column = Rect::from_min_size(
                pos2(area.left() + i as f32 * (half + gap), area.top()),
                vec2(half, area.height()),
            );
            let header = Rect::from_min_size(column.min, vec2(half, HEADER));
            let body = Rect::from_min_size(column.min + vec2(0.0, HEADER), vec2(half, body_h));
            match (texture, picture) {
                (Some(texture), Some(p)) => {
                    self.caption(
                        ui,
                        header,
                        &format!(
                            "{name} · {}×{} px",
                            p.width * self.pair.scale,
                            p.height * self.pair.scale
                        ),
                        Align2::LEFT_CENTER,
                    );
                    let rect = Rect::from_center_size(
                        body.center(),
                        vec2(p.width as f32 * scale, p.height as f32 * scale),
                    );
                    self.backdrop(ui, rect, checker);
                    paint(ui, rect, texture, rect);
                    self.frame(ui, rect);
                }
                _ => {
                    self.caption(ui, header, &format!("{name} · none"), Align2::LEFT_CENTER);
                    ui.painter().text(
                        body.center(),
                        Align2::CENTER_CENTER,
                        "No picture",
                        self.tokens.font(),
                        self.tokens.text_muted,
                    );
                }
            }
        }
        if half > 1.0 {
            let x = area.center().x;
            ui.painter().line_segment(
                [pos2(x, area.top() + 2.0), pos2(x, area.bottom() - 2.0)],
                Stroke::new(1.0, ui.visuals().widgets.noninteractive.bg_stroke.color),
            );
        }
    }

    fn difference(&self, ui: &mut Ui, area: Rect, t: &mut Textures, checker: bool) {
        let canvas = self.pair.canvas;
        let (header, body) = split_header(area);
        if t.difference.is_none() {
            if let Some(changes) = self.pair.changes() {
                t.difference = Some(upload(ui, "diff-changes", &changes.picture));
                ui.data_mut(|d| d.insert_temp(self.id.with("textures"), t.clone()));
            } else {
                self.caption(ui, header, "Comparing pixels…", Align2::LEFT_CENTER);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
                return;
            }
        }
        self.caption(ui, header, "Changed pixels", Align2::LEFT_CENTER);
        let rect = fit(body, canvas.0, canvas.1);
        self.backdrop(ui, rect, checker);
        if let Some(texture) = &t.difference {
            paint(ui, rect, texture, rect);
        }
        self.frame(ui, rect);
    }

    fn swipe(&self, ui: &mut Ui, area: Rect, t: &Textures, checker: bool) {
        let canvas = self.pair.canvas;
        let (header, body) = split_header(area);
        let frame = fit(body, canvas.0, canvas.1);
        let id = self.id.with("swipe");
        let mut at: f32 = ui.data(|d| d.get_temp(id)).unwrap_or(0.5);
        let response = ui.interact(frame, id, Sense::click_and_drag());
        if let Some(pos) = response.interact_pointer_pos()
            && frame.width() > 0.0
        {
            at = ((pos.x - frame.left()) / frame.width()).clamp(0.0, 1.0);
        }
        ui.data_mut(|d| d.insert_temp(id, at));
        let x = frame.left() + frame.width() * at;
        let scale = frame.width() / canvas.0.max(1) as f32;
        self.caption(ui, header, "Old", Align2::LEFT_CENTER);
        self.caption(ui, header, "New", Align2::RIGHT_CENTER);
        self.backdrop(ui, frame, checker);
        for (texture, picture, clip) in [
            (
                &t.left,
                &self.pair.left,
                Rect::from_min_max(frame.min, pos2(x, frame.bottom())),
            ),
            (
                &t.right,
                &self.pair.right,
                Rect::from_min_max(pos2(x, frame.top()), frame.max),
            ),
        ] {
            if let (Some(texture), Some(p)) = (texture, picture) {
                let rect = Rect::from_min_size(
                    frame.min,
                    vec2(p.width as f32 * scale, p.height as f32 * scale),
                );
                paint(ui, rect, texture, clip);
            }
        }
        self.frame(ui, frame);
        let accent = self.tokens.accent;
        let painter = ui.painter();
        painter.line_segment(
            [pos2(x, body.top()), pos2(x, body.bottom())],
            Stroke::new(2.0, accent),
        );
        painter.circle(
            pos2(x, body.center().y),
            7.0,
            accent,
            Stroke::new(1.5, self.tokens.bg),
        );
        response.on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
    }
}

/// Split `area` into a caption row and the picture body below it.
fn split_header(area: Rect) -> (Rect, Rect) {
    let header = Rect::from_min_size(area.min, vec2(area.width(), HEADER));
    let body = Rect::from_min_max(
        pos2(area.left(), area.top() + HEADER),
        pos2(
            area.right(),
            (area.bottom() - GUTTER).max(area.top() + HEADER + 1.0),
        ),
    );
    (header, body)
}

/// The zoom at which a `canvas_w`×`canvas_h` canvas fits `size`, enlarged at most `MAX_ZOOM`
/// times; every picture of a comparison is drawn at it.
fn shared_scale(size: egui::Vec2, canvas_w: u32, canvas_h: u32) -> f32 {
    (size.x / canvas_w.max(1) as f32)
        .min(size.y / canvas_h.max(1) as f32)
        .clamp(0.0, MAX_ZOOM)
}

/// The largest rect with the picture's aspect that fits `area`, centred, enlarged at most
/// `MAX_ZOOM` times.
fn fit(area: Rect, width: u32, height: u32) -> Rect {
    let scale = shared_scale(area.size(), width, height);
    Rect::from_center_size(
        area.center(),
        vec2(width as f32 * scale, height as f32 * scale),
    )
}

fn paint(ui: &Ui, rect: Rect, texture: &TextureHandle, clip: Rect) {
    ui.painter().with_clip_rect(clip).image(
        texture.id(),
        rect,
        Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
        egui::Rgba::WHITE.into(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_share_one_zoom_so_size_differences_stay_visible() {
        let size = vec2(200.0, 100.0);
        let scale = shared_scale(size, 100, 100);
        assert_eq!(scale, 1.0);
        assert_eq!(shared_scale(size, 400, 200), 0.5);
        assert_eq!(50.0 * scale, 50.0);
    }

    #[test]
    fn small_pictures_are_not_enlarged_without_limit() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(1000.0, 1000.0));
        assert_eq!(fit(area, 10, 10).width(), 10.0 * MAX_ZOOM);
    }
}
