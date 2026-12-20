//! The terminal pane for screen readers, against a real shell: the terminal node, one text
//! run per visible row, the caret and selection, the live region that speaks new output and
//! the exit banner.
#![cfg(unix)]
#![allow(clippy::expect_used)]

use std::time::{Duration, Instant};

use egui::accesskit::{Action, NodeId, Role};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use fm_engine::Session;
use fm_engine::term_cmds::TermSelection;
use fm_layout::PaneKind;
use fm_ui::Tokens;

fn harness() -> Harness<'static, Session> {
    let mut session = Session::default();
    session.registry = Session::new().expect("session").registry;
    session.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
    session.ensure_terminal(1).expect("shell");
    let tokens = Tokens::dark();
    Harness::builder()
        .with_size(egui::vec2(640.0, 340.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                // The shell's prompt and CJK text use glyphs the test fonts lack.
                ui.ctx()
                    .set_missing_glyph_policy(egui::MissingGlyphPolicy::Tofu);
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::terminal::show(ui, s, 1, &tokens, true);
            },
            session,
        )
}

/// What the live regions said: each change of a region to a non-empty text, as a screen
/// reader hears it (a region keeps its text until the next announcement).
#[derive(Default)]
struct Heard(String, std::collections::HashMap<String, String>);

impl Heard {
    fn collect(&mut self, h: &Harness<'_, Session>) {
        for node in h.query_all_by_role(Role::Status) {
            let label = node.accesskit_node().label().unwrap_or_default();
            let id = format!("{:?}", node.accesskit_node().id());
            if self.1.get(&id) == Some(&label) {
                continue;
            }
            if !label.is_empty() {
                self.0.push_str(&label);
                self.0.push('\n');
            }
            self.1.insert(id, label);
        }
    }
}

/// Run frames and polls for `secs`, or until `done` holds, collecting what is announced.
fn run_for(
    h: &mut Harness<'_, Session>,
    heard: &mut Heard,
    secs: f32,
    mut done: impl FnMut(&Harness<'_, Session>, &Heard) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs_f32(secs);
    while Instant::now() < deadline {
        h.state_mut().poll();
        h.step();
        heard.collect(h);
        if done(h, heard) {
            return;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
}

/// A terminal whose shell has printed `body` and idles; `heard` is what was announced on the
/// way. Nothing is drawn until the marker line is complete.
fn terminal(body: &str) -> (Harness<'static, Session>, Heard) {
    let mut h = harness();
    let mut heard = Heard::default();
    // Typing before the prompt is drawn would put the submitted line on the wrong row.
    run_for(&mut h, &mut heard, 1.5, |_, _| false);
    heard = Heard::default();
    h.state_mut().dispatch_or_notice(
        "term.input",
        &serde_json::json!({ "data": format!("{body}; printf 'DO%sE' N; exec sleep 1000\n") }),
    );
    run_for(&mut h, &mut heard, 10.0, |h, _| {
        h.state()
            .terminal_snapshot(1)
            .is_some_and(|s| (0..s.rows).any(|r| row_text(&s, r).starts_with("DONE")))
    });
    // Let the announcer's quiet period pass so the whole announcement is heard.
    run_for(&mut h, &mut heard, 1.0, |_, _| false);
    (h, heard)
}

fn row_text(snap: &fm_term::Snapshot, row: u16) -> String {
    (0..snap.cols)
        .filter_map(|c| snap.cell(row, c))
        .filter(|c| !c.wide_continuation)
        .map(|c| {
            if c.text.is_empty() {
                " "
            } else {
                c.text.as_str()
            }
        })
        .collect::<String>()
        .trim_end()
        .to_string()
}

fn runs(h: &Harness<'_, Session>) -> Vec<(NodeId, String)> {
    h.query_all_by_role(Role::TextRun)
        .map(|n| {
            (
                n.accesskit_node().locate().0,
                n.accesskit_node().value().unwrap_or_default(),
            )
        })
        .collect()
}

fn joined(h: &Harness<'_, Session>) -> String {
    runs(h).into_iter().map(|(_, v)| v).collect()
}

fn value_of(h: &Harness<'_, Session>, id: NodeId) -> String {
    runs(h)
        .into_iter()
        .find(|(n, _)| *n == id)
        .map(|(_, v)| v)
        .expect("run")
}

fn selection(h: &Harness<'_, Session>) -> egui::accesskit::TextSelection {
    *h.get_by_role(Role::Terminal)
        .accesskit_node()
        .data()
        .text_selection()
        .expect("text selection")
}

#[test]
fn the_terminal_has_the_terminal_role_and_a_name() {
    let (h, _) = terminal("echo hi");
    let label = h
        .get_by_role(Role::Terminal)
        .accesskit_node()
        .label()
        .expect("label");
    assert!(
        label == "Terminal" || label.starts_with("Terminal, "),
        "{label}"
    );
}

#[test]
fn every_visible_row_is_a_text_run_in_screen_order() {
    let (h, _) = terminal("printf 'alpha\\nbeta  \\n\\ngamma\\n'");
    let text = joined(&h);
    assert!(text.contains("alpha\nbeta\n\ngamma\nDONE"), "{text:?}");
    let snap = h.state().terminal_snapshot(1).expect("snapshot");
    assert_eq!(runs(&h).len(), usize::from(snap.rows));
}

#[test]
fn soft_wrapped_rows_continue_the_line_and_hard_ends_end_it() {
    let (h, _) = terminal("printf 'y%.0s' $(seq 1 300); printf '\\n'");
    let text = joined(&h);
    assert!(
        text.contains(&format!("{}\n", "y".repeat(300))),
        "wrapped rows are one line: {text:?}"
    );
}

#[test]
fn wide_characters_count_as_one_character() {
    let (h, _) = terminal("printf 'a\\344\\270\\226b\\n'");
    let node = h
        .query_all_by_role(Role::TextRun)
        .find(|n| {
            n.accesskit_node()
                .value()
                .is_some_and(|v| v.starts_with("a世b"))
        })
        .expect("the row");
    let data = node.accesskit_node().data();
    assert_eq!(data.character_lengths().get(..4), Some(&[1u8, 3, 1, 1][..]));
    let widths = data.character_widths().expect("widths");
    let cell = widths.first().copied().expect("width");
    assert_eq!(widths.get(..3), Some(&[cell, cell * 2.0, cell][..]));
}

#[test]
fn hostile_output_never_reaches_the_tree() {
    let (h, heard) = terminal("printf 'a\\342\\200\\256b\\342\\201\\246c\\n'");
    for text in [joined(&h), heard.0] {
        assert!(!text.contains(['\u{202E}', '\u{2066}']), "{text:?}");
    }
}

#[test]
fn the_caret_sits_at_the_cursor() {
    let (h, _) = terminal("echo one");
    let sel = selection(&h);
    assert_eq!(sel.anchor, sel.focus, "a caret is a collapsed selection");
    let row = value_of(&h, sel.anchor.node);
    assert_eq!(row, "DONE\n");
    assert_eq!(sel.anchor.character_index, 4);
}

#[test]
fn a_selection_in_the_view_is_the_text_selection() {
    let (mut h, _) = terminal("printf 'alpha\\nbeta\\n'");
    let snap = h.state().terminal_snapshot(1).expect("snapshot");
    let row = (0..snap.rows)
        .find(|&r| row_text(&snap, r) == "alpha")
        .expect("alpha row");
    h.state_mut().terminal_selection = Some(TermSelection {
        pane: 1,
        anchor: snap.buffer_cell((row, 1)),
        head: snap.buffer_cell((row + 1, 2)),
    });
    h.run_steps(2);
    let sel = selection(&h);
    assert_eq!(value_of(&h, sel.anchor.node), "alpha\n");
    assert_eq!(sel.anchor.character_index, 1);
    assert_eq!(value_of(&h, sel.focus.node), "beta\n");
    assert_eq!(sel.focus.character_index, 3);
}

#[test]
fn new_output_is_announced_without_the_typed_command() {
    let (mut h, mut heard) = terminal("printf 'hello\\nworld\\n'");
    run_for(&mut h, &mut heard, 3.0, |_, heard| {
        heard.0.contains("world")
    });
    assert!(heard.0.contains("hello\nworld"), "{:?}", heard.0);
    assert!(
        !heard.0.contains("printf"),
        "the typed line is not read: {:?}",
        heard.0
    );
    assert!(
        !heard.0.contains("DONE"),
        "the line being edited is not read: {:?}",
        heard.0
    );
}

#[test]
fn an_announcement_stays_readable_and_the_same_text_can_repeat() {
    let (mut h, mut heard) = terminal("printf 'once\\n'");
    run_for(&mut h, &mut heard, 3.0, |_, heard| heard.0.contains("once"));
    assert!(heard.0.contains("once"));
    // Windows screen readers fetch the text after the change event: it must still be there.
    h.run_steps(3);
    let now: Vec<_> = h
        .query_all_by_role(Role::Status)
        .filter_map(|n| n.accesskit_node().label())
        .filter(|l| !l.is_empty())
        .collect();
    assert_eq!(now.len(), 1, "{now:?}");
    assert!(now[0].contains("once"), "{now:?}");
    let before = heard.0.matches("once").count();
    h.state_mut()
        .dispatch("term.read_output", &serde_json::Value::Null)
        .expect("read output");
    run_for(&mut h, &mut heard, 3.0, |_, heard| {
        heard.0.matches("once").count() > before
    });
    assert!(heard.0.matches("once").count() > before, "{:?}", heard.0);
}

#[test]
fn with_announcing_off_nothing_is_spoken() {
    let mut h = harness();
    h.state_mut().prefs.terminal_announce_output = false;
    let mut heard = Heard::default();
    h.state_mut().dispatch_or_notice(
        "term.input",
        &serde_json::json!({ "data": "printf 'quiet\\n'; exec sleep 1000\n" }),
    );
    run_for(&mut h, &mut heard, 2.0, |_, _| false);
    assert!(joined(&h).contains("quiet"), "still readable by review");
    assert_eq!(heard.0, "");
}

#[test]
fn the_alternate_screen_is_not_announced() {
    let (mut h, mut heard) = terminal("printf '\\033[?1049h'; seq 1 30; printf 'inalt\\n'");
    run_for(&mut h, &mut heard, 2.0, |_, _| false);
    assert!(!heard.0.contains("inalt"), "{:?}", heard.0);
    assert!(
        joined(&h).contains("inalt"),
        "the visible screen is still readable"
    );
}

#[test]
fn the_exit_is_announced_and_the_restart_button_is_named_and_focusable() {
    let mut h = harness();
    let mut heard = Heard::default();
    run_for(&mut h, &mut heard, 2.0, |_, _| false);
    h.state_mut()
        .dispatch_or_notice("term.input", &serde_json::json!({ "data": "exit 3\n" }));
    run_for(&mut h, &mut heard, 10.0, |_, heard| {
        heard.0.contains("Process exited")
    });
    assert!(heard.0.contains("Process exited (code 3)"), "{:?}", heard.0);
    let button = h.get_by_label("Restart");
    assert_eq!(button.accesskit_node().role(), Role::Button);
    assert!(
        button
            .accesskit_node()
            .data()
            .supports_action(Action::Focus)
    );
}
