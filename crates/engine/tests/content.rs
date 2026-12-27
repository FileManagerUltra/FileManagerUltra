//! Content panes through `Session` commands (capability `preview-pane`).
#![allow(clippy::expect_used, clippy::panic)]

use std::time::{Duration, Instant};

use serde_json::json;

use fm_content::Content;
use fm_engine::Session;
use fm_engine::content_cmds::{Body, PreviewTop};
use fm_layout::{ContentSource, PaneId, PaneKind};
use fm_vfs::VfsUri;

struct Rig {
    s: Session,
    files: PaneId,
    content: PaneId,
    _dir: tempfile::TempDir,
}

#[test]
fn open_in_content_creates_once_then_reuses_and_retargets_existing_content() {
    let mut r = rig(&[("a.txt", b"first"), ("b.txt", b"second")]);
    r.select(&["a.txt", "b.txt"]);
    let uri =
        r.s.layout
            .state(r.files)
            .expect("files")
            .location
            .join("b.txt")
            .expect("uri");
    r.s.layout.close(r.content).expect("close initial preview");
    r.s.layout.focus_pane(r.files).expect("focus");
    r.s.dispatch("content.open", &json!({"uri": uri.to_string()}))
        .expect("open");
    assert_eq!(r.s.layout.panes().len(), 2);
    let content =
        r.s.layout
            .panes()
            .into_iter()
            .find(|id| r.s.pane_kind(*id) == Some(PaneKind::Content))
            .expect("content");
    assert_eq!(r.s.layout.focused(), r.files);
    assert_eq!(
        r.s.layout
            .state(r.files)
            .expect("files")
            .listing
            .selection()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        vec!["b.txt"],
    );
    assert!(pump(&mut r.s, |s| s.content_slot(content).is_some_and(
        |slot| slot.subject().is_some_and(|e| e.uri == uri)
            && matches!(slot.body(), Body::Static(_))
    )));
    r.s.layout.maximized = Some(r.files);
    r.s.dispatch("content.open", &json!({"uri": uri.to_string()}))
        .expect("reuse");
    assert_eq!(r.s.layout.maximized, None);
    assert_eq!(r.s.layout.panes().len(), 2);
    assert_eq!(r.s.pane_kind(content), Some(PaneKind::Content));
    let other =
        r.s.layout
            .split(r.files, fm_layout::Axis::Vertical, 0.5)
            .expect("split files");
    r.s.layout
        .state_mut(content)
        .expect("content")
        .content_source = ContentSource::Pane(other);
    r.s.layout.focus_pane(r.files).expect("focus");
    let first = uri.parent().expect("parent").join("a.txt").expect("uri");
    r.s.dispatch("content.open", &json!({"uri": first.to_string()}))
        .expect("retarget");
    assert_eq!(r.s.layout.panes().len(), 3);
    assert_eq!(r.s.layout.content_target(content), Some(r.files));
    assert!(pump(&mut r.s, |s| s.content_slot(content).is_some_and(
        |slot| slot.subject().is_some_and(|e| e.uri == first)
            && matches!(slot.body(), Body::Static(_))
    )));
}

#[test]
fn open_in_content_rejects_bad_or_missing_targets_without_layout_changes() {
    let mut r = rig(&[("a.txt", b"text")]);
    for bad in [
        json!(null),
        json!({}),
        json!({"uri": 4}),
        json!({"uri": ""}),
        json!({"uri": "/missing.txt"}),
        json!([]),
    ] {
        let panes = r.s.layout.panes();
        let focused = r.s.layout.focused();
        assert!(r.s.dispatch("content.open", &bad).is_err(), "{bad}");
        assert_eq!(r.s.layout.panes(), panes);
        assert_eq!(r.s.layout.focused(), focused);
    }
}

#[test]
fn open_in_content_from_thumbnails_selects_the_item_and_reuses_the_panel() {
    let mut r = rig(&[("a.txt", b"first")]);
    std::fs::create_dir(r._dir.path().join("sub")).expect("subfolder");
    std::fs::write(r._dir.path().join("sub/nested.txt"), b"nested").expect("file");
    let root = r.s.layout.state(r.files).expect("files").location.clone();
    r.s.refresh_read(root.clone()).expect("refresh");
    assert!(pump(&mut r.s, |s| s.pane_view_ready(r.files)));
    r.cursor("sub");
    let doc = r.wait_static();
    let Content::Dir(dir) = &*doc else {
        panic!("directory")
    };
    let entry = dir
        .items
        .iter()
        .find(|e| e.name == "nested.txt")
        .expect("nested file");
    let uri = entry.uri.clone();
    let sub = root.join("sub").expect("uri");
    r.s.grid_selection = Some(fm_engine::file_cmds::GridSelection {
        pane: r.content,
        dir: sub.clone(),
        items: vec![uri.clone()],
    });
    r.s.layout.focus_pane(r.content).expect("focus grid");
    r.s.dispatch("content.open", &json!({"uri": uri.to_string()}))
        .expect("preview thumbnail");
    assert_eq!(r.s.layout.panes().len(), 2);
    assert_eq!(r.s.layout.state(r.files).expect("files").location, sub);
    assert_eq!(r.s.layout.focused(), r.files);
    assert!(pump(&mut r.s, |s| s.content_slot(r.content).is_some_and(
        |slot| slot.subject().is_some_and(|e| e.uri == uri)
            && matches!(slot.body(), Body::Static(_))
    )));
    assert!(matches!(&*r.wait_static(), Content::Text(_)));
}

fn pump(s: &mut Session, mut until: impl FnMut(&mut Session) -> bool) -> bool {
    // Only a failure takes this long. Drawing an SVG first reads every system font, which took
    // over 10 s from a cold disk.
    let deadline = Instant::now() + Duration::from_secs(60);
    while Instant::now() < deadline {
        s.poll();
        if until(s) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

fn rig(files: &[(&str, &[u8])]) -> Rig {
    let dir = tempfile::tempdir().expect("tmp");
    for (n, data) in files {
        std::fs::write(dir.path().join(n), data).expect("write");
    }
    let mut s = Session::new().expect("session");
    let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
    let files_pane = s.layout.focused();
    s.layout
        .state_mut(files_pane)
        .expect("pane")
        .navigate(uri.clone());
    s.ensure_read(uri).expect("read");
    assert!(pump(&mut s, |s| s.pane_view_ready(files_pane)));
    s.dispatch("view.content.toggle", &json!({})).expect("open");
    let content = s
        .layout
        .panes()
        .into_iter()
        .find(|p| {
            s.layout
                .state(*p)
                .is_some_and(|st| st.kind == PaneKind::Content)
        })
        .expect("Content pane");
    Rig {
        s,
        files: files_pane,
        content,
        _dir: dir,
    }
}

impl Rig {
    fn select(&mut self, names: &[&str]) {
        self.s
            .layout
            .state_mut(self.files)
            .expect("pane")
            .listing
            .clear_selection();
        for name in names {
            let (entries, ix) = self.s.pane_view(self.files).expect("view");
            let row = ix
                .order
                .iter()
                .position(|i| entries.get(*i as usize).is_some_and(|e| e.name == *name))
                .expect("row");
            self.s
                .layout
                .state_mut(self.files)
                .expect("pane")
                .listing
                .toggle(name, row);
        }
    }

    fn cursor(&mut self, name: &str) {
        let (entries, ix) = self.s.pane_view(self.files).expect("view");
        let row = ix
            .order
            .iter()
            .position(|i| entries.get(*i as usize).is_some_and(|e| e.name == name))
            .expect("entry");
        let st = self.s.layout.state_mut(self.files).expect("pane");
        st.listing.on_current = false;
        st.listing.on_parent = false;
        st.listing.focused_row = row;
    }

    fn body(&self) -> &Body {
        self.s.content_slot(self.content).expect("slot").body()
    }

    fn wait_static(&mut self) -> std::sync::Arc<Content> {
        let p = self.content;
        assert!(pump(&mut self.s, |s| matches!(
            s.content_slot(p).map(|x| x.body()),
            Some(Body::Static(_))
        )));
        match self.body() {
            Body::Static(a) => a.clone(),
            _ => panic!("static"),
        }
    }
}

#[test]
fn new_content_pane_follows_focus_keeps_focus_and_never_closes() {
    let mut r = rig(&[("a.txt", b"hello")]);
    assert_eq!(r.s.layout.focused(), r.files);
    assert_eq!(
        r.s.layout.state(r.content).expect("st").content_source,
        ContentSource::Follow
    );
    r.s.dispatch("view.content.toggle", &json!({}))
        .expect("again");
    let panes = r.s.layout.panes();
    assert_eq!(panes.len(), 3, "a second Content pane, none closed");
    assert!(panes.contains(&r.content));
    assert_eq!(r.s.layout.focused(), r.files, "focus stays");
    let second = panes
        .into_iter()
        .find(|p| *p != r.files && *p != r.content)
        .expect("new pane");
    let st = r.s.layout.state(second).expect("st");
    assert_eq!(st.kind, PaneKind::Content);
    assert_eq!(st.content_source, ContentSource::Follow);
    assert!(st.edit.is_none());

    // A maximized pane is restored so the new pane shows.
    r.s.layout.maximized = Some(r.files);
    r.s.dispatch("view.content.toggle", &json!({}))
        .expect("from maximized");
    assert_eq!(r.s.layout.maximized, None);
    assert_eq!(r.s.layout.panes().len(), 4);
}

#[test]
fn filename_filters_reclassify_loaded_single_and_multi_contents() {
    let mut r = rig(&[("a.trace", b"alpha\n"), ("b.trace", b"beta\n")]);
    r.cursor("a.trace");
    assert!(matches!(&*r.wait_static(), Content::Text(_)));
    r.s.dispatch(
        "prefs.content.filters",
        &json!({"groups": [{"type": "logs", "patterns": ["*.trace"]}]}),
    )
    .expect("associate");
    let pane = r.content;
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|slot| slot.log())
        .is_some()));
    r.select(&["a.trace", "b.trace"]);
    wait_multi(&mut r, 2);
    r.s.dispatch(
        "prefs.content.filters",
        &json!({"groups": [{"type": "logs", "patterns": []}, {"type": "images", "patterns": ["*.trace"]}]}),
    )
    .expect("change");
    assert!(pump(&mut r.s, |s| matches!(
        s.content_slot(pane).map(|slot| slot.body()),
        Some(Body::Grid(_))
    )));
    r.s.dispatch(
        "prefs.content.filters",
        &json!({"groups": [{"type": "markdown", "patterns": ["*.trace"]}, {"type": "images", "patterns": []}]}),
    )
    .expect("markdown");
    r.select(&[]);
    r.cursor("a.trace");
    assert!(pump(
        &mut r.s,
        |s| matches!(s.content_slot(pane).map(|slot| slot.body()),
        Some(Body::Static(content)) if matches!(&**content, Content::Markdown(_)))
    ));
    r.s.dispatch("prefs.content.filters", &json!({"reset": true}))
        .expect("reset");
    assert!(pump(
        &mut r.s,
        |s| matches!(s.content_slot(pane).map(|slot| slot.body()),
        Some(Body::Static(content)) if matches!(&**content, Content::Text(_)))
    ));
}

#[test]
fn custom_structured_text_and_media_filters_reach_workers() {
    let mut r = rig(&[
        ("a.custom", b"{\"message\":\"hello\"}"),
        ("b.custom", b"<html>hello</html>"),
        ("c.custom", b"first,second\none,two\n"),
        ("d.custom", b"%PDF-1.7\n"),
    ]);
    r.s.dispatch(
        "prefs.content.filters",
        &json!({"groups": [
            {"type": "json", "patterns": ["a.custom"]},
            {"type": "html", "patterns": ["b.custom"]},
            {"type": "csv", "patterns": ["c.custom"]}
        ]}),
    )
    .expect("custom filters");
    r.cursor("a.custom");
    assert!(
        matches!(&*r.wait_static(), Content::Structured(doc) if doc.format == fm_content::Format::Json)
    );
    r.cursor("b.custom");
    let pane = r.content;
    assert!(pump(
        &mut r.s,
        |s| matches!(s.content_slot(pane).map(|slot| slot.body()),
        Some(Body::Static(content)) if matches!(&**content, Content::Text(doc) if doc.lang == "html"))
    ));
    // CSV associations open the table view.
    r.cursor("c.custom");
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|slot| slot.table())
        .is_some_and(|t| t.doc.columns.len() == 2)));
    r.cursor("d.custom");
    let pane = r.content;
    assert!(pump(
        &mut r.s,
        |s| matches!(s.content_slot(pane).map(|slot| slot.body()),
        Some(Body::Static(content)) if matches!(&**content, Content::Meta(doc) if doc.hint.as_deref().is_some_and(|hint| hint.contains("PDF"))))
    ));
}

fn wait_multi(rig: &mut Rig, sources: usize) {
    let pane = rig.content;
    assert!(pump(&mut rig.s, |s| s
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_some_and(|v| v.sources.len() == sources)));
}

fn visible_text(s: &Session, pane: PaneId) -> Vec<String> {
    let view = s.content_slot(pane).expect("slot").log().expect("log");
    let doc = view.doc.read().expect("doc");
    let indices: Vec<_> = view
        .filtered
        .as_ref()
        .map(|f| f.as_ref().clone())
        .unwrap_or_else(|| (0..doc.records.len() as u32).collect());
    indices
        .into_iter()
        .filter_map(|i| doc.records.get(i as usize).map(|r| r.text.clone()))
        .collect()
}

#[test]
fn selected_logs_share_filters_and_both_orders_without_losing_sources() {
    let mut r = rig(&[
        (
            "a.log",
            b"2024-05-01 11:00:00 ERROR alpha\n2024-05-01 12:00:00 INFO same-a\nunknown alpha\n",
        ),
        (
            "b.log",
            b"2024-05-01 10:00:00 ERROR beta\n2024-05-01 12:00:00 INFO same-b\nunknown beta\n",
        ),
        ("c.log", b"2024-05-01 09:00:00 ERROR gamma\n"),
    ]);
    r.select(&["b.log", "a.log"]);
    wait_multi(&mut r, 2);
    let pane = r.content;
    let lines = visible_text(&r.s, pane);
    assert!(lines[0].contains("alpha"));
    assert!(
        lines[3].contains("beta"),
        "concatenate in display order, not click order"
    );
    let view = r.s.content_slot(pane).expect("slot").log().expect("log");
    assert_eq!(
        view.sources
            .iter()
            .map(|s| s.entry.name.as_str())
            .collect::<Vec<_>>(),
        ["a.log", "b.log"]
    );
    assert_eq!(view.sources[0].records, 0..3);
    assert_eq!(view.sources[1].records, 3..6);
    for bad in [
        json!({"mode": null}),
        json!({"mode": "bad"}),
        json!({"mode": 1}),
    ] {
        assert!(r.s.dispatch("content.log.order", &bad).is_err());
    }
    r.s.dispatch("content.log.order", &json!({}))
        .expect("order");
    assert!(pump(&mut r.s, |s| visible_text(s, pane)[0].contains("beta")));
    let ordered = visible_text(&r.s, pane);
    assert!(ordered[2].contains("same-a"));
    assert!(ordered[3].contains("same-b"), "equal timestamps are stable");
    assert_eq!(&ordered[4..], &["unknown alpha", "unknown beta"]);
    r.s.dispatch(
        "content.log.search",
        &json!({"query": "alpha|beta", "regex": true}),
    )
    .expect("regex");
    r.s.dispatch("content.log.level", &json!({"level": "error"}))
        .expect("severity");
    assert!(pump(&mut r.s, |s| visible_text(s, pane).len() == 2));
    r.s.dispatch(
        "content.log.time_range",
        &json!({"from": "2024-05-01 10:30:00"}),
    )
    .expect("time");
    assert!(pump(&mut r.s, |s| visible_text(s, pane).len() == 1));
    assert!(visible_text(&r.s, pane)[0].contains("alpha"));
    r.s.dispatch("content.log.order", &json!({"mode": "concatenate"}))
        .expect("concat");
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_some_and(|v| !v.chronological)));
    assert_eq!(visible_text(&r.s, pane).len(), 1);
    assert!(
        r.s.dispatch("content.log.follow", &json!({"on": true}))
            .is_err()
    );
    r.select(&["a.log", "c.log"]);
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_some_and(|v| v
            .sources
            .get(1)
            .is_some_and(|s| s.entry.name == "c.log"))));
    assert_eq!(
        r.s.content_slot(pane)
            .expect("slot")
            .log()
            .expect("log")
            .filter
            .query,
        "alpha|beta"
    );
    r.select(&["c.log"]);
    assert!(pump(&mut r.s, |s| s.content_slot(pane).is_some_and(
        |slot| slot.subjects().len() == 1 && slot.log().is_some_and(|v| v.sources.is_empty())
    )));
}

#[test]
fn clearing_filters_restores_records_and_preserves_order_and_display_settings() {
    let mut r = rig(&[
        ("a.log", b"2024-05-01 11:00:00 ERROR alpha\n"),
        ("b.log", b"2024-05-01 10:00:00 INFO beta\n"),
    ]);
    r.select(&["a.log", "b.log"]);
    wait_multi(&mut r, 2);
    let pane = r.content;
    for (command, params) in [
        ("content.log.order", json!({"mode": "chronological"})),
        ("content.log.fold", json!({"mode": "expand"})),
        (
            "content.log.search",
            json!({"query": "alpha", "regex": true}),
        ),
        ("content.log.level", json!({"level": "error"})),
        (
            "content.log.time_range",
            json!({"from": "2024-05-01 10:30:00", "to": "2024-05-01 12:00:00"}),
        ),
    ] {
        r.s.dispatch(command, &params).expect("configure");
    }
    assert!(pump(&mut r.s, |s| visible_text(s, pane).len() == 1));
    for bad in [
        json!([]),
        json!({"pane": "bad"}),
        json!({"pane": -1}),
        json!({"pane": 9999}),
    ] {
        assert!(r.s.dispatch("content.log.clear_filters", &bad).is_err());
    }
    r.s.dispatch("content.log.clear_filters", &json!({"pane": pane}))
        .expect("clear");
    assert!(pump(&mut r.s, |s| visible_text(s, pane).len() == 2));
    let view = r.s.content_slot(pane).expect("slot").log().expect("log");
    assert!(view.filter.is_empty());
    assert!(view.filter_error.is_none());
    assert!(view.chronological && view.expand_all && view.columns);
    assert!(visible_text(&r.s, pane)[0].contains("beta"));
    r.s.dispatch("content.log.search", &json!({"query": "[", "regex": true}))
        .expect("bad regex");
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_some_and(|v| v.filter_error.is_some())));
    r.s.dispatch("content.log.clear_filters", &json!({"pane": pane}))
        .expect("clear error");
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_some_and(
            |v| v.filter.is_empty() && v.filter_error.is_none()
        )));
}

#[test]
fn selected_files_stay_loaded_until_explicit_reload_after_changes() {
    let mut r = rig(&[
        ("a.log", b"2024-05-01 11:00:00 ERROR alpha\n"),
        ("b.log", b"2024-05-01 10:00:00 INFO beta-longer\n"),
    ]);
    r.s.layout.focus_pane(r.files).expect("files");
    r.s.dispatch("view.sort.size", &json!({}))
        .expect("sort by size");
    r.select(&["a.log", "b.log"]);
    wait_multi(&mut r, 2);
    let pane = r.content;
    r.s.dispatch("content.log.order", &json!({"mode": "chronological"}))
        .expect("order");
    r.s.dispatch("content.log.search", &json!({"query": "alpha"}))
        .expect("search");
    assert!(pump(&mut r.s, |s| visible_text(s, pane).len() == 1));
    let doc =
        r.s.content_slot(pane)
            .expect("slot")
            .log()
            .expect("log")
            .doc
            .clone();
    std::fs::write(
        r._dir.path().join("a.log"),
        b"2024-05-01 11:00:00 ERROR alpha\n2024-05-01 12:00:00 ERROR alpha-new\n",
    )
    .expect("append");
    let location = r.s.layout.state(r.files).expect("pane").location.clone();
    r.s.refresh_read(location).expect("refresh listing");
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .is_some_and(|slot| slot.updates_available())));
    let view = r.s.content_slot(pane).expect("slot").log().expect("log");
    assert_eq!(
        view.sources[0].entry.name, "a.log",
        "metadata-driven sorting does not reload"
    );
    assert!(
        std::sync::Arc::ptr_eq(&doc, &view.doc),
        "keep the loaded document"
    );
    assert_eq!(visible_text(&r.s, pane).len(), 1);
    for bad in [
        json!([]),
        json!({"pane": "bad"}),
        json!({"pane": -1}),
        json!({"pane": 9999}),
    ] {
        assert!(r.s.dispatch("content.reload", &bad).is_err());
    }
    r.s.dispatch("content.reload", &json!({"pane": pane}))
        .expect("reload");
    assert!(pump(&mut r.s, |s| visible_text(s, pane).len() == 2));
    let slot = r.s.content_slot(pane).expect("slot");
    assert!(!slot.updates_available());
    let view = slot.log().expect("log");
    assert_eq!(
        view.sources[0].entry.name, "b.log",
        "explicit reload uses current listing order"
    );
    assert!(view.chronological);
    assert_eq!(view.filter.query, "alpha");
    assert!(!std::sync::Arc::ptr_eq(&doc, &view.doc));
    r.select(&["b.log"]);
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .is_some_and(|slot| slot.subjects().len() == 1)));
    assert!(
        r.s.dispatch("content.reload", &json!({"pane": pane}))
            .is_err()
    );
}

#[test]
fn selection_changes_even_with_an_unchanged_cursor_and_sort_order() {
    let mut r = rig(&[
        ("a.txt", b"alpha\n"),
        ("b.txt", b"beta\n"),
        ("c.txt", b"gamma\n"),
    ]);
    r.select(&["a.txt", "b.txt"]);
    wait_multi(&mut r, 2);
    let pane = r.content;
    let cursor = r.s.layout.state(r.files).expect("pane").listing.focused_row;
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .listing
        .toggle("c.txt", cursor);
    wait_multi(&mut r, 3);
    assert_eq!(
        r.s.layout.state(r.files).expect("pane").listing.focused_row,
        cursor
    );
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .listing
        .sort
        .dir = fm_layout::SortDir::Desc;
    r.s.invalidate_view(r.files);
    assert!(pump(&mut r.s, |s| s
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_some_and(|v| v
            .sources
            .first()
            .is_some_and(|source| source.entry.name == "c.txt"))));
    r.s.dispatch("content.log.search", &json!({"query": "beta"}))
        .expect("search");
    assert!(pump(&mut r.s, |s| visible_text(s, pane) == ["beta"]));
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .listing
        .clear_selection();
    r.cursor("a.txt");
    assert!(pump(&mut r.s, |s| s.content_slot(pane).is_some_and(
        |slot| slot.subjects().len() == 1 && matches!(slot.body(), Body::Static(_))
    )));
}

#[test]
fn gzip_rotations_and_missing_sources_are_not_silently_dropped() {
    use std::io::Write;
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
    gz.write_all(b"update-alternatives 2024-05-01 09:00:00: ERROR beta\n")
        .expect("compress");
    let compressed = gz.finish().expect("gz");
    let mut r = rig(&[
        ("a.log", b"2024-05-01 10:00:00 ERROR alpha\n"),
        ("b.log.1.gz", &compressed),
        ("gone.log", b"x"),
    ]);
    std::fs::remove_file(r._dir.path().join("gone.log")).expect("remove");
    // Keep the listing stale: a live refresh would (correctly) prune the vanished selection.
    r.s.watch.disable();
    r.select(&["a.log", "b.log.1.gz", "gone.log"]);
    wait_multi(&mut r, 3);
    let pane = r.content;
    let view = r.s.content_slot(pane).expect("slot").log().expect("log");
    assert!(
        view.sources[2]
            .note
            .as_ref()
            .expect("error")
            .contains("Cannot preview:")
    );
    assert_eq!(view.doc.read().expect("doc").records.len(), 2);
    r.s.dispatch("content.log.order", &json!({"mode": "chronological"}))
        .expect("sort");
    assert!(pump(&mut r.s, |s| visible_text(s, pane)[0].contains("beta")));
}

#[test]
fn images_and_mixed_formats_use_cards_and_source_count_is_bounded() {
    let mut r = rig(&[("a.txt", b"text"), ("b.bin", &[0, 1, 2, 3])]);
    r.select(&["a.txt", "b.bin"]);
    let pane = r.content;
    assert!(pump(
        &mut r.s,
        |s| matches!(s.content_slot(pane).map(|s| s.body()), Some(Body::Grid(items)) if items.len() == 2)
    ));
    assert!(!r.s.command_enabled("content.log.order"));
    let files: Vec<_> = (0..=fm_engine::content_multi::MAX_SOURCES)
        .map(|i| (format!("{i:02}.txt"), vec![b'x']))
        .collect();
    let refs: Vec<_> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_slice()))
        .collect();
    let mut r = rig(&refs);
    let names: Vec<_> = refs.iter().map(|(n, _)| *n).collect();
    r.select(&names);
    let pane = r.content;
    assert!(pump(
        &mut r.s,
        |s| matches!(s.content_slot(pane).map(|s| s.body()), Some(Body::Static(p)) if matches!(&**p, Content::Error(e) if e.contains("at most 64")))
    ));
}

#[test]
fn text_selection_renders_and_follows_the_cursor() {
    let mut r = rig(&[("a.txt", b"hello\nworld\n"), ("b.rs", b"fn main() {}\n")]);
    r.cursor("a.txt");
    let Content::Text(t) = &*r.wait_static() else {
        panic!("text")
    };
    assert_eq!(t.len(), 2);
    r.cursor("b.rs");
    assert!(pump(&mut r.s, |s| matches!(
        s.content_slot(r.content)
            .and_then(|x| x.subject())
            .map(|e| e.name.as_str()),
        Some("b.rs")
    )));
    let Content::Text(t) = &*r.wait_static() else {
        panic!("text")
    };
    assert_eq!(t.lang, "rs");
}

/// A text file larger than the first screen shows whole in the end, and while only its
/// start is shown the pane counts as busy (so the view keeps polling for the rest).
#[test]
fn a_large_text_file_arrives_whole_after_its_start() {
    let big = "a line of text\n".repeat(300_000);
    let mut r = rig(&[("big.txt", big.as_bytes())]);
    r.cursor("big.txt");
    let p = r.content;
    assert!(pump(&mut r.s, |s| matches!(
        s.content_slot(p).map(|x| x.body()),
        Some(Body::Static(c)) if matches!(&**c, Content::Text(d) if !d.loading)
    )));
    let Content::Text(t) = &*r.wait_static() else {
        panic!("text")
    };
    assert_eq!(t.line_count(), 300_000);
    assert!(!t.truncated);
    assert!(!r.s.content_slot(p).expect("slot").loading_rest());
}

/// A file larger than the preview holds (shrunk to 2 000 bytes here) shows the part around
/// a spot; Find counts and reaches every match in the whole file, loading the part around a
/// match outside the shown part when it is gone to.
#[test]
fn find_reaches_matches_outside_the_part_of_a_large_file() {
    use fm_engine::content_find_cmds::prepare;
    let text: String = (0..400)
        .map(|i| {
            if [10, 100, 390].contains(&i) {
                format!("line {i} needle\n")
            } else {
                format!("line {i}\n")
            }
        })
        .collect();
    let mut r = rig(&[("big.txt", text.as_bytes())]);
    r.s.contents.text_part_bytes = Some(2_000);
    r.cursor("big.txt");
    let p = r.content;
    let Content::Text(t) = &*r.wait_static() else {
        panic!("text")
    };
    assert!(t.is_part() && t.first_line == 0 && t.last_file_line() < 390);
    r.s.dispatch("content.find.open", &json!({})).expect("open");
    r.s.dispatch("content.find.set", &json!({"query": "needle"}))
        .expect("query");
    // The line of the current match, once Find settled.
    let settle = |s: &mut Session| -> (usize, usize, u64) {
        assert!(pump(s, |s| {
            prepare(s, p);
            !s.content_slot(p).expect("slot").find().busy
        }));
        let slot = s.content_slot(p).expect("slot");
        let find = slot.find();
        let Body::Static(c) = slot.body() else {
            panic!("static")
        };
        let Content::Text(doc) = &**c else {
            panic!("text")
        };
        let hit = find
            .matches
            .as_ref()
            .and_then(|m| m.hits.get(find.current))
            .expect("current match shown");
        (
            find.current_index(),
            find.total(),
            doc.file_line_of(hit.segment),
        )
    };
    assert_eq!(settle(&mut r.s), (0, 3, 10));
    let step = |s: &mut Session, dir: &str| {
        s.dispatch(&format!("content.find.{dir}"), &json!({}))
            .expect("step");
        settle(s)
    };
    assert_eq!(step(&mut r.s, "next"), (1, 3, 100));
    // Past the part: the part around line 390 is loaded and its match is current.
    assert_eq!(step(&mut r.s, "next"), (2, 3, 390));
    assert!(matches!(
        &*r.wait_static(),
        Content::Text(d) if d.first_line > 200 && d.is_part()
    ));
    // Back before the new part, and wrapping round from the first match to the last.
    assert_eq!(step(&mut r.s, "previous"), (1, 3, 100));
    assert_eq!(step(&mut r.s, "previous"), (0, 3, 10));
    assert_eq!(step(&mut r.s, "previous"), (2, 3, 390));
}

#[test]
fn parent_row_and_directories() {
    let mut r = rig(&[("a.txt", b"x")]);
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .listing
        .on_parent = true;
    r.s.poll();
    assert!(matches!(r.body(), Body::Empty));
    std::fs::create_dir(r._dir.path().join("sub")).expect("dir");
    std::fs::write(r._dir.path().join("sub/f"), b"1234").expect("f");
    let uri = r.s.layout.state(r.files).expect("pane").location.clone();
    r.s.refresh_read(uri).expect("refresh");
    assert!(pump(&mut r.s, |s| s
        .pane_view(r.files)
        .is_some_and(|(e, _)| e.len() == 2)));
    r.cursor("sub");
    let Content::Dir(d) = &*r.wait_static() else {
        panic!("dir")
    };
    assert_eq!((d.files, d.bytes), (1, 4));
}

#[test]
fn the_current_folder_row_shows_the_folder_itself() {
    let mut r = rig(&[("a.txt", b"x")]);
    let st = r.s.layout.state(r.files).expect("pane");
    assert!(st.listing.on_current, "navigating starts on `.`");
    let Content::Dir(d) = &*r.wait_static() else {
        panic!("dir")
    };
    assert_eq!((d.files, d.bytes), (1, 1));
    let location = r.s.layout.state(r.files).expect("pane").location.clone();
    let subject =
        r.s.content_slot(r.content)
            .and_then(|x| x.subject().map(|e| (e.name.clone(), e.uri.clone())));
    assert_eq!(subject, Some((".".to_string(), location)));
}

#[test]
fn pretty_is_opt_in_and_resets_on_file_change() {
    let mut r = rig(&[
        ("a.json", br#"{"a":1,"b":[1,2]}"#),
        ("bad.json", b"{oops"),
        ("c.json", b"[1]"),
    ]);
    r.cursor("a.json");
    let Content::Structured(d) = &*r.wait_static() else {
        panic!("structured")
    };
    assert_eq!(d.raw.len(), 1, "raw by default");
    assert!(!r.s.content_slot(r.content).expect("slot").file().pretty);
    r.s.dispatch("content.toggle_pretty", &json!({}))
        .expect("pretty");
    assert!(r.s.content_slot(r.content).expect("slot").file().pretty);
    r.s.dispatch("content.toggle_pretty", &json!({}))
        .expect("raw again");
    r.s.dispatch("content.toggle_pretty", &json!({}))
        .expect("pretty");
    r.cursor("c.json");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|x| x.subject())
            .is_some_and(|e| e.name == "c.json")
    }));
    assert!(
        !r.s.content_slot(r.content).expect("slot").file().pretty,
        "reset to raw"
    );
    r.cursor("bad.json");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|x| x.subject())
            .is_some_and(|e| e.name == "bad.json")
    }));
    r.wait_static();
    let err =
        r.s.dispatch("content.toggle_pretty", &json!({}))
            .expect_err("invalid");
    assert!(err.to_string().contains("not valid JSON"));
}

#[test]
fn svg_renders_and_toggles_to_its_source() {
    let mut r = rig(&[
        (
            "logo.svg",
            br##"<svg xmlns="http://www.w3.org/2000/svg" width="40" height="20"><rect width="40" height="20" fill="#00f"/><text x="2" y="15">Hi</text></svg>"##,
        ),
        ("broken.svg", b"<svg><g>"),
    ]);
    r.cursor("logo.svg");
    let Content::Svg(d) = &*r.wait_static() else {
        panic!("svg")
    };
    let image = d.image.as_ref().expect("drawn");
    assert_eq!(image.original, (40, 20));
    assert!(!d.source.raw.is_empty());
    // Pretty belongs to the source view.
    assert!(r.s.dispatch("content.toggle_pretty", &json!({})).is_err());
    r.s.dispatch("content.toggle_source", &json!({}))
        .expect("source");
    r.s.dispatch("content.toggle_pretty", &json!({}))
        .expect("pretty source");
    let slot = r.s.content_slot(r.content).expect("slot");
    assert!(slot.file().source && slot.file().pretty);
    r.s.dispatch("content.toggle_source", &json!({}))
        .expect("picture");
    let slot = r.s.content_slot(r.content).expect("slot");
    assert!(
        !slot.file().source && !slot.file().pretty,
        "back to the picture"
    );

    r.cursor("broken.svg");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|x| x.subject())
            .is_some_and(|e| e.name == "broken.svg")
    }));
    let Content::Svg(d) = &*r.wait_static() else {
        panic!("svg")
    };
    assert!(d.image.is_err(), "the reason is kept for the view");
    assert!(!d.source.raw.is_empty(), "and the source is shown");
}

#[test]
fn markdown_source_view_toggles_and_resets() {
    let mut r = rig(&[
        ("a.md", b"# Title\n\nsee [docs](https://example.org) here\n"),
        ("b.txt", b"plain"),
    ]);
    r.cursor("a.md");
    let Content::Markdown(d) = &*r.wait_static() else {
        panic!("markdown")
    };
    assert_eq!(d.source.len(), 3);
    assert!(!r.s.content_slot(r.content).expect("slot").file().source);
    r.s.dispatch("content.toggle_source", &json!({}))
        .expect("source");
    assert!(r.s.content_slot(r.content).expect("slot").file().source);
    r.s.dispatch("content.toggle_source", &json!({}))
        .expect("rendered again");
    r.s.dispatch("content.toggle_source", &json!({}))
        .expect("source");
    r.cursor("b.txt");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|x| x.subject())
            .is_some_and(|e| e.name == "b.txt")
    }));
    assert!(
        !r.s.content_slot(r.content).expect("slot").file().source,
        "reset"
    );
    r.wait_static();
    assert!(r.s.dispatch("content.toggle_source", &json!({})).is_err());
}

#[test]
fn relative_markdown_links_reveal_the_target_in_the_files_pane() {
    let mut r = rig(&[
        (
            "README.md",
            b"[other](other.txt#top) [gone](nothing-here.txt)",
        ),
        ("other.txt", b"x"),
    ]);
    r.cursor("README.md");
    r.wait_static();
    r.s.dispatch(
        "content.open_link",
        &json!({"url": "other.txt#top", "pane": r.content}),
    )
    .expect("relative link");
    assert_eq!(r.s.layout.focused(), r.files);
    assert_eq!(
        r.s.layout
            .state(r.files)
            .expect("pane")
            .listing
            .reveal
            .as_deref(),
        Some("other.txt")
    );
    for bad in [
        "#top",
        "/etc/passwd",
        "file:///etc/passwd",
        "../../../../../../../../x/\u{0}",
    ] {
        assert!(
            r.s.dispatch("content.open_link", &json!({"url": bad, "pane": r.content}))
                .is_err(),
            "{bad}"
        );
    }
}

#[test]
fn open_link_refuses_unsafe_links() {
    let mut s = Session::new().expect("session");
    for bad in [
        json!({}),
        json!({"url": 5}),
        json!({"url": "file:///etc/passwd"}),
        json!({"url": "javascript:alert(1)"}),
        json!({"url": "https://a b"}),
    ] {
        assert!(s.dispatch("content.open_link", &bad).is_err(), "{bad}");
    }
}

fn monolog(n: usize) -> Vec<u8> {
    (0..n)
        .map(|i| {
            format!(
                "[2024-05-01 10:00:{:02}] main.{}: line {i}\n",
                i % 60,
                if i % 5 == 0 { "ERROR" } else { "INFO" }
            )
        })
        .collect::<String>()
        .into_bytes()
}

#[test]
fn log_mode_filters_and_follows() {
    let mut r = rig(&[("app.log", &monolog(20))]);
    r.cursor("app.log");
    let p = r.content;
    assert!(pump(&mut r.s, |s| s
        .content_slot(p)
        .is_some_and(|x| x.log().is_some())));
    r.s.dispatch("content.log.level", &json!({"level": "error"}))
        .expect("level");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(p)
            .and_then(|x| x.log())
            .is_some_and(|l| l.filtered.as_ref().is_some_and(|f| f.len() == 4))
    }));
    assert!(
        r.s.dispatch("content.log.search", &json!({"query": "(", "regex": true}))
            .is_ok()
    );
    assert!(pump(&mut r.s, |s| s
        .content_slot(p)
        .and_then(|x| x.log())
        .is_some_and(|l| l.filter_error.is_some())));
    r.s.dispatch("content.log.search", &json!({"query": ""}))
        .expect("clear");
    assert!(
        r.s.dispatch("content.log.time_range", &json!({"from": "nonsense"}))
            .is_err()
    );
    r.s.dispatch("content.log.level", &json!({"level": null}))
        .expect("all");
    assert!(pump(&mut r.s, |s| s
        .content_slot(p)
        .and_then(|x| x.log())
        .is_some_and(|l| l.filtered.is_none())));

    r.s.dispatch("content.log.follow", &json!({"on": true}))
        .expect("follow");
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .open(r._dir.path().join("app.log"))
        .expect("open");
    std::io::Write::write_all(&mut f, b"[2024-05-01 11:00:00] main.CRITICAL: fresh\n")
        .expect("append");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(p)
            .and_then(|x| x.log())
            .is_some_and(|l| l.doc.read().expect("lock").records.len() == 21)
    }));
    r.s.dispatch("content.log.follow", &json!({"on": false}))
        .expect("off");
}

#[test]
fn configured_initial_tail_controls_single_and_combined_log_windows() {
    let data: String = (0..24_000)
        .map(|i| {
            format!(
                "[2024-05-01 10:00:00] main.INFO: record {i:06} {}\n",
                "x".repeat(80)
            )
        })
        .collect();
    assert!(data.len() > 2 << 20);
    for (tail, multi) in [(1, false), (0, false), (1, true), (0, true)] {
        let mut r = rig(&[("a.log", data.as_bytes()), ("b.log", data.as_bytes())]);
        r.s.dispatch("prefs.content.log", &json!({"tail_mib": tail}))
            .expect("setting");
        if multi {
            r.select(&["a.log", "b.log"]);
            wait_multi(&mut r, 2);
        } else {
            r.cursor("a.log");
            let pane = r.content;
            assert!(pump(&mut r.s, |s| s
                .content_slot(pane)
                .and_then(|slot| slot.log())
                .is_some()));
        }
        let v =
            r.s.content_slot(r.content)
                .expect("slot")
                .log()
                .expect("log");
        let d = v.doc.read().expect("doc");
        if tail == 0 {
            assert!(!d.more_before, "unlimited loads these small files fully");
            assert_eq!(d.records.len(), 24_000 * if multi { 2 } else { 1 });
        } else {
            assert!(d.more_before);
            assert!(
                d.records
                    .iter()
                    .map(|record| record.text.len())
                    .sum::<usize>()
                    <= (1 << 20) + 4096
            );
        }
    }
}

#[test]
fn combined_load_earlier_expands_all_sources_and_preserves_filters() {
    let payload: String = (0..30_000)
        .map(|i| {
            format!(
                "2024-05-01 10:00:00 INFO record{i:05} {}\n",
                "x".repeat(180)
            )
        })
        .collect();
    assert!(payload.len() > 4 << 20 && payload.len() < 8 << 20);
    let mut r = rig(&[("a.log", payload.as_bytes()), ("b.log", payload.as_bytes())]);
    r.select(&["a.log", "b.log"]);
    wait_multi(&mut r, 2);
    let pane = r.content;
    let view = r.s.content_slot(pane).expect("slot").log().expect("log");
    assert!(view.doc.read().expect("doc").more_before);
    assert!(view.doc.read().expect("doc").records.len() < 60_000);
    r.s.dispatch("content.log.search", &json!({"query": "record00000"}))
        .expect("search");
    assert!(pump(&mut r.s, |s| visible_text(s, pane).is_empty()));
    r.s.dispatch("content.log.order", &json!({"mode": "chronological"}))
        .expect("order");
    r.s.dispatch("content.log.earlier", &json!({}))
        .expect("earlier");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(pane).and_then(|s| s.log()).is_some_and(|v| {
            v.window_bytes == 16 << 20
                && !v.doc.read().expect("doc").more_before
                && v.filtered.as_ref().is_some_and(|f| f.len() == 2)
        })
    }));
    let view = r.s.content_slot(pane).expect("slot").log().expect("log");
    assert!(view.chronological);
    assert_eq!(view.filter.query, "record00000");
    let doc = view.doc.read().expect("doc");
    assert_eq!(doc.records.len(), 60_000);
    assert_ne!(
        view.record_key(0, &doc.records[0]),
        view.record_key(30_000, &doc.records[30_000])
    );
}

#[test]
fn log_marker_command_sets_and_clears() {
    let mut r = rig(&[("app.log", &monolog(5))]);
    r.cursor("app.log");
    let p = r.content;
    assert!(pump(&mut r.s, |s| s
        .content_slot(p)
        .is_some_and(|x| x.log().is_some())));
    r.s.dispatch("content.log.mark", &json!({})).expect("mark");
    let marks = |s: &Session| {
        s.content_slot(p)
            .and_then(|x| x.log())
            .map(|l| l.doc.read().expect("lock").marks.clone())
    };
    assert_eq!(marks(&r.s), Some(vec![5]));
    r.s.dispatch("content.log.mark", &json!({"clear": true}))
        .expect("clear");
    assert_eq!(marks(&r.s), Some(vec![]));
}

#[test]
fn source_pinning_and_missing_files_pane() {
    let mut r = rig(&[("a.txt", b"x")]);
    let other =
        r.s.layout
            .split(r.files, fm_layout::Axis::Vertical, 0.5)
            .expect("split");
    r.s.layout.focus_pane(r.files).expect("focus");
    r.s.dispatch("pane.content.source", &json!({"source": other}))
        .expect("pin");
    assert_eq!(r.s.layout.content_target(r.content), Some(other));
    assert!(
        r.s.dispatch("pane.content.source", &json!({"source": r.content}))
            .is_err()
    );
    r.s.dispatch("pane.content.source", &json!({"source": "focus"}))
        .expect("follow");
    assert_eq!(
        r.s.layout.state(r.content).expect("st").content_source,
        ContentSource::Follow
    );
    r.s.layout.state_mut(other).expect("st").kind = PaneKind::Git;
    r.s.dispatch("pane.content.source", &json!({"source": other}))
        .expect("pin a Git pane");
    assert_eq!(r.s.layout.content_git_source(r.content), Some(other));
    r.s.layout.state_mut(other).expect("st").kind = PaneKind::Terminal;
    assert!(
        r.s.dispatch("pane.content.source", &json!({"source": other}))
            .is_err(),
        "a Terminal pane is no source"
    );
}

#[test]
fn content_commands_without_a_content_pane_fail_gracefully() {
    let mut s = Session::new().expect("session");
    for id in [
        "content.zoom",
        "content.toggle_wrap",
        "content.toggle_pretty",
        "content.toggle_source",
        "content.log.follow",
        "content.log.mark",
        "content.log.earlier",
        "content.log.order",
    ] {
        assert!(!s.command_enabled(id), "{id}");
        assert!(s.dispatch(id, &json!({"mode": "in"})).is_err(), "{id}");
    }
}

#[test]
fn hostile_files_become_cards_not_crashes() {
    let mut big = vec![b'{'; 5000];
    big.extend(vec![b'['; 5000]);
    let mut r = rig(&[
        ("deep.json", &big),
        ("junk.png", b"\x89PNG\r\n\x1a\nxxxx"),
        ("blob.bin", &[0u8; 64]),
    ]);
    for name in ["deep.json", "junk.png", "blob.bin"] {
        r.cursor(name);
        assert!(pump(&mut r.s, |s| {
            s.content_slot(r.content)
                .and_then(|x| x.subject())
                .is_some_and(|e| e.name == name)
        }));
        r.wait_static();
    }
}

#[test]
fn thumbnail_mode_requests_only_the_visible_window() {
    use fm_engine::thumbs::ThumbState;
    let dir = tempfile::tempdir().expect("tmp");
    let tiny = |p: std::path::PathBuf| {
        image::RgbaImage::from_pixel(32, 16, image::Rgba([1, 2, 3, 255]))
            .save(p)
            .expect("png");
    };
    std::fs::create_dir(dir.path().join("photos")).expect("dir");
    for i in 0..40 {
        tiny(dir.path().join(format!("photos/{i:02}.png")));
    }
    std::fs::write(dir.path().join("photos/notes.txt"), b"x").expect("txt");
    let mut r = rig(&[]);
    let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .navigate(uri.clone());
    r.s.refresh_read(uri).expect("read");
    assert!(pump(&mut r.s, |s| s
        .pane_view(r.files)
        .is_some_and(|(e, _)| e.len() == 1)));
    r.cursor("photos");
    let Content::Dir(d) = &*r.wait_static() else {
        panic!("dir")
    };
    assert_eq!(d.items.len(), 41);

    r.s.dispatch("content.thumbs.toggle", &json!({}))
        .expect("on");
    r.s.dispatch("content.thumbs.visible", &json!({"first": 0, "count": 5}))
        .expect("visible");
    let items = d.items.clone();
    assert!(pump(&mut r.s, |s| {
        (0..5).all(|i| matches!(s.thumbs.get(&items[i], 160), ThumbState::Ready(_)))
    }));
    // Beyond one screen ahead nothing was queued.
    assert!(matches!(r.s.thumbs.get(&items[30], 160), ThumbState::None));
    // Text files get a tile, never a request.
    assert!(matches!(r.s.thumbs.get(&items[40], 160), ThumbState::None));

    r.s.dispatch("content.thumbs.visible", &json!({"first": 30, "count": 5}))
        .expect("scrolled");
    assert!(pump(&mut r.s, |s| {
        (30..35).all(|i| matches!(s.thumbs.get(&items[i], 160), ThumbState::Ready(_)))
    }));

    r.s.dispatch("content.thumbs.size", &json!({"size": "large"}))
        .expect("size");
    assert!(pump(&mut r.s, |s| {
        (30..35).all(|i| matches!(s.thumbs.get(&items[i], 512), ThumbState::Ready(_)))
    }));
    assert!(
        r.s.dispatch("content.thumbs.size", &json!({"size": "huge"}))
            .is_err()
    );
    r.s.dispatch("content.thumbs.sort", &json!({"by": "modified"}))
        .expect("sort");
    r.s.dispatch("content.thumbs.group", &json!({"on": false}))
        .expect("group");
    for bad in [json!({"by": "size"}), json!({}), json!({"by": 3})] {
        assert!(r.s.dispatch("content.thumbs.sort", &bad).is_err(), "{bad}");
    }
    assert!(
        r.s.dispatch("content.thumbs.group", &json!({"on": "yes"}))
            .is_err()
    );
    assert!(
        r.s.dispatch("content.thumbs.visible", &json!({"first": -1, "count": 5}))
            .is_err()
    );
    assert!(
        r.s.dispatch(
            "content.thumbs.visible",
            &json!({"first": 0, "count": 999999})
        )
        .is_err()
    );
}

#[test]
fn a_video_plays_pauses_and_seeks_in_the_content_pane() {
    let Some(ffmpeg) = fm_content::video::find_tool("ffmpeg") else {
        return;
    };
    let dir = tempfile::tempdir().expect("tmp");
    let clip = dir.path().join("clip.mp4");
    let made = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc=size=320x240:rate=25:duration=4")
        .args(["-pix_fmt", "yuv420p", "-y"])
        .arg(&clip)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        return;
    }
    let bytes = std::fs::read(&clip).expect("clip");
    let mut r = rig(&[("clip.mp4", &bytes)]);
    r.cursor("clip.mp4");
    let Content::Meta(m) = &*r.wait_static() else {
        panic!("video card")
    };
    assert!(m.video.is_some(), "ffprobe gave playback info");

    let state = |r: &Rig| {
        r.s.content_slot(r.content)
            .and_then(|sl| sl.video())
            .map(|v| (v.playing, v.pos, v.frame.is_some()))
    };
    // Nothing starts before the UI reports a width.
    assert!(pump(&mut r.s, |s| s
        .content_slot(r.content)
        .is_some_and(|sl| sl.video().is_some())));
    assert_eq!(state(&r).map(|t| t.2), Some(false));
    r.s.dispatch(
        "content.video.fit",
        &json!({"width": 300, "pane": r.content}),
    )
    .expect("fit");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|sl| sl.video())
            .is_some_and(|v| v.frame.is_some())
    }));
    let width = r.s.content_slot(r.content).and_then(|sl| sl.video());
    assert_eq!(
        width.and_then(|v| v.frame.as_ref()).map(|f| f.width),
        Some(300_u32.div_ceil(64) * 64).map(|w| w.min(320))
    );

    r.s.dispatch("content.video.play", &json!({"on": false}))
        .expect("pause");
    let paused = state(&r).expect("state");
    assert!(!paused.0);
    r.s.dispatch("content.video.seek", &json!({"to": 2.0}))
        .expect("seek");
    // A paused seek decodes one frame at the new position and stays paused.
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|sl| sl.video())
            .is_some_and(|v| v.player_is_idle() && v.frame.is_some() && (v.pos - 2.0).abs() < 0.01)
    }));
    assert!(!state(&r).expect("state").0);

    // Bad params are rejected and change nothing.
    assert!(
        r.s.dispatch("content.video.seek", &json!({"to": "x"}))
            .is_err()
    );
    assert!(
        r.s.dispatch("content.video.fit", &json!({"width": 0}))
            .is_err()
    );

    // Playing on to the end stops by itself.
    r.s.dispatch("content.video.play", &json!({"on": true}))
        .expect("play");
    r.s.dispatch("content.video.seek", &json!({"to": 3.9}))
        .expect("seek to the end");
    assert!(
        pump(&mut r.s, |s| {
            s.content_slot(r.content)
                .and_then(|sl| sl.video())
                .is_some_and(|v| !v.playing)
        }),
        "playback ends at the last frame"
    );
}

#[test]
fn a_folder_content_refreshes_after_a_file_action_inside_it() {
    let mut r = rig(&[]);
    let sub = r._dir.path().join("sub");
    std::fs::create_dir(&sub).expect("sub");
    std::fs::write(sub.join("x.txt"), b"x").expect("x");
    let sub_uri = VfsUri::parse(&sub.to_string_lossy()).expect("uri");
    r.s.refresh_read(r.s.layout.state(r.files).expect("pane").location.clone())
        .expect("refresh");
    let files = r.files;
    assert!(pump(&mut r.s, |s| s.pane_view_ready(files)));
    r.cursor("sub");
    let items = |p: &Content| match p {
        Content::Dir(d) => d.items.len(),
        _ => 0,
    };
    assert_eq!(items(&r.wait_static()), 1);
    r.s.dispatch(
        "file.mkdir",
        &json!({"parent": sub_uri.to_string(), "name": "z"}),
    )
    .expect("mkdir");
    let p = r.content;
    assert!(pump(&mut r.s, |s| matches!(
        s.content_slot(p).map(|x| x.body()),
        Some(Body::Static(a)) if items(a) == 2
    )));
}

#[test]
fn opening_a_folder_from_a_focused_content_navigates_the_files_pane() {
    let mut r = rig(&[]);
    let sub = r._dir.path().join("sub");
    std::fs::create_dir(&sub).expect("sub");
    let sub_uri = VfsUri::parse(&sub.to_string_lossy()).expect("uri");
    r.s.layout.focus_pane(r.content).expect("focus");
    r.s.dispatch("nav.open", &json!(sub_uri.to_string()))
        .expect("open");
    assert_eq!(r.s.layout.state(r.files).expect("files").location, sub_uri);
}

#[test]
fn new_images_in_a_shown_grid_get_thumbnails_without_a_window_change() {
    use fm_engine::thumbs::ThumbState;
    let mut r = rig(&[]);
    let sub = r._dir.path().join("sub");
    std::fs::create_dir(&sub).expect("sub");
    let png = |name: &str| {
        image::RgbaImage::from_pixel(8, 8, image::Rgba([1, 2, 3, 255]))
            .save(sub.join(name))
            .expect("png");
    };
    png("a.png");
    let files = r.files;
    r.s.refresh_read(r.s.layout.state(files).expect("pane").location.clone())
        .expect("refresh");
    assert!(pump(&mut r.s, |s| s.pane_view_ready(files)));
    r.cursor("sub");
    r.wait_static();
    r.s.dispatch("content.thumbs.toggle", &json!({}))
        .expect("on");
    r.s.dispatch("content.thumbs.visible", &json!({"first": 0, "count": 5}))
        .expect("visible");
    png("b.png");
    let sub_uri = VfsUri::parse(&sub.to_string_lossy()).expect("uri");
    r.s.refresh_read(sub_uri).expect("refresh");
    let p = r.content;
    let found = pump(&mut r.s, |s| {
        let Some(Body::Static(a)) = s.content_slot(p).map(|x| x.body()) else {
            return false;
        };
        let Content::Dir(d) = &**a else { return false };
        d.items
            .iter()
            .find(|e| e.name == "b.png")
            .is_some_and(|e| !matches!(s.thumbs.get(e, 160), ThumbState::None))
    });
    assert!(found, "new image was never requested");
}

/// A minimal CR2-like file: a little-endian TIFF whose IFD0 holds one JPEG strip.
fn tiny_raw(width: u32, height: u32) -> Vec<u8> {
    let mut jpeg = Vec::new();
    image::RgbImage::from_pixel(width, height, image::Rgb([200, 40, 40]))
        .write_to(
            &mut std::io::Cursor::new(&mut jpeg),
            image::ImageFormat::Jpeg,
        )
        .expect("jpeg");
    let mut data = b"II*\0\x08\0\0\0".to_vec();
    let entries: [(u16, u16, u32); 3] = [
        (259, 3, 6),
        (273, 4, 8 + 2 + 3 * 12 + 4),
        (279, 4, jpeg.len() as u32),
    ];
    data.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    for (tag, kind, value) in entries {
        data.extend_from_slice(&tag.to_le_bytes());
        data.extend_from_slice(&kind.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&jpeg);
    data
}

#[test]
fn raw_photos_show_and_thumbnail_without_a_configured_pattern() {
    use fm_engine::thumbs::ThumbState;
    let dir = tempfile::tempdir().expect("tmp");
    std::fs::create_dir(dir.path().join("photos")).expect("dir");
    std::fs::write(dir.path().join("photos/IMG_1.CR2"), tiny_raw(48, 32)).expect("raw");
    let mut r = rig(&[]);
    let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .navigate(uri.clone());
    r.s.refresh_read(uri).expect("read");
    assert!(pump(&mut r.s, |s| s
        .pane_view(r.files)
        .is_some_and(|(e, _)| e.len() == 1)));
    r.cursor("photos");
    let Content::Dir(d) = &*r.wait_static() else {
        panic!("dir")
    };
    let items = d.items.clone();
    assert!(
        r.s.prefs
            .content_filters
            .compile()
            .expect("rules")
            .kind("IMG_1.CR2")
            .is_none()
    );
    r.s.dispatch("content.thumbs.toggle", &json!({}))
        .expect("on");
    r.s.dispatch("content.thumbs.visible", &json!({"first": 0, "count": 5}))
        .expect("visible");
    assert!(pump(&mut r.s, |s| matches!(
        s.thumbs.get(&items[0], 160),
        ThumbState::Ready(t) if (t.width, t.height) == (48, 32)
    )));
    // The file itself previews as its embedded picture.
    let photos = VfsUri::parse(&dir.path().join("photos").to_string_lossy()).expect("uri");
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .navigate(photos.clone());
    r.s.refresh_read(photos).expect("read");
    assert!(pump(&mut r.s, |s| s
        .pane_view(r.files)
        .is_some_and(|(e, _)| e.len() == 1)));
    r.cursor("IMG_1.CR2");
    let content = r.content;
    let shown = pump(
        &mut r.s,
        |s| matches!(s.content_slot(content).map(|x| x.body()), Some(Body::Static(p)) if matches!(&**p, Content::Image(_))),
    );
    let Body::Static(p) = r.body() else {
        panic!("not loaded")
    };
    let Content::Image(doc) = &**p else {
        panic!("not a picture: {shown} {p:?}")
    };
    assert_eq!(
        (doc.width, doc.height, doc.format),
        (48, 32, "Canon CR2 camera preview")
    );
}

#[test]
fn closing_the_last_thumbnail_workspace_gives_back_thumbnail_memory() {
    use fm_engine::thumbs::ThumbState;
    let dir = tempfile::tempdir().expect("tmp");
    std::fs::create_dir(dir.path().join("photos")).expect("dir");
    for i in 0..4 {
        image::RgbaImage::from_pixel(64, 48, image::Rgba([9, 9, 9, 255]))
            .save(dir.path().join(format!("photos/{i}.png")))
            .expect("png");
    }
    let mut r = rig(&[]);
    let uri = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .navigate(uri.clone());
    r.s.refresh_read(uri).expect("read");
    assert!(pump(&mut r.s, |s| s
        .pane_view(r.files)
        .is_some_and(|(e, _)| e.len() == 1)));
    r.cursor("photos");
    let Content::Dir(d) = &*r.wait_static() else {
        panic!("dir")
    };
    let items = d.items.clone();
    r.s.dispatch("content.thumbs.toggle", &json!({}))
        .expect("on");
    r.s.dispatch("content.thumbs.visible", &json!({"first": 0, "count": 4}))
        .expect("visible");
    assert!(pump(&mut r.s, |s| items
        .iter()
        .all(|e| matches!(s.thumbs.get(e, 160), ThumbState::Ready(_)))));
    assert!(r.s.thumbs.memory_bytes() > 0);
    r.s.dispatch("workspace.new", &json!({})).expect("new");
    // Only hidden: the grid may come back, so its thumbnails stay.
    assert!(r.s.thumbs.memory_bytes() > 0);
    r.s.workspace_close_now(0).expect("close");
    assert_eq!(r.s.thumbs.memory_bytes(), 0);
}

#[test]
fn csv_files_open_as_a_live_table_that_sorts() {
    let mut csv = b"id;name;price\r\n".to_vec();
    for i in 0..3000 {
        csv.extend_from_slice(format!("{i};\"item\n{i}\";{},5\r\n", 3000 - i).as_bytes());
    }
    let mut r = rig(&[("export.csv", &csv), ("notes.txt", b"plain")]);
    r.cursor("export.csv");
    let content = r.content;
    assert!(pump(&mut r.s, |s| s
        .content_slot(content)
        .and_then(|slot| slot.table())
        .is_some_and(|t| t.indexing().is_none())));
    let table =
        r.s.content_slot(content)
            .and_then(|s| s.table())
            .expect("table");
    assert_eq!(table.doc.dialect.delimiter, b';');
    assert_eq!(table.total_rows(), 3000);
    assert_eq!(table.doc.column_name(2), "price");
    r.s.dispatch(
        "content.table.sort",
        &json!({"column": 2, "order": "asc", "pane": content}),
    )
    .expect("sort");
    let mut first = None;
    assert!(pump(&mut r.s, |s| {
        first = s
            .content_slot(content)
            .and_then(|slot| slot.table())
            .filter(|t| t.view_rows().is_some())
            .and_then(|t| t.row(0))
            .map(|(n, row)| (n, row.cell(0).to_string()));
        first.is_some()
    }));
    // Prices are 3000,5 down to 1,5 (decimal commas): the cheapest is the last row.
    assert_eq!(first, Some((2999, "2999".to_string())));
    // Another file replaces the table.
    r.cursor("notes.txt");
    assert!(pump(&mut r.s, |s| s
        .content_slot(content)
        .is_some_and(|slot| matches!(slot.body(), Body::Static(_)))));
}

fn png(w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    image::RgbaImage::from_pixel(w, h, image::Rgba([200, 30, 30, 255]))
        .write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
        .expect("png");
    out
}

/// `(texture width, texture height, original)` of the picture the Content pane shows.
fn shown_picture(s: &Session, pane: PaneId) -> Option<(u32, u32, (u32, u32))> {
    match s.content_slot(pane)?.body() {
        Body::Static(p) => match &**p {
            Content::Image(i) => Some((i.width, i.height, i.original)),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn a_downscaled_picture_is_decoded_again_at_the_size_asked_for() {
    let big = png(3000, 1500);
    let mut r = rig(&[("big.png", &big)]);
    r.cursor("big.png");
    let content = r.content;
    assert!(pump(&mut r.s, |s| shown_picture(s, content).is_some()));
    assert_eq!(
        shown_picture(&r.s, content),
        Some((2048, 1024, (3000, 1500))),
        "Fit gets the capped copy"
    );
    r.s.dispatch(
        "content.image.full",
        &json!({"pane": content, "edge": 4096}),
    )
    .expect("full");
    assert!(pump(&mut r.s, |s| shown_picture(s, content)
        .is_some_and(|i| i.0 == 3000)));
    assert_eq!(
        shown_picture(&r.s, content),
        Some((3000, 1500, (3000, 1500))),
        "never larger than the original"
    );
    // Asked once per picture: a second request starts nothing and changes nothing.
    r.s.dispatch(
        "content.image.full",
        &json!({"pane": content, "edge": 8192}),
    )
    .expect("again");
    assert_eq!(
        shown_picture(&r.s, content),
        Some((3000, 1500, (3000, 1500)))
    );
}

#[test]
fn a_picture_that_fits_is_not_decoded_again() {
    let small = png(800, 600);
    let mut r = rig(&[("small.png", &small)]);
    r.cursor("small.png");
    let content = r.content;
    assert!(pump(&mut r.s, |s| shown_picture(s, content).is_some()));
    let before = r.s.content_slot(content).map(|x| match x.body() {
        Body::Static(p) => std::sync::Arc::as_ptr(p),
        _ => std::ptr::null(),
    });
    r.s.dispatch(
        "content.image.full",
        &json!({"pane": content, "edge": 4096}),
    )
    .expect("full");
    for _ in 0..20 {
        r.s.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    let after = r.s.content_slot(content).map(|x| match x.body() {
        Body::Static(p) => std::sync::Arc::as_ptr(p),
        _ => std::ptr::null(),
    });
    assert_eq!(before, after, "the same picture stays");
    assert_eq!(shown_picture(&r.s, content), Some((800, 600, (800, 600))));
}

fn zip_with(files: &[(&str, &[u8])]) -> Vec<u8> {
    use std::io::{Cursor, Write};
    let mut w = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let o = zip::write::SimpleFileOptions::default();
    for (name, data) in files {
        w.start_file(*name, o).expect("start");
        w.write_all(data).expect("write");
    }
    w.finish().expect("finish").into_inner()
}

fn row<'a>(doc: &'a fm_content::MetaDoc, key: &str) -> Option<&'a str> {
    doc.rows
        .iter()
        .find(|(k, _)| k == key)
        .map(|(_, v)| v.as_str())
}

#[test]
fn an_archive_shows_as_a_card_without_mounting_it() {
    let zip = zip_with(&[("a.txt", b"hello"), ("sub/b.txt", b"world!!")]);
    let mut r = rig(&[("x.zip", &zip), ("broken.zip", b"not a zip at all")]);
    r.cursor("x.zip");
    let Content::Meta(doc) = &*r.wait_static() else {
        panic!("meta card")
    };
    assert_eq!(row(doc, "Format"), Some("zip"));
    assert_eq!(row(doc, "Entries"), Some("2 files, 1 folder"));
    assert!(row(doc, "Size").is_some_and(|s| s.contains("unpacked")));
    assert_eq!(row(doc, "Top level"), Some("a.txt, sub/"));
    assert!(row(doc, "Encrypted").is_none());
    assert!(
        doc.hint
            .as_deref()
            .is_some_and(|h| h.contains("Press Enter"))
    );
    assert!(r.s.archives.password_ask.is_none());

    r.cursor("broken.zip");
    assert!(pump(&mut r.s, |s| matches!(
        s.content_slot(r.content)
            .and_then(|x| x.subject())
            .map(|e| e.name.as_str()),
        Some("broken.zip")
    )));
    let Content::Meta(doc) = &*r.wait_static() else {
        panic!("meta card")
    };
    assert!(doc.hint.is_some());
}

/// A rotated, gzipped log previews as a log (the viewer reads it compressed), not as an
/// archive card; another single compressed file still shows the card.
#[test]
fn a_gzipped_log_shows_as_a_log_not_an_archive() {
    use std::io::Write;
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(b"2026-11-26 10:00:00 INFO started\n2026-11-26 10:00:01 WARN slow disk\n")
        .expect("gzip");
    let log = enc.finish().expect("gzip");
    let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    enc.write_all(b"{\"a\": 1}").expect("gzip");
    let json = enc.finish().expect("gzip");
    let mut r = rig(&[("alternatives.log.2.gz", &log), ("data.json.gz", &json)]);
    r.cursor("alternatives.log.2.gz");
    let p = r.content;
    assert!(
        pump(&mut r.s, |s| matches!(
            s.content_slot(p).map(|x| x.body()),
            Some(Body::Log(_))
        )),
        "the log viewer shows it"
    );
    r.cursor("data.json.gz");
    assert!(pump(&mut r.s, |s| matches!(
        s.content_slot(p)
            .and_then(|x| x.subject())
            .map(|e| e.name.as_str()),
        Some("data.json.gz")
    )));
    assert!(
        matches!(&*r.wait_static(), Content::Meta(_)),
        "archive card"
    );
}

#[test]
fn the_mode_label_follows_what_the_pane_shows() {
    use fm_engine::content_mode::ContentMode;
    let mut r = rig(&[("a.txt", b"x"), ("b.txt", b"y"), ("app.log", &monolog(5))]);
    let p = r.content;
    // Navigating starts on `.`: the folder itself.
    r.wait_static();
    assert_eq!(r.s.content_mode(p), Some(ContentMode::Folder));
    r.cursor("a.txt");
    assert!(pump(&mut r.s, |s| s.content_mode(p)
        == Some(ContentMode::Preview)));
    r.select(&["a.txt", "b.txt"]);
    assert!(pump(&mut r.s, |s| s.content_mode(p)
        == Some(ContentMode::Files(2))));
    r.select(&[]);
    r.cursor("app.log");
    assert!(pump(&mut r.s, |s| s
        .content_slot(p)
        .is_some_and(|x| x.log().is_some())));
    r.s.dispatch("content.log.follow", &json!({"on": true}))
        .expect("follow");
    assert_eq!(r.s.content_mode(p), Some(ContentMode::LiveLog));
    r.s.layout
        .state_mut(r.files)
        .expect("pane")
        .listing
        .on_parent = true;
    assert!(pump(&mut r.s, |s| s.content_mode(p).is_none()));
}

/// Rig with a 200-line `long.txt` previewed in the Content pane.
fn long_text_preview() -> (Rig, VfsUri) {
    let text: String = (1..=200).map(|n| format!("line {n}\n")).collect();
    let mut r = rig(&[("long.txt", text.as_bytes()), ("other.txt", b"x\n")]);
    r.cursor("long.txt");
    r.wait_static();
    let file =
        r.s.content_slot(r.content)
            .and_then(|slot| slot.subject())
            .map(|e| e.uri.clone())
            .expect("subject");
    (r, file)
}

/// F4 in the Content pane, then the editor's (top line, caret line) once loaded.
fn edit_and_report(r: &mut Rig) -> (usize, usize) {
    let pane = r.content;
    r.s.dispatch("editor.toggle", &json!({ "pane": pane }))
        .expect("edit");
    assert!(pump(&mut r.s, |s| {
        s.editor(pane)
            .is_some_and(|d| d.phase == fm_engine::editor_doc::Phase::Ready)
    }));
    let doc = r.s.editor(pane).expect("editor");
    let caret = doc.buffer.char_to_pos(doc.caret).expect("caret").line;
    (doc.scroll_line, caret)
}

fn leave_edit(r: &mut Rig) {
    let pane = r.content;
    r.s.dispatch("editor.toggle", &json!({ "pane": pane }))
        .expect("leave");
    assert!(pump(&mut r.s, |s| s.editor(pane).is_none()));
}

fn set_view_top(r: &mut Rig, top: PreviewTop) {
    let slot = r.s.content_slot_mut(r.content).expect("slot");
    slot.set_view_top(Some(top));
}

/// Capability `text-editor`: F4 keeps the scroll position, caret on the first visible line.
#[test]
fn edit_mode_opens_where_the_preview_was_scrolled() {
    let (mut r, _) = long_text_preview();
    set_view_top(&mut r, PreviewTop::Line(120));
    assert_eq!(edit_and_report(&mut r), (120, 120));
}

#[test]
fn a_rendered_preview_opens_at_the_same_fraction_and_a_stale_position_is_ignored() {
    let (mut r, _) = long_text_preview();
    set_view_top(&mut r, PreviewTop::Fraction(0.5));
    // 201 lines (the last is empty after the final newline): half way is line 100.
    assert_eq!(edit_and_report(&mut r), (100, 100));
    leave_edit(&mut r);
    // The position of one file does not hold for the next.
    let shows = |r: &mut Rig, name: &str| {
        let pane = r.content;
        r.cursor(name);
        assert!(pump(&mut r.s, |s| s
            .content_slot(pane)
            .and_then(|slot| slot.subject())
            .is_some_and(|e| e.name == name)));
        r.wait_static();
    };
    shows(&mut r, "other.txt");
    set_view_top(&mut r, PreviewTop::Line(150));
    shows(&mut r, "long.txt");
    assert_eq!(edit_and_report(&mut r), (0, 0));
}

#[test]
fn leaving_edit_mode_asks_the_preview_to_show_the_editors_top_line() {
    let (mut r, _) = long_text_preview();
    set_view_top(&mut r, PreviewTop::Line(80));
    edit_and_report(&mut r);
    leave_edit(&mut r);
    r.wait_static();
    let slot = r.s.content_slot_mut(r.content).expect("slot");
    assert_eq!(slot.take_reveal(), Some((80, 201)));
    assert_eq!(slot.take_reveal(), None, "once");
}

/// Double-clicking the previewed file (`editor.open` without a line) also keeps the place.
#[test]
fn opening_the_previewed_file_in_the_editor_keeps_the_preview_position() {
    let (mut r, file) = long_text_preview();
    set_view_top(&mut r, PreviewTop::Line(90));
    let pane = r.content;
    r.s.dispatch(
        "editor.open",
        &json!({ "uri": file.as_str(), "pane": pane, "activate": true }),
    )
    .expect("open");
    assert!(pump(&mut r.s, |s| {
        s.editor(pane)
            .is_some_and(|d| d.phase == fm_engine::editor_doc::Phase::Ready)
    }));
    let doc = r.s.editor(pane).expect("editor");
    assert_eq!(doc.scroll_line, 90);
}

/// Windows refuses to delete a file ffmpeg has open, so the player lets go first.
#[test]
fn a_video_that_is_playing_can_be_deleted() {
    let Some(ffmpeg) = fm_content::video::find_tool("ffmpeg") else {
        return;
    };
    let dir = tempfile::tempdir().expect("tmp");
    let clip = dir.path().join("clip.mp4");
    let made = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-f", "lavfi", "-i"])
        .arg("testsrc=size=320x240:rate=25:duration=30")
        .args(["-pix_fmt", "yuv420p", "-y"])
        .arg(&clip)
        .status();
    if !made.is_ok_and(|s| s.success()) {
        return;
    }
    let bytes = std::fs::read(&clip).expect("clip");
    let mut r = rig(&[("clip.mp4", &bytes)]);
    r.cursor("clip.mp4");
    let _ = r.wait_static();
    assert!(pump(&mut r.s, |s| s
        .content_slot(r.content)
        .is_some_and(|sl| sl.video().is_some())));
    r.s.dispatch(
        "content.video.fit",
        &json!({"width": 300, "pane": r.content}),
    )
    .expect("fit");
    r.s.dispatch(
        "content.video.play",
        &json!({"on": true, "pane": r.content}),
    )
    .expect("play");
    assert!(pump(&mut r.s, |s| {
        s.content_slot(r.content)
            .and_then(|sl| sl.video())
            .is_some_and(|v| v.playing && v.frame.is_some() && v.pos > 0.1)
    }));
    let uri =
        r.s.content_slot(r.content)
            .and_then(|sl| sl.subject())
            .map(|e| e.uri.clone())
            .expect("subject");
    let path = uri.local_path().expect("local");
    r.s.dispatch(
        "file.delete_permanent",
        &json!({"sources": [uri.to_string()], "confirm": true}),
    )
    .expect("delete");
    assert!(
        pump(&mut r.s, |_| !path.exists()),
        "still there: {:?}",
        r.s.notice
    );
}
