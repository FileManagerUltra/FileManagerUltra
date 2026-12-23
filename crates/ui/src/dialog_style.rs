//! Shared dialog chrome and typography. See `docs/style-guide.md`.

use egui::{Context, FontFamily, FontId, RichText, Ui, Window};

use crate::theme::Tokens;

/// Center initially, but retain the user's dragged position afterwards, until the app
/// window changes size (another screen, maximize, restore): then the dialog is centered
/// again instead of staying where the old layout put it.
pub fn window<'a>(ctx: &Context, tokens: &Tokens, title: &str, open: &'a mut bool) -> Window<'a> {
    let center = ctx.content_rect().center();
    window_at(
        ctx,
        tokens,
        title,
        open,
        egui::Align2::CENTER_CENTER,
        center,
    )
}

/// [`window`] with its `pivot` point at `home` (instead of its center at the screen's
/// center): it opens there and returns there when the app window changes size.
pub fn window_at<'a>(
    ctx: &Context,
    tokens: &Tokens,
    title: &str,
    open: &'a mut bool,
    pivot: egui::Align2,
    home: egui::Pos2,
) -> Window<'a> {
    let screen = ctx.content_rect();
    let window =
        Window::new(RichText::new(title).font(FontId::proportional(tokens.font_size + 2.0)));
    let window = if screen_changed(ctx, title, screen.size()) {
        window.current_pos(home)
    } else {
        window
    };
    window
        .open(open)
        .collapsible(false)
        .resizable(false)
        .movable(true)
        .pivot(pivot)
        .default_pos(home)
        .frame(crate::dialogs::frame(tokens))
}

/// Whether the app window's size differs from the last frame `title` was shown (kept with
/// the saved window positions, so it also holds across restarts). Records the new size.
fn screen_changed(ctx: &Context, title: &str, size: egui::Vec2) -> bool {
    let key = egui::Id::NULL.with("fm-dialog-screen").with(title);
    let now = (size.x.round(), size.y.round());
    let before = ctx.data_mut(|d| d.get_persisted::<(f32, f32)>(key));
    if before != Some(now) {
        ctx.data_mut(|d| d.insert_persisted(key, now));
    }
    before.is_some_and(|b| b != now)
}

/// Esc closes the dialog (clearing `open`), unless an open drop-down or menu needs the key
/// first. The key is consumed so a dialog underneath is not closed by the same press.
pub fn close_on_escape(ctx: &Context, open: &mut bool) -> bool {
    if !*open || egui::Popup::is_any_open(ctx) {
        return false;
    }
    let pressed = ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape));
    if pressed {
        *open = false;
    }
    pressed
}

/// A dialog that other dialogs (a chooser, say) can open: it lives on the Foreground layer so it
/// is always above the dialog that asked for it, whatever order the windows were used in.
pub fn sign_in_window<'a>(
    ctx: &Context,
    tokens: &Tokens,
    title: &str,
    open: &'a mut bool,
) -> Window<'a> {
    window(ctx, tokens, title, open).order(egui::Order::Foreground)
}

/// Call every frame with whether the dialog `window_id` is showing: when it appears it goes
/// in front of whatever opened it (a chooser that was already on screen keeps its layer).
pub fn raise_on_open(ctx: &Context, window_id: egui::Id, shown: bool) {
    let flag = window_id.with("raise-seen");
    let was = ctx.data(|d| d.get_temp::<bool>(flag)).unwrap_or(false);
    if shown && !was {
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, window_id));
    }
    if shown != was {
        ctx.data_mut(|d| d.insert_temp(flag, shown));
    }
}

/// Apply only to the dialog's UI, never the application's global style.
/// Roomy, large targets and clearly outlined buttons and inputs so every kind of user can
/// see what is clickable.
pub fn apply(ui: &mut Ui, tokens: &Tokens) {
    let lift = |amount: f32| tokens.panel.lerp_to_gamma(tokens.text, amount);
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        font.family = FontFamily::Proportional;
        font.size = tokens.font_size + 1.0;
    }
    style.spacing.interact_size.y = 34.0;
    style.spacing.item_spacing = egui::vec2(14.0, 12.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    let outline = |color| egui::Stroke::new(1.5, color);
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = lift(0.16);
    w.inactive.bg_fill = lift(0.16);
    w.inactive.bg_stroke = outline(lift(0.5));
    w.hovered.weak_bg_fill = lift(0.26);
    w.hovered.bg_fill = lift(0.26);
    w.hovered.bg_stroke = outline(tokens.accent);
    w.active.bg_stroke = outline(tokens.accent);
    if tokens.dark {
        // Inputs: clearly set apart from the panel instead of near-black holes.
        style.visuals.extreme_bg_color = lift(0.07);
    }
}

/// Bound long forms while leaving room for the title and footer actions.
pub fn body<R>(ui: &mut Ui, contents: impl FnOnce(&mut Ui) -> R) {
    let available = ui.ctx().content_rect().size();
    egui::ScrollArea::vertical()
        .max_height((available.y - 160.0).max(80.0))
        .show(ui, contents);
}

pub fn hint(ui: &mut Ui, tokens: &Tokens, text: impl Into<String>) {
    ui.label(
        RichText::new(text)
            .font(FontId::proportional(tokens.font_size - 1.0))
            .color(tokens.text_muted),
    );
}

/// [`section_heading`] with a small icon button at the end of its rule, like the plus of
/// the Bookmarks section. Returns the button's response.
pub(crate) fn section_heading_button(
    ui: &mut Ui,
    tokens: &Tokens,
    title: &str,
    icon: crate::tool_icons::Icon,
    name: &str,
    tip: &str,
) -> egui::Response {
    let side = tokens.font_size + 6.0;
    let response = ui
        .horizontal(|ui| {
            ui.label(RichText::new(title).strong().color(tokens.text));
            let rule = (ui.available_width() - side - ui.spacing().item_spacing.x).max(0.0);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(rule, 1.0), egui::Sense::hover());
            ui.painter().line_segment(
                [rect.left_center(), rect.right_center()],
                egui::Stroke::new(tokens.border_width, tokens.border),
            );
            let (rect, response) =
                ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
            let lit = response.hovered() || response.has_focus();
            if lit {
                ui.painter()
                    .rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
            }
            let color = if lit {
                tokens.accent_text
            } else {
                tokens.text_muted
            };
            crate::tool_icons::paint(ui.painter(), icon, rect.center(), side * 0.8, color);
            if response.has_focus() {
                ui.painter().rect_stroke(
                    rect,
                    tokens.corner_radius,
                    egui::Stroke::new(2.0, tokens.accent_text),
                    egui::StrokeKind::Inside,
                );
            }
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
            response.on_hover_text(tip)
        })
        .inner;
    ui.add_space(2.0);
    response
}

pub fn section_heading(ui: &mut Ui, tokens: &Tokens, title: &str) {
    ui.horizontal(|ui| {
        ui.label(RichText::new(title).strong().color(tokens.text));
        let (rect, _) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
        ui.painter().line_segment(
            [rect.left_center(), rect.right_center()],
            egui::Stroke::new(tokens.border_width, tokens.border),
        );
    });
    ui.add_space(2.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_resized_app_window_recenters_dialogs_once() {
        let ctx = Context::default();
        let big = egui::vec2(1920.0, 1080.0);
        assert!(
            !screen_changed(&ctx, "Properties", big),
            "first sight records only"
        );
        assert!(!screen_changed(&ctx, "Properties", big));
        assert!(screen_changed(
            &ctx,
            "Properties",
            egui::vec2(1280.0, 800.0)
        ));
        assert!(!screen_changed(
            &ctx,
            "Properties",
            egui::vec2(1280.0, 800.0)
        ));
        assert!(!screen_changed(
            &ctx,
            "Find Files",
            egui::vec2(1280.0, 800.0)
        ));
    }

    fn run_with_escape(open: &mut bool) {
        let ctx = Context::default();
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::Escape,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(input, |ui| {
            close_on_escape(ui.ctx(), open);
        });
        out.textures_delta.clear();
    }

    #[test]
    fn escape_closes_an_open_dialog() {
        let mut open = true;
        run_with_escape(&mut open);
        assert!(!open);
    }

    #[test]
    fn escape_leaves_a_closed_dialog_alone() {
        let mut open = false;
        run_with_escape(&mut open);
        assert!(!open);
    }
}
