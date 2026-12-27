//! Find in the terminal pane against a real shell: the bar and its keyboard, matches far back
//! in the history, output that keeps coming, the overview strip and what screen readers get.
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::time::{Duration, Instant};

use egui::accesskit::{Live, Role, Toggled};
use egui::{Event, Id, Key, Modifiers, PointerButton, pos2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use fm_engine::Session;
use fm_layout::PaneKind;
use fm_ui::Tokens;
use serde_json::json;

/// A terminal pane whose shell has printed `body` (a shell snippet) and then idles.
fn terminal(body: &str) -> Harness<'static, Session> {
    terminal_at(0.25, body)
}

/// The same with `dt` seconds between two frames.
fn terminal_at(dt: f32, body: &str) -> Harness<'static, Session> {
    let mut session = Session::default();
    session.registry = Session::new().expect("session").registry;
    session.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
    session.ensure_terminal(1).expect("shell");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 340.0))
        .with_step_dt(dt)
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::terminal::show(ui, s, 1, &tokens, true);
            },
            session,
        );
    // Nothing is drawn until the output is complete: the shell's own prompt may use glyphs
    // the test fonts lack.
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

fn extent(h: &Harness<'_, Session>) -> (usize, usize) {
    h.state().terminal_scroll_extent(1).expect("terminal")
}

/// Draws frames until the search has settled on `total` matches.
fn until(h: &mut Harness<'_, Session>, total: usize) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        h.state_mut().poll();
        h.step();
        let find = h.state().terminal_find(1).expect("open").find();
        if !find.busy && find.matches.is_some() && find.total() == total {
            break;
        }
        assert!(Instant::now() < deadline, "found {}", find.total());
        std::thread::sleep(Duration::from_millis(5));
    }
    h.run_steps(3);
    let hits = h.state().terminal_find_hits(1).0.len();
    assert_eq!(hits, total, "the matches are shown where they are");
}

fn run(h: &mut Harness<'_, Session>, id: &str, params: serde_json::Value) {
    h.state_mut().dispatch(id, &params).expect("command");
}

fn open(h: &mut Harness<'_, Session>, query: &str) {
    run(h, "term.find.open", json!(null));
    h.run_steps(3);
    h.event(Event::Text(query.into()));
    h.run_steps(2);
}

fn key(h: &mut Harness<'_, Session>, key: Key, modifiers: Modifiers) {
    h.key_press_modifiers(modifiers, key);
    h.run_steps(3);
}

fn screen(h: &Harness<'_, Session>) -> String {
    let snap = h.state().terminal_snapshot(1).expect("terminal");
    snap.text_between((0, 0), (snap.rows - 1, snap.cols - 1))
}

fn shows(h: &Harness<'_, Session>, label: &str) -> bool {
    // The count, with or without the word found before it.
    h.query_all_by_role(Role::Label).any(|n| {
        let said = n.accesskit_node().value().unwrap_or_default();
        said == label || said.ends_with(&format!(", {label}"))
    })
}

#[test]
fn an_error_far_back_is_scrolled_to_and_the_bar_owns_the_keyboard() {
    let mut h = terminal("echo 'error[E0599]: no method'; seq 1 500");
    let rows = h.state().terminal_snapshot(1).expect("terminal").rows;
    open(&mut h, "e0599");
    until(&mut h, 1);
    assert!(shows(&h, "1 of 1"));
    assert!(screen(&h).contains("error[E0599]"), "{}", screen(&h));
    let resized = h.state().terminal_snapshot(1).expect("terminal").rows;
    assert!(
        resized < rows,
        "the bar covers nothing: {resized} of {rows}"
    );

    // Chips are named buttons that say whether they are on; the count is announced.
    h.get_by_role_and_label(Role::Button, "Match case").click();
    h.run_steps(2);
    until(&mut h, 0);
    let chip = h.get_by_role_and_label(Role::Button, "Match case");
    assert_eq!(chip.accesskit_node().toggled(), Some(Toggled::True));
    let status = h.get_by_label("No matches");
    assert_eq!(status.accesskit_node().live(), Live::Polite);

    // Nothing typed reached the program; after Escape typing does again.
    run(&mut h, "term.find.open", json!(null));
    h.run_steps(3);
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().terminal_find(1).is_none(), "closed");
    h.event(Event::Text("typed".into()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !screen(&h).contains("typed") {
        assert!(Instant::now() < deadline, "{}", screen(&h));
        h.state_mut().poll();
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(screen(&h).contains("DONEtyped"), "{}", screen(&h));
}

#[test]
fn escape_closes_the_bar_while_the_shell_has_the_keyboard() {
    let mut h = terminal("echo needle");
    open(&mut h, "needle");
    until(&mut h, 1);
    let grid = Id::NULL.with(("fm-terminal", 1 as fm_layout::PaneId));
    h.ctx.memory_mut(|m| m.request_focus(grid));
    h.run_steps(3);
    key(&mut h, Key::Escape, Modifiers::NONE);
    assert!(h.state().terminal_find(1).is_none(), "closed");
    // That Escape was the bar's; the terminal would echo it as ^[.
    std::thread::sleep(Duration::from_millis(200));
    h.state_mut().poll();
    assert!(!screen(&h).contains("^["), "{}", screen(&h));
    key(&mut h, Key::Escape, Modifiers::NONE);
    let deadline = Instant::now() + Duration::from_secs(5);
    while !screen(&h).contains("^[") {
        assert!(Instant::now() < deadline, "{}", screen(&h));
        h.state_mut().poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// What Orca says of the Find status: it drops an announcement that comes within 0.1 s of the
/// previous one, also when that one was dropped or empty.
#[test]
fn a_screen_reader_hears_the_result_of_every_search() {
    let mut h = terminal_at(0.02, "for i in 1 2 3; do echo \"WARN $i\"; seq 1 60; done");
    run(&mut h, "term.find.open", json!(null));
    h.run_steps(3);
    let (mut now, mut last, mut before) = (0.0_f64, -1.0_f64, String::new());
    let mut hear = |h: &mut Harness<'_, Session>, wanted: &str| {
        let mut said = Vec::new();
        for _ in 0..150 {
            h.state_mut().poll();
            h.step();
            now += 0.02;
            let text = h
                .query_all_by_role(Role::Label)
                .find(|n| n.accesskit_node().live() == Live::Polite)
                .and_then(|n| n.accesskit_node().value())
                .unwrap_or_default();
            if text != before {
                if now - last >= 0.1 && !text.is_empty() {
                    said.push(text.clone());
                }
                (last, before) = (now, text);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(said.last().map(String::as_str), Some(wanted), "{said:?}");
    };
    h.event(Event::Text("WAR".into()));
    hear(&mut h, "WARN, 3 of 3");
    // Another query with the same count.
    h.event(Event::Text("N".into()));
    hear(&mut h, "WARN, 3 of 3");
    h.key_press_modifiers(Modifiers::SHIFT, Key::Enter);
    hear(&mut h, "WARN, 2 of 3");
    h.event(Event::Text("x".into()));
    hear(&mut h, "No matches");
}

#[test]
fn the_whole_word_around_a_match_is_said() {
    let mut h = terminal("echo 'ldapsearch  ldconfig  lessecho'");
    open(&mut h, "searc");
    until(&mut h, 1);
    let said = h.get_by_label("ldapsearch, 1 of 1");
    assert_eq!(said.accesskit_node().live(), Live::Polite);
}

#[test]
fn stepping_goes_to_older_and_newer_matches_and_wraps_around() {
    let mut h = terminal("for i in 1 2 3; do echo \"WARN $i\"; seq 1 60; done");
    open(&mut h, "WARN");
    until(&mut h, 3);
    assert!(shows(&h, "3 of 3"), "the newest first");
    key(&mut h, Key::Enter, Modifiers::SHIFT);
    assert!(shows(&h, "2 of 3") && screen(&h).contains("WARN 2"));
    key(&mut h, Key::F3, Modifiers::SHIFT);
    assert!(shows(&h, "1 of 3") && screen(&h).contains("WARN 1"));
    key(&mut h, Key::F3, Modifiers::NONE);
    key(&mut h, Key::Enter, Modifiers::NONE);
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert!(shows(&h, "1 of 3") && screen(&h).contains("WARN 1"));
}

#[test]
fn a_resize_shows_the_matches_again_and_keeps_the_current_one() {
    let mut h = terminal("for i in 1 2 3; do echo \"WARN $i\"; seq 1 60; done");
    open(&mut h, "WARN");
    until(&mut h, 3);
    key(&mut h, Key::Enter, Modifiers::SHIFT);
    h.set_size(egui::vec2(420.0, 260.0));
    h.step();
    until(&mut h, 3);
    assert!(shows(&h, "2 of 3") && screen(&h).contains("WARN 2"));
}

#[test]
fn new_output_is_counted_without_moving_the_view() {
    let tmp = tempfile::tempdir().expect("tmp");
    let go = tmp.path().join("go");
    let body = format!(
        "echo WARN a; seq 1 200; (while [ ! -e '{}' ]; do sleep 0.05; done; seq 1 40; echo WARN b) &",
        go.display()
    );
    // `&;` is no shell syntax: a no-op follows the background job.
    let mut h = terminal(&format!("{body} true"));
    open(&mut h, "WARN");
    until(&mut h, 1);
    let before = screen(&h);
    assert!(before.contains("WARN a"));
    std::fs::write(&go, "").expect("go");
    until(&mut h, 2);
    assert!(shows(&h, "1 of 2"));
    assert_eq!(screen(&h), before);
}

#[test]
fn the_strip_scrolls_through_history_and_has_a_name() {
    let mut h = terminal("echo needle; seq 1 300; echo needle");
    assert!(!shows(&h, "Terminal overview, 2 matches"));
    let cols = h.state().terminal_snapshot(1).expect("terminal").cols;
    open(&mut h, "needle");
    let open_cols = h.state().terminal_snapshot(1).expect("terminal").cols;
    until(&mut h, 2);
    let rect = h.get_by_label("Terminal overview, 2 matches").rect();
    let found_cols = h.state().terminal_snapshot(1).expect("terminal").cols;
    assert!(found_cols < cols);
    assert_eq!(open_cols, found_cols, "matches do not resize the shell");
    assert_eq!(extent(&h).0, 0, "the newest match is on the screen");
    let top = pos2(rect.center().x, rect.top() + 2.0);
    h.event(Event::PointerMoved(top));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: top,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.run_steps(3);
    let (offset, history) = extent(&h);
    assert_eq!(offset, history, "at the oldest row");
    assert!(screen(&h).contains("needle"));
}

/// The terminal takes the keyboard whenever no field has it; Enter after a click on an arrow
/// would then run what is typed in the shell.
#[test]
fn clicking_an_arrow_steps_and_leaves_the_keyboard_in_the_field() {
    let mut h = terminal("for i in 1 2 3; do echo \"WARN $i\"; seq 1 60; done");
    open(&mut h, "WARN");
    until(&mut h, 3);
    let field = |h: &Harness<'_, Session>| {
        let node = h.get_by_role(Role::TextInput);
        (
            node.accesskit_node().is_focused(),
            node.accesskit_node().description().unwrap_or_default(),
        )
    };
    let (focused, hint) = field(&h);
    assert!(focused && hint.contains("Shift+Enter"), "{hint}");
    let at = h
        .get_by_label("Previous match (Shift+Enter, Shift+F3)")
        .rect()
        .center_top()
        - egui::vec2(0.0, 3.0); // Just above it still counts as a click on it.
    h.event(Event::PointerMoved(at));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
        assert!(field(&h).0, "pressed: {pressed}");
    }
    h.run_steps(3);
    assert!(shows(&h, "2 of 3"));
    key(&mut h, Key::Enter, Modifiers::SHIFT);
    assert!(shows(&h, "1 of 3"));
    // A click in the terminal still gives it the keyboard.
    let shell = pos2(at.x, at.y + 150.0);
    h.event(Event::PointerMoved(shell));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: shell,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    assert!(!field(&h).0);
    // The arrow brings it back.
    h.event(Event::PointerMoved(at));
    h.step();
    for pressed in [true, false] {
        h.event(Event::PointerButton {
            pos: at,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        });
        h.step();
    }
    h.step();
    assert!(field(&h).0);
}

/// The terminal takes the keyboard whenever nothing else has it, which it did from the bar's
/// buttons too.
#[test]
fn tab_reaches_every_button_and_no_key_of_the_bar_reaches_the_shell() {
    let mut h = terminal("echo needle Needle");
    open(&mut h, "needle");
    until(&mut h, 2);
    let clean = screen(&h);
    let on =
        |h: &Harness<'_, Session>, name: &str| h.get_by_label(name).accesskit_node().is_focused();
    let buttons = [
        "Match case",
        "Whole words",
        "Regular expression",
        "Previous match (Shift+Enter, Shift+F3)",
        "Next match (Enter, F3)",
        "Close (Esc)",
    ];
    for name in buttons {
        key(&mut h, Key::Tab, Modifiers::NONE);
        assert!(on(&h, name), "{name}");
    }
    for name in buttons.iter().rev().skip(1) {
        key(&mut h, Key::Tab, Modifiers::SHIFT);
        assert!(on(&h, name), "back to {name}");
    }
    // Space and Enter press the button and the keyboard stays there; typing goes nowhere.
    h.event(Event::Text(" ".into()));
    key(&mut h, Key::Space, Modifiers::NONE);
    until(&mut h, 1);
    assert!(on(&h, "Match case"));
    h.event(Event::Text("typed".into()));
    key(&mut h, Key::Enter, Modifiers::NONE);
    until(&mut h, 2);
    assert!(on(&h, "Match case"));
    for _ in 0..4 {
        key(&mut h, Key::Tab, Modifiers::NONE);
    }
    let before = shows(&h, "1 of 2");
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert_ne!(shows(&h, "1 of 2"), before, "stepped");
    let at = shows(&h, "1 of 2");
    key(&mut h, Key::F3, Modifiers::NONE);
    assert_ne!(shows(&h, "1 of 2"), at, "F3 steps from a button too");
    assert!(on(&h, "Next match (Enter, F3)"));
    // Out of matches the arrow cannot keep the keyboard; the field gets it, not the shell.
    run(
        &mut h,
        "term.find.set",
        json!({ "pane": 1, "query": "nowhere" }),
    );
    until(&mut h, 0);
    assert!(h.get_by_role(Role::TextInput).accesskit_node().is_focused());
    // Past the last button is the shell, which does not get that Tab.
    for _ in 0..5 {
        key(&mut h, Key::Tab, Modifiers::NONE);
    }
    let grid = Id::NULL.with(("fm-terminal", 1 as fm_layout::PaneId));
    assert!(h.ctx.memory(|m| m.has_focus(grid)));
    // Close by Enter gives the shell the keyboard, but not that Enter.
    run(&mut h, "term.find.open", json!(null));
    h.run_steps(3);
    for _ in 0..4 {
        key(&mut h, Key::Tab, Modifiers::NONE);
    }
    assert!(on(&h, "Close (Esc)"));
    key(&mut h, Key::Enter, Modifiers::NONE);
    assert!(h.state().terminal_find(1).is_none(), "closed");
    std::thread::sleep(Duration::from_millis(200));
    h.state_mut().poll();
    h.run_steps(2);
    assert_eq!(screen(&h).trim_end(), clean.trim_end(), "nothing was typed");
    let cursor = h.state().terminal_snapshot(1).expect("terminal").cursor;
    h.event(Event::Text("typed".into()));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !screen(&h).contains("DONEtyped") {
        assert!(Instant::now() < deadline, "{cursor:?} {}", screen(&h));
        h.state_mut().poll();
        h.step();
        std::thread::sleep(Duration::from_millis(5));
    }
}
