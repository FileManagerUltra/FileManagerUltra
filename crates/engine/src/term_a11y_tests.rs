use std::time::{Duration, Instant};

use fm_term::Emulator;
use serde_json::json;

use crate::session::Session;
use crate::term_a11y_cmds::{Announcer, MAX_ANNOUNCE_CHARS, MAX_WAIT, MIN_GAP, QUIET, Rows};

fn ms(t0: Instant, n: u64) -> Instant {
    t0 + Duration::from_millis(n)
}

/// A shell prompt on an otherwise empty screen, looked at once; its line counts as typed.
fn at_prompt() -> (Emulator, Announcer, Instant) {
    let mut e = Emulator::new(8, 40);
    let mut a = Announcer::default();
    let t0 = Instant::now();
    e.feed(b"user@host:~$ ");
    a.step(&mut e, t0, true);
    submit(&e, &mut a);
    (e, a, t0)
}

/// The line the cursor is on was just typed by the user.
fn submit(e: &Emulator, a: &mut Announcer) {
    let row = Rows::cursor_abs_row(e).expect("primary screen");
    a.note_submitted((row, row));
}

/// Feed `bytes` at `at` ms and look once at the end of the burst and once after it went quiet.
fn burst(e: &mut Emulator, a: &mut Announcer, t0: Instant, at: u64, bytes: &[u8], publish: bool) {
    e.feed(bytes);
    a.note_activity();
    a.step(e, ms(t0, at), publish);
    a.step(e, ms(t0, at + 2 * QUIET.as_millis() as u64), publish);
}

fn lines(range: std::ops::RangeInclusive<usize>) -> Vec<u8> {
    range
        .map(|i| format!("line {i}\r\n"))
        .collect::<String>()
        .into_bytes()
}

#[test]
fn ls_like_output_is_announced_once_without_the_command_line() {
    let (mut e, mut a, t0) = at_prompt();
    e.feed(b"ls\r\nfile1  file2\r\nfile3\r\nuser@host:~$ ");
    a.note_activity();
    a.step(&mut e, ms(t0, 10), true);
    assert_eq!(a.take_pending(), None, "still within the quiet period");
    a.step(&mut e, ms(t0, 10 + QUIET.as_millis() as u64), true);
    assert_eq!(a.take_pending().as_deref(), Some("file1  file2\nfile3"));
    a.step(&mut e, ms(t0, 2_000), true);
    assert_eq!(a.take_pending(), None, "nothing is announced twice");
}

#[test]
fn a_pasted_command_that_wraps_is_not_read() {
    // Submitted before its echo arrives, so only the prompt's row is known to be typed.
    let (mut e, mut a, t0) = at_prompt();
    let command = "echo one two three four five six seven eight nine ten eleven twelve";
    let echo = format!("{command}\r\nresult\r\nuser@host:~$ ");
    burst(&mut e, &mut a, t0, 10, echo.as_bytes(), true);
    assert_eq!(a.take_pending().as_deref(), Some("result"));

    // The same when a look falls in the middle of the echo.
    submit(&e, &mut a);
    let (first, rest) = echo.split_at(60);
    burst(&mut e, &mut a, t0, 2_000, first.as_bytes(), true);
    assert_eq!(a.take_pending(), None);
    burst(&mut e, &mut a, t0, 4_000, rest.as_bytes(), true);
    assert_eq!(a.take_pending().as_deref(), Some("result"));
}

#[test]
fn a_progress_bar_is_read_once_it_completes_not_while_it_updates() {
    let (mut e, mut a, t0) = at_prompt();
    e.feed(b"run\r\nprogress 10%\rprogress 50%\rprogress 100%");
    a.note_activity();
    a.step(&mut e, ms(t0, 400), true);
    assert_eq!(
        a.take_pending(),
        None,
        "the line at the cursor is still being edited"
    );
    e.feed(b"\r\ndone\r\nuser@host:~$ ");
    a.note_activity();
    a.step(&mut e, ms(t0, 1_000), true);
    a.step(&mut e, ms(t0, 1_300), true);
    assert_eq!(a.take_pending().as_deref(), Some("progress 100%\ndone"));
}

#[test]
fn a_continuous_stream_is_announced_after_the_longest_wait() {
    let (mut e, mut a, t0) = at_prompt();
    let mut now = t0;
    let mut heard = Vec::new();
    for i in 0..30u64 {
        now = ms(t0, 100 * (i + 1));
        e.feed(format!("tick {i}\r\n").as_bytes());
        a.note_activity();
        a.step(&mut e, now, true);
        heard.extend(a.take_pending());
    }
    assert!(
        !heard.is_empty(),
        "output that never goes quiet is still announced"
    );
    assert!(heard.len() <= 7, "{} announcements in 3 s", heard.len());
    let _ = (now, MAX_WAIT);
}

#[test]
fn a_flood_gives_at_most_two_short_announcements_a_second() {
    let mut e = Emulator::new(8, 80);
    let mut a = Announcer::default();
    let t0 = Instant::now();
    a.step(&mut e, t0, true);
    let mut heard = Vec::new();
    // 100 000 lines over three simulated seconds, looked at every 30 ms.
    for chunk in 0..100u64 {
        let first = usize::try_from(chunk * 1000 + 1).unwrap_or(1);
        e.feed(&lines(first..=first + 999));
        a.note_activity();
        a.step(&mut e, ms(t0, 30 * (chunk + 1)), true);
        heard.extend(a.take_pending());
    }
    a.step(&mut e, ms(t0, 10_000), true);
    heard.extend(a.take_pending());
    assert!(!heard.is_empty());
    assert!(heard.len() <= 7, "{} announcements in 3 s", heard.len());
    for text in &heard {
        assert!(text.chars().count() <= MAX_ANNOUNCE_CHARS, "{}", text.len());
    }
    assert!(
        heard.iter().any(|t| t.contains("more lines")),
        "a cut announcement says how much it left out"
    );
}

#[test]
fn announcements_are_cut_at_a_line_and_say_how_many_lines_remain() {
    let (mut e, mut a, t0) = at_prompt();
    burst(
        &mut e,
        &mut a,
        t0,
        400,
        &[b"\r\n".as_slice(), &lines(1..=300)].concat(),
        true,
    );
    let text = a.take_pending().expect("announcement");
    assert!(text.chars().count() <= MAX_ANNOUNCE_CHARS);
    assert!(text.starts_with("line "));
    let (body, tail) = text.rsplit_once('\n').expect("tail");
    assert!(
        tail.starts_with("and ") && tail.ends_with(" more lines"),
        "{tail}"
    );
    assert!(body.lines().all(|l| l.starts_with("line ")));
}

#[test]
fn the_alternate_screen_is_silent_and_output_after_it_counts_again() {
    let (mut e, mut a, t0) = at_prompt();
    e.feed(b"\r\n\x1b[?1049h");
    for i in 0..5 {
        burst(&mut e, &mut a, t0, 400 + 1_000 * i, &lines(1..=40), true);
        assert_eq!(a.take_pending(), None);
    }
    e.feed(b"\x1b[?1049l");
    burst(&mut e, &mut a, t0, 6_000, b"", true);
    assert_eq!(
        a.take_pending(),
        None,
        "leaving the program announces nothing old"
    );
    burst(&mut e, &mut a, t0, 8_000, b"back\r\nuser@host:~$ ", true);
    assert_eq!(a.take_pending().as_deref(), Some("back"));
}

#[test]
fn with_announcing_off_nothing_is_queued_but_read_output_still_has_it() {
    let (mut e, mut a, t0) = at_prompt();
    burst(
        &mut e,
        &mut a,
        t0,
        500,
        b"\r\nquiet text\r\nuser@host:~$ ",
        false,
    );
    assert_eq!(a.take_pending(), None);
    a.replay();
    assert_eq!(a.take_pending().as_deref(), Some("quiet text"));
}

#[test]
fn replay_without_output_says_so() {
    let mut a = Announcer::default();
    a.replay();
    assert_eq!(a.take_pending().as_deref(), Some("No output"));
}

#[test]
fn a_repaint_after_a_resize_is_not_announced_again() {
    let (mut e, mut a, t0) = at_prompt();
    burst(
        &mut e,
        &mut a,
        t0,
        500,
        b"\r\nalpha\r\nbeta\r\nuser@host:~$ ",
        true,
    );
    assert_eq!(a.take_pending().as_deref(), Some("alpha\nbeta"));
    // The terminal repaints everything after a resize, as ConPTY does.
    a.note_resize(ms(t0, 2_000));
    e.feed(b"\x1b[2J\x1b[H\r\nalpha\r\nbeta\r\nuser@host:~$ ");
    a.note_activity();
    a.step(&mut e, ms(t0, 2_100), true);
    a.step(&mut e, ms(t0, 4_000), true);
    assert_eq!(a.take_pending(), None);
}

#[test]
fn identical_rows_are_not_announced_twice_after_the_cursor_moves_back() {
    let (mut e, mut a, t0) = at_prompt();
    burst(
        &mut e,
        &mut a,
        t0,
        500,
        b"\r\nalpha\r\nbeta\r\nuser@host:~$ ",
        true,
    );
    assert_eq!(a.take_pending().as_deref(), Some("alpha\nbeta"));
    submit(&e, &mut a);
    burst(
        &mut e,
        &mut a,
        t0,
        2_000,
        b"\x1b[2;1Halpha\r\nbeta\r\nuser@host:~$ ",
        true,
    );
    assert_eq!(a.take_pending(), None);
}

#[test]
fn hostile_output_is_sanitised_before_it_is_queued() {
    let (mut e, mut a, t0) = at_prompt();
    let bytes = "\r\nevil \u{202E}txt\u{2066}\u{200F}\u{85}end\r\nuser@host:~$ ";
    burst(&mut e, &mut a, t0, 500, bytes.as_bytes(), true);
    assert_eq!(a.take_pending().as_deref(), Some("evil txtend"));
}

#[test]
fn exit_is_announced_once_for_the_focused_terminal_only() {
    let mut a = Announcer::default();
    a.exited(3, true);
    assert_eq!(a.take_pending().as_deref(), Some("Process exited (code 3)"));
    a.exited(3, true);
    assert_eq!(a.take_pending(), None);
    let mut b = Announcer::default();
    b.exited(0, false);
    assert_eq!(b.take_pending(), None);
}

#[test]
fn the_minimum_gap_holds_back_the_second_announcement() {
    let (mut e, mut a, t0) = at_prompt();
    e.feed(b"\r\none\r\nuser@host:~$ ");
    a.note_activity();
    a.step(&mut e, ms(t0, 400), true);
    a.step(&mut e, ms(t0, 600), true);
    assert_eq!(a.take_pending().as_deref(), Some("one"));
    submit(&e, &mut a);
    e.feed(b"\r\ntwo\r\nuser@host:~$ ");
    a.note_activity();
    a.step(&mut e, ms(t0, 600), true);
    a.step(&mut e, ms(t0, 600 + QUIET.as_millis() as u64 + 1), true);
    assert_eq!(a.take_pending(), None, "inside the minimum gap");
    a.step(&mut e, ms(t0, 600 + MIN_GAP.as_millis() as u64 + 1), true);
    assert_eq!(a.take_pending().as_deref(), Some("two"));
}

#[test]
fn read_output_refuses_other_panes_and_bad_params() {
    let mut s = Session::new().expect("session");
    // A Files pane, named explicitly or by default.
    let files = s.layout.focused();
    assert!(
        s.dispatch("term.read_output", &json!({"pane": files}))
            .is_err()
    );
    assert!(
        s.dispatch("term.read_output", &json!({"pane": "x"}))
            .is_err()
    );
    assert!(
        s.dispatch("term.read_output", &json!({"pane": -1}))
            .is_err()
    );
    assert!(s.dispatch("term.read_output", &json!([1, 2])).is_err());
    assert!(s.dispatch("term.read_output", &json!("nope")).is_err());
    assert!(s.take_announcement(files).is_none());
}

#[cfg(unix)]
mod real_shell {
    use super::*;

    fn terminal_session() -> Option<(Session, u64)> {
        let mut s = Session::new().ok()?;
        let pane = s.layout.focused();
        s.dispatch("pane.kind.set", &json!({"kind": "terminal"}))
            .ok()?;
        Some((s, pane))
    }

    fn wait_for(
        s: &mut Session,
        pane: u64,
        secs: u64,
        mut done: impl FnMut(&str) -> bool,
    ) -> String {
        let deadline = Instant::now() + Duration::from_secs(secs);
        let mut heard = String::new();
        while Instant::now() < deadline {
            s.poll();
            if let Some(text) = s.take_announcement(pane) {
                heard.push_str(&text);
                heard.push('\n');
            }
            if done(&heard) {
                break;
            }
            std::thread::sleep(Duration::from_millis(15));
        }
        heard
    }

    #[test]
    fn a_typed_command_is_announced_by_its_output_alone() {
        let Some((mut s, pane)) = terminal_session() else {
            return;
        };
        // Let the shell's start-up output settle and be heard.
        let _ = wait_for(&mut s, pane, 3, |_| false);
        s.dispatch(
            "term.input",
            &json!({"data": "echo hello-from-the-shell\r", "pane": pane}),
        )
        .expect("input");
        let heard = wait_for(&mut s, pane, 10, |h| h.contains("hello-from-the-shell"));
        assert!(
            heard.lines().any(|l| l.trim() == "hello-from-the-shell"),
            "heard: {heard:?}"
        );
        assert!(
            !heard.contains("echo hello-from-the-shell"),
            "the typed line is not read back: {heard:?}"
        );
        // And it can be heard again on request.
        s.dispatch("term.read_output", &json!({}))
            .expect("read_output");
        assert!(
            s.take_announcement(pane)
                .is_some_and(|t| t.contains("hello-from-the-shell"))
        );
    }

    #[test]
    fn the_shell_exiting_is_announced_with_its_code() {
        let Some((mut s, pane)) = terminal_session() else {
            return;
        };
        let _ = wait_for(&mut s, pane, 2, |_| false);
        s.dispatch("term.input", &json!({"data": "exit 3\r", "pane": pane}))
            .expect("input");
        let heard = wait_for(&mut s, pane, 10, |h| h.contains("Process exited"));
        assert!(
            heard.contains("Process exited (code 3)"),
            "heard: {heard:?}"
        );
    }
}
