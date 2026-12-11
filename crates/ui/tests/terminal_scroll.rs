//! Scrolling of the terminal pane against a real shell: the history scroll bar (drag, track
//! click, nothing leaks to the selection or the application), its accessibility node and
//! actions, and the sub-line position.
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::time::{Duration, Instant};

use egui::accesskit::{Action, ActionData, ActionRequest, Role, TreeId};
use egui::{Event, Id, Modifiers, PointerButton, Pos2, pos2};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use fm_engine::term_cmds::TermSelection;
use fm_engine::{CommandSpec, Registry, Session};
use fm_layout::PaneKind;
use fm_ui::Tokens;

const BAR: &str = "Terminal history";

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

fn press(h: &mut Harness<'_, Session>, pos: Pos2, pressed: bool) {
    h.event(Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    });
    h.step();
}

fn move_to(h: &mut Harness<'_, Session>, pos: Pos2) {
    h.event(Event::PointerMoved(pos));
    h.step();
}

fn request(h: &mut Harness<'_, Session>, action: Action, data: Option<ActionData>) {
    let pane: fm_layout::PaneId = 1;
    let target_node = Id::NULL
        .with(("fm-terminal", pane))
        .with("history-bar")
        .accesskit_id();
    h.event(Event::AccessKitActionRequest(ActionRequest {
        action,
        target_tree: TreeId::ROOT,
        target_node,
        data,
    }));
    h.run_steps(3);
}

fn value(h: &Harness<'_, Session>) -> f64 {
    h.get_by_label(BAR)
        .accesskit_node()
        .numeric_value()
        .expect("value")
}

#[test]
fn bar_is_hidden_without_history_and_on_the_alternate_screen() {
    let none = terminal("seq 1 3");
    assert!(none.query_by_label(BAR).is_none(), "no history");
    let alternate = terminal("printf '\\033[?1049h'; seq 1 300");
    assert_eq!(extent(&alternate).1, 0);
    assert!(alternate.query_by_label(BAR).is_none(), "alternate screen");
    let history = terminal("seq 1 300");
    assert!(
        history.query_by_label(BAR).is_some(),
        "history shows the bar"
    );
}

#[test]
fn bar_node_reports_roles_labels_and_the_position() {
    let mut h = terminal("seq 1 300");
    let (_, len) = extent(&h);
    assert!(len > 200, "history {len}");
    let terminal_node = h.get_by_role(Role::Terminal);
    assert!(
        terminal_node
            .accesskit_node()
            .label()
            .is_some_and(|l| l.starts_with("Terminal")),
    );
    let bar = h.get_by_role(Role::ScrollBar);
    let node = bar.accesskit_node();
    assert_eq!(node.label().as_deref(), Some(BAR));
    assert_eq!(
        node.orientation(),
        Some(egui::accesskit::Orientation::Vertical)
    );
    assert_eq!(node.min_numeric_value(), Some(0.0));
    assert_eq!(node.max_numeric_value(), Some(len as f64));
    assert_eq!(
        node.numeric_value(),
        Some(len as f64),
        "live screen = newest"
    );
    assert!(node.controls().any(|c| c.role() == Role::Terminal));

    request(&mut h, Action::ScrollUp, None);
    let page = f64::from(h.state().terminal_snapshot(1).expect("snap").rows - 1);
    assert_eq!(
        value(&h),
        len as f64 - page,
        "one screen towards older output"
    );
    assert_eq!(extent(&h).0 as f64, page);
    request(&mut h, Action::ScrollDown, None);
    assert_eq!(value(&h), len as f64);

    request(
        &mut h,
        Action::SetValue,
        Some(ActionData::NumericValue(0.0)),
    );
    assert_eq!(value(&h), 0.0, "oldest row");
    assert_eq!(extent(&h).0, len);
    request(
        &mut h,
        Action::SetValue,
        Some(ActionData::NumericValue(1.0e9)),
    );
    assert_eq!(value(&h), len as f64, "clamped to the live screen");
    request(
        &mut h,
        Action::SetValue,
        Some(ActionData::NumericValue(100.0)),
    );
    assert_eq!(value(&h), 100.0);
    assert_eq!(extent(&h).0, len - 100);
}

#[test]
fn dragging_the_handle_sets_the_offset_and_a_track_click_centres_it() {
    let mut h = terminal("seq 1 300");
    let (_, len) = extent(&h);
    let track = h.get_by_label(BAR).rect();
    let rows = f32::from(h.state().terminal_snapshot(1).expect("snap").rows);
    let thumb_h = (track.height() * rows / (rows + len as f32)).clamp(24.0, track.height());
    let span = track.height() - thumb_h;
    let x = track.center().x;
    // At the live screen the handle is flush with the bottom of the track.
    let grab_y = track.bottom() - thumb_h / 2.0;
    move_to(&mut h, pos2(x, grab_y));
    press(&mut h, pos2(x, grab_y), true);
    let target_y = track.top() + span / 2.0 + thumb_h / 2.0;
    move_to(&mut h, pos2(x, target_y));
    press(&mut h, pos2(x, target_y), false);
    h.run_steps(2);
    let (offset, _) = extent(&h);
    let expected = len as f32 / 2.0;
    assert!(
        (offset as f32 - expected).abs() <= 2.0,
        "half way: offset {offset}, expected about {expected}"
    );

    // A click on the empty track centres the handle on the pointer.
    let click_y = track.top() + thumb_h / 2.0 + 2.0;
    move_to(&mut h, pos2(x, click_y));
    press(&mut h, pos2(x, click_y), true);
    press(&mut h, pos2(x, click_y), false);
    h.run_steps(2);
    let (offset, _) = extent(&h);
    assert!(
        offset as f32 > len as f32 * 0.9,
        "near the oldest row: {offset}/{len}"
    );
}

#[test]
fn pressing_the_bar_keeps_the_selection_and_sends_no_mouse_report() {
    // The application asks for mouse reports; the bar must not leak any.
    let mut h = terminal("seq 1 300; printf '\\033[?1000h\\033[?1006h'");
    assert!(
        h.state()
            .terminal_snapshot(1)
            .expect("snap")
            .mouse
            .enabled()
    );
    let (_, len) = extent(&h);
    let selection = TermSelection {
        pane: 1,
        anchor: (len + 2, 1),
        head: (len + 4, 3),
    };
    h.state_mut().terminal_select(Some(selection));
    h.state_mut().registry = Registry::from_specs(vec![CommandSpec {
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
    let track = h.get_by_label(BAR).rect();
    let at = pos2(track.center().x, track.bottom() - 6.0);
    move_to(&mut h, at);
    press(&mut h, at, true);
    move_to(&mut h, pos2(at.x, at.y - 80.0));
    press(&mut h, pos2(at.x, at.y - 80.0), false);
    h.run_steps(2);
    assert!(extent(&h).0 > 0, "the handle moved the view");
    assert_eq!(h.state().terminal_selection, Some(selection));
    assert!(
        h.state().clipboard_outbox.is_none(),
        "no mouse report: {:?}",
        h.state().clipboard_outbox
    );
}

#[test]
fn typing_returns_to_the_live_screen_without_a_leftover_fraction() {
    let mut h = terminal("seq 1 300");
    request(
        &mut h,
        Action::SetValue,
        Some(ActionData::NumericValue(100.5)),
    );
    assert!(extent(&h).0 > 0);
    h.state_mut()
        .dispatch_or_notice("term.input", &serde_json::json!({ "data": "x" }));
    h.run_steps(3);
    assert_eq!(extent(&h).0, 0);
    let (_, len) = extent(&h);
    assert_eq!(value(&h), len as f64);
}

#[test]
fn a_drag_held_past_the_top_scrolls_and_extends_the_selection() {
    let mut h = terminal("seq 1 300");
    let (_, len) = extent(&h);
    let rows = h.state().terminal_snapshot(1).expect("snap").rows;
    let start = pos2(200.0, 60.0);
    move_to(&mut h, start);
    press(&mut h, start, true);
    // Inside the view nothing scrolls.
    move_to(&mut h, pos2(260.0, 100.0));
    assert_eq!(extent(&h).0, 0);
    let anchor = h.state().terminal_selection.expect("selecting").anchor;
    // Held above the window: the view keeps scrolling while the pointer stays still.
    move_to(&mut h, pos2(260.0, -60.0));
    let mut heads = Vec::new();
    for _ in 0..12 {
        h.step();
        heads.push(h.state().terminal_selection.expect("selecting").head.0);
    }
    let (offset, _) = extent(&h);
    assert!(
        offset > usize::from(rows),
        "scrolled past a screen: {offset}"
    );
    assert!(heads.windows(2).all(|w| w[1] <= w[0]), "{heads:?}");
    let selection = h.state().terminal_selection.expect("selecting");
    assert_eq!(selection.anchor, anchor, "the anchor stays");
    assert!(
        selection.head.0 + usize::from(rows) < anchor.0,
        "{selection:?}"
    );
    press(&mut h, pos2(260.0, -60.0), false);
    let copied = h.state().terminal_selection.expect("kept");
    assert_eq!(copied.anchor, anchor);
    // Pulled back inside, the drag stops scrolling.
    let (before, _) = extent(&h);
    h.run_steps(5);
    assert_eq!(extent(&h).0, before, "released: no more scrolling ({len})");
}
