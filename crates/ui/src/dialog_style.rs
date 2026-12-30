//! Shared dialog chrome and typography, and who has the keyboard. See `docs/style-guide.md`.
//!
//! A floating window is a **dialog** ([`window`], [`sign_in_window`]) or a **panel**
//! ([`panel_at`]). Building a dialog records it as open, so it has the keyboard
//! ([`dialog_open`]) without being listed anywhere. The dialog opened last is on top: only it
//! gets Esc ([`escape`]) and Enter ([`enter`]).

use egui::{Context, FontFamily, FontId, Id, Key, Modifiers, RichText, Ui, Window};

use crate::theme::Tokens;

/// The dialogs on screen. Panes and shortcuts are handled before dialogs are drawn, so they
/// ask about the last finished frame.
#[derive(Clone, Default)]
struct Dialogs {
    /// The frame `drawn` belongs to.
    frame: u64,
    /// Dialogs drawn in `frame`, each with whether a menu was open when it was built.
    drawn: Vec<(Id, bool)>,
    /// Dialogs of the frame before, in the order they were opened.
    open: Vec<Id>,
}

impl Dialogs {
    /// Start frame `now`: what was drawn in the frame before is what is open.
    fn advance(&mut self, now: u64) {
        if now == self.frame {
            return;
        }
        let drawn = std::mem::take(&mut self.drawn);
        if now != self.frame.wrapping_add(1) {
            // Nothing asked or drew in between: those dialogs are gone.
            self.open.clear();
        } else {
            self.open.retain(|id| drawn.iter().any(|(d, _)| d == id));
            for (id, _) in drawn {
                if !self.open.contains(&id) {
                    self.open.push(id);
                }
            }
        }
        self.frame = now;
    }
}

fn dialogs<R>(ctx: &Context, f: impl FnOnce(&mut Dialogs) -> R) -> R {
    let now = ctx.cumulative_frame_nr();
    ctx.data_mut(|d| {
        let open = d.get_temp_mut_or_default::<Dialogs>(Id::NULL.with("fm-open-dialogs"));
        open.advance(now);
        f(open)
    })
}

/// Record that dialog `id` is on screen this frame. [`window`] does this; only a dialog that
/// builds its own window calls it.
pub fn register(ctx: &Context, id: Id) {
    let menu = egui::Popup::is_any_open(ctx);
    dialogs(ctx, |d| {
        if !d.drawn.iter().any(|(known, _)| *known == id) {
            d.drawn.push((id, menu));
        }
    });
}

/// A dialog is open, so it has the keyboard: panes and pane shortcuts leave every key alone.
pub fn dialog_open(ctx: &Context) -> bool {
    dialogs(ctx, |d| !d.open.is_empty())
}

/// Dialog `id` was opened last. False in the frame it appears, so the key press that opened
/// it does not answer it.
pub fn is_top(ctx: &Context, id: Id) -> bool {
    dialogs(ctx, |d| d.open.last() == Some(&id))
}

/// Whether a dialog nobody asked for just now may appear: it is on screen already, or no other
/// dialog is.
pub fn may_appear(ctx: &Context, id: Id) -> bool {
    dialogs(ctx, |d| {
        d.open.contains(&id) || (d.open.is_empty() && d.drawn.iter().all(|(other, _)| *other == id))
    })
}

/// Esc was pressed for dialog `id`: it is on top and no menu inside it needs the key first.
/// Takes the key, so one press answers one dialog.
pub fn escape(ctx: &Context, id: Id) -> bool {
    let menu = egui::Popup::is_any_open(ctx)
        || dialogs(ctx, |d| {
            d.drawn.iter().any(|(known, menu)| *known == id && *menu)
        });
    !menu && is_top(ctx, id) && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape))
}

/// Enter was pressed for dialog `id`. The key stays, so a focused button still gets it.
pub fn enter(ctx: &Context, id: Id) -> bool {
    is_top(ctx, id) && ctx.input(|i| i.key_pressed(Key::Enter))
}

/// A dialog: it asks something or holds a form, and has the keyboard while it is drawn.
///
/// Center initially, but retain the user's dragged position afterwards, until the app
/// window changes size (another screen, maximize, restore): then the dialog is centered
/// again instead of staying where the old layout put it.
pub fn window<'a>(
    ctx: &Context,
    tokens: &Tokens,
    id: Id,
    title: &str,
    open: &'a mut bool,
) -> Window<'a> {
    register(ctx, id);
    let center = ctx.content_rect().center();
    let pivot = egui::Align2::CENTER_CENTER;
    build(ctx, tokens, title, open, pivot, center).id(id)
}

/// A panel: a window open beside the work, which leaves the keyboard to the panes. Its `pivot`
/// point is at `home`: it opens there and returns there when the app window changes size.
pub fn panel_at<'a>(
    ctx: &Context,
    tokens: &Tokens,
    title: &str,
    open: &'a mut bool,
    pivot: egui::Align2,
    home: egui::Pos2,
) -> Window<'a> {
    build(ctx, tokens, title, open, pivot, home)
}

fn build<'a>(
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
    let key = Id::NULL.with("fm-dialog-screen").with(title);
    let now = (size.x.round(), size.y.round());
    let before = ctx.data_mut(|d| d.get_persisted::<(f32, f32)>(key));
    if before != Some(now) {
        ctx.data_mut(|d| d.insert_persisted(key, now));
    }
    before.is_some_and(|b| b != now)
}

/// Esc closes dialog `id` (clearing `open`); see [`escape`].
pub fn close_on_escape(ctx: &Context, id: Id, open: &mut bool) -> bool {
    let pressed = *open && escape(ctx, id);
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
    id: Id,
    title: &str,
    open: &'a mut bool,
) -> Window<'a> {
    window(ctx, tokens, id, title, open).order(egui::Order::Foreground)
}

/// Call every frame with whether the dialog `window_id` is showing: when it appears it goes
/// in front of whatever opened it (a chooser that was already on screen keeps its layer).
pub fn raise_on_open(ctx: &Context, window_id: Id, shown: bool) {
    let flag = window_id.with("raise-seen");
    let was = ctx.data(|d| d.get_temp::<bool>(flag)).unwrap_or(false);
    if shown && !was {
        ctx.move_to_top(egui::LayerId::new(egui::Order::Foreground, window_id));
    }
    if shown != was {
        ctx.data_mut(|d| d.insert_temp(flag, shown));
    }
}

/// Width of the ring around the control with the keyboard in a dialog.
const FOCUS_RING: f32 = 2.5;

/// Apply only to the dialog's UI, never the application's global style.
/// Roomy, large targets and clearly outlined buttons and inputs so every kind of user can
/// see what is clickable.
pub fn apply(ui: &mut Ui, tokens: &Tokens) {
    let lift = |amount: f32| tokens.panel.lerp_to_gamma(tokens.text, amount);
    let style = ui.style_mut();
    for font in style.text_styles.values_mut() {
        // Fingerprints, licences and permission strings keep their fixed-width face.
        if font.family != FontFamily::Monospace {
            font.family = FontFamily::Proportional;
        }
        font.size = tokens.font_size + 1.0;
    }
    style.spacing.interact_size.y = 34.0;
    style.spacing.item_spacing = egui::vec2(14.0, 12.0);
    style.spacing.button_padding = egui::vec2(14.0, 7.0);
    let outline = |color| egui::Stroke::new(1.5, color);
    let w = &mut style.visuals.widgets;
    w.inactive.weak_bg_fill = lift(0.16);
    // Boxes and radio buttons: the tick needs a plain ground.
    w.inactive.bg_fill = tokens.bg;
    w.inactive.bg_stroke = outline(lift(0.5));
    w.hovered.weak_bg_fill = lift(0.26);
    w.hovered.bg_fill = tokens.bg;
    w.hovered.bg_stroke = outline(tokens.text_muted);
    w.active.weak_bg_fill = lift(0.26);
    w.active.bg_fill = tokens.bg;
    // egui rounds margins to whole points: this width takes the room of the resting outline,
    // so nothing moves when the focus does (tested).
    w.active.bg_stroke = egui::Stroke::new(FOCUS_RING, tokens.accent);
    style.visuals.selection.stroke.width = FOCUS_RING;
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

    /// The focus ring never moves a button or a field, in dialogs and elsewhere.
    #[test]
    fn taking_the_focus_does_not_move_controls() {
        for dialog in [true, false] {
            let t = Tokens::dark();
            let ctx = Context::default();
            crate::theme::apply_to(&ctx, &t);
            ctx.set_theme(egui::Theme::Dark);
            let mut text = String::from("name");
            let mut seen = Vec::new();
            for focus in [
                None,
                None,
                Some(0),
                Some(0),
                Some(0),
                Some(1),
                Some(1),
                Some(1),
            ] {
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    if dialog {
                        apply(ui, &t);
                    }
                    let controls = [ui.button("Open"), ui.text_edit_singleline(&mut text)];
                    if let Some(control) = focus.and_then(|i: usize| controls.get(i)) {
                        control.request_focus();
                    }
                    let after = ui.label("after").rect;
                    seen.push((controls.map(|c| c.rect), after));
                });
                output.textures_delta.clear();
            }
            assert!(
                seen.iter().skip(1).all(|s| *s == seen[1]),
                "dialog {dialog}: {seen:?}"
            );
        }
    }

    /// Capability `theming`: outlines 3:1, labels and ticks 4.5:1, fixed-width text stays so.
    #[test]
    fn dialog_controls_are_visible_with_any_accent_in_both_themes() {
        use crate::theme::contrast;
        for theme in [
            fm_engine::ThemePreference::Dark,
            fm_engine::ThemePreference::Light,
        ] {
            for accent in ["#5cb2ff", "#e3b65a", "#fafafa", "#101010"] {
                let prefs = fm_engine::Prefs {
                    theme,
                    accent: Some(accent.into()),
                    ..Default::default()
                };
                let t = Tokens::resolve_with(&prefs, false);
                let ctx = Context::default();
                crate::theme::apply_to(&ctx, &t);
                ctx.set_theme(if t.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let mut output = ctx.run_ui(Default::default(), |ui| {
                    apply(ui, &t);
                    let v = ui.visuals();
                    for w in [&v.widgets.inactive, &v.widgets.hovered, &v.widgets.active] {
                        assert!(contrast(w.bg_stroke.color, t.panel) >= 3.0, "{accent}");
                        assert!(contrast(t.text, w.weak_bg_fill) >= 4.5, "{accent}");
                        assert!(contrast(w.fg_stroke.color, w.bg_fill) >= 4.5, "{accent}");
                    }
                    assert_eq!(v.selection.stroke.color, t.accent_text);
                    assert_eq!(v.widgets.active.bg_stroke.color, t.accent);
                    let styles = &ui.style().text_styles;
                    assert_eq!(
                        styles[&egui::TextStyle::Monospace].family,
                        FontFamily::Monospace
                    );
                    assert_eq!(
                        styles[&egui::TextStyle::Body].family,
                        FontFamily::Proportional
                    );
                });
                output.textures_delta.clear();
            }
        }
    }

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

    /// One frame with `keys` pressed; `f` stands for the app's frame.
    fn frame(ctx: &Context, keys: &[Key], f: impl FnMut(&Context)) {
        let mut input = egui::RawInput::default();
        for key in keys {
            input.events.push(egui::Event::Key {
                key: *key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
        }
        let mut f = f;
        let mut out = ctx.run_ui(input, |ui| f(ui.ctx()));
        out.textures_delta.clear();
    }

    fn ids() -> (Id, Id) {
        (Id::NULL.with("form"), Id::NULL.with("chooser"))
    }

    #[test]
    fn escape_closes_only_the_dialog_opened_last() {
        let ctx = Context::default();
        let (form, chooser) = ids();
        frame(&ctx, &[], |c| register(c, form));
        // Drawn first, yet opened later: the order of drawing does not matter.
        frame(&ctx, &[], |c| {
            register(c, chooser);
            register(c, form);
        });
        let (mut a, mut b) = (true, true);
        frame(&ctx, &[Key::Escape], |c| {
            close_on_escape(c, form, &mut a);
            close_on_escape(c, chooser, &mut b);
            register(c, form);
        });
        assert_eq!((a, b), (true, false));
        // The chooser is gone, so the next press is for the form.
        frame(&ctx, &[Key::Escape], |c| {
            close_on_escape(c, form, &mut a);
        });
        assert!(!a);
    }

    #[test]
    fn the_press_that_opens_a_dialog_does_not_answer_it() {
        let ctx = Context::default();
        let (form, _) = ids();
        frame(&ctx, &[Key::Enter, Key::Escape], |c| {
            register(c, form);
            assert!(!enter(c, form));
            assert!(!escape(c, form));
        });
        frame(&ctx, &[Key::Enter], |c| {
            assert!(enter(c, form));
            register(c, form);
        });
    }

    #[test]
    fn a_dialog_has_the_keyboard_until_the_frame_after_it_closes() {
        let ctx = Context::default();
        let (form, _) = ids();
        frame(&ctx, &[], |c| {
            assert!(!dialog_open(c));
            register(c, form);
        });
        frame(&ctx, &[], |c| assert!(dialog_open(c)));
        frame(&ctx, &[], |c| assert!(!dialog_open(c)));
        // Frames in which nobody asks do not bring it back.
        frame(&ctx, &[], |c| register(c, form));
        frame(&ctx, &[], |_| {});
        frame(&ctx, &[], |c| assert!(!dialog_open(c)));
    }

    #[test]
    fn a_frame_of_two_passes_counts_once() {
        let ctx = Context::default();
        let (form, _) = ids();
        let mut passes = 0;
        frame(&ctx, &[], |c| {
            passes += 1;
            assert!(!dialog_open(c), "opened in this frame");
            register(c, form);
            if passes == 1 {
                c.request_discard("test");
            }
        });
        assert_eq!(passes, 2);
        frame(&ctx, &[], |c| assert!(is_top(c, form)));
    }

    #[test]
    fn an_unasked_dialog_waits_for_the_others() {
        let ctx = Context::default();
        let (form, question) = ids();
        frame(&ctx, &[], |c| register(c, form));
        frame(&ctx, &[], |c| assert!(!may_appear(c, question)));
        frame(&ctx, &[], |c| {
            assert!(may_appear(c, question));
            register(c, question);
        });
        // Once shown it stays, also when another dialog opens over it.
        frame(&ctx, &[], |c| {
            register(c, question);
            register(c, form);
        });
        frame(&ctx, &[], |c| {
            assert!(may_appear(c, question));
            assert!(is_top(c, form));
        });
    }

    #[test]
    fn a_panel_leaves_the_keyboard_alone() {
        let ctx = Context::default();
        let tokens = Tokens::dark();
        for _ in 0..2 {
            frame(&ctx, &[], |c| {
                assert!(!dialog_open(c));
                let mut open = true;
                let (pivot, home) = (egui::Align2::RIGHT_BOTTOM, egui::pos2(100.0, 100.0));
                panel_at(c, &tokens, "Activity", &mut open, pivot, home).show(c, |ui| {
                    ui.label("job");
                });
            });
        }
    }
}
