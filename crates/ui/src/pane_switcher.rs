//! The Pane Switcher (Ctrl+Shift+Tab, capability `pane-switcher`): pane kinds on the left
//! (a letter opens a new pane of that kind), open workspaces on the right (a digit switches,
//! `W` / `+` adds one). While it is open it owns the keyboard: [`handle_keys`] runs before
//! any pane so no key reaches a terminal or listing underneath.

use egui::{
    Align2, Color32, Context, Event, FontId, Id, Key, Painter, Pos2, Rect, Response, Role, Sense,
    Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};
use fm_engine::Session;
use fm_engine::pane_open_cmds::{PaneSwitcher, SwitcherColumn};
use fm_layout::{PaneId, PaneKind};
use serde_json::json;

use crate::kit::{self, Glyph};
use crate::theme::Tokens;

const DIGITS: [Key; 10] = [
    Key::Num1,
    Key::Num2,
    Key::Num3,
    Key::Num4,
    Key::Num5,
    Key::Num6,
    Key::Num7,
    Key::Num8,
    Key::Num9,
    Key::Num0,
];

/// What a key press or click in the switcher asks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Open(PaneKind),
    Switch(usize),
    NewWorkspace,
    Up,
    Down,
    Home,
    End,
    Column,
    Activate,
    Close,
}

fn focused_rect_id() -> Id {
    Id::NULL.with("fm-pane-switcher-focused-rect")
}

/// Pane rendering calls this with each pane's rect; the focused one decides whether a new
/// pane opens to the right (wide) or below (tall).
pub fn note_pane_rect(ctx: &Context, s: &Session, pane: PaneId, rect: Rect) {
    if s.layout.focused() == pane {
        ctx.data_mut(|d| d.insert_temp(focused_rect_id(), rect));
    }
}

fn axis(ctx: &Context) -> &'static str {
    match ctx.data(|d| d.get_temp::<Rect>(focused_rect_id())) {
        Some(r) if r.height() > r.width() => "vertical",
        _ => "horizontal",
    }
}

fn rows(s: &Session, column: SwitcherColumn) -> usize {
    match column {
        SwitcherColumn::Kinds => PaneKind::ALL.len(),
        SwitcherColumn::Workspaces => s.workspaces.tabs.len() + 1,
    }
}

fn key_action(key: Key, physical: Option<Key>, shift: bool) -> Option<Action> {
    if let Some(kind) = PaneKind::ALL.into_iter().find(|k| {
        k.switcher_key()
            .and_then(|c| Key::from_name(&c.to_string()))
            .is_some_and(|k| k == key)
    }) {
        return Some(Action::Open(kind));
    }
    let digit = physical.unwrap_or(key);
    if let Some(ix) = DIGITS.iter().position(|d| *d == digit) {
        return Some(Action::Switch(ix));
    }
    Some(match key {
        Key::W | Key::Plus => Action::NewWorkspace,
        Key::ArrowUp => Action::Up,
        Key::ArrowDown => Action::Down,
        Key::Tab if shift => Action::Up,
        Key::Tab => Action::Down,
        Key::Home => Action::Home,
        Key::End => Action::End,
        Key::ArrowLeft | Key::ArrowRight => Action::Column,
        Key::Enter => Action::Activate,
        Key::Escape => Action::Close,
        _ => return None,
    })
}

/// While the switcher is open, take every key, text and clipboard event of this frame and
/// act on the first that means something. Returns whether the switcher had the keyboard;
/// call it before any other shortcut handling and stop there when it returns `true`.
pub fn handle_keys(ctx: &Context, s: &mut Session) -> bool {
    if s.pane_switcher.is_none() {
        return false;
    }
    if !ctx.input(|i| i.viewport().focused.unwrap_or(true)) {
        s.pane_switcher = None;
        return true;
    }
    let actions = ctx.input_mut(|input| {
        let mut found = Vec::new();
        input.events.retain(|event| match event {
            Event::Key {
                key,
                physical_key,
                pressed,
                modifiers,
                ..
            } => {
                if *pressed && let Some(a) = key_action(*key, *physical_key, modifiers.shift) {
                    found.push(a);
                }
                false
            }
            Event::Text(text) => {
                if text == "+" {
                    found.push(Action::NewWorkspace);
                }
                false
            }
            Event::Copy | Event::Cut | Event::Paste(_) | Event::Ime(_) => false,
            _ => true,
        });
        found
    });
    // A plus sign comes as a key and as text: one press, one workspace.
    let mut new_done = false;
    for action in actions {
        if action == Action::NewWorkspace {
            if new_done {
                continue;
            }
            new_done = true;
        }
        apply(ctx, s, action);
        if s.pane_switcher.is_none() {
            break;
        }
    }
    true
}

fn apply(ctx: &Context, s: &mut Session, action: Action) {
    let Some(mut state) = s.pane_switcher else {
        return;
    };
    let count = rows(s, state.column).max(1);
    match action {
        Action::Up => state.row = (state.row + count - 1) % count,
        Action::Down => state.row = (state.row + 1) % count,
        Action::Home => state.row = 0,
        Action::End => state.row = count - 1,
        Action::Column => {
            state = match state.column {
                SwitcherColumn::Kinds => PaneSwitcher {
                    column: SwitcherColumn::Workspaces,
                    row: s.workspaces.active,
                },
                SwitcherColumn::Workspaces => PaneSwitcher {
                    column: SwitcherColumn::Kinds,
                    row: 0,
                },
            };
        }
        Action::Activate => {
            let chosen = match state.column {
                SwitcherColumn::Kinds => PaneKind::ALL.get(state.row).copied().map(Action::Open),
                SwitcherColumn::Workspaces if state.row < s.workspaces.tabs.len() => {
                    Some(Action::Switch(state.row))
                }
                SwitcherColumn::Workspaces => Some(Action::NewWorkspace),
            };
            if let Some(chosen) = chosen {
                apply(ctx, s, chosen);
            }
            return;
        }
        Action::Close => {
            s.pane_switcher = None;
            return;
        }
        Action::Open(kind) => {
            s.pane_switcher = None;
            s.dispatch_or_notice(
                "pane.open",
                &json!({ "kind": kind.as_str(), "axis": axis(ctx) }),
            );
            return;
        }
        Action::Switch(ix) => {
            if ix >= s.workspaces.tabs.len() {
                // No workspace with that digit: nothing to do, the switcher stays open.
                return;
            }
            s.pane_switcher = None;
            if ix != s.workspaces.active {
                s.dispatch_or_notice("workspace.switch", &json!({ "n": ix + 1 }));
            }
            return;
        }
        Action::NewWorkspace => {
            s.pane_switcher = None;
            s.dispatch_or_notice("workspace.new", &serde_json::Value::Null);
            return;
        }
    }
    s.pane_switcher = Some(state);
}

/// Paint the icon of a pane kind centred on `c` in a square of side `size`.
pub fn paint_kind(p: &Painter, kind: PaneKind, c: Pos2, size: f32, color: Color32) {
    let k = size / 16.0;
    let st = Stroke::new(1.5 * k.max(0.75), color);
    let at = |x: f32, y: f32| pos2(c.x + x * k, c.y + y * k);
    let line = |points: &[(f32, f32)]| {
        p.add(Shape::line(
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
    match kind {
        PaneKind::Files => kit::paint(p, Glyph::Folder, c, size, color),
        PaneKind::Content => kit::paint(p, Glyph::Eye, c, size, color),
        PaneKind::Trash => kit::paint(p, Glyph::Trash, c, size, color),
        PaneKind::Media => kit::paint(p, Glyph::Play, c, size, color),
        PaneKind::Terminal => {
            // A window with a prompt: `>_`.
            rect(-7.0, -6.0, 7.0, 6.0);
            line(&[(-4.0, -2.5), (-1.0, 0.0), (-4.0, 2.5)]);
            line(&[(0.5, 3.0), (4.5, 3.0)]);
        }
        PaneKind::Sftp => {
            // A server: two stacked units with status lights.
            rect(-6.5, -6.5, 6.5, -0.5);
            rect(-6.5, 0.5, 6.5, 6.5);
            p.circle_filled(at(-3.5, -3.5), 1.0 * k, color);
            p.circle_filled(at(-3.5, 3.5), 1.0 * k, color);
        }
        PaneKind::Network | PaneKind::Smb => {
            // Three linked hosts.
            p.circle_stroke(at(0.0, -4.5), 2.2 * k, st);
            p.circle_stroke(at(-5.0, 4.5), 2.2 * k, st);
            p.circle_stroke(at(5.0, 4.5), 2.2 * k, st);
            line(&[(-1.1, -2.6), (-3.9, 2.6)]);
            line(&[(1.1, -2.6), (3.9, 2.6)]);
            line(&[(-2.8, 4.5), (2.8, 4.5)]);
        }
        PaneKind::Git => {
            // A branch: a trunk with a side line merging back.
            p.circle_stroke(at(-3.5, -5.0), 1.8 * k, st);
            p.circle_stroke(at(-3.5, 5.0), 1.8 * k, st);
            p.circle_stroke(at(4.0, -2.0), 1.8 * k, st);
            line(&[(-3.5, -3.2), (-3.5, 3.2)]);
            line(&[(4.0, -0.2), (4.0, 1.0), (-2.0, 3.8)]);
        }
    }
}

struct Row<'a> {
    key: Option<String>,
    label: &'a str,
    selected: bool,
    accessible: String,
}

/// One roomy row: key hint, icon, label and whatever `extra` paints at the right.
fn row(
    ui: &mut Ui,
    tokens: &Tokens,
    width: f32,
    r: Row<'_>,
    icon: impl FnOnce(&Painter, Pos2, f32, Color32),
    extra: impl FnOnce(&Painter, Rect, Color32),
) -> Response {
    let height = (ui.text_style_height(&egui::TextStyle::Body) * 2.0).max(28.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &r.accessible));
    if ui.is_rect_visible(rect) {
        let p = ui.painter();
        let (fill, fg) = if r.selected {
            (tokens.selection_bg, tokens.selection_text)
        } else if response.hovered() {
            (tokens.hover_bg, tokens.text)
        } else {
            (tokens.panel, tokens.text)
        };
        p.rect_filled(rect, tokens.corner_radius, fill);
        let font = FontId::proportional(tokens.font_size);
        let key_x = rect.left() + 10.0;
        if let Some(key) = &r.key {
            let muted = if r.selected { fg } else { tokens.text_muted };
            p.text(
                pos2(key_x, rect.center().y),
                Align2::LEFT_CENTER,
                key,
                FontId::monospace(tokens.font_size),
                muted,
            );
        }
        let icon_size = tokens.font_size * 1.15;
        let icon_c = pos2(
            key_x + tokens.font_size * 1.6 + icon_size / 2.0,
            rect.center().y,
        );
        icon(p, icon_c, icon_size, fg);
        let label_x = icon_c.x + icon_size / 2.0 + 10.0;
        let galley = p.layout_no_wrap(r.label.to_owned(), font, fg);
        let label_end = label_x + galley.size().x;
        p.galley(
            pos2(label_x, rect.center().y - galley.size().y / 2.0),
            galley,
            fg,
        );
        let extra_rect = Rect::from_min_max(
            pos2(label_end + 8.0, rect.top()),
            pos2(rect.right() - 10.0, rect.bottom()),
        );
        extra(p, extra_rect, fg);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn heading(ui: &mut Ui, tokens: &Tokens, text: &str) {
    ui.add_space(2.0);
    ui.label(
        egui::RichText::new(text)
            .color(tokens.text_muted)
            .font(FontId::proportional(tokens.font_size * 0.9)),
    );
    ui.add_space(4.0);
}

/// Render the switcher while `s.pane_switcher` is open. Call once per frame, after the panes.
pub fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(state) = s.pane_switcher else {
        return;
    };
    let focused = s.layout.focused();
    let present = s.workspace_pane_kinds(s.workspaces.active);
    let folder = s
        .layout
        .state(focused)
        .map(|st| fm_vfs::display_form(&st.location, cfg!(windows)))
        .unwrap_or_default();
    let workspaces: Vec<(String, Vec<PaneKind>)> = s
        .workspaces
        .tabs
        .iter()
        .enumerate()
        .map(|(ix, tab)| (tab.name.clone(), s.workspace_pane_kinds(ix)))
        .collect();
    let active = s.workspaces.active;
    let mut clicked: Option<Action> = None;
    let col_w = tokens.font_size * 16.0;
    crate::dialog_style::register(ctx, Id::NULL.with("fm-pane-switcher"));
    let modal = egui::Modal::new(Id::NULL.with("fm-pane-switcher"))
        .frame(crate::dialogs::frame(tokens))
        .show(ctx, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.label(
                egui::RichText::new("Switcher")
                    .color(tokens.text)
                    .font(FontId::proportional(tokens.font_size + 2.0)),
            );
            ui.add_space(6.0);
            let columns = ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(col_w);
                    heading(ui, tokens, "New pane");
                    for (ix, kind) in PaneKind::ALL.into_iter().enumerate() {
                        let key = kind.switcher_key().map(String::from);
                        let open = present.contains(&kind);
                        let accessible = format!("New {} pane", kind.label());
                        let r = Row {
                            key,
                            label: kind.label(),
                            selected: state.column == SwitcherColumn::Kinds && state.row == ix,
                            accessible,
                        };
                        let resp = row(
                            ui,
                            tokens,
                            col_w,
                            r,
                            |p, c, size, fg| paint_kind(p, kind, c, size, fg),
                            |p, rect, _| {
                                if open {
                                    p.circle_filled(
                                        pos2(rect.right() - 4.0, rect.center().y),
                                        3.5,
                                        tokens.accent,
                                    );
                                }
                            },
                        );
                        let tip = if open {
                            format!("Open another {} pane", kind.label())
                        } else {
                            format!("Open a {} pane", kind.label())
                        };
                        if resp.on_hover_text(tip).clicked() {
                            clicked = Some(Action::Open(kind));
                        }
                    }
                });
                ui.add_space(8.0);
                let sep_x = ui.cursor().left();
                ui.add_space(8.0);
                ui.vertical(|ui| {
                    ui.set_width(col_w * 1.2);
                    heading(ui, tokens, "Workspaces");
                    for (ix, (name, kinds)) in workspaces.iter().enumerate() {
                        let key = DIGITS.get(ix).map(|d| d.symbol_or_name().to_string());
                        let is_active = ix == active;
                        let accessible = format!("Workspace {name}");
                        let r = Row {
                            key,
                            label: name,
                            selected: state.column == SwitcherColumn::Workspaces && state.row == ix,
                            accessible,
                        };
                        let resp = row(
                            ui,
                            tokens,
                            col_w * 1.2,
                            r,
                            |p, c, size, fg| {
                                if is_active {
                                    p.circle_filled(c, size * 0.22, tokens.accent);
                                } else {
                                    p.circle_stroke(c, size * 0.22, Stroke::new(1.0, fg));
                                }
                            },
                            |p, rect, fg| {
                                let size = tokens.font_size * 0.9;
                                let mut x = rect.right() - size / 2.0;
                                for kind in kinds.iter().rev() {
                                    if x - size / 2.0 < rect.left() {
                                        break;
                                    }
                                    paint_kind(
                                        p,
                                        *kind,
                                        pos2(x, rect.center().y),
                                        size,
                                        fg.gamma_multiply(0.7),
                                    );
                                    x -= size + 6.0;
                                }
                            },
                        );
                        let tip = if is_active {
                            "The current workspace".to_string()
                        } else {
                            format!("Switch to {name}")
                        };
                        if resp.on_hover_text(tip).clicked() {
                            clicked = Some(Action::Switch(ix));
                        }
                    }
                    let r = Row {
                        key: Some("W".to_string()),
                        label: "New Workspace",
                        selected: state.column == SwitcherColumn::Workspaces
                            && state.row == workspaces.len(),
                        accessible: "New Workspace".to_string(),
                    };
                    let resp = row(
                        ui,
                        tokens,
                        col_w * 1.2,
                        r,
                        |p, c, size, fg| kit::paint(p, Glyph::Plus, c, size, fg),
                        |_, _, _| {},
                    );
                    if resp.on_hover_text("Add a workspace (W or +)").clicked() {
                        clicked = Some(Action::NewWorkspace);
                    }
                });
                sep_x
            });
            let r = columns.response.rect;
            ui.painter().vline(
                columns.inner,
                r.top()..=r.bottom(),
                Stroke::new(tokens.border_width, tokens.border),
            );
            ui.add_space(8.0);
            ui.label(
                egui::RichText::new(folder)
                    .color(tokens.text_muted)
                    .font(FontId::proportional(tokens.font_size * 0.9)),
            );
        });
    if let Some(action) = clicked {
        apply(ctx, s, action);
    } else if modal.should_close() {
        s.pane_switcher = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn press(h: &mut Harness<'_, Session>, key: Key, modifiers: egui::Modifiers) {
        h.input_mut().events.push(Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        });
    }

    fn harness(s: Session) -> Harness<'static, Session> {
        Harness::builder()
            .with_size(vec2(900.0, 600.0))
            .build_ui_state(
                |ui, s: &mut Session| {
                    let tokens = Tokens::dark();
                    handle_keys(ui.ctx(), s);
                    show(ui.ctx(), s, &tokens);
                },
                s,
            )
    }

    fn open() -> Session {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.switcher", &serde_json::Value::Null)
            .expect("open");
        s
    }

    #[test]
    fn a_letter_opens_a_new_pane_of_that_kind_even_with_modifiers_held() {
        let mut h = harness(open());
        h.run();
        let mods = egui::Modifiers::CTRL | egui::Modifiers::SHIFT;
        press(&mut h, Key::B, mods);
        h.run();
        let s = h.state();
        assert!(s.pane_switcher.is_none());
        assert_eq!(s.layout.panes().len(), 2);
        assert_eq!(
            s.layout.state(s.layout.focused()).map(|st| st.kind),
            Some(PaneKind::Trash)
        );
    }

    #[test]
    fn w_adds_a_workspace_and_a_digit_switches() {
        let mut h = harness(open());
        h.run();
        press(&mut h, Key::W, egui::Modifiers::NONE);
        h.run();
        assert_eq!(h.state().workspaces.tabs.len(), 2);
        assert_eq!(h.state().workspaces.active, 1);
        assert!(h.state().pane_switcher.is_none());
        h.state_mut()
            .dispatch("pane.switcher", &serde_json::Value::Null)
            .expect("reopen");
        h.run();
        press(&mut h, Key::Num1, egui::Modifiers::NONE);
        h.run();
        assert_eq!(h.state().workspaces.active, 0);
        assert!(h.state().pane_switcher.is_none());
    }

    #[test]
    fn a_digit_without_a_workspace_keeps_the_switcher_open() {
        let mut h = harness(open());
        h.run();
        press(&mut h, Key::Num7, egui::Modifiers::NONE);
        h.run();
        assert!(h.state().pane_switcher.is_some());
    }

    #[test]
    fn arrows_move_between_columns_and_enter_picks() {
        let mut h = harness(open());
        h.run();
        press(&mut h, Key::ArrowDown, egui::Modifiers::NONE);
        h.run();
        assert_eq!(
            h.state().pane_switcher,
            Some(PaneSwitcher {
                column: SwitcherColumn::Kinds,
                row: 1
            })
        );
        press(&mut h, Key::ArrowRight, egui::Modifiers::NONE);
        press(&mut h, Key::End, egui::Modifiers::NONE);
        press(&mut h, Key::Enter, egui::Modifiers::NONE);
        h.run();
        assert_eq!(h.state().workspaces.tabs.len(), 2);
        assert!(h.state().pane_switcher.is_none());
    }

    #[test]
    fn escape_closes_and_other_keys_are_swallowed() {
        let mut h = harness(open());
        h.run();
        press(&mut h, Key::X, egui::Modifiers::NONE);
        h.input_mut().events.push(Event::Text("x".to_string()));
        h.run();
        assert!(h.state().pane_switcher.is_some());
        assert_eq!(h.state().layout.panes().len(), 1);
        press(&mut h, Key::Escape, egui::Modifiers::NONE);
        h.run();
        assert!(h.state().pane_switcher.is_none());
        assert_eq!(h.state().layout.panes().len(), 1);
    }

    #[test]
    fn clicking_a_row_opens_that_kind() {
        let mut h = harness(open());
        h.run();
        h.get_by_label("New Git pane").click();
        h.run();
        let s = h.state();
        assert!(s.pane_switcher.is_none());
        assert_eq!(
            s.layout.state(s.layout.focused()).map(|st| st.kind),
            Some(PaneKind::Git)
        );
    }

    #[test]
    fn handle_keys_does_nothing_while_closed() {
        let ctx = Context::default();
        let mut s = Session::new().expect("session");
        assert!(!handle_keys(&ctx, &mut s));
    }

    #[test]
    fn tall_focused_pane_opens_below() {
        let ctx = Context::default();
        let s = Session::new().expect("session");
        let pane = s.layout.focused();
        note_pane_rect(
            &ctx,
            &s,
            pane,
            Rect::from_min_size(Pos2::ZERO, vec2(200.0, 600.0)),
        );
        assert_eq!(axis(&ctx), "vertical");
        note_pane_rect(
            &ctx,
            &s,
            pane,
            Rect::from_min_size(Pos2::ZERO, vec2(800.0, 600.0)),
        );
        assert_eq!(axis(&ctx), "horizontal");
    }
}
