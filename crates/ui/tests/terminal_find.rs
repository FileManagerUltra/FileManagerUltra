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
    h.query_by_label(label).is_some()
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
