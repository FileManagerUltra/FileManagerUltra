//! The terminal's text cursor and its right-click Copy/Paste menu, against a real shell: the
//! menu copies the selection, and while a program uses the mouse a plain right-click stays
//! the program's (Shift+right-click opens the menu).
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::time::{Duration, Instant};

use egui::{CursorIcon, Event, Modifiers, PointerButton, Pos2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use fm_engine::Session;
use fm_engine::term_cmds::TermSelection;
use fm_layout::PaneKind;
use fm_ui::Tokens;

/// A terminal pane whose shell has run `body` (a shell snippet) and then idles.
fn terminal(body: &str) -> Harness<'static, Session> {
    let mut session = Session::default();
    session.registry = Session::new().expect("session").registry;
    session.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
    session.ensure_terminal(1).expect("shell");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 340.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::terminal::show(ui, s, 1, &tokens, true);
            },
            session,
        );
    harness.state_mut().dispatch_or_notice(
        "term.input",
        &serde_json::json!({ "data": format!("clear; {body}; printf 'DO%sE' N; exec sleep 1000\n") }),
    );
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.state_mut().poll();
        let snap = harness.state().terminal_snapshot(1).expect("terminal");
        let done = (0..snap.rows).any(|r| {
            (0..snap.cols.saturating_sub(3)).any(|c| {
                ["D", "O", "N", "E"]
                    .iter()
                    .enumerate()
                    .all(|(i, ch)| snap.cell(r, c + i as u16).is_some_and(|x| x.text == *ch))
            })
        });
        if done {
            break;
        }
        assert!(Instant::now() < deadline, "output never appeared");
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run_steps(3);
    harness
}

/// Menu items are announced with their shortcut, like the app's other menus.
const COPY: &str = "Copy Ctrl+Shift+C";
const PASTE: &str = "Paste Ctrl+Shift+V";

const MIDDLE: Pos2 = egui::pos2(200.0, 150.0);

fn hover(h: &mut Harness<'_, Session>, modifiers: Modifiers) -> CursorIcon {
    h.event(Event::PointerMoved(MIDDLE));
    h.event(Event::ModifiersChanged(modifiers));
    h.step();
    h.output().platform_output.cursor_icon
}

fn right_click(h: &mut Harness<'_, Session>, modifiers: Modifiers) {
    // Far enough after any earlier click not to count as a double click.
    h.run_steps(40);
    h.event(Event::PointerMoved(MIDDLE));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: MIDDLE,
            button: PointerButton::Secondary,
            pressed,
            modifiers,
        });
        h.step();
    }
    h.run_steps(3);
}

#[test]
fn the_text_cursor_shows_and_the_menu_copies_the_selection() {
    let mut h = terminal("printf 'hello world\\n'");
    assert_eq!(hover(&mut h, Modifiers::NONE), CursorIcon::Text);

    // Without a selection Copy is offered but off.
    right_click(&mut h, Modifiers::NONE);
    assert!(h.get_by_label(COPY).accesskit_node().is_disabled());
    assert!(h.query_by_label(PASTE).is_some());
    h.key_press(egui::Key::Escape);
    h.run_steps(2);

    let snap = h.state().terminal_snapshot(1).expect("snap");
    let row = (0..snap.rows)
        .find(|&r| snap.cell(r, 0).is_some_and(|c| c.text == "h"))
        .expect("hello row");
    h.state_mut().terminal_select(Some(TermSelection {
        pane: 1,
        anchor: snap.buffer_cell((row, 0)),
        head: snap.buffer_cell((row, 4)),
    }));
    right_click(&mut h, Modifiers::NONE);
    h.get_by_label(COPY).click();
    h.run_steps(2);
    assert_eq!(h.state().clipboard_out.as_deref(), Some("hello"));
    assert!(h.query_by_label(PASTE).is_none(), "the menu closed");
}

#[test]
fn a_program_using_the_mouse_keeps_the_right_click_until_shift() {
    // Mouse reporting on, as htop or vim do.
    let mut h = terminal("printf '\\033[?1000h'");
    assert!(
        h.state()
            .terminal_snapshot(1)
            .expect("snap")
            .mouse
            .enabled()
    );
    assert_ne!(hover(&mut h, Modifiers::NONE), CursorIcon::Text);
    right_click(&mut h, Modifiers::NONE);
    assert!(
        h.query_by_label(PASTE).is_none(),
        "the click went to the program"
    );

    assert_eq!(hover(&mut h, Modifiers::SHIFT), CursorIcon::Text);
    right_click(&mut h, Modifiers::SHIFT);
    assert!(
        h.query_by_label(PASTE).is_some(),
        "Shift+right-click opens the menu"
    );
}
