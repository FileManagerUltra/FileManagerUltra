use super::*;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use fm_engine::file_cmds::selection_uris;
use fm_testkit::MemFs;
use fm_vfs::Scheme;

fn group(folder: &str, start: usize, count: usize, collapsed: bool) -> Group {
    let root = VfsUri::parse("/r").expect("uri");
    let mut entry = fm_vfs::Entry::new(root.join(folder).expect("uri"), fm_vfs::EntryKind::Dir);
    entry.name = folder.to_string();
    Group {
        folder: fm_engine::gallery::Folder::root(root).child(&entry),
        start,
        count,
        collapsed,
    }
}

#[test]
fn the_plan_follows_headings_and_folded_groups() {
    // Three columns, 10 high rows, 4 high headings.
    let row = |_: usize, _: usize| 10.0;
    let flat = GridPlan::new(7, &[], 3, &row, 4.0);
    assert_eq!((flat.rows.len(), flat.total), (3, 30.0));
    assert_eq!(flat.step_rows(1, 1), 4);
    assert_eq!(flat.step_rows(5, 1), 6, "a short last row");
    assert_eq!(flat.step_rows(5, 10), 6, "a page past the end");
    assert_eq!(flat.step_rows(5, -10), 0);
    assert_eq!(flat.visible(0.0, 10.0), 0..1);
    assert_eq!(flat.window(&(1..3)), Some((3, 4)));

    let groups = [
        group("a", 0, 4, false),
        group("b", 4, 9, true),
        group("c", 4, 2, false),
    ];
    let plan = GridPlan::new(6, &groups, 3, &row, 4.0);
    let kinds: Vec<RowKind> = plan.rows.iter().map(|r| r.kind).collect();
    use RowKind::{Cells, Header};
    assert_eq!(
        kinds,
        [
            Header(0),
            Cells(0, 3),
            Cells(3, 4),
            Header(1),
            Header(2),
            Cells(4, 6)
        ]
    );
    assert_eq!(plan.step_rows(3, 1), 4);
    assert_eq!(plan.step_rows(5, -1), 3, "a shorter row above");
    assert_eq!(plan.window(&(3..5)), None, "only headings");
    assert_eq!(GridPlan::new(0, &[], 3, &row, 4.0).step_rows(0, 1), 0);
}

fn session(files: &[String]) -> Session {
    let mem = MemFs::new();
    for name in files {
        mem.put_str(name, b"x").expect("put");
    }
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem));
    open(&mut s, VfsUri::parse("/r").expect("uri"));
    s
}

fn open(s: &mut Session, uri: VfsUri) {
    s.layout.state_mut(1).expect("pane").navigate(uri.clone());
    s.ensure_read(uri).expect("read");
    until(s, |s| s.pane_view_ready(1));
    s.dispatch("view.mode.thumbnails", &json!({}))
        .expect("view");
}

fn until(s: &mut Session, mut done: impl FnMut(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.poll();
        if done(s) {
            return;
        }
        assert!(Instant::now() < deadline, "timed out");
        std::thread::sleep(Duration::from_millis(2));
    }
}

fn include(s: &mut Session, files: usize) {
    s.dispatch("content.thumbs.recursive", &json!({"on": true}))
        .expect("subfolders");
    until(s, |s| {
        !s.gallery_scanning(1) && s.gallery_view(1).is_some_and(|v| v.files == files)
    });
}

fn harness(s: Session, width: f32) -> Harness<'static, Session> {
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(vec2(width, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                crate::theme::apply_to(ui.ctx(), &tokens);
                let _ = crate::listing::show(ui, s, 1, &tokens, true);
            },
            s,
        );
    h.run_steps(3);
    h
}

fn names(files: &[&str]) -> Vec<String> {
    files.iter().map(|f| f.to_string()).collect()
}

fn selected(h: &Harness<'_, Session>) -> Vec<String> {
    let mut all: Vec<String> = selection_uris(h.state(), 1)
        .iter()
        .map(|u| u.path_str().to_string())
        .collect();
    all.sort();
    all
}

#[test]
fn tiles_of_one_name_have_different_accessible_names_and_select_by_place() {
    let mut s = session(&names(&["/r/a.txt", "/r/one/a.txt", "/r/two/a.txt"]));
    include(&mut s, 3);
    let mut h = harness(s, 900.0);
    h.set_size(vec2(900.0, 1000.0));
    h.run_steps(2);
    h.get_by_label("one/a.txt").click();
    h.run_steps(3);
    assert_eq!(selected(&h), ["/r/one/a.txt"]);
    assert_eq!(
        h.get_by_label("one/a.txt").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    h.get_by_label("two/a.txt")
        .click_modifiers(egui::Modifiers::COMMAND);
    h.run_steps(3);
    assert_eq!(selected(&h), ["/r/one/a.txt", "/r/two/a.txt"]);
    // Files of one name in two folders are counted once each, with both their sizes.
    assert_eq!(h.state().gallery_selected_size(1), Some((2, 2, 2)));
    // Folding a group takes its file out of the selection.
    h.get_by_label("one, 1 file").click();
    h.run_steps(3);
    assert_eq!(selected(&h), ["/r/two/a.txt"]);
    assert!(h.query_by_label("one/a.txt").is_none());
    // The keyboard opens it again.
    h.get_by_label("one, 1 file").focus();
    h.run_steps(2);
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(h.query_by_label("one/a.txt").is_some());
    assert_eq!(selected(&h), ["/r/two/a.txt"]);
}

#[test]
fn the_panes_own_line_counts_the_files_below_it() {
    let mut s = session(&names(&["/r/a.txt", "/r/one/a.txt", "/r/two/a.txt"]));
    include(&mut s, 3);
    assert_eq!(
        s.gallery_status(1).as_ref().and_then(status_text),
        None,
        "a finished search needs no line of its own"
    );
    let one = VfsUri::parse("/r/one/a.txt").expect("uri");
    assert!(s.gallery_select_uri(1, &one));
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(vec2(900.0, 40.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                crate::theme::apply_to(ui.ctx(), &tokens);
                crate::pane_status::show(ui, s, 1, &tokens, 28.0);
            },
            s,
        );
    h.run_steps(3);
    h.get_by_label("3 files in 3 folders");
    h.get_by_label("1 selected · 1 B");
}

#[test]
fn ten_thousand_tiles_answer_keys_and_draw_only_what_is_on_screen() {
    let files: Vec<String> = (0..10_000)
        .map(|i| format!("/r/d{:02}/{i:05}.txt", i % 20))
        .collect();
    let mut s = session(&files);
    include(&mut s, 10_000);
    s.dispatch("content.thumbs.group", &json!({"on": false}))
        .expect("flat");
    let mut h = harness(s, 900.0);
    let drawn = |h: &Harness<'_, Session>| h.query_all_by_role(Role::ListItem).count();
    assert!(drawn(&h) < 60, "{}", drawn(&h));
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    assert_eq!(h.state().gallery_cursor(1), Some(0), "enters at the first");
    h.key_press(Key::ArrowDown);
    h.run_steps(2);
    let below = h.state().gallery_cursor(1).expect("cursor");
    assert!(below > 1, "{below}");
    h.key_press(Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(h.state().gallery_cursor(1), Some(below + 1));
    h.key_press_modifiers(egui::Modifiers::SHIFT, Key::ArrowRight);
    h.run_steps(2);
    assert_eq!(selected(&h).len(), 2);
    h.key_press(Key::End);
    h.run_steps(3);
    assert_eq!(h.state().gallery_cursor(1), Some(9_999));
    let last = h.get_by_label_contains("d19/09999.txt").rect();
    assert!(last.top() >= 0.0 && last.bottom() <= 500.0, "{last}");
    assert!(drawn(&h) < 60);
    h.key_press(Key::Home);
    h.run_steps(3);
    assert_eq!(h.state().gallery_cursor(1), Some(0));
}

#[test]
fn the_header_changes_size_sort_and_grouping() {
    let mut s = session(&names(&["/r/a.txt", "/r/one/b.txt"]));
    include(&mut s, 2);
    let mut h = harness(s, 1000.0);
    let of = |h: &Harness<'_, Session>| h.state().layout.state(1).expect("pane").clone();
    h.get_by_label("Larger thumbnails").click();
    h.run_steps(3);
    assert_eq!(of(&h).gallery.size, 1);
    h.get_by_label("Smaller thumbnails").click();
    h.run_steps(3);
    assert_eq!(of(&h).gallery.size, 0);
    h.get_by_label_contains("Sorted ascending").click();
    h.run_steps(3);
    assert_eq!(of(&h).listing.sort.dir, SortDir::Desc);
    h.get_by_label("Include subfolders").click();
    h.run_steps(3);
    assert!(!of(&h).gallery.recursive);
    assert!(h.query_by_label("one/b.txt").is_none());
    assert!(h.query_by_label("one/").is_some(), "the folder itself");
    assert_eq!(h.state().notice, None);
}

/// Every control is at least 24 points and inside the pane, however narrow it is.
#[test]
fn the_header_fits_any_width() {
    for width in [
        220.0, 250.0, 280.0, 300.0, 330.0, 360.0, 420.0, 640.0, 1000.0,
    ] {
        let mut s = session(&names(&["/r/a.txt", "/r/one/b.txt"]));
        include(&mut s, 2);
        let h = harness(s, width);
        for name in [
            "Include subfolders",
            "Smaller thumbnails",
            "Larger thumbnails",
            "View mode: Thumbnails",
            "Choose view mode",
        ] {
            let rect = h.get_by_label(name).rect();
            assert!(
                rect.left() >= 0.0 && rect.right() <= width + 0.5,
                "{name} at {width}: {rect}"
            );
            assert!(
                rect.width() >= 23.5 && rect.height() >= 23.5,
                "{name} at {width}: {rect}"
            );
        }
        let option = h.get_by_label("Include subfolders").rect();
        let view = h.get_by_label("View mode: Thumbnails").rect();
        assert!(option.right() <= view.left(), "{width}");
        assert!((option.center().y - view.center().y).abs() < 4.0, "{width}");
        let smaller = h.get_by_label("Smaller thumbnails").rect();
        let larger = h.get_by_label("Larger thumbnails").rect();
        assert!(
            (smaller.center().y - larger.center().y).abs() < 1.0,
            "the size controls stay together at {width}"
        );
    }
}

#[test]
fn a_server_shows_names_and_says_why() {
    let mem = MemFs::new().with_scheme(Scheme::Sftp);
    let at = VfsUri::parse("sftp://host/r").expect("uri");
    mem.put_file(&at.join("photo.png").expect("uri"), b"x")
        .expect("put");
    let mut s = Session::new().expect("session");
    s.backends.register_at(at.authority(), Arc::new(mem));
    open(&mut s, at);
    let h = harness(s, 700.0);
    h.get_by_label("photo.png");
    h.get_by_label_contains("only for folders on this computer");
    assert!(
        h.get_by_label("Include subfolders")
            .accesskit_node()
            .is_disabled()
    );
    assert_eq!(h.state().notice, None);
}

#[test]
fn a_picture_that_arrives_keeps_the_tile_on_top_in_place() {
    let files: Vec<String> = (0..400).map(|i| format!("/r/m/{i:03}.txt")).collect();
    let mut s = session(&files);
    include(&mut s, 400);
    s.dispatch("content.thumbs.group", &json!({"on": false}))
        .expect("flat");
    let mut h = harness(s, 700.0);
    h.state_mut()
        .layout
        .state_mut(1)
        .expect("pane")
        .listing
        .scroll = 4000.0;
    h.run_steps(3);
    let top = |h: &Harness<'_, Session>| -> VfsUri {
        let a: Option<Anchor> = h
            .ctx
            .data(|d| d.get_temp(Id::NULL.with(("gallery-anchor", 1u64))));
        a.expect("anchor").tile
    };
    let before = top(&h);
    // A larger size moves every row; the tile at the top stays at the top.
    h.state_mut()
        .dispatch("content.thumbs.size", &json!({"size": "medium"}))
        .expect("size");
    h.run_steps(3);
    let view = h.state_mut().gallery_view(1).expect("tiles");
    let row = |uri: &VfsUri| view.position(uri).expect("tile") as isize;
    let after = top(&h);
    assert!((row(&after) - row(&before)).abs() < 4, "{before} {after}");
}

/// What is dragged is what is on screen as selected; a tile outside the selection goes alone.
#[test]
fn a_drag_carries_the_picked_files_by_their_whole_path() {
    let mut s = session(&names(&["/r/a.txt", "/r/one/a.txt", "/r/two/a.txt"]));
    include(&mut s, 3);
    for uri in ["/r/one/a.txt", "/r/two/a.txt"] {
        let view = s.gallery_view(1).expect("tiles");
        let row = view.position(&VfsUri::parse(uri).expect("uri"));
        s.gallery_pick(1, row.expect("tile"), Pick::Toggle);
    }
    for (tile, fold, expected) in [
        ("one/a.txt", false, vec!["/r/one/a.txt", "/r/two/a.txt"]),
        ("one/a.txt", true, vec!["/r/one/a.txt"]),
        ("a.txt", true, vec!["/r/a.txt"]),
    ] {
        s.dispatch(
            "content.thumbs.collapse",
            &json!({"folder": "two", "on": fold}),
        )
        .expect("fold");
        let mut h = harness(session_like(&mut s), 900.0);
        let at = h.get_by_label(tile).rect().center();
        let press = |pressed, pos| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        h.event(egui::Event::PointerMoved(at));
        h.run_steps(1);
        h.event(press(true, at));
        h.run_steps(1);
        h.event(egui::Event::PointerMoved(at + vec2(30.0, 30.0)));
        h.run_steps(2);
        let payload =
            egui::DragAndDrop::payload::<crate::dnd::DragPayload>(&h.ctx).expect("a drag");
        let mut sources: Vec<&str> = payload.sources.iter().map(|u| u.path_str()).collect();
        sources.sort();
        assert_eq!(sources, expected, "{tile}");
        s = std::mem::replace(h.state_mut(), Session::new().expect("session"));
    }
}

fn session_like(s: &mut Session) -> Session {
    std::mem::replace(s, Session::new().expect("session"))
}

#[test]
fn only_files_in_a_subfolder_offer_show_in_files() {
    let mut s = session(&names(&["/r/a.txt", "/r/one/b.txt"]));
    include(&mut s, 2);
    let mut h = harness(s, 900.0);
    for (tile, offered) in [("one/b.txt", true), ("a.txt", false)] {
        h.get_by_label(tile).click_secondary();
        h.run_steps(3);
        assert_eq!(h.query_by_label("Show in Files").is_some(), offered);
        assert_eq!(h.state().gallery_selected_count(1), 1);
        h.key_press(Key::Escape);
        h.run_steps(3);
    }
    h.get_by_label("one/b.txt").click_secondary();
    h.run_steps(3);
    h.get_by_label("Show in Files").click();
    h.run_steps(2);
    let action = crate::context_menu::take_folder_action(&h.ctx).expect("queued");
    assert_eq!(action.id, "file.reveal");
    assert_eq!(action.folder.path_str(), "/r/one/b.txt");
}

#[test]
fn the_view_button_opens_a_list_of_modes() {
    let mut h = harness(session(&names(&["/r/a.txt"])), 700.0);
    h.get_by_label("Choose view mode").click();
    h.run_steps(3);
    h.get_by_label_contains("Details").click();
    h.run_steps(3);
    let view = h.state().layout.state(1).expect("pane").view;
    assert_eq!(view, Some(fm_layout::ListingView::Details));
    assert_eq!(h.state().notice, None);
}
