//! Terminal pane body: paints the engine's screen snapshot and turns key, paste, wheel
//! and mouse input into `term.*` commands. No pty access here (capability `terminal-pane`).

use egui::{
    Align2, Color32, Event, EventFilter, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, Ui, vec2,
};
use fm_engine::Session;
use fm_engine::term_cmds::{TermSelection, exit_code};
use fm_layout::PaneId;
use fm_term::{MouseAction, MouseButton, MouseEvent, Snapshot};

use crate::theme::Tokens;
use crate::{terminal_a11y, terminal_find, terminal_glyphs, terminal_scroll};

const PAD: f32 = 4.0;
pub const MENU_PASTE_REQUESTED: &str = "fm-terminal-menu-paste-requested";

pub fn request_paste(ctx: &egui::Context) {
    ctx.data_mut(|data| {
        data.insert_persisted(Id::NULL.with(MENU_PASTE_REQUESTED), true);
    });
    ctx.send_viewport_cmd(egui::ViewportCommand::RequestPaste);
}

/// xterm modifier parameter: 1 + shift + 2*alt + 4*ctrl.
fn mod_param(m: Modifiers) -> u8 {
    1 + u8::from(m.shift) + 2 * u8::from(m.alt) + 4 * u8::from(m.ctrl)
}

fn csi_letter(letter: char, m: Modifiers, app_cursor: bool) -> Vec<u8> {
    if mod_param(m) > 1 {
        format!("\x1b[1;{}{letter}", mod_param(m)).into_bytes()
    } else if app_cursor {
        format!("\x1bO{letter}").into_bytes()
    } else {
        format!("\x1b[{letter}").into_bytes()
    }
}

fn csi_tilde(code: u8, m: Modifiers) -> Vec<u8> {
    if mod_param(m) > 1 {
        format!("\x1b[{code};{}~", mod_param(m)).into_bytes()
    } else {
        format!("\x1b[{code}~").into_bytes()
    }
}

/// The bytes a key press sends to the shell, or `None` when the key is not for the
/// terminal: plain printable keys (they arrive as text events) and `Ctrl+Shift+…` chords
/// (app shortcuts such as copy/paste and pane swap).
pub fn key_bytes(key: Key, m: Modifiers, app_cursor: bool) -> Option<Vec<u8>> {
    if m.ctrl && m.shift {
        return None;
    }
    let plain = Modifiers { shift: false, ..m };
    let bytes = match key {
        Key::Enter => b"\r".to_vec(),
        Key::Backspace => vec![if m.ctrl { 0x08 } else { 0x7f }],
        Key::Tab if m.shift => b"\x1b[Z".to_vec(),
        Key::Tab => b"\t".to_vec(),
        Key::Escape => vec![0x1b],
        Key::ArrowUp => csi_letter('A', m, app_cursor),
        Key::ArrowDown => csi_letter('B', m, app_cursor),
        Key::ArrowRight => csi_letter('C', m, app_cursor),
        Key::ArrowLeft => csi_letter('D', m, app_cursor),
        Key::Home => csi_letter('H', m, app_cursor),
        Key::End => csi_letter('F', m, app_cursor),
        Key::Insert => csi_tilde(2, m),
        Key::Delete => csi_tilde(3, m),
        Key::PageUp => csi_tilde(5, m),
        Key::PageDown => csi_tilde(6, m),
        Key::F1 | Key::F2 | Key::F3 | Key::F4 => {
            let letter = match key {
                Key::F1 => 'P',
                Key::F2 => 'Q',
                Key::F3 => 'R',
                _ => 'S',
            };
            if mod_param(m) > 1 {
                format!("\x1b[1;{}{letter}", mod_param(m)).into_bytes()
            } else {
                format!("\x1bO{letter}").into_bytes()
            }
        }
        Key::F5 => csi_tilde(15, m),
        Key::F6 => csi_tilde(17, m),
        Key::F7 => csi_tilde(18, m),
        Key::F8 => csi_tilde(19, m),
        Key::F9 => csi_tilde(20, m),
        Key::F10 => csi_tilde(21, m),
        Key::F11 => csi_tilde(23, m),
        Key::F12 => csi_tilde(24, m),
        Key::Space if m.ctrl => vec![0],
        _ if m.ctrl && !m.alt => vec![ctrl_byte(key)?],
        _ if m.alt && !m.ctrl => {
            let c = key_char(key)?;
            let c = if m.shift { c.to_ascii_uppercase() } else { c };
            vec![0x1b, c as u8]
        }
        _ => return None,
    };
    let _ = plain;
    Some(bytes)
}

fn key_char(key: Key) -> Option<char> {
    let name = key.name();
    let mut chars = name.chars();
    let c = chars.next()?;
    (chars.next().is_none() && c.is_ascii_alphanumeric()).then(|| c.to_ascii_lowercase())
}

fn ctrl_byte(key: Key) -> Option<u8> {
    match key {
        Key::OpenBracket => Some(0x1b),
        Key::Backslash => Some(0x1c),
        Key::CloseBracket => Some(0x1d),
        _ => {
            let c = key_char(key)?;
            c.is_ascii_lowercase().then(|| c as u8 - b'a' + 1)
        }
    }
}

#[derive(Clone, Copy)]
struct Metrics {
    cw: f32,
    /// Row height: the glyph height times the line spacing, a whole number of physical pixels.
    ch: f32,
    /// The font's own text height; the text sits centred in the taller row.
    glyph: f32,
    /// Where the first row of the drawn snapshot starts, below the pane's top: the padding,
    /// plus the sub-line scroll shift, minus a row when the history row above the view is
    /// part of the snapshot.
    top: f32,
}

/// Row height for a glyph height and line spacing: whole physical pixels, never shorter than
/// the glyph itself.
/// Row height in points for a glyph height and line spacing: whole pixels, never below the
/// glyph from 100 % up; below 100 % (tight spacing) rows are shorter than the glyph.
fn row_height(glyph: f32, spacing: f32, ppp: f32) -> f32 {
    let ppp = ppp.max(0.1);
    let spaced = (glyph * spacing.max(0.5) * ppp).round();
    let least = if spacing >= 1.0 {
        (glyph * ppp).ceil()
    } else {
        1.0
    };
    spaced.max(least).max(1.0) / ppp
}

fn metrics(ui: &Ui, tokens: &Tokens) -> Metrics {
    let galley = ui
        .painter()
        .layout_no_wrap("M".to_string(), tokens.term_font(), tokens.text);
    let glyph = galley.size().y.max(1.0);
    Metrics {
        cw: galley.size().x.max(1.0),
        ch: row_height(glyph, tokens.term_line_spacing, ui.ctx().pixels_per_point()),
        glyph,
        top: PAD,
    }
}

/// How long a changed line spacing must stay put before the shell is resized for it.
const SPACING_SETTLE: f64 = 0.15;

/// The spacing the pty size was last computed for, per terminal.
#[derive(Clone, Copy)]
struct SpacingState {
    applied: f32,
    seen: f32,
    since: f64,
    was_down: bool,
}

/// The spacing to size the shell for: a changed value is previewed on screen at once but only
/// applied (one pty resize) after the pointer is released or the value has been stable for
/// [`SPACING_SETTLE`]. Returns it and whether a change is still waiting.
fn settle_spacing(state: &mut SpacingState, wanted: f32, now: f64, down: bool) -> (f32, bool) {
    if (wanted - state.seen).abs() > f32::EPSILON {
        state.seen = wanted;
        state.since = now;
    }
    let released = state.was_down && !down;
    if (wanted - state.applied).abs() > f32::EPSILON
        && !down
        && (released || now - state.since >= SPACING_SETTLE)
    {
        state.applied = wanted;
    }
    state.was_down = down;
    (state.applied, (wanted - state.applied).abs() > f32::EPSILON)
}

/// The pointer position for selecting. While a drag is held but the pointer has left the
/// window (egui then reports no position), the last known one stands in, so the selection
/// keeps extending, auto-scrolls and resumes as the pointer comes back.
fn drag_pos(ctx: &egui::Context, response: &egui::Response) -> Option<Pos2> {
    let id = response.id.with("drag-pos");
    if !response.dragged() {
        ctx.data_mut(|d| d.remove_temp::<Pos2>(id));
        return response.interact_pointer_pos();
    }
    let pos = response
        .interact_pointer_pos()
        .or_else(|| ctx.input(|i| i.pointer.latest_pos()))
        .or_else(|| ctx.data(|d| d.get_temp::<Pos2>(id)))?;
    ctx.data_mut(|d| d.insert_temp(id, pos));
    Some(pos)
}

fn cell_at(rect: Rect, m: &Metrics, snap: &Snapshot, pos: Pos2) -> (u16, u16) {
    let col = ((pos.x - rect.left() - PAD) / m.cw).floor().max(0.0) as u16;
    let row = ((pos.y - rect.top() - m.top) / m.ch).floor().max(0.0) as u16;
    (
        row.min(snap.rows.saturating_sub(1)),
        col.min(snap.cols.saturating_sub(1)),
    )
}

/// The snapshot to draw and hit-test, and the metrics for it. Scrolled a part of a line past
/// a whole one, the grid is drawn lower by that part, and the history row above joins the
/// snapshot as its first row.
fn scrolled_view(
    ctx: &egui::Context,
    pane: PaneId,
    m: &Metrics,
    snap: &Snapshot,
) -> (Snapshot, Metrics) {
    let ppp = ctx.pixels_per_point();
    let frac = terminal_scroll::frac(ctx, pane, snap);
    let shift = terminal_scroll::shift_px(frac, m.ch, ppp);
    if shift <= 0.0 || snap.lead.is_empty() {
        return (snap.clone(), *m);
    }
    (
        terminal_scroll::with_lead(snap),
        Metrics {
            top: PAD + shift - m.ch,
            ..*m
        },
    )
}

/// Render the pane's terminal and forward input. Call only for `PaneKind::Terminal`.
pub fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens, focused: bool) {
    let spacing_y = std::mem::take(&mut ui.spacing_mut().item_spacing.y);
    terminal_find::bar(ui, s, pane, tokens, focused);
    let size = ui.available_size();
    let (mut rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.spacing_mut().item_spacing.y = spacing_y;
    rect.max.x = (rect.max.x - terminal_find::strip_room(s, pane)).max(rect.min.x);
    let id = Id::NULL.with(("fm-terminal", pane));
    let response = ui.interact(rect, id, Sense::click_and_drag());
    // This terminal's own text zoom (set from the pane header) scales its grid; the banner
    // keeps the UI size.
    let ui_tokens = *tokens;
    let scale = s.layout.state(pane).map_or(1.0, |st| st.term_scale());
    let mut scaled = *tokens;
    scaled.term_font_size = tokens.term_font_size * scale;
    let tokens = &scaled;
    let m = metrics(ui, tokens);

    let ctx = ui.ctx().clone();
    let spacing_id = id.with("line-spacing");
    let mut spacing = ctx
        .data(|d| d.get_temp::<SpacingState>(spacing_id))
        .unwrap_or(SpacingState {
            applied: tokens.term_line_spacing,
            seen: tokens.term_line_spacing,
            since: 0.0,
            was_down: false,
        });
    let (applied, pending) = settle_spacing(
        &mut spacing,
        tokens.term_line_spacing,
        ctx.input(|i| i.time),
        ctx.input(|i| i.pointer.any_down()),
    );
    ctx.data_mut(|d| d.insert_temp(spacing_id, spacing));
    if pending {
        ctx.request_repaint_after(std::time::Duration::from_millis(60));
    }
    let resize_ch = row_height(m.glyph, applied, ctx.pixels_per_point());
    let cols = ((rect.width() - 2.0 * PAD) / m.cw).floor().max(2.0) as u16;
    let rows = ((rect.height() - 2.0 * PAD) / resize_ch).floor().max(2.0) as u16;
    // Restored workspaces carry terminal panes without a shell; start it on first render.
    if s.terminal(pane).is_none()
        && let Err(err) = s.ensure_terminal(pane)
    {
        s.notice = Some(err.to_string());
    }
    s.terminal_resize(pane, rows, cols);

    let Some(mut snap) = s.terminal_snapshot(pane) else {
        ui.painter().rect_filled(rect, 0.0, tokens.term_bg);
        return;
    };

    let exited = exit_code(s, pane);
    if focused
        && exited.is_none()
        && !crate::dialog_style::dialog_open(ui.ctx())
        && (!ui.ctx().text_edit_focused() || response.clicked())
    {
        if response.clicked() || !ui.ctx().text_edit_focused() {
            response.request_focus();
        }
        ui.memory_mut(|mem| {
            mem.set_focus_lock_filter(
                id,
                EventFilter {
                    tab: true,
                    horizontal_arrows: true,
                    vertical_arrows: true,
                    escape: true,
                },
            );
        });
        forward_input(ui, s, pane, &snap);
        if let Some(updated) = s.terminal_snapshot(pane) {
            snap = updated;
        }
    }
    let interactive = exited.is_none() && s.pending_kind.is_none();
    let bar = if interactive {
        terminal_scroll::bar(ui, s, pane, rect, m.ch, id, &snap)
    } else {
        None
    };
    if interactive {
        handle_pointer(ui, s, pane, &response, rect, &m, &snap);
    }
    if let Some(updated) = s.terminal_snapshot(pane) {
        snap = updated;
    }
    let (view, vm) = scrolled_view(ui.ctx(), pane, &m, &snap);
    paint(
        ui,
        s,
        pane,
        tokens,
        rect,
        &vm,
        &view,
        focused && exited.is_none(),
    );
    if let Some(bar) = &bar {
        terminal_scroll::paint_bar(ui, rect, bar, tokens);
    }
    terminal_find::strip(ui, s, pane, rect, &snap, &ui_tokens);
    if snap.scrollback_offset > 0 {
        let right = if bar.is_some() {
            crate::theme::SCROLL_BAR_WIDE
        } else {
            0.0
        };
        ui.painter().with_clip_rect(rect).text(
            rect.right_top() + vec2(-PAD - 2.0 - right, PAD),
            Align2::RIGHT_TOP,
            format!("scrollback -{} (type to return)", snap.scrollback_offset),
            tokens.term_font(),
            tokens.warning,
        );
    }
    if interactive {
        // Dragging selects text unless a program uses the mouse (then only with Shift).
        let selectable = !snap.mouse.enabled() || ui.input(|i| i.modifiers.shift);
        // The history bar keeps the arrow.
        let over_bar = bar.is_some()
            && ui
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|p| p.x >= rect.right() - crate::theme::SCROLL_BAR_WIDE);
        if selectable && response.hovered() && !over_bar {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
        }
        copy_paste_menu(ui, s, pane, &response, selectable);
        // After the text cursor: a Ctrl-hovered link shows the hand instead.
        link_under_pointer(ui, s, pane, tokens, &response, rect, &vm, &view);
    }
    terminal_a11y::expose(
        ui,
        s,
        pane,
        id,
        &terminal_a11y::Geometry {
            rect,
            left: rect.left() + PAD,
            top: rect.top() + m.top,
            cw: m.cw,
            ch: m.ch,
        },
        &snap,
        focused,
    );

    if let Some(code) = exited {
        banner(ui, s, pane, &ui_tokens, rect, code);
    }
}

fn forward_input(ui: &Ui, s: &mut Session, pane: PaneId, snap: &Snapshot) {
    if crate::dialog_style::dialog_open(ui.ctx()) || ui.ctx().text_edit_focused() {
        return;
    }
    let (events, mods) = ui.input(|i| (i.events.clone(), i.modifiers));
    let mut data = String::new();
    let mut scroll = 0i32;
    let mut pasted = false;
    let flush = |s: &mut Session, data: &mut String| {
        if !data.is_empty() {
            s.dispatch_or_notice(
                "term.input",
                &serde_json::json!({ "pane": pane, "data": std::mem::take(data) }),
            );
        }
    };
    for ev in events {
        match ev {
            Event::Text(t) if !mods.alt && !mods.ctrl => data.push_str(&t),
            Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if modifiers.shift
                    && (modifiers.ctrl || modifiers.command || modifiers.mac_cmd)
                    && !modifiers.alt
                    && key == Key::C
                {
                    flush(s, &mut data);
                    s.dispatch_or_notice("term.copy", &serde_json::Value::Null);
                } else if modifiers.shift
                    && (modifiers.ctrl || modifiers.command || modifiers.mac_cmd)
                    && !modifiers.alt
                    && key == Key::V
                {
                    flush(s, &mut data);
                    request_paste(ui.ctx());
                } else if modifiers.shift
                    && !modifiers.ctrl
                    && matches!(key, Key::PageUp | Key::PageDown)
                {
                    scroll += if key == Key::PageUp {
                        i32::from(snap.rows) - 1
                    } else {
                        1 - i32::from(snap.rows)
                    };
                } else if let Some(bytes) = key_bytes(key, modifiers, snap.application_cursor) {
                    data.push_str(&String::from_utf8_lossy(&bytes));
                }
            }
            // egui-winit turns Ctrl/Cmd+C/X/V into these events and drops the key press.
            Event::Copy if cfg!(target_os = "macos") => {
                flush(s, &mut data);
                s.dispatch_or_notice("term.copy", &serde_json::Value::Null);
            }
            // With text selected Ctrl+C copies it and drops the selection, so pressing it
            // again (Ctrl+C, C) sends the interrupt; with nothing selected it interrupts at once.
            Event::Copy if s.terminal_selection.is_some_and(|x| x.pane == pane) => {
                flush(s, &mut data);
                s.dispatch_or_notice("term.copy", &serde_json::Value::Null);
                s.terminal_select(None);
            }
            Event::Copy => data.push('\u{3}'),
            Event::Cut => data.push('\u{18}'),
            Event::Paste(text) => {
                let menu_requested = ui.ctx().data_mut(|data| {
                    let id = Id::NULL.with(MENU_PASTE_REQUESTED);
                    let requested = data.get_persisted::<bool>(id).unwrap_or(false);
                    if requested {
                        data.insert_persisted(id, false);
                    }
                    requested
                });
                if cfg!(target_os = "macos") || menu_requested {
                    pasted = true;
                    flush(s, &mut data);
                    s.dispatch_or_notice(
                        "term.paste",
                        &serde_json::json!({ "pane": pane, "text": text }),
                    );
                } else {
                    data.push('\u{16}');
                }
            }
            _ => {}
        }
    }
    let typed = !data.is_empty() || pasted;
    flush(s, &mut data);
    if typed || scroll != 0 {
        terminal_scroll::reset_frac(ui.ctx(), pane);
    }
    if scroll != 0 {
        s.terminal_scroll(pane, scroll);
    }
}

#[derive(Clone, Default)]
struct MouseState {
    pressed: [bool; 3],
    last_cell: Option<(u16, u16)>,
    wheel: f32,
}

fn mouse_button(button: egui::PointerButton) -> Option<(usize, MouseButton)> {
    match button {
        egui::PointerButton::Primary => Some((0, MouseButton::Left)),
        egui::PointerButton::Middle => Some((1, MouseButton::Middle)),
        egui::PointerButton::Secondary => Some((2, MouseButton::Right)),
        _ => None,
    }
}

impl MouseState {
    fn held(&self) -> Option<MouseButton> {
        [MouseButton::Left, MouseButton::Middle, MouseButton::Right]
            .into_iter()
            .zip(self.pressed)
            .find_map(|(button, held)| held.then_some(button))
    }

    fn event(
        &mut self,
        event: &Event,
        snap: &Snapshot,
        cell: Option<(u16, u16)>,
        inside: bool,
        modifiers: Modifiers,
        cell_height: f32,
    ) -> Vec<MouseEvent> {
        if !snap.mouse.enabled() {
            *self = Self::default();
            return Vec::new();
        }
        let Some((row, col)) = cell.or(self.last_cell) else {
            return Vec::new();
        };
        let mut actions = Vec::new();
        let mut mods = modifiers;
        match event {
            Event::PointerButton {
                button,
                pressed,
                modifiers,
                ..
            } => {
                mods = *modifiers;
                let Some((index, button)) = mouse_button(*button) else {
                    return Vec::new();
                };
                let Some(held) = self.pressed.get_mut(index) else {
                    return Vec::new();
                };
                if *pressed && inside && !mods.shift {
                    *held = true;
                    actions.push(MouseAction::Press(button));
                    self.last_cell = Some((row, col));
                } else if !pressed && *held {
                    // Finish an application drag even outside the pane or after Shift.
                    *held = false;
                    actions.push(MouseAction::Release(button));
                    self.last_cell = Some((row, col));
                }
            }
            Event::PointerMoved(_) if !mods.shift && (inside || self.held().is_some()) => {
                if self.last_cell != Some((row, col)) {
                    self.last_cell = Some((row, col));
                    actions.push(MouseAction::Move(self.held()));
                }
            }
            Event::MouseWheel {
                unit,
                delta,
                modifiers,
                ..
            } if inside && !modifiers.shift => {
                mods = *modifiers;
                let lines = match unit {
                    egui::MouseWheelUnit::Point => delta.y / cell_height,
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Page => delta.y * f32::from(snap.rows),
                };
                self.wheel = (self.wheel + lines).clamp(-32.0, 32.0);
                let steps = self.wheel.trunc() as i32;
                self.wheel -= steps as f32;
                let action = if steps > 0 {
                    MouseAction::ScrollUp
                } else {
                    MouseAction::ScrollDown
                };
                actions.extend(std::iter::repeat_n(action, steps.unsigned_abs() as usize));
            }
            Event::PointerGone => {
                for (held, button) in self.pressed.iter_mut().zip([
                    MouseButton::Left,
                    MouseButton::Middle,
                    MouseButton::Right,
                ]) {
                    if *held {
                        actions.push(MouseAction::Release(button));
                        *held = false;
                    }
                }
                self.last_cell = None;
            }
            _ => {}
        }
        actions
            .into_iter()
            .map(|action| MouseEvent {
                row,
                col,
                action,
                shift: mods.shift,
                alt: mods.alt,
                ctrl: mods.ctrl,
            })
            .collect()
    }
}

fn handle_pointer(
    ui: &Ui,
    s: &mut Session,
    pane: PaneId,
    response: &egui::Response,
    rect: Rect,
    m: &Metrics,
    snap: &Snapshot,
) {
    let state_id = response.id.with("mouse");
    let mut state = ui
        .ctx()
        .data_mut(|d| d.get_temp::<MouseState>(state_id).unwrap_or_default());
    let (events, mods, pointer) =
        ui.input(|i| (i.events.clone(), i.modifiers, i.pointer.hover_pos()));
    for event in events {
        let pos = match &event {
            Event::PointerButton { pos, .. } | Event::PointerMoved(pos) => Some(*pos),
            _ => pointer,
        };
        let inside = response.hovered() && pos.is_some_and(|p| rect.contains(p));
        let cell = pos.map(|p| cell_at(rect, m, snap, p));
        if inside
            && mods.command
            && matches!(event, Event::PointerButton { .. })
            && cell.is_some_and(|(row, col)| fm_term::link_at(snap, row, col).is_some())
        {
            continue;
        }
        for event in state.event(&event, snap, cell, inside, mods, m.ch) {
            if matches!(
                event.action,
                MouseAction::Press(_) | MouseAction::ScrollUp | MouseAction::ScrollDown
            ) {
                s.terminal_select(None);
            }
            let (action, button) = match event.action {
                MouseAction::Press(b) => ("press", Some(b)),
                MouseAction::Release(b) => ("release", Some(b)),
                MouseAction::Move(b) => ("move", b),
                MouseAction::ScrollUp => ("up", None),
                MouseAction::ScrollDown => ("down", None),
            };
            let button = button.map(|b| match b {
                MouseButton::Left => "left",
                MouseButton::Middle => "middle",
                MouseButton::Right => "right",
            });
            let mut params = serde_json::json!({
                "pane": pane, "row": event.row, "col": event.col, "action": action,
                "shift": event.shift, "alt": event.alt, "ctrl": event.ctrl,
            });
            if let Some(button) = button
                && let Some(obj) = params.as_object_mut()
            {
                obj.insert("button".into(), button.into());
            }
            s.dispatch_or_notice("term.mouse", &params);
        }
    }
    ui.ctx().data_mut(|d| d.insert_temp(state_id, state));
    let app_owns_mouse = snap.mouse.enabled() && !mods.shift;
    terminal_scroll::wheel_scroll(
        ui,
        s,
        pane,
        response.hovered(),
        !app_owns_mouse,
        (m.ch, snap.rows),
    );
    if app_owns_mouse {
        return;
    }
    let Some(pos) = drag_pos(ui.ctx(), response) else {
        if response.clicked() {
            s.terminal_select(None);
        }
        return;
    };
    // A selection dragged to or past the top or bottom edge scrolls, faster the further the
    // pointer is past it, even when it is held still or outside the window.
    if response.dragged() {
        let speed = crate::scrollkit::edge_speed(rect.top() - pos.y, pos.y - rect.bottom());
        if speed != 0.0 {
            let dt = ui.input(|i| i.stable_dt).min(0.1);
            terminal_scroll::scroll_by_px(ui.ctx(), s, pane, -speed * dt, m.ch);
            ui.ctx().request_repaint();
        }
    }
    let fresh = s.terminal_snapshot(pane).unwrap_or_else(|| snap.clone());
    let (snap, m) = scrolled_view(ui.ctx(), pane, m, &fresh);
    let (snap, m) = (&snap, &m);
    let cell = snap.buffer_cell(cell_at(rect, m, snap, pos));
    if response.drag_started() {
        let anchor = ui
            .input(|i| i.pointer.press_origin())
            .map_or(cell, |pos| snap.buffer_cell(cell_at(rect, m, snap, pos)));
        s.terminal_select(Some(TermSelection {
            pane,
            anchor,
            head: cell,
        }));
    } else if response.dragged()
        && let Some(sel) = s.terminal_selection.filter(|x| x.pane == pane)
    {
        s.terminal_select(Some(TermSelection { head: cell, ..sel }));
    } else if response.triple_clicked() {
        let (row, _) = cell_at(rect, m, snap, pos);
        select_line(s, snap, pane, row);
    } else if response.double_clicked() {
        let (row, col) = cell_at(rect, m, snap, pos);
        let (from, to) = word_span(snap, row, col);
        let word = TermSelection {
            pane,
            anchor: snap.buffer_cell((row, from)),
            head: snap.buffer_cell((row, to)),
        };
        // Double-clicking the word that was just selected widens it to the whole line. The
        // first click of the new double click has already cleared the selection, so the last
        // word is remembered separately.
        let memo = response.id.with("last-word");
        let now = ui.input(|i| i.time);
        let again = ui
            .ctx()
            .data(|d| d.get_temp::<(TermSelection, f64)>(memo))
            .is_some_and(|(prev, at)| prev == word && now - at < 3.0);
        if again {
            ui.ctx().data_mut(|d| d.insert_temp(memo, (word, f64::MIN)));
            select_line(s, snap, pane, row);
        } else {
            ui.ctx().data_mut(|d| d.insert_temp(memo, (word, now)));
            s.terminal_select(Some(word));
        }
    } else if response.clicked() {
        if mods.shift
            && let Some(sel) = s.terminal_selection.filter(|sel| sel.pane == pane)
        {
            s.terminal_select(Some(TermSelection { head: cell, ..sel }));
        } else {
            s.terminal_select(None);
        }
    }
}

fn select_line(s: &mut Session, snap: &Snapshot, pane: PaneId, row: u16) {
    s.terminal_select(Some(TermSelection {
        pane,
        anchor: snap.buffer_cell((row, 0)),
        head: snap.buffer_cell((row, snap.cols.saturating_sub(1))),
    }));
}

/// The columns `(first, last)` of the word under `(row, col)`: a run of cells that are neither
/// blank nor a bracket, quote or separator. A blank or separator selects just itself.
fn word_span(snap: &Snapshot, row: u16, col: u16) -> (u16, u16) {
    let is_word = |c: u16| {
        snap.cell(row, c).is_some_and(|cell| {
            cell.wide_continuation
                || cell
                    .text
                    .chars()
                    .all(|ch| !ch.is_whitespace() && !"\"'`()[]{}<>|;,".contains(ch))
                    && !cell.text.is_empty()
        })
    };
    if !is_word(col) {
        return (col, col);
    }
    let mut from = col;
    while from > 0 && is_word(from - 1) {
        from -= 1;
    }
    let mut to = col;
    while to + 1 < snap.cols && is_word(to + 1) {
        to += 1;
    }
    (from, to)
}

/// Right-click menu with Copy and Paste. While a program uses the mouse a right-click is
/// its own, so the menu then opens with Shift+right-click, like selecting.
fn copy_paste_menu(
    ui: &Ui,
    s: &mut Session,
    pane: PaneId,
    response: &egui::Response,
    selectable: bool,
) {
    let menu_id = response.id.with("copy-paste-menu");
    if !selectable && !egui::Popup::is_id_open(ui.ctx(), menu_id) {
        return;
    }
    let selected = s.terminal_selection.is_some_and(|x| x.pane == pane);
    let (mut copy, mut paste) = (false, false);
    egui::Popup::context_menu(response).id(menu_id).show(|ui| {
        let item = |label: &str, keys: &str| egui::Button::new(label).shortcut_text(keys);
        let r = ui
            .add_enabled(selected, item("Copy", "Ctrl+Shift+C"))
            .on_disabled_hover_text("Select text first: drag over it, or double-click a word");
        if r.clicked() {
            copy = true;
            ui.close();
        }
        if ui.add(item("Paste", "Ctrl+Shift+V")).clicked() {
            paste = true;
            ui.close();
        }
    });
    if copy || paste {
        // Both act on the focused terminal: make it this one.
        let _ = s.layout.focus_pane(pane);
    }
    if copy {
        s.dispatch_or_notice("term.copy", &serde_json::Value::Null);
    }
    if paste {
        request_paste(ui.ctx());
    }
}

/// Ctrl+click (Cmd on macOS) opens a web link; while the key is held the link is underlined.
/// This also works while a terminal app captures the mouse: the click is kept from the app.
#[allow(clippy::too_many_arguments)]
fn link_under_pointer(
    ui: &Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    response: &egui::Response,
    rect: Rect,
    m: &Metrics,
    snap: &Snapshot,
) {
    let mods = ui.input(|i| i.modifiers);
    if !mods.command || !response.hovered() {
        return;
    }
    let Some(pos) = ui.input(|i| i.pointer.hover_pos()) else {
        return;
    };
    let (row, col) = cell_at(rect, m, snap, pos);
    let Some(link) = fm_term::link_at(snap, row, col) else {
        return;
    };
    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    // A link the terminal wrapped is underlined on every row it covers.
    let painter = ui.painter().with_clip_rect(rect);
    for span in &link.spans {
        let y = rect.top() + m.top + f32::from(span.row) * m.ch + (m.ch + m.glyph) / 2.0 - 1.0;
        let x0 = rect.left() + PAD + f32::from(span.start) * m.cw;
        let x1 = rect.left() + PAD + f32::from(span.end + 1) * m.cw;
        painter.line_segment(
            [Pos2::new(x0, y), Pos2::new(x1, y)],
            Stroke::new(1.5, tokens.accent),
        );
    }
    if response.clicked() {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice(
            "term.open_link",
            &serde_json::json!({ "pane": pane, "row": row, "col": col }),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn paint(
    ui: &Ui,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    rect: Rect,
    m: &Metrics,
    snap: &Snapshot,
    focused: bool,
) {
    let painter = ui.painter().with_clip_rect(rect);
    painter.rect_filled(rect, 0.0, tokens.term_bg);
    let ppp = ui.ctx().pixels_per_point().max(0.1);
    let snap_px = |v: f32| (v * ppp).round() / ppp;
    let origin = Pos2::new(snap_px(rect.left() + PAD), snap_px(rect.top() + m.top));
    // The text sits centred in the row; below 100 % spacing it reaches into its neighbours.
    let text_dy = snap_px((m.ch - m.glyph) / 2.0);
    let font = tokens.term_font();
    let selection = s.terminal_selection.filter(|x| x.pane == pane).map(|x| {
        if x.anchor <= x.head {
            (x.anchor, x.head)
        } else {
            (x.head, x.anchor)
        }
    });

    let marks = terminal_find::marks(s, pane, snap);
    let mark = |row: u16, col: u16| {
        let at = usize::from(row) * usize::from(snap.cols) + usize::from(col);
        marks.get(at).copied().unwrap_or_default()
    };
    // Matches look as they do in every other view.
    let colors = |row: u16, col: u16, cell: &fm_term::Cell| match mark(row, col) {
        terminal_find::Mark::None => cell_colors(tokens, cell),
        terminal_find::Mark::Match => (tokens.selection_text, tokens.selection_bg),
        terminal_find::Mark::Current => (tokens.on_accent(), tokens.accent),
    };

    let cell_rect = |row: u16, col: u16| {
        let (x, y) = (
            origin.x + f32::from(col) * m.cw,
            origin.y + f32::from(row) * m.ch,
        );
        Rect::from_min_max(Pos2::new(x, y), Pos2::new(x + m.cw, y + m.ch))
    };
    // Backgrounds, selection, cursor and the app-drawn box and block characters of every row
    // first, then the text: with tight spacing letters overhang their row, and a later row's
    // cells must not cover them.
    let mut drawn = vec![false; usize::from(snap.rows) * usize::from(snap.cols)];
    for row in 0..snap.rows {
        for col in 0..snap.cols {
            let Some(cell) = snap.cell(row, col) else {
                continue;
            };
            let (fg, bg) = colors(row, col, cell);
            let rect = cell_rect(row, col);
            if bg != tokens.term_bg {
                painter.rect_filled(rect, 0.0, bg);
            }
            let buffer_cell = snap.buffer_cell((row, col));
            if selection.is_some_and(|(a, b)| buffer_cell >= a && buffer_cell <= b) {
                painter.rect_filled(rect, 0.0, tokens.term_selection);
            }
            if snap.cursor == Some((row, col)) {
                if focused {
                    painter.rect_filled(rect, 0.0, tokens.term_cursor.gamma_multiply(0.85));
                } else {
                    painter.rect_stroke(
                        rect,
                        0.0,
                        Stroke::new(1.0, tokens.term_cursor),
                        egui::StrokeKind::Inside,
                    );
                }
            }
            if !cell.wide_continuation
                && !cell.text.is_empty()
                && terminal_glyphs::paint(&painter, rect, &cell.text, fg)
                && let Some(slot) =
                    drawn.get_mut(usize::from(row) * usize::from(snap.cols) + usize::from(col))
            {
                *slot = true;
            }
        }
    }
    for row in 0..snap.rows {
        let y = origin.y + f32::from(row) * m.ch;
        let mut run = String::new();
        let mut run_start = 0u16;
        let mut run_style: Option<(Color32, bool, bool)> = None;
        let flush = |text: &mut String, start: u16, style: Option<(Color32, bool, bool)>| {
            if let Some((fg, bold, underline)) = style
                && !text.trim().is_empty()
            {
                let pos = Pos2::new(origin.x + f32::from(start) * m.cw, y + text_dy);
                painter.text(pos, Align2::LEFT_TOP, text.as_str(), font.clone(), fg);
                if bold {
                    painter.text(
                        pos + vec2(0.6, 0.0),
                        Align2::LEFT_TOP,
                        text.as_str(),
                        font.clone(),
                        fg,
                    );
                }
                if underline {
                    let w = text.chars().count() as f32 * m.cw;
                    let uy = pos.y + m.glyph - 1.5;
                    painter.line_segment(
                        [Pos2::new(pos.x, uy), Pos2::new(pos.x + w, uy)],
                        Stroke::new(1.0, fg),
                    );
                }
            }
            text.clear();
        };
        for col in 0..snap.cols {
            let Some(cell) = snap.cell(row, col) else {
                continue;
            };
            let (fg, _) = colors(row, col, cell);
            if cell.wide_continuation {
                continue;
            }
            let style = (fg, cell.bold, cell.underline);
            if run_style != Some(style) {
                flush(&mut run, run_start, run_style);
                run_style = Some(style);
                run_start = col;
            }
            let painted = drawn
                .get(usize::from(row) * usize::from(snap.cols) + usize::from(col))
                .copied()
                .unwrap_or(false);
            if cell.text.is_empty() || painted {
                run.push(' ');
            } else {
                run.push_str(&cell.text);
            }
        }
        flush(&mut run, run_start, run_style);
    }
}

/// A cell's text and background colours, after inverse video and dimming.
fn cell_colors(tokens: &Tokens, cell: &fm_term::Cell) -> (Color32, Color32) {
    let (mut fg, mut bg) = (
        tokens.term_color(cell.fg, true),
        tokens.term_color(cell.bg, false),
    );
    if cell.inverse {
        std::mem::swap(&mut fg, &mut bg);
    }
    if cell.dim {
        fg = fg.gamma_multiply(0.6);
    }
    (fg, bg)
}

fn banner(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens, rect: Rect, code: i32) {
    let h = tokens.row_height + 2.0 * tokens.padding;
    let strip = Rect::from_min_max(Pos2::new(rect.left(), rect.bottom() - h), rect.max);
    ui.painter().rect_filled(strip, 0.0, tokens.panel);
    let mut restart = false;
    ui.scope_builder(
        egui::UiBuilder::new().max_rect(strip.shrink(tokens.padding)),
        |ui| {
            ui.horizontal_centered(|ui| {
                ui.label(tokens.muted(format!("process exited (code {code})")));
                if crate::kit::button(
                    ui,
                    crate::kit::Glyph::Refresh,
                    "Restart",
                    "Start a new shell in this terminal",
                )
                .clicked()
                {
                    restart = true;
                }
            });
        },
    );
    if restart {
        s.dispatch_or_notice("term.restart", &serde_json::json!({ "pane": pane }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn double_click_selects_the_word_under_the_pointer() {
        let line = "ls  /tmp/a-b.txt (x)";
        let cells = line
            .chars()
            .map(|c| fm_term::Cell {
                text: if c == ' ' {
                    String::new()
                } else {
                    c.to_string()
                },
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let snap = Snapshot {
            rows: 1,
            cols: cells.len() as u16,
            cells,
            ..Default::default()
        };
        assert_eq!(word_span(&snap, 0, 1), (0, 1));
        assert_eq!(word_span(&snap, 0, 8), (4, 15));
        assert_eq!(word_span(&snap, 0, 2), (2, 2), "a blank selects itself");
        assert_eq!(word_span(&snap, 0, 17), (17, 17), "x between brackets");
    }

    fn mouse_snapshot() -> Snapshot {
        let mut emulator = fm_term::Emulator::new(24, 80);
        emulator.feed(b"\x1b[?1002h\x1b[?1006h");
        emulator.snapshot()
    }

    fn button(pressed: bool, modifiers: Modifiers) -> Event {
        Event::PointerButton {
            pos: egui::pos2(20.0, 20.0),
            button: egui::PointerButton::Primary,
            pressed,
            modifiers,
        }
    }

    fn wheel(lines: f32, modifiers: Modifiers) -> Event {
        Event::MouseWheel {
            unit: egui::MouseWheelUnit::Line,
            delta: vec2(0.0, lines),
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Unknown,
            modifiers,
        }
    }

    #[test]
    fn application_click_drag_release_and_shift_override() {
        let snap = mouse_snapshot();
        let mut state = MouseState::default();
        let cell = Some((2, 4));
        let press = state.event(
            &button(true, Modifiers::NONE),
            &snap,
            cell,
            true,
            Modifiers::NONE,
            16.0,
        );
        assert_eq!(press.len(), 1);
        assert_eq!(press[0].action, MouseAction::Press(MouseButton::Left));
        let moved = Event::PointerMoved(egui::pos2(30.0, 20.0));
        assert!(
            state
                .event(&moved, &snap, cell, true, Modifiers::NONE, 16.0)
                .is_empty()
        );
        let drag = state.event(&moved, &snap, Some((2, 5)), true, Modifiers::NONE, 16.0);
        assert_eq!(drag[0].action, MouseAction::Move(Some(MouseButton::Left)));
        let release = state.event(
            &button(false, Modifiers::SHIFT),
            &snap,
            Some((2, 79)),
            false,
            Modifiers::SHIFT,
            16.0,
        );
        assert_eq!(release[0].action, MouseAction::Release(MouseButton::Left));
        assert!(state.held().is_none());
        assert!(
            state
                .event(
                    &button(true, Modifiers::SHIFT),
                    &snap,
                    cell,
                    true,
                    Modifiers::SHIFT,
                    16.0
                )
                .is_empty()
        );
        assert!(
            state.held().is_none(),
            "Shift selection is not captured by the app"
        );
        assert!(
            state
                .event(
                    &button(false, Modifiers::NONE),
                    &snap,
                    cell,
                    true,
                    Modifiers::NONE,
                    16.0
                )
                .is_empty()
        );
        assert!(
            state
                .event(
                    &button(true, Modifiers::NONE),
                    &snap,
                    cell,
                    false,
                    Modifiers::NONE,
                    16.0
                )
                .is_empty()
        );
    }

    #[test]
    fn application_wheel_is_fractional_bounded_and_shift_bypasses_it() {
        let snap = mouse_snapshot();
        let mut state = MouseState::default();
        let cell = Some((0, 0));
        for _ in 0..3 {
            assert!(
                state
                    .event(
                        &wheel(0.25, Modifiers::NONE),
                        &snap,
                        cell,
                        true,
                        Modifiers::NONE,
                        16.0
                    )
                    .is_empty()
            );
        }
        let events = state.event(
            &wheel(0.25, Modifiers::NONE),
            &snap,
            cell,
            true,
            Modifiers::NONE,
            16.0,
        );
        assert_eq!(events[0].action, MouseAction::ScrollUp);
        assert!(
            state
                .event(
                    &wheel(1.0, Modifiers::SHIFT),
                    &snap,
                    cell,
                    true,
                    Modifiers::SHIFT,
                    16.0
                )
                .is_empty()
        );
        assert!(
            state
                .event(
                    &wheel(1.0, Modifiers::NONE),
                    &snap,
                    cell,
                    false,
                    Modifiers::NONE,
                    16.0
                )
                .is_empty()
        );
        let flood = state.event(
            &wheel(-1e9, Modifiers::NONE),
            &snap,
            cell,
            true,
            Modifiers::NONE,
            16.0,
        );
        assert_eq!(flood.len(), 32);
        assert!(flood.iter().all(|e| e.action == MouseAction::ScrollDown));
        let disabled = Snapshot::default();
        assert!(
            state
                .event(
                    &button(true, Modifiers::NONE),
                    &disabled,
                    cell,
                    true,
                    Modifiers::NONE,
                    16.0
                )
                .is_empty()
        );
    }

    #[test]
    fn selection_keeps_its_position_when_the_pointer_leaves_the_window() {
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(egui::pos2(0.0, 0.0), vec2(200.0, 100.0));
        let frame = |events: Vec<Event>| {
            let mut got = None;
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events,
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ui| {
                    let response = ui.interact(rect, Id::NULL.with("t"), Sense::click_and_drag());
                    got = Some((response.dragged(), drag_pos(ui.ctx(), &response)));
                },
            );
            out.textures_delta.clear();
            got.unwrap_or((false, None))
        };
        let at = egui::pos2(50.0, 40.0);
        let press = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        frame(vec![Event::PointerMoved(at)]);
        frame(vec![press(true)]);
        let moved = egui::pos2(80.0, 90.0);
        let (dragging, pos) = frame(vec![Event::PointerMoved(moved)]);
        assert!(dragging);
        assert_eq!(pos, Some(moved));
        let (dragging, pos) = frame(vec![Event::PointerGone]);
        assert!(dragging, "the drag survives the pointer leaving");
        assert_eq!(pos, Some(moved), "the last position stands in");
        let back = egui::pos2(10.0, 20.0);
        let (dragging, pos) = frame(vec![Event::PointerMoved(back)]);
        assert!(dragging);
        assert_eq!(pos, Some(back), "selection resumes on re-entering");
        frame(vec![Event::PointerButton {
            pos: back,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Modifiers::NONE,
        }]);
        let (dragging, _) = frame(vec![]);
        assert!(!dragging);
    }

    #[test]
    fn leaving_the_window_releases_captured_buttons() {
        let snap = mouse_snapshot();
        let mut state = MouseState::default();
        state.event(
            &button(true, Modifiers::NONE),
            &snap,
            Some((1, 2)),
            true,
            Modifiers::NONE,
            16.0,
        );
        let release = state.event(
            &Event::PointerGone,
            &snap,
            None,
            false,
            Modifiers::NONE,
            16.0,
        );
        assert_eq!(release[0].action, MouseAction::Release(MouseButton::Left));
        assert!(state.held().is_none());
    }

    #[test]
    fn pointer_reports_dispatch_through_the_command_registry() {
        use fm_engine::{CommandSpec, Params, Registry};
        let mut s = Session::default();
        s.registry = Registry::from_specs(vec![CommandSpec {
            id: "term.mouse",
            label: "Mouse",
            menu: &[],
            shortcut: None,
            params: "mouse",
            enabled: |_| true,
            run: |s, params| {
                s.clipboard_outbox
                    .get_or_insert_default()
                    .push_str(&format!("{params}\n"));
                Ok(())
            },
        }])
        .expect("registry");
        let snap = mouse_snapshot();
        let ctx = egui::Context::default();
        let render = |s: &mut Session, mut events: Vec<Event>, shift| {
            events.insert(
                0,
                Event::ModifiersChanged(if shift {
                    Modifiers::SHIFT
                } else {
                    Modifiers::NONE
                }),
            );
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(500.0, 350.0))),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(400.0, 300.0), Sense::click_and_drag());
                    handle_pointer(
                        ui,
                        s,
                        1,
                        &response,
                        rect,
                        &Metrics {
                            cw: 8.0,
                            ch: 16.0,
                            glyph: 16.0,
                            top: PAD,
                        },
                        &snap,
                    );
                });
            });
            output.textures_delta.clear();
        };
        render(&mut s, vec![], false);
        render(
            &mut s,
            vec![
                Event::PointerMoved(egui::pos2(20.0, 20.0)),
                button(true, Modifiers::NONE),
            ],
            false,
        );
        render(
            &mut s,
            vec![button(false, Modifiers::NONE), wheel(-1.0, Modifiers::NONE)],
            false,
        );
        let reports: Vec<Params> = s
            .clipboard_outbox
            .take()
            .expect("reports")
            .lines()
            .map(|line| serde_json::from_str(line).expect("json"))
            .collect();
        assert!(
            reports
                .iter()
                .any(|e| e["action"] == "press" && e["row"] == 0 && e["col"] == 1)
        );
        assert!(reports.iter().any(|e| e["action"] == "release"));
        assert!(reports.iter().any(|e| e["action"] == "down"));
        render(
            &mut s,
            vec![button(true, Modifiers::SHIFT), wheel(1.0, Modifiers::SHIFT)],
            true,
        );
        for x in [80.0, 120.0] {
            render(&mut s, vec![Event::PointerMoved(egui::pos2(x, 20.0))], true);
        }
        render(&mut s, vec![button(false, Modifiers::SHIFT)], true);
        assert!(
            s.clipboard_outbox.is_none(),
            "Shift must keep local selection/scrollback"
        );
        let selection = s.terminal_selection.expect("Shift drag selects text");
        assert_ne!(selection.anchor, selection.head);
        render(&mut s, vec![], false);
        assert_eq!(
            s.terminal_selection,
            Some(selection),
            "selection survives releasing Shift"
        );
    }

    #[test]
    fn hits_follow_the_sub_line_shift_including_the_lead_row() {
        let mut emulator = fm_term::Emulator::new(5, 20);
        emulator.feed(b"a\r\nb\r\nc\r\nd\r\ne\r\nf\r\ng\r\nh\r\ni\r\nj\r\n");
        emulator.scroll(2);
        let snap = emulator.snapshot();
        let m = Metrics {
            cw: 8.0,
            ch: 16.0,
            glyph: 16.0,
            top: PAD,
        };
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let ctx = egui::Context::default();
        let first = snap.buffer_cell((0, 0)).0;
        let hit = |frac: f32, y: f32| {
            terminal_scroll::set_frac(&ctx, 1, frac);
            let (view, vm) = scrolled_view(&ctx, 1, &m, &snap);
            view.buffer_cell(cell_at(rect, &vm, &view, egui::pos2(PAD + 10.0, y)))
                .0
        };
        // Whole lines: rows start under the padding, nothing above them.
        assert_eq!(hit(0.0, PAD + 1.0), first);
        assert_eq!(hit(0.0, PAD + 17.0), first + 1);
        assert_eq!(
            hit(0.0, 0.0),
            first,
            "above the grid still hits the first row"
        );
        // Half a line down: the strip above the grid is the history row just above the view,
        // the rows below sit half a row lower.
        assert_eq!(hit(0.5, PAD + 2.0), first - 1);
        assert_eq!(hit(0.5, PAD + 9.0), first);
        assert_eq!(hit(0.5, PAD + 8.0 + 16.0 + 1.0), first + 1);
        // The drawn rows are the view's rows after the lead row.
        terminal_scroll::set_frac(&ctx, 1, 0.5);
        let (view, vm) = scrolled_view(&ctx, 1, &m, &snap);
        assert_eq!(view.rows, snap.rows + 1);
        assert_eq!(vm.top, PAD + 8.0 - 16.0);
        // At the live screen the fraction is ignored.
        let live = Snapshot {
            scrollback_offset: 0,
            lead: Vec::new(),
            ..snap.clone()
        };
        let (view, vm) = scrolled_view(&ctx, 1, &m, &live);
        assert_eq!((view.rows, vm.top), (live.rows, PAD));
    }

    fn bytes(key: Key, m: Modifiers) -> Option<String> {
        key_bytes(key, m, false).map(|b| String::from_utf8_lossy(&b).into_owned())
    }

    fn frame(s: &mut Session, events: Vec<Event>) {
        let tokens = Tokens::dark();
        let ctx = egui::Context::default();
        crate::theme::apply_to(&ctx, &tokens);
        let input = egui::RawInput {
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show(ui, |ui| show(ui, s, 1, &tokens, true));
        });
        out.textures_delta.clear();
    }

    fn record_terminal_command(
        s: &mut Session,
        id: &str,
        params: &fm_engine::Params,
        key: Option<&str>,
    ) -> Result<(), fm_vfs::FmError> {
        let value = key
            .and_then(|key| params.get(key))
            .and_then(fm_engine::Params::as_str)
            .unwrap_or_default();
        s.clipboard_outbox = Some(format!("{id}:{value}"));
        Ok(())
    }

    fn record_input(s: &mut Session, params: &fm_engine::Params) -> Result<(), fm_vfs::FmError> {
        record_terminal_command(s, "term.input", params, Some("data"))
    }

    fn record_copy(s: &mut Session, params: &fm_engine::Params) -> Result<(), fm_vfs::FmError> {
        record_terminal_command(s, "term.copy", params, None)
    }

    fn record_paste(s: &mut Session, params: &fm_engine::Params) -> Result<(), fm_vfs::FmError> {
        record_terminal_command(s, "term.paste", params, Some("text"))
    }

    fn forwarded_input(events: Vec<Event>, modifiers: Modifiers) -> Option<String> {
        forwarded_input_with_menu_paste(events, modifiers, false)
    }

    fn forwarded_input_with_menu_paste(
        events: Vec<Event>,
        modifiers: Modifiers,
        menu_paste: bool,
    ) -> Option<String> {
        use fm_engine::{CommandSpec, Registry};

        let mut s = Session::default();
        s.registry = Registry::from_specs(vec![
            CommandSpec {
                id: "term.input",
                label: "Terminal input test",
                menu: &[],
                shortcut: None,
                params: "test",
                enabled: |_| true,
                run: record_input,
            },
            CommandSpec {
                id: "term.copy",
                label: "Terminal copy test",
                menu: &[],
                shortcut: None,
                params: "test",
                enabled: |_| true,
                run: record_copy,
            },
            CommandSpec {
                id: "term.paste",
                label: "Terminal paste test",
                menu: &[],
                shortcut: None,
                params: "test",
                enabled: |_| true,
                run: record_paste,
            },
        ])
        .expect("registry");

        let ctx = egui::Context::default();
        if menu_paste {
            request_paste(&ctx);
        }
        let events = std::iter::once(Event::ModifiersChanged(modifiers))
            .chain(events)
            .collect();
        let mut out = ctx.run_ui(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ui| forward_input(ui, &mut s, 1, &Snapshot::default()),
        );
        out.textures_delta.clear();
        s.clipboard_outbox
    }

    #[test]
    fn preferences_keep_clipboard_and_typing_events_out_of_the_terminal() {
        let ctx = egui::Context::default();
        let mut s = Session::default();
        s.preferences_open = true;
        let mut output = ctx.run_ui(Default::default(), |ui| {
            crate::preferences::show(ui.ctx(), &mut s, &Tokens::dark());
        });
        output.textures_delta.clear();
        let events = vec![
            Event::Copy,
            Event::Cut,
            Event::Paste("#68b7dc".into()),
            Event::Text("edited".into()),
            key(Key::Enter, Modifiers::NONE),
        ];
        let mut output = ctx.run_ui(
            egui::RawInput {
                events: events.clone(),
                ..Default::default()
            },
            |ui| {
                forward_input(ui, &mut s, 1, &Snapshot::default());
                assert_eq!(ui.input(|i| i.events.clone()), events);
            },
        );
        output.textures_delta.clear();
        assert!(
            s.notice.is_none(),
            "no command may reach the underlying terminal"
        );
        assert!(s.clipboard_out.is_none());
    }

    #[test]
    fn clipboard_events_distinguish_terminal_shortcuts_from_control_input() {
        let ctrl = Modifiers::CTRL;
        let ctrl_shift = Modifiers::CTRL | Modifiers::SHIFT;

        assert_eq!(
            forwarded_input(vec![key(Key::C, ctrl_shift)], ctrl_shift).as_deref(),
            Some("term.copy:")
        );
        assert_eq!(
            forwarded_input(
                vec![key(Key::V, ctrl_shift), Event::Paste("pasted".into()),],
                ctrl_shift
            )
            .as_deref(),
            Some("term.paste:pasted")
        );
        assert_eq!(
            forwarded_input_with_menu_paste(vec![Event::Paste("menu pasted".into())], ctrl, true)
                .as_deref(),
            Some("term.paste:menu pasted")
        );
        if cfg!(target_os = "macos") {
            assert_eq!(
                forwarded_input(vec![Event::Copy], Modifiers::MAC_CMD).as_deref(),
                Some("term.copy:")
            );
            assert_eq!(
                forwarded_input(vec![Event::Paste("pasted".into())], Modifiers::MAC_CMD).as_deref(),
                Some("term.paste:pasted")
            );
        } else {
            assert_eq!(
                forwarded_input(vec![Event::Copy], ctrl).as_deref(),
                Some("term.input:\u{3}")
            );
            assert_eq!(
                forwarded_input(vec![Event::Paste("pasted".into())], ctrl).as_deref(),
                Some("term.input:\u{16}")
            );
        }
    }

    fn key(key: Key, modifiers: Modifiers) -> Event {
        Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    fn wait(s: &mut Session, mut done: impl FnMut(&Session) -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while std::time::Instant::now() < deadline {
            s.poll();
            if done(s) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        false
    }

    #[allow(clippy::expect_used)]
    #[test]
    fn backspace_and_ctrl_c_reach_the_shell() {
        let mut s = Session::new().expect("session");
        if s.dispatch("pane.kind.set", &serde_json::json!({"kind": "terminal"}))
            .is_err()
        {
            return;
        }
        // Resize happens on the first frame; typed text, Backspace and Enter follow.
        frame(&mut s, vec![]);
        frame(
            &mut s,
            vec![
                Event::Text("echoo".into()),
                key(Key::Backspace, Modifiers::NONE),
                Event::Text(" fm-$((6*7))".into()),
                key(Key::Enter, Modifiers::NONE),
            ],
        );
        assert!(wait(&mut s, |s| {
            s.terminal_snapshot(1).is_some_and(|n| {
                n.text_between((0, 0), (n.rows - 1, n.cols - 1))
                    .contains("fm-42")
            })
        }));

        // On non-mac platforms egui-winit delivers Ctrl+C as `Event::Copy`, never as a key.
        // Busy detection reads the pty's foreground process group, which exists on Unix only.
        if cfg!(target_os = "macos") || !cfg!(unix) {
            return;
        }
        frame(
            &mut s,
            vec![
                Event::Text("sleep 30".into()),
                key(Key::Enter, Modifiers::NONE),
            ],
        );
        assert!(wait(&mut s, |s| s.terminal_busy(1)));
        frame(&mut s, vec![Event::Copy]);
        assert!(
            wait(&mut s, |s| !s.terminal_busy(1)),
            "Ctrl+C should interrupt sleep"
        );

        // With a selection Ctrl+C only copies; the next one interrupts.
        frame(
            &mut s,
            vec![
                Event::Text("sleep 30".into()),
                key(Key::Enter, Modifiers::NONE),
            ],
        );
        assert!(wait(&mut s, |s| s.terminal_busy(1)));
        let Some(snap) = s.terminal_snapshot(1) else {
            return;
        };
        s.terminal_select(Some(TermSelection {
            pane: 1,
            anchor: snap.buffer_cell((0, 0)),
            head: snap.buffer_cell((0, 3)),
        }));
        frame(&mut s, vec![Event::Copy]);
        assert!(
            s.terminal_selection.is_none(),
            "copying drops the selection"
        );
        std::thread::sleep(std::time::Duration::from_millis(200));
        s.poll();
        assert!(s.terminal_busy(1), "copy must not interrupt");
        frame(&mut s, vec![Event::Copy]);
        assert!(
            wait(&mut s, |s| !s.terminal_busy(1)),
            "second Ctrl+C interrupts"
        );
    }

    #[test]
    fn control_letters_become_control_bytes() {
        assert_eq!(key_bytes(Key::C, Modifiers::CTRL, false), Some(vec![3]));
        assert_eq!(key_bytes(Key::D, Modifiers::CTRL, false), Some(vec![4]));
        assert_eq!(key_bytes(Key::Z, Modifiers::CTRL, false), Some(vec![26]));
        assert_eq!(
            key_bytes(Key::OpenBracket, Modifiers::CTRL, false),
            Some(vec![0x1b])
        );
        assert_eq!(key_bytes(Key::Space, Modifiers::CTRL, false), Some(vec![0]));
    }

    #[test]
    fn plain_printable_keys_come_as_text_not_key_bytes() {
        assert_eq!(key_bytes(Key::A, Modifiers::NONE, false), None);
        assert_eq!(key_bytes(Key::Num5, Modifiers::SHIFT, false), None);
        assert_eq!(key_bytes(Key::Space, Modifiers::NONE, false), None);
    }

    #[test]
    fn ctrl_shift_chords_stay_with_the_app() {
        let m = Modifiers::CTRL | Modifiers::SHIFT;
        for key in [Key::C, Key::V, Key::Tab, Key::ArrowLeft] {
            assert_eq!(key_bytes(key, m, false), None);
        }
    }

    #[test]
    fn editing_keys_use_xterm_sequences() {
        assert_eq!(bytes(Key::Enter, Modifiers::NONE).as_deref(), Some("\r"));
        assert_eq!(
            key_bytes(Key::Backspace, Modifiers::NONE, false),
            Some(vec![0x7f])
        );
        assert_eq!(bytes(Key::Tab, Modifiers::SHIFT).as_deref(), Some("\x1b[Z"));
        assert_eq!(
            bytes(Key::Delete, Modifiers::NONE).as_deref(),
            Some("\x1b[3~")
        );
        assert_eq!(
            bytes(Key::PageUp, Modifiers::NONE).as_deref(),
            Some("\x1b[5~")
        );
        assert_eq!(bytes(Key::F1, Modifiers::NONE).as_deref(), Some("\x1bOP"));
        assert_eq!(bytes(Key::F5, Modifiers::NONE).as_deref(), Some("\x1b[15~"));
        assert_eq!(
            bytes(Key::F12, Modifiers::NONE).as_deref(),
            Some("\x1b[24~")
        );
    }

    #[test]
    fn arrows_follow_application_cursor_mode_and_modifiers() {
        assert_eq!(
            bytes(Key::ArrowUp, Modifiers::NONE).as_deref(),
            Some("\x1b[A")
        );
        assert_eq!(
            key_bytes(Key::ArrowUp, Modifiers::NONE, true)
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .as_deref(),
            Some("\x1bOA")
        );
        assert_eq!(
            bytes(Key::ArrowRight, Modifiers::CTRL).as_deref(),
            Some("\x1b[1;5C")
        );
        assert_eq!(
            bytes(Key::ArrowLeft, Modifiers::ALT).as_deref(),
            Some("\x1b[1;3D")
        );
        assert_eq!(
            bytes(Key::Delete, Modifiers::CTRL).as_deref(),
            Some("\x1b[3;5~")
        );
    }

    #[test]
    fn alt_letters_send_escape_prefix() {
        assert_eq!(bytes(Key::B, Modifiers::ALT).as_deref(), Some("\x1bb"));
        assert_eq!(bytes(Key::F, Modifiers::ALT).as_deref(), Some("\x1bf"));
    }

    #[test]
    fn row_height_is_whole_pixels_and_never_below_the_glyph() {
        for ppp in [1.0_f32, 1.25, 1.5, 1.75] {
            for spacing in [0.75_f32, 0.9, 1.0, 1.1, 1.3, 1.5, 2.0] {
                let glyph = 15.3;
                let ch = row_height(glyph, spacing, ppp);
                if spacing >= 1.0 {
                    assert!(ch >= glyph, "{ppp} {spacing}");
                } else {
                    // Tight: shorter than the glyph, but no more than half a pixel off.
                    assert!(ch < glyph, "{ppp} {spacing}");
                    assert!(ch >= glyph * spacing - 0.5 / ppp - 1e-3, "{ppp} {spacing}");
                }
                assert!(
                    (ch * ppp - (ch * ppp).round()).abs() < 1e-3,
                    "{ppp} {spacing}: {ch}"
                );
                assert!(ch <= glyph * spacing + 1.0 / ppp + 1e-3);
            }
        }
        // 100 % keeps the glyph height; 150 % is half as tall again, 200 % twice as tall.
        assert_eq!(row_height(16.0, 1.0, 1.0), 16.0);
        assert_eq!(row_height(16.0, 1.5, 1.0), 24.0);
        assert_eq!(row_height(16.0, 2.0, 1.0), 32.0);
        assert_eq!(row_height(16.0, 0.75, 1.0), 12.0);
        // Never taller at a smaller spacing.
        let heights: Vec<f32> = (15..=40)
            .map(|pct| row_height(15.3, pct as f32 * 0.05, 1.25))
            .collect();
        assert!(heights.windows(2).all(|w| w[0] <= w[1]), "{heights:?}");
    }

    #[test]
    fn rows_follow_the_spacing_and_hits_land_on_row_boundaries() {
        let height = 2.0 * PAD + 480.0;
        let rows_at = |spacing: f32| {
            let ch = row_height(16.0, spacing, 1.0);
            ((height - 2.0 * PAD) / ch).floor() as u16
        };
        assert_eq!(rows_at(0.75), 40);
        assert_eq!(rows_at(1.0), 30);
        assert_eq!(rows_at(1.1), 26);
        assert_eq!(rows_at(1.5), 20);

        let m = Metrics {
            cw: 8.0,
            ch: row_height(16.0, 1.5, 1.0),
            glyph: 16.0,
            top: PAD,
        };
        let snap = mouse_snapshot();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, height));
        let at = |y: f32| cell_at(rect, &m, &snap, Pos2::new(PAD + 1.0, y)).0;
        assert_eq!(at(PAD), 0);
        assert_eq!(at(PAD + 23.9), 0);
        assert_eq!(at(PAD + 24.0), 1);
        assert_eq!(at(PAD + 47.9), 1);
        assert_eq!(at(PAD + 48.0), 2.min(snap.rows.saturating_sub(1)));
    }

    #[test]
    fn spacing_changes_are_previewed_but_resize_once_when_settled() {
        let mut st = SpacingState {
            applied: 1.1,
            seen: 1.1,
            since: 0.0,
            was_down: false,
        };
        // Dragging: every step differs, nothing is applied while the pointer is down.
        for (i, v) in [1.15_f32, 1.2, 1.3, 1.5].into_iter().enumerate() {
            let (applied, pending) = settle_spacing(&mut st, v, 1.0 + i as f64 * 0.5, true);
            assert_eq!(applied, 1.1, "step {i}");
            assert!(pending);
        }
        // Release applies the final value once.
        assert_eq!(settle_spacing(&mut st, 1.5, 3.1, false), (1.5, false));
        // Without a pointer (keyboard) the value waits to be stable.
        assert_eq!(settle_spacing(&mut st, 1.4, 4.0, false), (1.5, true));
        assert_eq!(settle_spacing(&mut st, 1.4, 4.1, false), (1.5, true));
        assert_eq!(settle_spacing(&mut st, 1.4, 4.2, false), (1.4, false));
        // Moving again restarts the wait.
        assert_eq!(settle_spacing(&mut st, 1.3, 4.3, false), (1.4, true));
        assert_eq!(settle_spacing(&mut st, 1.2, 4.4, false), (1.4, true));
    }
}
