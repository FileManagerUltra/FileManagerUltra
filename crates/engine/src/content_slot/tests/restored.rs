//! File settings through a workspace restore (step 3 of `content-slot`).

use fm_layout::{PaneId, PaneKind};
use fm_testkit::MemFs;
use fm_vfs::VfsUri;
use serde_json::{Value, json};

use super::{content_pane, disk, previewing, run, session_on, slot, wait, wait_shown};
use crate::Session;

fn files_pane(s: &Session) -> PaneId {
    s.layout
        .panes()
        .into_iter()
        .find(|p| s.pane_kind(*p) == Some(PaneKind::Files))
        .expect("Files pane")
}

/// The workspace file of `s`, opened at startup.
fn saved(mut s: Session) -> String {
    run(&mut s, "workspace.save", json!({"name": "P"}));
    run(&mut s, "workspace.startup", Value::Null);
    s.workspace_tick().expect("workspace file")
}

/// Opens the workspace file `text` in a new session, up to the first render, which must be
/// of `uri`.
fn reopen(text: &str, mem: &MemFs, uri: &VfsUri, wrap: bool) -> (Session, PaneId) {
    let mut t = session_on(mem);
    t.prefs.content_wrap = wrap;
    assert_eq!(t.workspace_startup(text), None, "opens without a message");
    let pane = content_pane(&t);
    // Nothing is listed yet: an empty selection must not use up the restored settings.
    t.poll();
    let files = files_pane(&t);
    let dir = t.layout.state(files).expect("pane").location.clone();
    assert_eq!(Some(dir.clone()), uri.parent(), "the folder is restored");
    t.ensure_read(dir).expect("read");
    wait(&mut t, "the first file", |t| {
        slot(t, pane).subject.is_some()
    });
    let first = slot(&t, pane).subject.as_ref().map(|e| e.uri.clone());
    assert_eq!(first.as_ref(), Some(uri), "nothing else was shown first");
    wait_shown(&mut t, uri);
    (t, pane)
}

fn restart(s: Session, mem: &MemFs, uri: &VfsUri, wrap: bool) -> (Session, PaneId) {
    reopen(&saved(s), mem, uri, wrap)
}

// B4
#[test]
fn a_restored_workspace_keeps_pretty_for_the_same_file() {
    let (mem, uri) = disk("a.json", "{\"a\":1,\"b\":[1,2]}\n");
    let (mut s, pane) = previewing(&mem, &uri);
    run(&mut s, "content.toggle_pretty", json!({ "pane": pane }));
    assert!(slot(&s, pane).file.pretty);
    let (t, pane) = restart(s, &mem, &uri, false);
    assert!(slot(&t, pane).file.pretty);
}

// B5
#[test]
fn a_restored_workspace_keeps_wrap_off_for_the_same_file() {
    let (mem, uri) = disk("a.txt", "one line\n");
    let (mut s, pane) = previewing(&mem, &uri);
    s.prefs.content_wrap = true;
    assert!(slot(&s, pane).wraps(true));
    run(&mut s, "content.toggle_wrap", json!({ "pane": pane }));
    assert!(!slot(&s, pane).wraps(true));
    let (t, pane) = restart(s, &mem, &uri, true);
    assert!(!slot(&t, pane).wraps(t.prefs.content_wrap));
}

const JSON: &str = "{\"a\":1,\"b\":[1,2]}\n";

/// Pretty on and Wrap set by hand on `/w/a.json`.
fn with_file_settings(mem: &MemFs, uri: &VfsUri) -> (Session, PaneId) {
    let (mut s, pane) = previewing(mem, uri);
    run(&mut s, "content.toggle_pretty", json!({ "pane": pane }));
    run(&mut s, "content.toggle_wrap", json!({ "pane": pane }));
    assert!(slot(&s, pane).file.pretty && slot(&s, pane).wraps(false));
    (s, pane)
}

#[test]
fn a_workspace_that_opens_on_another_file_drops_the_file_settings() {
    let (mem, uri) = disk("a.json", JSON);
    let (s, _) = with_file_settings(&mem, &uri);
    let text = saved(s);
    // a.json is gone by the time the workspace opens.
    let (mem, other) = disk("b.json", JSON);
    let (t, pane) = reopen(&text, &mem, &other, false);
    assert!(!slot(&t, pane).file.pretty && !slot(&t, pane).wraps(false));
}

#[test]
fn an_older_workspace_file_opens_without_its_file_settings() {
    let (mem, uri) = disk("a.json", JSON);
    let (mut s, pane) = with_file_settings(&mem, &uri);
    run(
        &mut s,
        "content.zoom",
        json!({"mode": "actual", "pane": pane}),
    );
    let mut doc: Value = serde_json::from_str(&saved(s)).expect("json");
    let contents = doc
        .pointer_mut("/workspaces/0/snapshot/contents")
        .and_then(Value::as_object_mut)
        .expect("contents");
    for settings in contents.values_mut() {
        let settings = settings.as_object_mut().expect("settings");
        assert!(settings.remove("file").is_some(), "saved with the file");
        settings.insert("pretty".into(), json!(true));
        settings.insert("wrap".into(), json!(true));
    }
    let (t, pane) = reopen(&doc.to_string(), &mem, &uri, false);
    let slot = slot(&t, pane);
    assert!(!slot.file.pretty && !slot.wraps(false));
    assert_eq!(slot.pane.zoom, crate::content_cmds::Zoom::Actual);
}

#[test]
fn file_settings_and_magnification_are_no_unsaved_change_but_pane_settings_are() {
    let (mem, uri) = disk("a.json", JSON);
    let other = VfsUri::parse("/w/b.json").expect("uri");
    mem.put_file(&other, JSON.as_bytes()).expect("put");
    let (mut s, pane) = previewing(&mem, &uri);
    run(&mut s, "workspace.save", json!({"name": "P"}));
    run(&mut s, "content.toggle_pretty", json!({ "pane": pane }));
    run(&mut s, "content.toggle_wrap", json!({ "pane": pane }));
    run(&mut s, "content.scale.in", json!({ "pane": pane }));
    assert!(s.workspace_unsaved().is_empty(), "settings of the file");
    run(&mut s, "content.open", json!({ "uri": other.to_string() }));
    wait_shown(&mut s, &other);
    assert!(s.workspace_unsaved().is_empty(), "another file");

    run(
        &mut s,
        "content.zoom",
        json!({"mode": "actual", "pane": pane}),
    );
    assert_eq!(s.workspace_unsaved().len(), 1, "the zoom mode");
    run(&mut s, "content.zoom", json!({"mode": "fit", "pane": pane}));
    assert!(s.workspace_unsaved().is_empty(), "back as saved");
    s.contents.slots.get_mut(&pane).expect("slot").pane.thumbs = true;
    assert_eq!(s.workspace_unsaved().len(), 1, "thumbnails");
}
