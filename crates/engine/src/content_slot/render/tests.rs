//! The render rules as a list of what a slot is told and what it answers: no threads, no
//! sleeps. The last three tests go through a session.

use fm_content::TextDoc;
use fm_vfs::VfsUri;

use super::*;
use crate::Session;
use crate::content_cmds::{ContentHub, Msg};

const MS: fn(u64) -> Duration = Duration::from_millis;

/// A slot with a clock that only the test moves.
struct Bench {
    slot: ContentSlot,
    cx: Context,
}

/// `/w/{name}` at `version` (as its size: another version is another state of the file).
fn file(name: &str, version: u64) -> Entry {
    let uri = VfsUri::parse(&format!("/w/{name}")).expect("uri");
    let mut e = Entry::new(uri, EntryKind::File);
    e.size = Some(version);
    e
}

fn folder(name: &str) -> Entry {
    Entry::new(
        VfsUri::parse(&format!("/w/{name}")).expect("uri"),
        EntryKind::Dir,
    )
}

fn text(s: &str) -> Body {
    let line = fm_content::Span {
        text: s.into(),
        class: fm_content::Class::Plain,
    };
    Body::Static(Arc::new(Content::Text(TextDoc::from_lines(
        vec![vec![line]],
        "text",
        false,
        s.len() as u64,
    ))))
}

fn scan(scanning: bool) -> Body {
    let fs = fm_testkit::MemFs::new();
    fs.mkdirs_str("/w/d/sub").expect("dirs");
    let root = fm_vfs::Vfs::stat(&fs, &folder("d").uri).expect("stat");
    let mut doc = fm_content::dir::summarize(&fs, &root, &fm_content::Limits::default(), true)
        .expect("summary");
    doc.scanning = scanning;
    Body::Static(Arc::new(Content::Dir(doc)))
}

impl Bench {
    fn new() -> Self {
        Self {
            slot: ContentSlot::new(),
            cx: Context {
                now: Instant::now(),
                recursive: false,
                show_hidden: false,
                log_tail: LogLimits::default().initial_tail,
                live_max: LIVE_MAX_BYTES,
            },
        }
    }

    fn later(&mut self, by: Duration) -> &mut Self {
        self.cx.now += by;
        self
    }

    fn disk(&mut self, entries: &[Entry]) -> Step {
        let wanted = Wanted::Disk {
            entries: entries.to_vec(),
            sort: None,
        };
        self.slot.follow(wanted, &self.cx)
    }

    /// The editor of `/w/{name}`, opened for the `opening`th time, at `version`.
    fn editor(&mut self, name: &str, opening: u64, version: u64) -> Step {
        self.editor_of(name, opening, version, 5)
    }

    fn editor_of(&mut self, name: &str, opening: u64, version: u64, bytes: usize) -> Step {
        let id = SnapshotId {
            uri: file(name, 0).uri,
            opening,
            version,
        };
        let buffer = Buffer::from_text("draft");
        let wanted = Wanted::Editor {
            id,
            bytes,
            buffer: &buffer,
        };
        self.slot.follow(wanted, &self.cx)
    }

    /// Selects `entries` and shows `body` for them.
    fn showing(entries: &[Entry], body: Body) -> Self {
        let mut b = Self::new();
        assert!(b.disk(entries).request.is_none(), "a selection settles");
        let request = b.later(DEBOUNCE).disk(entries).request.expect("render");
        b.slot.finish(request.token, body);
        b.settled(entries);
        b
    }

    /// Nothing more happens for `entries`, however long it takes.
    #[track_caller]
    fn settled(&mut self, entries: &[Entry]) {
        let step = self.later(MS(5000)).disk(entries);
        assert!(!step.changed && step.request.is_none(), "{step:?}");
        assert!(!self.slot.busy(), "a settled slot does not keep polling");
    }

    /// What is on screen: the text, or the kind of body.
    fn screen(&self) -> String {
        match &self.slot.body {
            Body::Empty => "empty".into(),
            Body::Loading => "loading".into(),
            Body::Grid(_) => "grid".into(),
            Body::Static(c) => match &**c {
                Content::Text(d) => d.plain_text().trim_end().to_string(),
                Content::Error(e) => e.clone(),
                Content::Dir(_) => "folder".into(),
                other => format!("{other:?}"),
            },
            other => format!("{other:?}"),
        }
    }
}

#[test]
fn a_new_selection_settles_loads_and_shows() {
    let mut b = Bench::new();
    let a = [file("a", 1)];
    assert!(b.disk(&a).request.is_none());
    assert!(b.later(DEBOUNCE - MS(1)).disk(&a).request.is_none());
    assert!(b.slot.busy(), "waiting");
    let request = b.later(MS(1)).disk(&a).request.expect("due");
    assert!(request.other_file && request.snapshot.is_none());
    assert_eq!(request.entries, a);
    assert_eq!(b.screen(), "loading");
    assert!(b.disk(&a).request.is_none(), "asked once");
    b.slot.finish(request.token, text("a1"));
    assert_eq!(b.screen(), "a1");
    b.settled(&a);
}

#[test]
fn moving_quickly_renders_only_where_it_stops() {
    let mut b = Bench::showing(&[file("a", 1)], text("a1"));
    for name in ["b", "c", "d"] {
        assert!(b.disk(&[file(name, 1)]).request.is_none(), "{name}");
        assert!(
            b.later(MS(60)).disk(&[file(name, 1)]).request.is_none(),
            "{name}"
        );
    }
    assert_eq!(b.screen(), "a1", "the old view until then");
    let request = b.later(MS(60)).disk(&[file("d", 1)]).request.expect("due");
    assert_eq!(request.entries, [file("d", 1)]);
}

#[test]
fn back_on_the_shown_file_within_the_pause_nothing_renders() {
    let a = [file("a", 1)];
    let mut b = Bench::showing(&a, text("a1"));
    let _ = b.disk(&[file("b", 1)]);
    assert!(!b.slot.playback_ready(), "players stop at once");
    assert!(b.later(MS(50)).disk(&a).request.is_none());
    assert!(b.slot.playback_ready());
    b.settled(&a);
}

/// A render or scan given up by moving away is started again on coming back.
#[test]
fn back_on_an_unfinished_render_it_starts_again() {
    let d = [folder("d")];
    let finished = |body: Option<Body>| {
        let mut b = Bench::new();
        let _ = b.disk(&d);
        let first = b.later(DEBOUNCE).disk(&d).request.expect("render");
        if let Some(body) = body {
            b.slot.finish(first.token, body);
        }
        (b, first)
    };
    // Still loading, halfway a scan, and reading again what is already shown.
    let (loading, scanning, mut again) = (
        finished(None),
        finished(Some(scan(true))),
        finished(Some(scan(false))),
    );
    again.0.slot.mark_changed();
    again.1 = again.0.disk(&d).request.expect("again");
    for (what, (mut b, first)) in [
        ("loading", loading),
        ("scanning", scanning),
        ("again", again),
    ] {
        let _ = b.disk(&[file("b", 1)]);
        assert!(first.cancelled.load(Ordering::Relaxed), "{what}: stopped");
        b.slot.finish(first.token, text("late"));
        assert_ne!(b.screen(), "late", "{what}: given up");
        assert!(b.later(MS(50)).disk(&d).request.is_none(), "{what}");
        let second = b.later(DEBOUNCE).disk(&d).request;
        let second = second.unwrap_or_else(|| panic!("{what}: starts again"));
        b.slot.finish(second.token, scan(false));
        b.settled(&d);
    }
}

#[test]
fn a_change_on_disk_renders_in_place() {
    let mut b = Bench::showing(&[file("a", 1)], text("a1"));
    let changed = [file("a", 2)];
    assert!(b.disk(&changed).request.is_none(), "settles");
    let request = b.later(DEBOUNCE).disk(&changed).request.expect("render");
    assert!(!request.other_file);
    assert_eq!(b.screen(), "a1", "no spinner");
    assert!(!b.slot.playback_ready(), "no player on the old view");
    assert!(b.slot.busy(), "the result is still to come");
    b.slot.finish(request.token, text("a2"));
    assert!(b.slot.playback_ready());
    b.settled(&changed);
}

/// A changed folder, preference or password, and a save in the editor: at once, in place.
#[test]
fn what_happened_to_the_shown_file_renders_it_again_at_once() {
    let a = [file("a", 1)];
    for event in [ContentSlot::mark_changed, ContentSlot::file_saved] {
        let mut b = Bench::showing(&a, text("a1"));
        event(&mut b.slot);
        let request = b.disk(&a).request.expect("at once");
        assert_eq!(b.screen(), "a1");
        assert!(b.slot.playback_ready(), "players go on");
        b.slot.finish(request.token, text("a1 again"));
        b.settled(&a);
    }
    // The pane was pinned elsewhere, to the same file: a normal selection.
    let mut b = Bench::showing(&a, text("a1"));
    b.slot.source_changed();
    assert!(b.disk(&a).request.is_none());
    assert!(b.later(DEBOUNCE).disk(&a).request.is_some());
}

#[test]
fn a_change_while_the_cursor_was_away_does_not_render_the_other_file() {
    let a = [file("a", 1)];
    let mut b = Bench::showing(&a, text("a1"));
    let _ = b.disk(&[file("b", 1)]);
    b.slot.mark_changed();
    let request = b.later(MS(50)).disk(&a).request.expect("at once");
    assert_eq!(request.entries, a);
}

#[test]
fn from_disk_to_the_editor_and_back() {
    let a = [file("a", 1)];
    let mut b = Bench::showing(&a, text("a1"));
    let request = b.editor("a", 1, 0).request.expect("a new source at once");
    let snapshot = request.snapshot.expect("the editor's text");
    assert_eq!(request.entries, [snapshot.entry()]);
    assert_eq!(b.screen(), "a1", "the same file keeps its view");
    assert!(b.slot.source().is_some_and(|s| !s.is_snapshot()));
    b.slot.finish(request.token, text("draft"));
    assert!(b.slot.source().is_some_and(ShownSource::is_snapshot));
    let step = b.later(MS(5000)).editor("a", 1, 0);
    assert!(!step.changed && step.request.is_none());
    assert!(!b.slot.busy(), "a settled live preview does not poll");

    // Closed without saving: the file on disk is what it was, the screen is not.
    assert!(b.disk(&a).request.is_none());
    let request = b.later(DEBOUNCE).disk(&a).request.expect("from disk");
    assert_eq!(b.screen(), "draft");
    assert!(
        b.slot.source().is_some_and(ShownSource::is_snapshot),
        "reads still go to what is on screen"
    );
    b.slot.finish(request.token, text("a1"));
    b.settled(&a);
}

#[test]
fn typing_renders_after_a_pause_that_grows_with_the_text() {
    let mut b = Bench::new();
    let first = b.editor("a", 1, 0).request.expect("at once");
    b.slot.finish(first.token, text("0"));
    for version in 1..5 {
        assert!(b.later(MS(100)).editor("a", 1, version).request.is_none());
    }
    assert!(b.later(MS(249)).editor("a", 1, 4).request.is_none());
    let request = b.later(MS(1)).editor("a", 1, 4).request.expect("pause");
    b.slot.finish(request.token, text("4"));

    // The same version of another opening is another text; another file comes at once.
    assert!(b.editor("a", 2, 4).request.is_none());
    assert!(b.later(MS(250)).editor("a", 2, 4).request.is_some());
    assert!(b.editor("b", 3, 0).request.is_some());

    assert_eq!(live_debounce(0), MS(250));
    assert_eq!(live_debounce(4 << 20), MS(650));
}

#[test]
fn a_save_does_not_render_a_live_preview_but_a_preference_does() {
    let mut b = Bench::new();
    let first = b.editor("a", 1, 0).request.expect("at once");
    b.slot.finish(first.token, text("0"));
    b.slot.file_saved();
    b.slot.source_changed();
    assert!(b.later(MS(5000)).editor("a", 1, 0).request.is_none());
    b.slot.mark_changed();
    assert!(b.editor("a", 1, 0).request.is_some());
}

#[test]
fn a_text_too_large_for_a_live_preview_says_so_and_drops_late_results() {
    let mut b = Bench::new();
    let first = b.editor("a", 1, 0).request.expect("at once");
    let step = b.editor_of("a", 1, 1, LIVE_MAX_BYTES + 1);
    assert!(step.changed && step.request.is_none());
    b.slot.finish(first.token, text("late"));
    assert!(b.screen().contains("over 64 MiB"), "{}", b.screen());
    let step = b.editor_of("a", 1, 1, LIVE_MAX_BYTES + 1);
    assert!(!step.changed && !b.slot.busy());
}

/// The first part of a large file is there while the rest is read.
#[test]
fn a_file_whose_rest_is_still_read_keeps_the_pane_busy() {
    let a = [file("a", 1)];
    let mut b = Bench::showing(&a, text("a1"));
    let mut start = TextDoc::from_lines(Vec::new(), "text", false, 0);
    start.loading = true;
    let token = b.slot.token();
    b.slot
        .finish(token, Body::Static(Arc::new(Content::Text(start))));
    assert!(b.slot.loading_rest() && b.slot.busy());
    b.slot.finish(token, text("all"));
    b.settled(&a);
}

#[test]
fn a_superseded_render_is_dropped() {
    let mut b = Bench::new();
    let _ = b.disk(&[file("a", 1)]);
    let old = b.later(DEBOUNCE).disk(&[file("a", 1)]).request.expect("a");
    let new = b.editor("a", 1, 0).request.expect("editor");
    assert!(old.cancelled.load(Ordering::Relaxed));
    b.slot.finish(old.token, text("from disk"));
    assert_eq!(b.screen(), "loading");
    b.slot.finish(new.token, text("draft"));
    b.slot.finish(old.token, text("from disk"));
    assert_eq!(b.screen(), "draft");
}

#[test]
fn another_reading_replaces_a_render_under_way() {
    let a = [file("a", 1)];
    let mut b = Bench::showing(&a, text("a1"));
    let live = b.editor("a", 1, 0).request.expect("editor");
    let token = b.slot.read_again();
    assert!(
        b.slot.source().is_some_and(ShownSource::is_snapshot),
        "of the newest source"
    );
    b.slot.finish(live.token, text("draft"));
    assert_eq!(b.screen(), "loading");
    b.slot.finish(token, text("draft, other options"));
    assert!(b.editor("a", 1, 0).request.is_none());
    assert!(!b.slot.busy());
}

#[test]
fn several_files_keep_their_view_and_say_there_are_updates() {
    let files = [file("a", 1), file("b", 1)];
    let mut b = Bench::showing(&files, Body::Grid(Vec::new()));
    let changed = [file("a", 1), file("b", 2)];
    let step = b.disk(&changed);
    assert!(step.changed && step.request.is_none());
    assert!(b.slot.updates_available());
    b.settled(&changed);
    // Reloading keeps the view until the new one is there.
    let request = b.slot.render_now(changed.to_vec(), None, &b.cx);
    assert!(!b.slot.updates_available());
    assert_eq!(b.screen(), "grid");
    b.slot.finish(request.token, Body::Grid(Vec::new()));
    b.settled(&changed);
    // A larger window renders with it.
    b.slot.grow_window().expect("room");
    let wider = b.disk(&changed).request.expect("again").window;
    assert!(wider > request.window);
}

#[test]
fn an_empty_selection_clears_the_pane() {
    let a = [file("a", 1)];
    let mut b = Bench::showing(&a, text("a1"));
    b.slot.file.wrap = Some(true);
    let old = b.slot.token();
    assert!(b.disk(&[]).changed);
    b.slot.finish(old, text("late"));
    assert_eq!(b.screen(), "empty");
    assert!(b.slot.subject.is_none() && b.slot.file.wrap.is_none());
    b.settled(&[]);
}

/// A scan kept from before is there at once, as the answer to the request.
#[test]
fn a_kept_folder_scan_settles_at_once() {
    let d = [folder("d")];
    let mut b = Bench::showing(&d, scan(false));
    b.cx.recursive = true;
    let _ = b.disk(&d);
    let request = b.later(DEBOUNCE).disk(&d).request.expect("a setting");
    assert!(request.recursive);
    assert_eq!(b.screen(), "folder", "in place");
    b.slot.finish(request.token, scan(false));
    b.settled(&d);
}

#[test]
fn selection_change_stops_players_before_the_debounce_and_does_not_restart_them() {
    for video in [false, true] {
        let a = Entry::new(VfsUri::parse("/a.mp3").expect("uri"), EntryKind::File);
        let b = Entry::new(VfsUri::parse("/b.mp3").expect("uri"), EntryKind::File);
        let mut s = Session::default();
        let mut slot = ContentSlot::new();
        let token = slot
            .render_now(vec![a], None, &s.render_context(Instant::now()))
            .token;
        let body = Body::Static(Arc::new(Content::Meta(fm_content::MetaDoc {
            rows: vec![],
            hint: None,
            poster: None,
            video: video.then(|| fm_content::VideoInfo {
                path: "/a.mp4".into(),
                range: None,
                width: 640,
                height: 360,
                fps: 25.0,
                duration: 60.0,
                audio: None,
                audio_delay: 0.0,
                tracks: Default::default(),
            }),
            audio: (!video).then(|| fm_content::audio::AudioDoc {
                path: "/a.mp3".into(),
                duration: Some(60.0),
            }),
        })));
        slot.finish(token, body);
        s.contents.slots.insert(1, slot);
        s.audio_content_tick();
        s.video_tick();
        let slot = s.contents.slot(1).expect("slot");
        assert_eq!(slot.audio.is_some(), !video);
        assert_eq!(slot.video.is_some(), video);

        s.advance_slot(1, vec![b], Instant::now());
        assert!(s.contents.slot(1).expect("slot").audio.is_none());
        s.prefs.content_audio_autoplay = true;
        s.audio_content_tick();
        s.video_tick();
        let slot = s.contents.slot(1).expect("slot");
        assert!(slot.waiting());
        assert!(
            slot.audio.is_none(),
            "old audio must not restart while settling"
        );
        assert!(
            slot.video.is_none(),
            "old video must not restart while settling"
        );
    }
}

/// The rules above, for the message several files answer with.
#[test]
fn a_late_result_for_several_files_does_not_fill_a_cleared_pane() {
    let mut s = Session::default();
    let mut slot = ContentSlot::new();
    let files = vec![file("a", 1), file("b", 1)];
    let cx = s.render_context(Instant::now());
    let token = slot.render_now(files, None, &cx).token;
    s.contents.slots.insert(1, slot);
    s.advance_slot(1, Vec::new(), cx.now);
    let body = Body::Grid(Vec::new());
    ContentHub::push(
        &s.contents.inbox,
        Msg::BatchRendered {
            pane: 1,
            token,
            body,
        },
    );
    s.drain_contents();
    assert!(matches!(
        s.contents.slot(1).expect("slot").body,
        Body::Empty
    ));
}

#[test]
fn mixed_servers_do_not_use_the_first_servers_backend() {
    let mut s = Session::default();
    s.contents.slots.insert(1, ContentSlot::new());
    let files = ["sftp://alice@first/a.log", "sftp://alice@second/b.log"]
        .map(|uri| Entry::new(VfsUri::parse(uri).expect("uri"), EntryKind::File));
    let now = Instant::now();
    s.advance_slot(1, files.to_vec(), now);
    s.advance_slot(1, files.to_vec(), now + DEBOUNCE);
    assert!(matches!(&s.contents.slot(1).expect("slot").body,
        Body::Static(p) if matches!(&**p, Content::Error(e) if e.contains("single filesystem"))
    ));
}
