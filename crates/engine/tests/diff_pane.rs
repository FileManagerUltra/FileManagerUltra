#![allow(clippy::unwrap_used, clippy::expect_used)]
//! The Content pane's diff: preview first, navigation commands, hostile params.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use fm_engine::diff_cmds::{DiffStatus, Outcome};
use fm_engine::{Params, Session};
use fm_layout::PaneKind;
use serde_json::json;

fn git(dir: &Path, args: &[&str]) {
    let ok = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@t"])
        .args(args)
        .current_dir(dir)
        .status()
        .unwrap()
        .success();
    assert!(ok, "git {args:?}");
}

fn exit_timeout(what: &str) -> ! {
    eprintln!("timed out: {what}");
    std::process::exit(101)
}

fn pump(s: &mut Session, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        s.poll();
        if done(s) {
            return;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    exit_timeout(what)
}

fn open_in_content(s: &mut Session, path: &Path) -> u64 {
    let dir = fm_vfs::VfsUri::parse(&path.parent().unwrap().to_string_lossy()).unwrap();
    let files = s.layout.focused();
    s.layout.state_mut(files).unwrap().navigate(dir.clone());
    s.ensure_read(dir).unwrap();
    pump(s, "listing", |s| s.pane_view_ready(files));
    let uri = fm_vfs::VfsUri::parse(&path.to_string_lossy()).unwrap();
    s.dispatch("content.open", &json!({ "uri": uri.to_string() }))
        .unwrap();
    s.layout
        .panes()
        .into_iter()
        .find(|p| s.pane_kind(*p) == Some(PaneKind::Content))
        .unwrap()
}

fn repo(committed: &str, working: &str) -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    let d = tmp.path();
    git(d, &["init", "-q", "-b", "main"]);
    std::fs::write(d.join("a.txt"), committed).unwrap();
    git(d, &["add", "."]);
    git(d, &["commit", "-q", "-m", "i"]);
    std::fs::write(d.join("a.txt"), working).unwrap();
    tmp
}

#[test]
fn a_modified_file_opens_in_the_preview_and_its_diff_navigates() {
    let tmp = repo("1\n2\n3\n4\n5\n6\n7\n8\n", "1\nX\n3\n4\n5\n6\n7\nY\n");
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    pump(&mut s, "diff available", |s| s.pane_diff(pane).is_some());
    for _ in 0..10 {
        s.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    // Only the Git pane opens a diff by itself; from Files the preview comes first.
    assert!(!s.pane_diff(pane).unwrap().active);
    s.dispatch("content.diff.toggle", &json!({"show": true}))
        .unwrap();
    let mut model = None;
    pump(&mut s, "diff ready", |s| {
        if let Some(DiffStatus::Ready(o)) = s.diff_view(pane).map(|v| v.status.clone())
            && let Outcome::Text(m) = o.as_ref()
        {
            model = Some(m.clone());
            return true;
        }
        false
    });
    assert_eq!(model.unwrap().changes.len(), 2);

    let current = |s: &Session| s.pane_diff(pane).unwrap().state.current;
    s.dispatch("content.diff.next", &json!({})).unwrap();
    s.dispatch("content.diff.next", &json!({})).unwrap();
    assert_eq!(current(&s), 1);
    s.dispatch("content.diff.prev", &json!({})).unwrap();
    assert_eq!(current(&s), 0);
    // Following a hand scroll: the current change moves, the view is not asked to jump.
    let jumps = s.pane_diff(pane).unwrap().state.jumps;
    s.dispatch("content.diff.current", &json!({"index": 1}))
        .unwrap();
    assert_eq!(current(&s), 1);
    assert_eq!(s.pane_diff(pane).unwrap().state.jumps, jumps);
    for bad in [
        json!({"index": 2}),
        json!({"index": -1}),
        json!({}),
        json!({"index": "1"}),
    ] {
        assert!(s.dispatch("content.diff.current", &bad).is_err(), "{bad}");
    }
    assert_eq!(current(&s), 1);
    s.dispatch("content.diff.prev", &json!({})).unwrap();
    assert_eq!(current(&s), 0);
    s.dispatch("content.diff.mode", &json!({"mode": "unified"}))
        .unwrap();
    s.dispatch("content.diff.eol", &Params::Null).unwrap();

    // The user's choice sticks until the selection changes.
    s.dispatch("content.diff.toggle", &json!({})).unwrap();
    s.poll();
    assert!(!s.pane_diff(pane).unwrap().active);
    s.dispatch("content.diff.toggle", &json!({})).unwrap();
    assert!(s.pane_diff(pane).unwrap().active);
}

#[test]
fn an_unmodified_file_shows_the_preview_until_diff_is_chosen() {
    let tmp = repo("same\n", "same\n");
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    pump(&mut s, "diff available", |s| s.pane_diff(pane).is_some());
    for _ in 0..10 {
        s.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(!s.pane_diff(pane).unwrap().active);
    s.dispatch("content.diff.toggle", &json!({"show": true}))
        .unwrap();
    pump(&mut s, "no changes", |s| {
        matches!(
            s.diff_view(pane).map(|v| v.status.clone()),
            Some(DiffStatus::Ready(o)) if matches!(o.as_ref(), Outcome::Text(m) if m.identical())
        )
    });
}

#[test]
fn a_file_outside_a_repository_has_no_diff() {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.txt"), "x\n").unwrap();
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    for _ in 0..10 {
        s.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(s.pane_diff(pane).is_none());
    assert!(s.dispatch("content.diff.toggle", &json!({})).is_err());
}

#[test]
fn hostile_params_are_rejected() {
    let tmp = repo("a\n", "b\n");
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    pump(&mut s, "diff available", |s| s.pane_diff(pane).is_some());
    for (id, p) in [
        ("content.diff.mode", json!({"mode": "bogus"})),
        ("content.diff.toggle", json!({"show": "yes"})),
        ("content.diff.rev", json!({})),
        ("content.diff.rev", json!({"rev": "--output=x"})),
        ("content.diff.rev", json!({"rev": ""})),
        ("content.diff.rev", json!({"rev": 5})),
        ("content.diff.next", json!({"pane": 9999})),
        ("content.diff.swap", json!({})),
        ("content.diff.swap", json!({"pane": 9999})),
    ] {
        assert!(s.dispatch(id, &p).is_err(), "{id} {p}");
    }
    assert!(
        s.dispatch("pane.kind.set", &json!({"kind": "diff"}))
            .is_err()
    );
}

#[test]
fn the_picker_lists_refs_and_choosing_one_closes_it() {
    let tmp = repo("a\n", "b\n");
    git(tmp.path(), &["branch", "feature/x"]);
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    pump(&mut s, "diff available", |s| s.pane_diff(pane).is_some());
    s.dispatch("content.diff.picker", &json!({"open": true}))
        .unwrap();
    pump(&mut s, "refs", |s| {
        s.pane_diff(pane).is_some_and(|d| d.refs.is_some())
    });
    let refs = s.pane_diff(pane).unwrap().refs.clone().unwrap();
    assert!(refs.local.iter().any(|b| b == "feature/x"));
    s.dispatch("content.diff.rev", &json!({"rev": "feature/x"}))
        .unwrap();
    let d = s.pane_diff(pane).unwrap();
    assert!(!d.picker);
    assert_eq!(d.rev(), "feature/x");
    assert!(
        s.dispatch("content.diff.picker", &json!({"open": "yes"}))
            .is_err()
    );
}

#[test]
fn a_bad_revision_fails_with_a_message() {
    let tmp = repo("a\n", "b\n");
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    pump(&mut s, "diff available", |s| s.pane_diff(pane).is_some());
    s.dispatch("content.diff.toggle", &json!({"show": true}))
        .unwrap();
    s.dispatch("content.diff.rev", &json!({"rev": "no-such-branch"}))
        .unwrap();
    pump(&mut s, "failure", |s| {
        matches!(
            s.diff_view(pane).map(|v| v.status.clone()),
            Some(DiffStatus::Failed(_))
        )
    });
}

#[test]
fn the_diff_choice_and_revision_follow_the_pane_between_files() {
    let tmp = repo("1\n2\n", "1\nX\n");
    let d = tmp.path();
    std::fs::write(d.join("b.txt"), "b\n").unwrap();
    git(d, &["add", "b.txt"]);
    git(d, &["commit", "-q", "-m", "b"]);
    git(d, &["branch", "topic"]);
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &d.join("a.txt"));
    pump(&mut s, "diff available", |s| s.pane_diff(pane).is_some());
    s.dispatch("content.diff.toggle", &json!({"show": true}))
        .unwrap();
    s.dispatch("content.diff.rev", &json!({ "pane": pane, "rev": "topic" }))
        .unwrap();
    s.poll();
    // b.txt is unmodified, which would normally default to the plain preview.
    let uri = fm_vfs::VfsUri::parse(&d.join("b.txt").to_string_lossy()).unwrap();
    s.dispatch("content.open", &json!({ "uri": uri.to_string() }))
        .unwrap();
    pump(&mut s, "sticky diff on next file", |s| {
        s.pane_diff(pane)
            .is_some_and(|x| x.path.ends_with("b.txt") && x.active && x.rev() == "topic")
    });
}

fn plain_pair() -> tempfile::TempDir {
    let tmp = tempfile::tempdir().unwrap();
    std::fs::write(tmp.path().join("a.txt"), "1\n2\n3\n").unwrap();
    std::fs::write(tmp.path().join("b.txt"), "1\nX\n3\n").unwrap();
    tmp
}

fn diff_text_changes(s: &mut Session, pane: u64) -> usize {
    let mut changes = None;
    pump(s, "pair diff ready", |s| {
        if let Some(DiffStatus::Ready(o)) = s.diff_view(pane).map(|v| v.status.clone())
            && let Outcome::Text(m) = o.as_ref()
        {
            changes = Some(m.changes.len());
            return true;
        }
        false
    });
    changes.unwrap()
}

#[test]
fn two_selected_files_can_be_compared_without_git() {
    let tmp = plain_pair();
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    let files = s.layout.focused();
    let row = {
        let (entries, ix) = s.pane_view(files).unwrap();
        ix.order
            .iter()
            .position(|i| entries[*i as usize].name == "b.txt")
            .unwrap()
    };
    s.layout
        .state_mut(files)
        .unwrap()
        .listing
        .toggle("b.txt", row);
    pump(&mut s, "pair target", |s| {
        s.pane_diff(pane).is_some_and(|d| d.is_pair())
    });
    // Offered, not forced: the pane keeps the preview until Diff is chosen.
    assert!(!s.pane_diff(pane).unwrap().active);
    s.dispatch("content.diff.toggle", &json!({"show": true}))
        .unwrap();
    assert_eq!(diff_text_changes(&mut s, pane), 1);
    for id in ["content.diff.rev", "content.diff.picker"] {
        assert!(s.dispatch(id, &json!({"rev": "HEAD"})).is_err(), "{id}");
    }
}

#[test]
fn swapping_a_pair_exchanges_its_sides_and_survives_a_reload() {
    let tmp = plain_pair();
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    let a = fm_vfs::VfsUri::parse(&tmp.path().join("a.txt").to_string_lossy()).unwrap();
    let b = fm_vfs::VfsUri::parse(&tmp.path().join("b.txt").to_string_lossy()).unwrap();
    s.dispatch("file.compare_with", &json!({"uri": a.to_string()}))
        .unwrap();
    s.dispatch(
        "content.diff.compare",
        &json!({"a": a.to_string(), "b": b.to_string()}),
    )
    .unwrap();
    pump(&mut s, "diff shown", |s| {
        s.pane_diff(pane).is_some_and(|d| d.active)
    });
    let before = s.pane_diff(pane).unwrap().state.clone();
    let changes = diff_text_changes(&mut s, pane);
    s.dispatch("content.diff.swap", &json!({})).unwrap();
    let after = s.pane_diff(pane).unwrap().state.clone();
    assert_eq!((&after.left, &after.right), (&before.right, &before.left));
    assert_eq!(diff_text_changes(&mut s, pane), changes);
    s.dispatch("content.diff.reload", &json!({})).unwrap();
    pump(&mut s, "reloaded", |s| s.pane_diff(pane).is_some());
    assert_eq!(s.pane_diff(pane).unwrap().state.left, before.right);
}

/// A pane showing the comparison of two files with these texts.
fn compared(s: &mut Session, dir: &Path, left: &str, right: &str) -> u64 {
    let (a, b) = (dir.join("left.txt"), dir.join("right.txt"));
    std::fs::write(&a, left).unwrap();
    std::fs::write(&b, right).unwrap();
    let pane = open_in_content(s, &a);
    let uri = |p: &Path| {
        fm_vfs::VfsUri::parse(&p.to_string_lossy())
            .unwrap()
            .to_string()
    };
    s.dispatch("content.diff.compare", &json!({"a": uri(&a), "b": uri(&b)}))
        .unwrap();
    pump(s, "diff shown", |s| {
        s.pane_diff(pane).is_some_and(|d| d.active)
    });
    diff_text_changes(s, pane);
    pane
}

fn find_in_diff(s: &mut Session, pane: u64, options: Params) {
    s.dispatch("content.find.open", &json!({"pane": pane}))
        .unwrap();
    let mut params = options;
    params
        .as_object_mut()
        .unwrap()
        .insert("pane".into(), json!(pane));
    s.dispatch("content.find.set", &params).unwrap();
    fm_engine::diff_find_cmds::prepare(s, pane);
}

fn searched(s: &mut Session, pane: u64) {
    // Only `poll` runs here: a result arrives without the pane being drawn.
    pump(s, "searched", |s| {
        s.diffs_find(pane).is_some_and(|f| !f.busy)
    });
}

#[test]
fn find_works_inside_the_diff() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new().unwrap();
    let pane = compared(&mut s, tmp.path(), "x same\nx old\n", "x same\nx new\n");
    assert!(s.command_enabled("content.find.open"));
    find_in_diff(&mut s, pane, json!({"query": "x"}));
    searched(&mut s, pane);
    let find = s.diffs_find(pane).unwrap();
    assert_eq!(
        (find.open, find.total(), find.current_index()),
        (true, 3, 0)
    );
    s.dispatch("content.find.next", &json!({"pane": pane}))
        .unwrap();
    assert_eq!(s.diffs_find(pane).unwrap().current_index(), 1);
    find_in_diff(&mut s, pane, json!({"query": "zzzz-none"}));
    searched(&mut s, pane);
    assert_eq!(s.diffs_find(pane).unwrap().total(), 0);
    let next = json!({"pane": pane});
    assert!(s.dispatch("content.find.next", &next).is_err());
    for bad in [
        json!({"pane": pane, "query": 5}),
        json!({"pane": pane, "query": "x", "regex": "yes"}),
        json!({"pane": pane, "query": "x", "whole_word": 1}),
        json!({"pane": pane, "query": "x", "fuzzy": true}),
    ] {
        assert!(s.dispatch("content.find.set", &bad).is_err(), "{bad}");
    }
    find_in_diff(&mut s, pane, json!({"query": "(", "regex": true}));
    searched(&mut s, pane);
    let find = s.diffs_find(pane).unwrap();
    assert!(find.error.is_some() && !find.can_step());
    find_in_diff(&mut s, pane, json!({"query": "^x (old|new)$"}));
    searched(&mut s, pane);
    assert_eq!(s.diffs_find(pane).unwrap().total(), 2, "regex stays on");
    s.dispatch("content.find.close", &json!({"pane": pane}))
        .unwrap();
}

#[test]
fn a_large_diff_is_searched_in_the_background_and_every_match_is_reached() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new().unwrap();
    let text = "x\n".repeat(25_000);
    let pane = compared(&mut s, tmp.path(), &text, &format!("{text}last\n"));
    find_in_diff(&mut s, pane, json!({"query": "x"}));
    let find = s.diffs_find(pane).unwrap();
    assert!(
        find.busy && find.matches.is_none(),
        "preparing a frame only starts the search"
    );
    assert!(s.is_busy(), "the app keeps polling until it is done");
    searched(&mut s, pane);
    // Other background work may still run; a search that never counts as done would hang here.
    pump(&mut s, "at rest", |s| !s.is_busy());
    let at = |s: &Session| {
        let f = s.diffs_find(pane).unwrap();
        (f.current_index(), f.total(), f.current_hit().map(|h| h.row))
    };
    assert_eq!(at(&s), (0, 25_000, Some(0)));
    s.dispatch("content.find.previous", &json!({"pane": pane}))
        .unwrap();
    fm_engine::diff_find_cmds::prepare(&mut s, pane);
    searched(&mut s, pane);
    assert_eq!(at(&s), (24_999, 25_000, Some(24_999)));
}

#[test]
fn a_diff_reloaded_during_a_search_shows_only_its_own_matches() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new().unwrap();
    let pane = compared(&mut s, tmp.path(), "same\nneedle\n", "same\n");
    find_in_diff(&mut s, pane, json!({"query": "needle"}));
    s.dispatch("content.diff.swap", &json!({"pane": pane}))
        .unwrap();
    diff_text_changes(&mut s, pane);
    fm_engine::diff_find_cmds::prepare(&mut s, pane);
    searched(&mut s, pane);
    let find = s.diffs_find(pane).unwrap();
    let hit = find.current_hit().unwrap();
    assert_eq!(
        (find.total(), hit.right),
        (1, true),
        "the sides are swapped"
    );
}

#[test]
fn find_in_a_diff_is_forgotten_with_its_pane_but_not_with_its_tab() {
    let tmp = tempfile::tempdir().unwrap();
    let mut s = Session::new().unwrap();
    let pane = compared(&mut s, tmp.path(), "a\n", "b\n");
    find_in_diff(&mut s, pane, json!({"query": "a"}));
    searched(&mut s, pane);
    s.dispatch("workspace.new", &Params::Null).unwrap();
    s.poll();
    assert!(!s.layout.states.contains_key(&pane), "another workspace");
    assert!(s.diffs_find(pane).is_some(), "parked with its workspace");
    s.dispatch("workspace.prev", &Params::Null).unwrap();
    s.poll();
    assert_eq!(s.diffs_find(pane).unwrap().options.query, "a");
    s.layout.close(pane).unwrap();
    s.poll();
    assert!(s.diffs_find(pane).is_none());
}

#[test]
fn compare_with_pins_a_pair_until_the_selection_moves() {
    let tmp = plain_pair();
    let a = fm_vfs::VfsUri::parse(&tmp.path().join("a.txt").to_string_lossy()).unwrap();
    let b = fm_vfs::VfsUri::parse(&tmp.path().join("b.txt").to_string_lossy()).unwrap();
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    s.dispatch("file.compare_with", &json!({"uri": a.to_string()}))
        .unwrap();
    assert!(s.compare.is_some());
    s.dispatch("file.compare_with.select", &json!({"uri": b.to_string()}))
        .unwrap();
    s.dispatch("content.diff.compare", &Params::Null).unwrap();
    assert!(s.compare.is_none());
    pump(&mut s, "pinned diff shown", |s| {
        s.pane_diff(pane).is_some_and(|d| d.is_pair() && d.active)
    });
    assert_eq!(diff_text_changes(&mut s, pane), 1);

    s.dispatch("content.open", &json!({"uri": b.to_string()}))
        .unwrap();
    pump(&mut s, "pin dropped", |s| s.pane_diff(pane).is_none());
}

#[test]
fn compare_with_rejects_bad_input() {
    let tmp = plain_pair();
    let a = fm_vfs::VfsUri::parse(&tmp.path().join("a.txt").to_string_lossy()).unwrap();
    let mut s = Session::new().unwrap();
    open_in_content(&mut s, &tmp.path().join("a.txt"));
    for (id, p) in [
        ("file.compare_with", json!({"uri": 3})),
        ("file.compare_with.navigate", json!({"uri": a.to_string()})),
        ("file.compare_with.select", json!({"uri": a.to_string()})),
        ("content.diff.compare", json!({"a": a.to_string()})),
        (
            "content.diff.compare",
            json!({"a": a.to_string(), "b": a.to_string()}),
        ),
    ] {
        assert!(s.dispatch(id, &p).is_err(), "{id} {p}");
    }
}

#[test]
fn the_compare_toggle_survives_a_workspace_round_trip() {
    let tmp = plain_pair();
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    let files = s.layout.focused();
    let row = {
        let (entries, ix) = s.pane_view(files).unwrap();
        ix.order
            .iter()
            .position(|i| entries[*i as usize].name == "b.txt")
            .unwrap()
    };
    s.layout
        .state_mut(files)
        .unwrap()
        .listing
        .toggle("b.txt", row);
    pump(&mut s, "pair target", |s| {
        s.pane_diff(pane).is_some_and(|d| d.is_pair())
    });
    s.dispatch("content.diff.toggle", &json!({"show": true}))
        .unwrap();
    assert!(s.pane_diff(pane).unwrap().active);
    s.dispatch("workspace.new", &json!({})).unwrap();
    for _ in 0..5 {
        s.poll();
    }
    s.dispatch("workspace.switch", &json!({"n": 1})).unwrap();
    pump(&mut s, "compare back on", |s| {
        s.pane_diff(pane).is_some_and(|d| d.active)
    });
}

#[test]
fn save_patch_writes_a_unified_diff_and_refuses_to_overwrite() {
    let tmp = plain_pair();
    let mut s = Session::new().unwrap();
    let pane = open_in_content(&mut s, &tmp.path().join("a.txt"));
    let a = fm_vfs::VfsUri::parse(&tmp.path().join("a.txt").to_string_lossy()).unwrap();
    let b = fm_vfs::VfsUri::parse(&tmp.path().join("b.txt").to_string_lossy()).unwrap();
    let out = tmp.path().join("out.patch");
    let uri = fm_vfs::VfsUri::parse(&out.to_string_lossy())
        .unwrap()
        .to_string();

    assert!(
        s.dispatch("content.diff.save_patch", &json!({"uri": uri}))
            .is_err(),
        "no diff is showing yet"
    );
    s.dispatch(
        "content.diff.compare",
        &json!({"a": a.to_string(), "b": b.to_string()}),
    )
    .unwrap();
    assert_eq!(diff_text_changes(&mut s, pane), 1);
    for bad in [
        json!({}),
        json!({"uri": 3}),
        json!({"uri": uri, "overwrite": "yes"}),
    ] {
        assert!(
            s.dispatch("content.diff.save_patch", &bad).is_err(),
            "{bad}"
        );
    }
    s.dispatch("content.diff.save_patch", &json!({"uri": uri}))
        .unwrap();
    pump(&mut s, "patch written", |_| out.exists());
    pump(&mut s, "confirmation", |s| s.info.is_some());
    let text = std::fs::read_to_string(&out).unwrap();
    assert!(text.contains("@@"), "{text}");
    assert!(text.contains("-2\n+X\n"), "{text}");

    std::fs::write(&out, "keep").unwrap();
    s.dispatch("content.diff.save_patch", &json!({"uri": uri}))
        .unwrap();
    pump(&mut s, "refusal", |s| s.notice.is_some());
    assert_eq!(std::fs::read_to_string(&out).unwrap(), "keep");
    s.dispatch(
        "content.diff.save_patch",
        &json!({"uri": uri, "overwrite": true}),
    )
    .unwrap();
    pump(&mut s, "overwritten", |_| {
        std::fs::read_to_string(&out).is_ok_and(|t| t.contains("@@"))
    });
}
