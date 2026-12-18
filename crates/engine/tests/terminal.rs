//! Pane kinds and terminal panes through `Session` commands.
#![allow(clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use serde_json::json;

use fm_engine::Session;
use fm_layout::PaneKind;
use fm_vfs::VfsUri;

fn session_in(dir: &std::path::Path) -> Session {
    let mut s = Session::new().expect("session");
    let uri = VfsUri::parse(&dir.to_string_lossy()).expect("uri");
    let pane = s.layout.focused();
    s.layout.state_mut(pane).expect("pane").navigate(uri);
    s
}

fn kind_of(s: &Session) -> PaneKind {
    s.focused_kind().expect("kind")
}

fn screen_text(s: &Session, pane: u64) -> String {
    let snap = s.terminal_snapshot(pane).expect("terminal");
    snap.text_between((0, 0), (snap.rows - 1, snap.cols - 1))
}

/// Visual rows: soft-wrapped lines stay separate (selection text joins them).
#[cfg(unix)]
fn screen_rows(s: &Session, pane: u64) -> String {
    let snap = s.terminal_snapshot(pane).expect("terminal");
    (0..snap.rows)
        .map(|r| snap.text_between((r, 0), (r, snap.cols - 1)))
        .collect::<Vec<_>>()
        .join("\n")
}

fn wait_for(s: &mut Session, pane: u64, needle: &str) -> bool {
    // PowerShell can take well over 10 s to start on a busy CI runner; the wait ends as soon
    // as the text shows, so the margin costs nothing when it is fast.
    let limit = if cfg!(windows) { 45 } else { 10 };
    let deadline = Instant::now() + Duration::from_secs(limit);
    while Instant::now() < deadline {
        s.poll();
        if screen_text(s, pane).contains(needle) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn has_pty(s: &mut Session) -> bool {
    s.dispatch("pane.kind.set", &json!({"kind": "terminal"}))
        .is_ok()
}

#[test]
fn new_panes_are_files_and_unknown_kinds_are_rejected() {
    let mut s = Session::new().expect("session");
    assert_eq!(kind_of(&s), PaneKind::Files);
    for bad in [
        json!(null),
        json!("terminal"),
        json!({}),
        json!({"kind": 3}),
        json!({"kind": "floppy"}),
        json!({"kind": "terminal", "pane": "x"}),
        json!({"kind": "files", "pane": 9999}),
    ] {
        assert!(s.dispatch("pane.kind.set", &bad).is_err(), "{bad}");
    }
    assert_eq!(kind_of(&s), PaneKind::Files);
}

#[test]
fn network_kind_roots_the_pane_at_the_network_folder() {
    let mut s = Session::new().expect("session");
    s.backends
        .register(std::sync::Arc::new(fm_discovery::NetworkFs::fixed(
            fm_discovery::HostList::new(),
        )));
    s.dispatch("pane.kind.set", &json!({ "kind": "network" }))
        .expect("network");
    assert_eq!(kind_of(&s), PaneKind::Network);
    let pane = s.layout.focused();
    let st = s.layout.state(pane).expect("pane");
    assert_eq!(st.location, VfsUri::network());
}

#[test]
fn files_state_survives_a_round_trip_through_a_terminal() {
    let dir = tempfile::tempdir().expect("tmp");
    std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
    let mut s = session_in(dir.path());
    let pane = s.layout.focused();
    let before = s.layout.state(pane).expect("pane").clone();
    if !has_pty(&mut s) {
        return;
    }
    assert_eq!(kind_of(&s), PaneKind::Terminal);
    s.dispatch("pane.kind.set", &json!({"kind": "files"}))
        .expect("back");
    let after = s.layout.state(pane).expect("pane");
    assert_eq!(after.kind, PaneKind::Files);
    assert_eq!(after.location, before.location);
    assert_eq!(after.history, before.history);
    assert_eq!(after.listing, before.listing);
    assert!(
        s.terminal(pane).is_none(),
        "leaving a terminal ends its shell"
    );
}

#[cfg(unix)]
#[test]
fn terminal_starts_in_the_pane_directory_and_echoes_input() {
    let dir = tempfile::tempdir().expect("tmp");
    let canonical = std::fs::canonicalize(dir.path()).expect("canon");
    let mut s = session_in(&canonical);
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("term.input", &json!({"data": "pwd; echo fm-$((6*7))\r"}))
        .expect("input");
    assert!(wait_for(&mut s, pane, "fm-42"));
    let leaf = canonical
        .file_name()
        .expect("leaf")
        .to_string_lossy()
        .into_owned();
    assert!(screen_text(&s, pane).contains(&leaf));
}

#[test]
fn program_clipboard_writes_reach_the_host_from_the_focused_pane_only() {
    let mut s = Session::new().expect("session");
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    // The default shell is POSIX on Unix and PowerShell on Windows; `$((6*7))` is 42 in both.
    let send = if cfg!(windows) {
        "[Console]::Write([char]27 + ']52;c;aGVsbG8=' + [char]7); echo done-$((6*7))\r"
    } else {
        "printf '\\033]52;c;aGVsbG8=\\007'; echo done-$((6*7))\r"
    };
    s.dispatch("term.input", &json!({"data": send}))
        .expect("input");
    assert!(wait_for(&mut s, pane, "done-42"));
    assert_eq!(s.clipboard_out.take().as_deref(), Some("hello"));

    let other = s
        .layout
        .split(pane, fm_layout::Axis::Vertical, 0.5)
        .expect("split");
    s.layout.focus_pane(pane).expect("focus");
    s.dispatch(
        "term.input",
        &json!({"data": send.replace("done-42", "done-43").replace("6*7", "6*7+1")}),
    )
    .expect("input");
    s.layout.focus_pane(other).expect("focus");
    assert!(wait_for(&mut s, pane, "done-43"));
    assert_eq!(s.clipboard_out, None);
}

#[test]
#[cfg(unix)]
fn terminal_resize_reflows_real_shell_output() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.terminal_resize(pane, 20, 80);
    s.dispatch(
        "term.input",
        &json!({
            "data": "printf '\\033[2J\\033[Habcdefghijklmnopqrstuvwx\\r\\nREFLOW_%s\\r\\n' 42\r"
        }),
    )
    .expect("output");
    assert!(wait_for(&mut s, pane, "REFLOW_42"));
    s.terminal_resize(pane, 20, 8);
    assert!(screen_rows(&s, pane).contains("abcdefgh\nijklmnop\nqrstuvwx"));
    s.terminal_resize(pane, 20, 80);
    assert!(screen_rows(&s, pane).contains("abcdefghijklmnopqrstuvwx\nREFLOW_42"));
}

#[test]
#[cfg(unix)]
fn selection_survives_scrolling_and_copies_offscreen_history() {
    use fm_engine::term_cmds::TermSelection;
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.terminal_resize(pane, 8, 80);
    s.dispatch("term.input", &json!({
        "data": "i=0; while [ \"$i\" -lt 40 ]; do printf 'selected-row-%02d\\n' \"$i\"; i=$((i+1)); done\r"
    })).expect("output");
    assert!(wait_for(&mut s, pane, "selected-row-39"));
    s.terminal_scroll(pane, 1000);
    let top = s.terminal_snapshot(pane).expect("top");
    let mut selection = TermSelection {
        pane,
        anchor: top.buffer_cell((0, 0)),
        head: top.buffer_cell((top.rows - 1, top.cols - 1)),
    };
    s.terminal_select(Some(selection));
    s.terminal_scroll(pane, -1000);
    assert_eq!(s.terminal_selection, Some(selection));
    let bottom = s.terminal_snapshot(pane).expect("bottom");
    selection.head = bottom.buffer_cell((bottom.rows - 1, bottom.cols - 1));
    s.terminal_select(Some(selection));
    s.terminal_scroll(pane, 5);
    let offset = s
        .terminal_snapshot(pane)
        .expect("scrolled")
        .scrollback_offset;
    s.dispatch("term.copy", &json!(null)).expect("copy");
    let copied = s.clipboard_out.take().expect("clipboard");
    for row in 0..40 {
        assert!(copied.contains(&format!("selected-row-{row:02}")), "{row}");
    }
    assert_eq!(s.terminal_selection, Some(selection));
    assert_eq!(
        s.terminal_snapshot(pane).expect("after").scrollback_offset,
        offset
    );
}

#[test]
fn file_commands_are_disabled_on_a_terminal_pane() {
    let dir = tempfile::tempdir().expect("tmp");
    std::fs::write(dir.path().join("a"), b"a").expect("file");
    let mut s = session_in(dir.path());
    if !has_pty(&mut s) {
        return;
    }
    for id in [
        "file.copy",
        "file.move",
        "file.delete",
        "file.mkdir",
        "file.newfile",
        "nav.goto",
    ] {
        let spec = s.registry.get(id).expect(id);
        assert!(!(spec.enabled)(&s), "{id} must be disabled");
    }
    let spec = s.registry.get("term.input").expect("term.input");
    assert!((spec.enabled)(&s));
}

#[test]
fn a_terminal_pane_is_never_the_other_pane_destination() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    s.dispatch("pane.split.horizontal", &json!(null))
        .expect("split");
    let panes = s.layout.panes();
    let (a, b) = (panes[0], panes[1]);
    s.layout.focus_pane(b).expect("focus");
    if s.dispatch("pane.kind.set", &json!({"kind": "terminal", "pane": b}))
        .is_err()
    {
        return;
    }
    s.layout.focus_pane(a).expect("focus");
    assert!(fm_engine::file_cmds::other_pane_dir(&s).is_none());
}

#[cfg(unix)]
#[test]
fn cd_here_quotes_hostile_directory_names() {
    let dir = tempfile::tempdir().expect("tmp");
    let hostile = dir.path().join("it's; echo pwned #");
    std::fs::create_dir(&hostile).expect("mkdir");
    let mut s = session_in(dir.path());
    s.dispatch("pane.split.horizontal", &json!(null))
        .expect("split");
    let panes = s.layout.panes();
    let (files, term) = (panes[0], panes[1]);
    let hostile_uri = VfsUri::parse(&hostile.to_string_lossy()).expect("uri");
    s.layout
        .state_mut(files)
        .expect("pane")
        .navigate(hostile_uri);
    s.layout.focus_pane(term).expect("focus");
    if s.dispatch("pane.kind.set", &json!({"kind": "terminal", "pane": term}))
        .is_err()
    {
        return;
    }
    s.layout.focus_pane(term).expect("focus");
    s.dispatch("term.cd_here", &json!(null)).expect("cd_here");
    s.dispatch("term.input", &json!({"data": "echo [$PWD]\r"}))
        .expect("input");
    assert!(
        wait_for(&mut s, term, "[") && {
            let leaf = hostile
                .file_name()
                .expect("leaf")
                .to_string_lossy()
                .into_owned();
            wait_for(&mut s, term, &format!("{leaf}]"))
        }
    );
    // An injected `echo pwned` prints `pwned` on a line of its own. The echoed command
    // line also contains the word, and a row can wrap right after it (the prompt length
    // depends on the host name), so match whole lines only.
    assert!(
        !screen_text(&s, term)
            .lines()
            .any(|line| line.trim_end() == "pwned"),
        "no injected command ran"
    );
}

#[test]
fn terminal_commands_reject_bad_params_and_wrong_panes() {
    let mut s = Session::new().expect("session");
    for id in ["term.input", "term.paste"] {
        assert!(
            s.dispatch(id, &json!({"data": "x", "text": "x"})).is_err(),
            "{id} on a Files pane"
        );
    }
    assert!(s.dispatch("term.restart", &json!({"pane": 1})).is_err());
    if !has_pty(&mut s) {
        return;
    }
    assert!(s.dispatch("term.input", &json!({"data": 5})).is_err());
    assert!(s.dispatch("term.input", &json!("x")).is_err());
    assert!(s.dispatch("term.input", &json!({})).is_err());
    let big = "x".repeat(fm_engine::term_cmds::MAX_KEYS_BYTES + 1);
    assert!(s.dispatch("term.input", &json!({"data": big})).is_err());
    let huge = "x".repeat(fm_engine::term_cmds::MAX_PASTE_BYTES + 1);
    assert!(s.dispatch("term.paste", &json!({"text": huge})).is_err());
    assert!(s.dispatch("term.paste", &json!({"text": "ok"})).is_ok());
}

#[cfg(unix)]
#[test]
fn closing_a_terminal_pane_kills_its_shell() {
    let mut s = Session::new().expect("session");
    s.dispatch("pane.split.horizontal", &json!(null))
        .expect("split");
    let term = s.layout.focused();
    if !has_pty(&mut s) {
        return;
    }
    assert!(s.terminal(term).is_some());
    s.dispatch("pane.close", &json!(null)).expect("close");
    assert!(!s.has_terminals());
}

#[cfg(unix)]
#[test]
fn restart_replaces_an_exited_shell() {
    let mut s = Session::new().expect("session");
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("term.input", &json!({"data": "exit 3\r"}))
        .expect("input");
    let deadline = Instant::now() + Duration::from_secs(10);
    while fm_engine::term_cmds::exit_code(&s, pane).is_none() && Instant::now() < deadline {
        s.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert_eq!(fm_engine::term_cmds::exit_code(&s, pane), Some(3));
    s.dispatch("term.restart", &json!(null)).expect("restart");
    assert_eq!(fm_engine::term_cmds::exit_code(&s, pane), None);
}

#[cfg(unix)]
#[test]
fn exiting_the_shell_closes_the_pane_unless_it_is_the_last() {
    let mut s = Session::new().expect("session");
    s.dispatch("pane.split.horizontal", &json!(null))
        .expect("split");
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("term.input", &json!({"data": "exit\r"}))
        .expect("input");
    let deadline = Instant::now() + Duration::from_secs(10);
    while s.layout.panes().contains(&pane) && Instant::now() < deadline {
        s.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!s.layout.panes().contains(&pane), "pane closed");
    assert!(!s.has_terminals());
}

#[test]
fn copy_hands_the_selection_to_the_clipboard_slot() {
    use fm_engine::term_cmds::TermSelection;
    let mut s = Session::new().expect("session");
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("term.input", &json!({"data": "echo copy-me\r"}))
        .expect("input");
    assert!(wait_for(&mut s, pane, "copy-me\n") || wait_for(&mut s, pane, "copy-me"));
    s.dispatch("term.copy", &json!(null)).expect("noop");
    assert!(s.clipboard_out.is_none(), "nothing selected");
    s.terminal_select(Some(TermSelection {
        pane,
        anchor: (0, 0),
        head: (23, 79),
    }));
    s.dispatch("term.copy", &json!(null)).expect("copy");
    assert!(
        s.clipboard_out
            .as_deref()
            .is_some_and(|t| t.contains("copy-me"))
    );
}

#[test]
fn leaving_an_idle_terminal_ends_it_without_asking() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("pane.kind.set", &json!({"kind": "files"}))
        .expect("switch");
    assert_eq!(kind_of(&s), PaneKind::Files);
    assert!(s.terminal(pane).is_none());
    assert!(s.pending_kind.is_none());
}

#[cfg(unix)]
#[test]
fn leaving_a_busy_terminal_asks_first_and_confirm_ends_it() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("term.input", &json!({"data": "sleep 30\r"}))
        .expect("input");
    let deadline = Instant::now() + Duration::from_secs(10);
    while !s.terminal_busy(pane) && Instant::now() < deadline {
        s.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(s.terminal_busy(pane), "sleep should own the terminal");

    s.dispatch("pane.kind.set", &json!({"kind": "files"}))
        .expect("switch");
    assert_eq!(kind_of(&s), PaneKind::Terminal);
    assert_eq!(s.pending_kind, Some((pane, PaneKind::Files)));
    assert!(s.terminal(pane).is_some());

    s.dispatch("pane.kind.set", &json!({"kind": "files", "confirm": true}))
        .expect("confirmed");
    assert_eq!(kind_of(&s), PaneKind::Files);
    assert!(s.terminal(pane).is_none());
    assert!(s.pending_kind.is_none());
}

#[cfg(unix)]
#[test]
fn dropped_paths_are_pasted_quoted_without_running_anything() {
    let dir = tempfile::tempdir().expect("tmp");
    let canonical = std::fs::canonicalize(dir.path()).expect("canon");
    let mut s = session_in(&canonical);
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    let hostile = canonical.join("a b; touch pwned's");
    std::fs::write(&hostile, b"x").expect("file");
    s.dispatch(
        "term.drop_paths",
        &json!({"paths": [hostile.to_string_lossy(), "smb://host/share/x"], "pane": pane}),
    )
    .expect("drop");
    assert!(s.notice.is_some(), "the remote item is reported as skipped");
    assert!(wait_for(&mut s, pane, "pwned"));
    std::thread::sleep(Duration::from_millis(200));
    s.poll();
    assert!(!canonical.join("pwned").exists(), "nothing ran");
    let text = screen_text(&s, pane);
    assert!(text.contains("touch pwned"), "{text}");
}

#[test]
fn drop_paths_rejects_bad_params_and_remote_only_drops() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    if !has_pty(&mut s) {
        return;
    }
    for p in [
        json!(null),
        json!({}),
        json!({"paths": "x"}),
        json!({"paths": []}),
        json!({"paths": ["smb://h/s/x"]}),
        json!({"paths": vec!["/x"; 501]}),
    ] {
        assert!(s.dispatch("term.drop_paths", &p).is_err(), "{p}");
    }
}

/// Closing a pane or a workspace tab whose terminal runs a program asks first, listing the
/// program; Cancel keeps it running, Close anyway ends it. An idle shell closes unasked.
#[cfg(unix)]
#[test]
fn closing_a_busy_terminal_pane_or_tab_asks_first() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    s.dispatch("pane.split.vertical", &json!({}))
        .expect("split");
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("term.input", &json!({"data": "sleep 30\r"}))
        .expect("input");
    // Busy shows as soon as the shell forks; the child is named "sleep" only once it has
    // exec'd, a moment later.
    let named = |s: &Session| {
        cfg!(not(target_os = "linux"))
            || s.terminals
                .get(&pane)
                .and_then(|t| t.foreground_name())
                .as_deref()
                == Some("sleep")
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !(s.terminal_busy(pane) && named(&s)) && Instant::now() < deadline {
        s.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(s.terminal_busy(pane), "sleep should own the terminal");

    // Closing the pane asks; Cancel keeps both the pane and the program.
    s.dispatch("pane.close", &json!({"pane": pane}))
        .expect("close");
    let busy = s.unsaved_prompt.as_ref().map(|p| p.busy.clone());
    let busy = busy.expect("closing asks first");
    assert_eq!(busy.len(), 1, "{busy:?}");
    #[cfg(target_os = "linux")]
    assert_eq!(busy[0], "\u{201c}sleep\u{201d} in a terminal");
    s.dispatch("workspace.prompt", &json!({"choice": "cancel"}))
        .expect("cancel");
    assert!(s.layout.panes().contains(&pane));
    assert!(s.terminal_busy(pane), "cancel keeps the program running");

    // Closing the tab asks the same way.
    s.dispatch("workspace.close", &json!({}))
        .expect("close tab");
    assert!(s.unsaved_prompt.as_ref().is_some_and(|p| p.busy == busy));
    s.dispatch("workspace.prompt", &json!({"choice": "cancel"}))
        .expect("cancel");
    assert!(s.terminal_busy(pane));

    // Close anyway ends it.
    s.dispatch("pane.close", &json!({"pane": pane}))
        .expect("close");
    s.dispatch("workspace.prompt", &json!({"choice": "discard"}))
        .expect("close anyway");
    assert!(!s.layout.panes().contains(&pane));
    assert!(s.terminal(pane).is_none());
    assert!(s.unsaved_prompt.is_none());
}

/// An idle shell is nothing to lose: its pane closes without a question.
#[test]
fn closing_an_idle_terminal_pane_does_not_ask() {
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = session_in(dir.path());
    s.dispatch("pane.split.vertical", &json!({}))
        .expect("split");
    if !has_pty(&mut s) {
        return;
    }
    let pane = s.layout.focused();
    s.dispatch("pane.close", &json!({"pane": pane}))
        .expect("close");
    assert!(s.unsaved_prompt.is_none());
    assert!(!s.layout.panes().contains(&pane));
    assert!(s.terminal(pane).is_none());
}
