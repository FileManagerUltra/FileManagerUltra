//! The shared button kit: line glyphs painted with the painter (the bundled fonts have no
//! symbol glyphs) and buttons that pair a glyph with a short label.
//!
//! Every constructor takes a mandatory `tip`, a sentence saying what the button does, so a
//! button without a tooltip does not compile. Colours come from the visuals that
//! `theme::apply_to` installs from the semantic tokens, so both palettes work unchanged.

use egui::{
    Color32, Painter, Pos2, Rect, Response, Role, Sense, Shape, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};

/// The keyboard cursor of a list: an accent outline just inside the row, over whatever fill the
/// row has, so it is never mistaken for the selection. Only the focused pane draws it.
pub(crate) fn cursor_outline(painter: &Painter, rect: Rect, tokens: &crate::theme::Tokens) {
    painter.rect_stroke(
        rect.shrink2(vec2(2.0, 1.0)),
        tokens.corner_radius,
        Stroke::new(tokens.border_width.max(1.5), tokens.accent),
        StrokeKind::Inside,
    );
}

/// What a button shows. Drawn on a 16-unit grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Glyph {
    Check,
    Cross,
    Save,
    Folder,
    Trash,
    Restore,
    Refresh,
    Back,
    Forward,
    Plug,
    Unplug,
    Copy,
    Pencil,
    Up,
    Down,
    Play,
    Plus,
    Minus,
    Reset,
    Download,
    Lock,
    Unlock,
    Pin,
    Unpin,
    Search,
    Warning,
    External,
    Info,
    Sort,
    Eye,
    Shield,
    Key,
    Star,
    Swap,
    Columns,
    Rows,
    LineEnd,
    Regex,
    Swipe,
    Difference,
    Checker,
    /// Show the item in the Files pane.
    Target,
}

/// The visual weight of a button.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    /// Quiet: a frame that fills on hover.
    Neutral,
    /// The one action the dialog is for: filled with the accent.
    Primary,
    /// Destructive: error coloured.
    Danger,
}

/// A button with a glyph and a label. `tip` says what it does.
pub fn button(ui: &mut Ui, glyph: Glyph, label: &str, tip: &str) -> Response {
    styled(ui, glyph, Some(label), tip, Tone::Neutral, true)
}

/// [`button`] that can be disabled (the tooltip stays, explaining the action).
pub fn button_enabled(
    ui: &mut Ui,
    enabled: bool,
    glyph: Glyph,
    label: &str,
    tip: &str,
) -> Response {
    styled(ui, glyph, Some(label), tip, Tone::Neutral, enabled)
}

/// The accent-filled action of a dialog.
pub fn primary(ui: &mut Ui, enabled: bool, glyph: Glyph, label: &str, tip: &str) -> Response {
    styled(ui, glyph, Some(label), tip, Tone::Primary, enabled)
}

/// A destructive action.
pub fn danger(ui: &mut Ui, enabled: bool, glyph: Glyph, label: &str, tip: &str) -> Response {
    styled(ui, glyph, Some(label), tip, Tone::Danger, enabled)
}

/// A square button with only a glyph; `tip` is also its accessible name.
pub fn icon_only(ui: &mut Ui, enabled: bool, glyph: Glyph, tip: &str) -> Response {
    styled(ui, glyph, None, tip, Tone::Neutral, enabled)
}

/// [`icon_only`] with an on/off state: an accent outline, and pressed or not for assistive
/// technology.
pub fn icon_toggle(ui: &mut Ui, on: bool, glyph: Glyph, tip: &str) -> Response {
    let response = icon_outlined(ui, on, glyph, tip);
    let enabled = response.enabled();
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, tip));
    response
}

/// [`icon_only`] with an accent outline when `on`, for a button whose `tip` names its state:
/// it is no toggle to assistive technology.
pub fn icon_outlined(ui: &mut Ui, on: bool, glyph: Glyph, tip: &str) -> Response {
    let response = icon_only(ui, true, glyph, tip);
    if on {
        let accent = ui.visuals().hyperlink_color;
        ui.painter().rect_stroke(
            response.rect,
            ui.visuals().widgets.inactive.corner_radius,
            Stroke::new(1.5, accent),
            StrokeKind::Inside,
        );
    }
    response
}

/// A pin toggle (capability `content-pane`): an upright pin with an accent outline when `on`,
/// a tilted one when not. `name` is what assistive technology reads, with `on` as its
/// pressed state; `tip` is the tooltip, shown also while disabled.
pub fn pin(ui: &mut Ui, enabled: bool, on: bool, name: &str, tip: &str) -> Response {
    let glyph = if on { Glyph::Pin } else { Glyph::Unpin };
    let response = styled(ui, glyph, None, tip, Tone::Neutral, enabled);
    if on {
        let accent = ui.visuals().hyperlink_color;
        let accent = if enabled {
            accent
        } else {
            accent.gamma_multiply(0.5)
        };
        ui.painter().rect_stroke(
            response.rect,
            ui.visuals().widgets.inactive.corner_radius,
            Stroke::new(1.5, accent),
            StrokeKind::Inside,
        );
    }
    response.widget_info(|| WidgetInfo::selected(Role::Button, enabled, on, name));
    response
}

/// Cancel / Close style button: a cross and a word.
pub fn cancel(ui: &mut Ui, label: &str, tip: &str) -> Response {
    button(ui, Glyph::Cross, label, tip)
}

/// Height of a button with a label. A bottom-up layout needs it for a row of them: what is
/// taller than the room a row asks for sticks out below.
pub fn button_height(ui: &Ui) -> f32 {
    let font = egui::TextStyle::Button.resolve(ui.style());
    let text = ui.fonts_mut(|f| f.row_height(&font));
    (text + ui.spacing().button_padding.y * 2.0).max(ui.spacing().interact_size.y)
}

fn styled(
    ui: &mut Ui,
    glyph: Glyph,
    label: Option<&str>,
    tip: &str,
    tone: Tone,
    enabled: bool,
) -> Response {
    let visuals = ui.visuals().clone();
    let pad = ui.spacing().button_padding;
    // From the size of the text, not its line height: that differs between fonts, and the
    // icons beside this one do not follow it.
    let icon = (egui::TextStyle::Body.resolve(ui.style()).size * 1.2).max(12.6);
    let accent = visuals.hyperlink_color;
    let fg = match tone {
        Tone::Primary => visuals.extreme_bg_color,
        Tone::Danger => visuals.error_fg_color,
        Tone::Neutral => visuals.text_color(),
    };
    let fg = if enabled { fg } else { fg.gamma_multiply(0.45) };
    let galley = label.map(|text| {
        ui.painter().layout_no_wrap(
            text.to_owned(),
            egui::TextStyle::Button.resolve(ui.style()),
            fg,
        )
    });
    let min = ui.spacing().interact_size.y;
    let width = match &galley {
        Some(g) => pad.x * 2.0 + icon + 6.0 + g.size().x,
        None => min.max(icon + pad.x * 2.0),
    };
    let height = match &galley {
        Some(g) => (g.size().y + pad.y * 2.0).max(min),
        None => width,
    };
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), sense);
    let name = label.unwrap_or(tip);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, name));
    if ui.is_rect_visible(rect) {
        let state = ui.style().interact(&response);
        let radius = visuals.widgets.inactive.corner_radius;
        let (fill, stroke) = match tone {
            Tone::Primary => (
                if response.hovered() && enabled {
                    accent.gamma_multiply(0.85)
                } else {
                    accent
                },
                Stroke::NONE,
            ),
            Tone::Danger => (
                state.weak_bg_fill,
                Stroke::new(1.0, visuals.error_fg_color.gamma_multiply(0.7)),
            ),
            Tone::Neutral => (state.weak_bg_fill, state.bg_stroke),
        };
        let fill = if enabled {
            fill
        } else {
            fill.gamma_multiply(0.6)
        };
        ui.painter()
            .rect(rect, radius, fill, stroke, StrokeKind::Inside);
        if response.has_focus() {
            ui.painter().rect_stroke(
                rect.expand(1.0),
                radius,
                Stroke::new(1.5, accent),
                StrokeKind::Outside,
            );
        }
        let icon_center = match &galley {
            Some(_) => pos2(rect.left() + pad.x + icon / 2.0, rect.center().y),
            None => rect.center(),
        };
        paint(ui.painter(), glyph, icon_center, icon, fg);
        if let Some(g) = galley {
            let at = pos2(
                rect.left() + pad.x + icon + 6.0,
                rect.center().y - g.size().y / 2.0,
            );
            ui.painter().galley(at, g, fg);
        }
    }
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    always_tip(response, tip)
}

/// Attaches `tip` so it shows whether or not the button can be used.
///
/// A hand-drawn button that is off senses hover only, in a Ui that is still enabled: there
/// egui shows `on_hover_text` and never `on_disabled_hover_text`. Inside a disabled Ui
/// (`add_enabled_ui(false, ..)`) it is the other way round. Every hand-drawn button ends with
/// this so a greyed-out button still says what it does or why it is off.
pub(crate) fn always_tip(response: Response, tip: &str) -> Response {
    response.on_hover_text(tip).on_disabled_hover_text(tip)
}

fn arc(c: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    (0..=16)
        .map(|i| {
            let a = from + (to - from) * i as f32 / 16.0;
            pos2(c.x + r * a.cos(), c.y + r * a.sin())
        })
        .collect()
}

/// Paint `glyph` centred on `c` in a square of side `size`.
pub fn paint(p: &Painter, glyph: Glyph, c: Pos2, size: f32, color: Color32) {
    use std::f32::consts::{PI, TAU};
    let k = size / 16.0;
    let st = Stroke::new(1.5 * k.max(0.75), color);
    let at = |x: f32, y: f32| pos2(c.x + x * k, c.y + y * k);
    let line = |points: &[(f32, f32)]| {
        p.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            st,
        ));
    };
    let closed = |points: &[(f32, f32)]| {
        p.add(Shape::closed_line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            st,
        ));
    };
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| {
        p.rect_stroke(
            Rect::from_min_max(at(x0, y0), at(x1, y1)),
            1.5 * k,
            st,
            StrokeKind::Middle,
        );
    };
    match glyph {
        Glyph::Target => {
            p.circle_stroke(c, 5.5 * k, st);
            for (x, y) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                line(&[(x * 2.5, y * 2.5), (x * 7.5, y * 7.5)]);
            }
        }
        Glyph::Check => line(&[(-6.0, 0.5), (-2.0, 4.5), (6.5, -4.5)]),
        Glyph::Cross => {
            line(&[(-5.0, -5.0), (5.0, 5.0)]);
            line(&[(5.0, -5.0), (-5.0, 5.0)]);
        }
        Glyph::Save => {
            closed(&[
                (-6.5, -6.5),
                (3.5, -6.5),
                (6.5, -3.5),
                (6.5, 6.5),
                (-6.5, 6.5),
            ]);
            line(&[(-3.5, -6.5), (-3.5, -3.0), (2.0, -3.0), (2.0, -6.5)]);
            rect(-3.5, 1.5, 3.5, 6.5);
        }
        Glyph::Folder => {
            closed(&[
                (-7.0, -4.5),
                (-2.5, -4.5),
                (-1.0, -2.5),
                (7.0, -2.5),
                (7.0, 5.5),
                (-7.0, 5.5),
            ]);
        }
        Glyph::Trash => {
            line(&[(-6.5, -4.0), (6.5, -4.0)]);
            line(&[(-2.0, -4.0), (-2.0, -6.5), (2.0, -6.5), (2.0, -4.0)]);
            line(&[(-5.0, -4.0), (-4.2, 6.5), (4.2, 6.5), (5.0, -4.0)]);
            line(&[(-1.5, -1.0), (-1.5, 3.5)]);
            line(&[(1.5, -1.0), (1.5, 3.5)]);
        }
        Glyph::Restore => {
            p.add(Shape::line(
                arc(at(0.5, 0.5), 5.5 * k, -PI * 0.15, -PI * 1.6 + TAU),
                st,
            ));
            line(&[(-6.5, -1.0), (-5.0, -5.5), (-1.0, -3.5)]);
            line(&[(0.5, -2.0), (0.5, 3.0)]);
            line(&[(-1.8, 0.5), (0.5, -2.0), (2.8, 0.5)]);
        }
        Glyph::Reset => {
            // Undo arrow: points left, then curves round and back underneath.
            line(&[(-2.5, -7.5), (-6.5, -3.5), (-2.5, 0.5)]);
            line(&[(-6.5, -3.5), (1.5, -3.5)]);
            p.add(Shape::line(
                arc(at(1.5, 1.0), 4.5 * k, -PI * 0.5, PI * 0.5),
                st,
            ));
            line(&[(1.5, 5.5), (-3.5, 5.5)]);
        }
        Glyph::Refresh => {
            p.add(Shape::line(arc(c, 6.0 * k, -PI * 0.9, PI * 0.45), st));
            line(&[(6.5, -6.5), (6.0, -2.0), (1.5, -3.0)]);
        }
        Glyph::Back => {
            line(&[(6.5, 0.0), (-6.5, 0.0)]);
            line(&[(-2.5, -4.5), (-6.5, 0.0), (-2.5, 4.5)]);
        }
        Glyph::Forward => {
            line(&[(-6.5, 0.0), (6.5, 0.0)]);
            line(&[(2.5, -4.5), (6.5, 0.0), (2.5, 4.5)]);
        }
        Glyph::Plug => {
            line(&[(-3.0, -7.0), (-3.0, -3.0)]);
            line(&[(3.0, -7.0), (3.0, -3.0)]);
            closed(&[
                (-5.5, -3.0),
                (5.5, -3.0),
                (5.5, 1.0),
                (0.0, 5.0),
                (-5.5, 1.0),
            ]);
            line(&[(0.0, 5.0), (0.0, 7.5)]);
        }
        Glyph::Unplug => {
            line(&[(-3.0, -7.0), (-3.0, -3.0)]);
            line(&[(3.0, -7.0), (3.0, -3.0)]);
            closed(&[
                (-5.5, -3.0),
                (5.5, -3.0),
                (5.5, 1.0),
                (0.0, 5.0),
                (-5.5, 1.0),
            ]);
            line(&[(-7.0, 7.0), (7.0, -7.0)]);
        }
        Glyph::Copy => {
            rect(-2.0, -2.0, 6.5, 6.5);
            line(&[
                (-4.5, 3.0),
                (-6.5, 3.0),
                (-6.5, -6.5),
                (2.5, -6.5),
                (2.5, -4.5),
            ]);
        }
        Glyph::Pencil => {
            closed(&[
                (-6.5, 6.5),
                (-5.8, 2.5),
                (3.5, -6.8),
                (6.8, -3.5),
                (-2.5, 5.8),
            ]);
            line(&[(1.0, -4.5), (4.5, -1.0)]);
        }
        Glyph::Up => {
            line(&[(0.0, 6.5), (0.0, -6.5)]);
            line(&[(-4.5, -2.5), (0.0, -6.5), (4.5, -2.5)]);
        }
        Glyph::Down => {
            line(&[(0.0, -6.5), (0.0, 6.5)]);
            line(&[(-4.5, 2.5), (0.0, 6.5), (4.5, 2.5)]);
        }
        Glyph::Play => {
            closed(&[(-4.0, -6.0), (6.0, 0.0), (-4.0, 6.0)]);
        }
        Glyph::Plus => {
            line(&[(-6.0, 0.0), (6.0, 0.0)]);
            line(&[(0.0, -6.0), (0.0, 6.0)]);
        }
        Glyph::Minus => line(&[(-6.0, 0.0), (6.0, 0.0)]),
        Glyph::Download => {
            line(&[(0.0, -7.0), (0.0, 3.5)]);
            line(&[(-4.0, 0.0), (0.0, 4.0), (4.0, 0.0)]);
            line(&[(-6.5, 7.0), (6.5, 7.0)]);
        }
        Glyph::Lock => {
            rect(-5.5, -1.0, 5.5, 6.5);
            p.add(Shape::line(arc(at(0.0, -2.0), 3.5 * k, PI, TAU), st));
            p.circle_filled(at(0.0, 3.0), 1.1 * k, color);
        }
        Glyph::Unlock => {
            // The same body; the shackle lifted, its right leg free of the body.
            rect(-5.5, -1.0, 5.5, 6.5);
            p.add(Shape::line(arc(at(0.0, -4.5), 3.5 * k, PI, TAU), st));
            line(&[(-3.5, -4.5), (-3.5, -1.0)]);
            p.circle_filled(at(0.0, 3.0), 1.1 * k, color);
        }
        Glyph::Pin | Glyph::Unpin => {
            // A push pin: upright when pinned, tilted over when it is not.
            let turn: f32 = if glyph == Glyph::Pin { 0.0 } else { PI / 4.0 };
            let (sin, cos) = turn.sin_cos();
            let rot = |points: &[(f32, f32)]| -> Vec<(f32, f32)> {
                points
                    .iter()
                    .map(|&(x, y)| (x * cos - y * sin, x * sin + y * cos))
                    .collect()
            };
            line(&rot(&[(-4.5, -7.0), (4.5, -7.0)]));
            closed(&rot(&[
                (-2.5, -7.0),
                (-2.5, -2.5),
                (-5.5, 1.0),
                (5.5, 1.0),
                (2.5, -2.5),
                (2.5, -7.0),
            ]));
            line(&rot(&[(0.0, 1.0), (0.0, 7.5)]));
        }
        Glyph::Search => {
            p.circle_stroke(at(-1.5, -1.5), 4.8 * k, st);
            p.line_segment([at(2.0, 2.0), at(6.5, 6.5)], Stroke::new(2.0 * k, color));
        }
        Glyph::Warning => {
            closed(&[(0.0, -6.5), (7.0, 6.0), (-7.0, 6.0)]);
            line(&[(0.0, -2.0), (0.0, 2.0)]);
            p.circle_filled(at(0.0, 4.3), 0.9 * k, color);
        }
        Glyph::External => {
            line(&[
                (1.0, -6.0),
                (-6.0, -6.0),
                (-6.0, 6.0),
                (6.0, 6.0),
                (6.0, -1.0),
            ]);
            line(&[(-1.0, 1.0), (7.0, -7.0)]);
            line(&[(2.0, -7.0), (7.0, -7.0), (7.0, -2.0)]);
        }
        Glyph::Info => {
            p.circle_stroke(c, 6.8 * k, st);
            line(&[(0.0, -0.5), (0.0, 3.5)]);
            p.circle_filled(at(0.0, -3.3), 0.9 * k, color);
        }
        Glyph::Sort => {
            line(&[(-3.5, 6.0), (-3.5, -6.0)]);
            line(&[(-6.0, -3.5), (-3.5, -6.0), (-1.0, -3.5)]);
            line(&[(3.5, -6.0), (3.5, 6.0)]);
            line(&[(1.0, 3.5), (3.5, 6.0), (6.0, 3.5)]);
        }
        Glyph::Eye => {
            let lid = |sign: f32| {
                (0..=10)
                    .map(|i| {
                        let x = -7.5 + 1.5 * i as f32;
                        at(x, sign * 4.8 * (1.0 - (x / 7.5).powi(2)))
                    })
                    .collect::<Vec<_>>()
            };
            p.add(Shape::line(lid(-1.0), st));
            p.add(Shape::line(lid(1.0), st));
            p.circle_filled(c, 2.2 * k, color);
        }
        Glyph::Shield => {
            closed(&[
                (0.0, -7.0),
                (6.0, -4.5),
                (6.0, 1.0),
                (0.0, 7.0),
                (-6.0, 1.0),
                (-6.0, -4.5),
            ]);
            line(&[(-2.5, 0.0), (-0.5, 2.2), (3.0, -2.2)]);
        }
        Glyph::Key => {
            p.circle_stroke(at(-3.5, 0.0), 3.2 * k, st);
            line(&[(-0.5, 0.0), (7.0, 0.0)]);
            line(&[(4.5, 0.0), (4.5, 3.0)]);
            line(&[(7.0, 0.0), (7.0, 3.0)]);
        }
        Glyph::Star => {
            let pts: Vec<(f32, f32)> = (0..10)
                .map(|i| {
                    let a = -PI / 2.0 + i as f32 * PI / 5.0;
                    let r = if i % 2 == 0 { 7.0 } else { 3.0 };
                    (r * a.cos(), r * a.sin())
                })
                .collect();
            closed(&pts);
        }
        Glyph::Swap => {
            line(&[(-6.5, -3.0), (6.5, -3.0)]);
            line(&[(3.0, -6.5), (6.5, -3.0), (3.0, 0.0)]);
            line(&[(6.5, 3.5), (-6.5, 3.5)]);
            line(&[(-3.0, 0.5), (-6.5, 3.5), (-3.0, 6.5)]);
        }
        Glyph::Columns => {
            rect(-7.0, -6.0, 7.0, 6.0);
            line(&[(0.0, -6.0), (0.0, 6.0)]);
        }
        Glyph::Rows => {
            rect(-7.0, -6.0, 7.0, 6.0);
            line(&[(-4.0, -2.5), (4.0, -2.5)]);
            line(&[(-4.0, 2.0), (4.0, 2.0)]);
        }
        Glyph::Swipe => {
            // A picture cut by a vertical divider with arrows pointing both ways.
            rect(-7.0, -6.0, 7.0, 6.0);
            line(&[(0.0, -7.5), (0.0, 7.5)]);
            line(&[(-2.5, -1.5), (-4.5, 0.0), (-2.5, 1.5)]);
            line(&[(2.5, -1.5), (4.5, 0.0), (2.5, 1.5)]);
        }
        Glyph::Difference => {
            // Two overlapping squares, the shared part filled.
            rect(-7.0, -7.0, 2.0, 2.0);
            rect(-2.0, -2.0, 7.0, 7.0);
            p.rect_filled(Rect::from_min_max(at(-2.0, -2.0), at(2.0, 2.0)), 0.0, color);
        }
        Glyph::Checker => {
            // A framed 2×2 checkerboard.
            rect(-7.0, -7.0, 7.0, 7.0);
            p.rect_filled(Rect::from_min_max(at(-7.0, -7.0), at(0.0, 0.0)), 0.0, color);
            p.rect_filled(Rect::from_min_max(at(0.0, 0.0), at(7.0, 7.0)), 0.0, color);
        }
        Glyph::LineEnd => {
            line(&[(6.5, -6.0), (6.5, 1.0), (-5.5, 1.0)]);
            line(&[(-2.5, -2.0), (-6.0, 1.0), (-2.5, 4.0)]);
            line(&[(-6.5, 6.0), (6.5, 6.0)]);
        }
        Glyph::Regex => {
            // A dot and an asterisk: the `.*` of a pattern.
            p.circle_filled(at(-5.0, 4.5), 1.4 * k, color);
            line(&[(2.0, -6.0), (2.0, 2.0)]);
            line(&[(-1.5, -4.0), (5.5, 0.0)]);
            line(&[(-1.5, 0.0), (5.5, -4.0)]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::kittest::Queryable;

    const ALL: [Glyph; 42] = [
        Glyph::Check,
        Glyph::Cross,
        Glyph::Save,
        Glyph::Folder,
        Glyph::Trash,
        Glyph::Restore,
        Glyph::Refresh,
        Glyph::Back,
        Glyph::Forward,
        Glyph::Plug,
        Glyph::Unplug,
        Glyph::Copy,
        Glyph::Pencil,
        Glyph::Up,
        Glyph::Down,
        Glyph::Play,
        Glyph::Plus,
        Glyph::Minus,
        Glyph::Reset,
        Glyph::Download,
        Glyph::Lock,
        Glyph::Unlock,
        Glyph::Pin,
        Glyph::Unpin,
        Glyph::Search,
        Glyph::Warning,
        Glyph::External,
        Glyph::Info,
        Glyph::Sort,
        Glyph::Eye,
        Glyph::Shield,
        Glyph::Key,
        Glyph::Star,
        Glyph::Swap,
        Glyph::Columns,
        Glyph::Rows,
        Glyph::LineEnd,
        Glyph::Regex,
        Glyph::Swipe,
        Glyph::Difference,
        Glyph::Checker,
        Glyph::Target,
    ];

    /// Every glyph paints, in both palettes, enabled and disabled, with and without a label,
    /// and the button keeps its accessible name and clicks.
    #[test]
    fn every_glyph_renders_and_the_button_is_named_and_clickable() {
        for tokens in [crate::theme::Tokens::dark(), crate::theme::Tokens::light()] {
            let clicked = std::cell::Cell::new(0);
            let mut h = egui_kittest::Harness::new_ui(|ui| {
                crate::theme::apply_to(ui.ctx(), &tokens);
                for g in ALL {
                    if button(ui, g, "Do it", "Does the thing").clicked() {
                        clicked.set(clicked.get() + 1);
                    }
                    icon_only(ui, false, g, "Icon tip");
                    primary(ui, true, g, "Go", "Goes");
                    danger(ui, true, g, "Delete", "Deletes");
                }
            });
            h.run();
            let first = h.get_all_by_label("Do it").next();
            assert!(first.is_some());
            if let Some(node) = first {
                node.click();
            }
            h.run();
            assert_eq!(clicked.get(), 1);
        }
    }

    /// A greyed-out button still shows its tooltip: drawn off in an enabled Ui, and drawn
    /// inside a disabled Ui, for both the kit buttons and the pane-bar tool buttons.
    #[test]
    fn disabled_buttons_show_their_tooltip() {
        let tokens = crate::theme::Tokens::dark();
        for (case, tip) in [
            (0, "Kit button that is off"),
            (1, "Kit button in a disabled Ui"),
            (2, "Tool button that is off"),
            (3, "Tool button in a disabled Ui"),
        ] {
            let mut h = egui_kittest::Harness::new_ui(|ui| {
                crate::theme::apply_to(ui.ctx(), &tokens);
                ui.style_mut().interaction.tooltip_delay = 0.0;
                ui.style_mut().interaction.show_tooltips_only_when_still = false;
                match case {
                    0 => {
                        icon_only(ui, false, Glyph::Lock, tip);
                    }
                    1 => {
                        ui.add_enabled_ui(false, |ui| icon_only(ui, true, Glyph::Lock, tip));
                    }
                    2 => {
                        crate::tool_icons::tool_button(
                            ui,
                            &tokens,
                            crate::tool_icons::Icon::Wrap,
                            "Wrap",
                            tip,
                            false,
                            Some(false),
                        );
                    }
                    _ => {
                        ui.add_enabled_ui(false, |ui| {
                            crate::tool_icons::tool_button(
                                ui,
                                &tokens,
                                crate::tool_icons::Icon::Wrap,
                                "Wrap",
                                tip,
                                true,
                                Some(false),
                            )
                        });
                    }
                }
            });
            h.run();
            let name = if case < 2 { tip } else { "Wrap" };
            h.get_by_label(name).hover();
            h.run_steps(5);
            let shown = h.get_all_by_label(tip).count();
            assert!(shown >= (if case < 2 { 2 } else { 1 }), "{tip}: no tooltip");
        }
    }
}
