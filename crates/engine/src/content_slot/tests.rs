mod restored;

use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_content::Content;
use fm_layout::{ContentSource, PaneId, PaneKind};
use fm_testkit::MemFs;
use fm_vfs::{Entry, EntryKind, VfsUri};
use serde_json::{Value, json};

use crate::Session;
use crate::content_cmds::{Body, ContentSlot};
use crate::editor_doc::Phase;

fn run(s: &mut Session, id: &str, params: Value) {
    if let Err(e) = s.dispatch(id, &params) {
        panic!("{id} {params}: {e}");
    }
}

#[track_caller]
fn wait(s: &mut Session, what: &str, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !done(s) {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Polls well past every debounce, so a render that is still coming has landed.
fn settle(s: &mut Session) {
    let until = Instant::now() + Duration::from_millis(700);
    while Instant::now() < until {
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// `/w/{name}` holding `text`, on a disk that can outlive a session.
fn disk(name: &str, text: &str) -> (MemFs, VfsUri) {
    let mem = MemFs::new();
    let uri = VfsUri::parse(&format!("/w/{name}")).expect("uri");
    mem.put_file(&uri, text.as_bytes()).expect("put");
    (mem, uri)
}

fn session_on(mem: &MemFs) -> Session {
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem.clone()));
    // Leaving an editor asks instead of saving, so a test can discard.
    s.prefs.editor.autosave = false;
    s
}

fn slot(s: &Session, pane: PaneId) -> &ContentSlot {
    s.content_slot(pane).expect("slot")
}

/// The preview's own text: rendered blocks, raw lines or the column names of a table.
fn shown(s: &Session, pane: PaneId) -> String {
    match s.content_slot(pane).map(|slot| &slot.body) {
        Some(Body::Static(c)) => match &**c {
            Content::Text(d) => d.plain_text(),
            Content::Structured(d) => d.raw.plain_text(),
            Content::Markdown(d) => d.source.plain_text(),
            other => format!("{other:?}"),
        },
        Some(Body::Table(t)) => columns(t).join("|"),
        other => format!("{other:?}"),
    }
}

fn columns(t: &crate::content_table::TableView) -> Vec<String> {
    t.doc.columns.iter().map(|c| c.name.to_string()).collect()
}

fn open_editor(s: &mut Session, uri: &VfsUri) -> PaneId {
    run(s, "editor.open", json!({ "uri": uri.to_string() }));
    let editor = s.layout.focused();
    wait_editor(s, editor);
    editor
}

fn wait_editor(s: &mut Session, editor: PaneId) {
    wait(s, "the editor to load", |s| {
        s.editor(editor).is_some_and(|d| d.phase == Phase::Ready)
    });
}

/// Replaces the editor's whole text without saving.
fn retype(s: &mut Session, editor: PaneId, text: &str) {
    for params in [
        json!({"op": "select_all", "pane": editor}),
        json!({"op": "insert", "text": text, "pane": editor}),
    ] {
        run(s, "editor.input", params);
    }
    assert!(s.editor(editor).expect("editor").dirty());
}

/// Copies everything shown in Content pane `pane`.
fn copy_all(s: &mut Session, pane: PaneId) -> String {
    s.layout.focus_pane(pane).expect("focus");
    s.clipboard_out = None;
    run(s, "content.text.select_all", Value::Null);
    run(s, "content.text.copy", Value::Null);
    wait(s, "the copy", |s| {
        s.clipboard_out.is_some() || s.notice.is_some()
    });
    s.clipboard_out
        .take()
        .unwrap_or_else(|| panic!("copy failed: {:?}", s.notice))
}

// B1
#[test]
fn copying_a_live_preview_copies_the_unsaved_text() {
    let (mem, uri) = disk("a.txt", "saved text\n");
    let mut s = session_on(&mem);
    let editor = open_editor(&mut s, &uri);
    let live = s.open_live_preview(editor).expect("live preview");
    retype(&mut s, editor, "unsaved text\n");
    wait(&mut s, "the live text", |s| {
        shown(s, live).contains("unsaved text")
    });
    assert_eq!(copy_all(&mut s, live), "unsaved text\n");
}

#[test]
fn a_text_over_the_live_limit_shows_the_file_until_it_is_edited_and_once_it_is_saved() {
    let (mem, uri) = disk("a.csv", "one,two\n1,2\n3,4\n");
    let mut s = session_on(&mem);
    s.contents.live_max_bytes = Some(8);
    let editor = open_editor(&mut s, &uri);
    let live = s.open_live_preview(editor).expect("live preview");
    wait(&mut s, "the file", |s| shown(s, live) == "one|two");
    settle(&mut s);
    assert!(!slot(&s, live).busy(), "settled, not polling");

    retype(&mut s, editor, "three,four\n5,6\n7,8\n");
    wait(&mut s, "the reason", |s| {
        shown(s, live).contains("unsaved text over")
    });

    run(&mut s, "editor.save", json!({ "pane": editor }));
    wait(&mut s, "the saved file", |s| shown(s, live) == "three|four");
}

// B2
#[test]
fn dialect_choices_in_a_live_preview_read_the_unsaved_text() {
    let (mem, uri) = disk("a.csv", "old1,old2\n1,2\n3,4\n");
    let mut s = session_on(&mem);
    let editor = open_editor(&mut s, &uri);
    let live = s.open_live_preview(editor).expect("live preview");
    retype(&mut s, editor, "new1,new2\n5,6\n7,8\n");
    wait(&mut s, "the live table", |s| shown(s, live) == "new1|new2");
    run(
        &mut s,
        "content.table.dialect",
        json!({"delimiter": "semicolon", "header": "yes", "pane": live}),
    );
    wait(&mut s, "the table to be read again", |s| {
        slot(s, live).table().is_some()
    });
    assert_eq!(shown(&s, live), "new1,new2");
}

// B3
#[test]
fn a_pinned_live_preview_drops_text_discarded_in_the_editor() {
    let (mem, uri) = disk("a.txt", "saved text\n");
    let (mut s, editor) = previewing(&mem, &uri);
    run(&mut s, "editor.toggle", json!({ "pane": editor }));
    wait_editor(&mut s, editor);
    let live = s.open_live_preview(editor).expect("live preview");
    // Back to preview: the pinned pane shows the file from disk.
    run(&mut s, "editor.toggle", json!({ "pane": editor }));
    settle(&mut s);
    assert!(s.editor(editor).is_none(), "the editor closed");
    assert_eq!(shown(&s, live).trim_end(), "saved text");
    run(&mut s, "editor.toggle", json!({ "pane": editor }));
    wait_editor(&mut s, editor);
    retype(&mut s, editor, "discarded\n");
    wait(&mut s, "the live text", |s| {
        shown(s, live).contains("discarded")
    });

    run(&mut s, "editor.toggle", json!({ "pane": editor }));
    run(
        &mut s,
        "editor.resolve",
        json!({"choice": "discard", "pane": editor}),
    );
    settle(&mut s);
    assert!(s.editor(editor).is_none(), "the editor closed");
    assert_eq!(
        mem.get_file(&uri).expect("file"),
        b"saved text\n",
        "nothing was saved"
    );
    assert_eq!(
        s.layout.state(live).expect("pane").content_source,
        ContentSource::Editor(editor),
        "still pinned"
    );
    assert_eq!(shown(&s, live).trim_end(), "saved text");
}

#[test]
fn a_pinned_live_preview_of_a_log_drops_discarded_text() {
    let (mem, uri) = disk("a.log", "2026-01-01 10:00:00 INFO saved\n");
    let (mut s, editor) = previewing(&mem, &uri);
    run(&mut s, "editor.toggle", json!({ "pane": editor }));
    wait_editor(&mut s, editor);
    let live = s.open_live_preview(editor).expect("live preview");
    retype(&mut s, editor, "2026-01-01 10:00:00 INFO discarded\n");
    wait(&mut s, "the live log", |s| {
        log_text(s, live).contains("discarded")
    });
    run(&mut s, "editor.toggle", json!({ "pane": editor }));
    run(
        &mut s,
        "editor.resolve",
        json!({"choice": "discard", "pane": editor}),
    );
    wait(&mut s, "the saved log", |s| {
        log_text(s, live).contains("saved")
    });
}

fn log_text(s: &Session, pane: PaneId) -> String {
    s.content_slot(pane)
        .and_then(|slot| slot.log())
        .map(|v| format!("{:?}", v.doc.read().expect("log")))
        .unwrap_or_default()
}

/// Buffer versions start over when the file is read again, so equal versions of two
/// readings are different texts.
#[test]
fn a_live_preview_tells_two_openings_of_an_editor_apart() {
    let (mem, uri) = disk("a.txt", "saved text\n");
    let mut s = session_on(&mem);
    let editor = open_editor(&mut s, &uri);
    let live = s.open_live_preview(editor).expect("live preview");
    retype(&mut s, editor, "first draft\n");
    wait(&mut s, "the first draft", |s| {
        shown(s, live).contains("first draft")
    });
    let version = s.editor(editor).expect("editor").buffer.version();
    run(
        &mut s,
        "editor.resolve",
        json!({"choice": "discard", "pane": editor}),
    );
    wait_editor(&mut s, editor);
    retype(&mut s, editor, "other draft\n");
    assert_eq!(
        s.editor(editor).expect("editor").buffer.version(),
        version,
        "the case this test is about"
    );
    wait(&mut s, "the other draft", |s| {
        shown(s, live).contains("other draft")
    });
}

/// The pane moves to a live preview while the file is still being read: the file's late
/// result is dropped, and nothing keeps the slot busy.
#[test]
fn a_late_result_from_disk_does_not_replace_a_live_preview() {
    let (mem, uri) = disk("a.txt", "saved text\n");
    let mut s = session_on(&mem);
    let editor = open_editor(&mut s, &uri);
    retype(&mut s, editor, "unsaved text\n");
    let live = s.open_live_preview(editor).expect("live preview");
    let entry = Entry::new(uri.clone(), EntryKind::File);
    let cx = s.render_context(Instant::now());
    let slot = s
        .contents
        .slots
        .entry(live)
        .or_insert_with(ContentSlot::new);
    let late = slot.render_now(vec![entry], None, &cx).token;
    wait(&mut s, "the live text", |s| {
        shown(s, live).contains("unsaved text")
    });
    crate::content_cmds::ContentHub::push(
        &s.contents.inbox,
        crate::content_cmds::Msg::Rendered {
            pane: live,
            token: late,
            content: Box::new(Content::Error("late".into())),
        },
    );
    settle(&mut s);
    assert_eq!(shown(&s, live).trim_end(), "unsaved text");
}

#[test]
fn copying_after_a_save_and_more_typing_copies_what_is_shown() {
    let (mem, uri) = disk("a.txt", "saved text\n");
    let mut s = session_on(&mem);
    let editor = open_editor(&mut s, &uri);
    let live = s.open_live_preview(editor).expect("live preview");
    retype(&mut s, editor, "second save\n");
    run(&mut s, "editor.save", json!({ "pane": editor }));
    wait(&mut s, "the save", |s| {
        s.editor(editor).is_some_and(|d| !d.dirty())
    });
    retype(&mut s, editor, "typed after\n");
    wait(&mut s, "the live text", |s| {
        shown(s, live).contains("typed after")
    });
    assert_eq!(copy_all(&mut s, live), "typed after\n");
}

#[test]
fn another_file_drops_file_settings_and_keeps_pane_settings() {
    let (mem, uri) = disk("a.json", "{\"a\":1}\n");
    let other = VfsUri::parse("/w/b.json").expect("uri");
    mem.put_file(&other, b"{\"b\":2}\n").expect("put");
    let (mut s, pane) = previewing(&mem, &uri);
    run(&mut s, "content.toggle_pretty", json!({ "pane": pane }));
    run(&mut s, "content.toggle_wrap", json!({ "pane": pane }));
    run(&mut s, "content.scale.in", json!({ "pane": pane }));
    let scale = slot(&s, pane).pane.scale;
    assert!(slot(&s, pane).wraps(false) && scale > 1.0);
    for file in [&other, &uri] {
        run(&mut s, "content.open", json!({ "uri": file.to_string() }));
        wait_shown(&mut s, file);
        let slot = slot(&s, pane);
        assert!(!slot.file.pretty, "{file} is shown as stored");
        assert!(!slot.wraps(false) && slot.wraps(true), "the preference");
        assert_eq!(slot.pane.scale, scale);
    }
}

#[test]
fn a_live_preview_of_the_shown_file_keeps_its_wrap_and_another_drops_it() {
    let (mem, uri) = disk("a.txt", "saved text\n");
    let other = VfsUri::parse("/w/b.txt").expect("uri");
    mem.put_file(&other, b"other text\n").expect("put");
    let (mut s, pane) = previewing(&mem, &uri);
    run(&mut s, "content.toggle_wrap", json!({ "pane": pane }));
    let editor = s
        .layout
        .split(pane, fm_layout::Axis::Horizontal, 0.5)
        .expect("split");
    s.layout.state_mut(editor).expect("pane").kind = PaneKind::Content;
    for (file, wraps) in [(&uri, true), (&other, false)] {
        run(
            &mut s,
            "editor.open",
            json!({"uri": file.to_string(), "pane": editor}),
        );
        wait_editor(&mut s, editor);
        s.follow_editor(pane, editor).expect("live preview");
        wait(&mut s, "the live preview", |s| {
            let slot = slot(s, pane);
            !slot.busy()
                && slot
                    .source()
                    .and_then(|x| x.snapshot_id())
                    .is_some_and(|id| id.uri == *file)
        });
        assert_eq!(slot(&s, pane).wraps(false), wraps, "{file}");
    }
}

fn content_pane(s: &Session) -> PaneId {
    s.layout
        .panes()
        .into_iter()
        .find(|p| s.pane_kind(*p) == Some(PaneKind::Content))
        .expect("Content pane")
}

fn wait_shown(s: &mut Session, uri: &VfsUri) -> PaneId {
    let pane = content_pane(s);
    wait(s, "the preview", |s| {
        s.content_slot(pane).is_some_and(|slot| {
            slot.subject.as_ref().is_some_and(|e| e.uri == *uri)
                && matches!(slot.body, Body::Static(_) | Body::Log(_))
        })
    });
    pane
}

/// A Files pane on `/w` with its only file previewed beside it.
fn previewing(mem: &MemFs, uri: &VfsUri) -> (Session, PaneId) {
    let mut s = session_on(mem);
    let files = s.layout.focused();
    let dir = uri.parent().expect("dir");
    s.layout
        .state_mut(files)
        .expect("pane")
        .navigate(dir.clone());
    s.ensure_read(dir).expect("read");
    wait(&mut s, "the listing", |s| s.pane_view_ready(files));
    run(&mut s, "content.open", json!({ "uri": uri.to_string() }));
    let pane = wait_shown(&mut s, uri);
    (s, pane)
}
