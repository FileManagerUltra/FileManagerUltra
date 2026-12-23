//! Who gets the keyboard: an open dialog keeps every key from the panes behind it, the one
//! opened last gets Esc and Enter, and a job's question waits for other dialogs.
#![allow(clippy::expect_used)]

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use egui::{Context, Event, Key};
use egui_kittest::{Harness, kittest::Queryable};
use fm_engine::{Session, remote::SftpPrompt};
use fm_ui::{
    Tokens,
    dialogs::{Dialog, Dialogs},
};
use fm_vfs::VfsUri;
use serde_json::json;

type State = (Dialogs, Session);

/// Every window of the app, in the order of `fm-app`.
fn windows(ctx: &Context, dialogs: &mut Dialogs, s: &mut Session, tokens: &Tokens) {
    dialogs.show(ctx, s, tokens);
    fm_ui::jobs::show(ctx, s, tokens);
    fm_ui::preferences::show(ctx, s, tokens);
    fm_ui::properties::show(ctx, s, tokens);
    fm_ui::search::show(ctx, s, tokens);
    fm_ui::sync::show(ctx, s, tokens);
    fm_ui::open_with::show(ctx, s, tokens);
    fm_ui::ffmpeg_prompt::show(ctx, s, tokens);
    fm_ui::compare_with::show(ctx, s, tokens);
    fm_ui::remote::host_key_dialog(ctx, s, tokens);
    fm_ui::remote::login_dialog(ctx, s, tokens);
    fm_ui::firewall_card::confirm_dialog(ctx, s, tokens);
    fm_ui::sftp_popup::sftp_prompt_dialog(ctx, s, tokens);
    fm_ui::picker::show(ctx, s, tokens);
    fm_ui::remote::host_key_alert(ctx, s, tokens);
    fm_ui::pane_switcher::show(ctx, s, tokens);
    fm_ui::about::licenses_dialog(ctx, tokens, &mut s.licenses_open);
    fm_ui::about::dialog(ctx, tokens, &mut s.about_open, &mut s.licenses_open);
}

fn uri(path: &str) -> VfsUri {
    VfsUri::parse(path).expect("uri")
}

fn send(s: &mut Session, id: &str, params: serde_json::Value) {
    s.dispatch(id, &params).expect(id);
}

type Open = fn(&mut Dialogs, &mut Session);

/// How to open each dialog. The ones that need a live server, a player or an opened archive
/// are covered by `every_window_is_built_by_dialog_style`.
fn every_dialog() -> Vec<(&'static str, Open)> {
    vec![
        ("New folder", |d, _| {
            d.request(Dialog::Mkdir {
                dir: uri("/dst"),
                name: String::new(),
            });
        }),
        ("New file", |d, _| {
            d.request(Dialog::NewFile {
                dir: uri("/dst"),
                name: String::new(),
            });
        }),
        ("Rename", |d, _| {
            d.request(Dialog::Rename {
                dir: uri("/dst"),
                current: "a.txt".into(),
                name: "a.txt".into(),
            });
        }),
        ("Rename workspace", |d, _| {
            d.request(Dialog::RenameWorkspace {
                tab: 0,
                name: "new".into(),
            });
        }),
        ("Rename bookmark", |d, _| {
            d.request(Dialog::RenameBookmark {
                uri: "/dst".into(),
                name: "new".into(),
            });
        }),
        ("Select by pattern", |d, _| {
            d.request(Dialog::SelectPattern {
                pattern: String::new(),
                mode: "replace",
            });
        }),
        ("Copy to", |d, _| {
            d.request(Dialog::Destination {
                command: "file.copy",
                sources: vec![uri("/dst/a.txt")],
                dest: String::new(),
            });
        }),
        ("Subtitles", |d, _| {
            d.request(Dialog::Subtitle {
                path: String::new(),
            });
        }),
        ("Playlist", |d, _| {
            d.request(Dialog::Playlist {
                save: false,
                path: String::new(),
            });
        }),
        ("Delete", |d, _| {
            d.request(Dialog::ConfirmDelete {
                sources: vec![uri("/dst/b.txt")],
            });
        }),
        ("Run program", |d, _| {
            d.request(Dialog::ConfirmRun {
                uri: uri("/dst/missing"),
                name: "missing".into(),
                editable: true,
            });
        }),
        ("Discard archive changes", |d, _| {
            d.request(Dialog::ConfirmArchiveDiscard {
                root: uri("/dst"),
                name: "site.zip".into(),
            });
        }),
        ("Close archive", |d, _| {
            d.request(Dialog::ConfirmArchiveClose {
                root: uri("/dst"),
                name: "site.zip".into(),
                count: 2,
            });
        }),
        ("Compress", |d, _| {
            let form = fm_ui::compress_dialog::CompressForm::new(vec![uri("/dst/a.txt")]);
            d.request(Dialog::Compress(Box::new(form.expect("form"))));
        }),
        ("End running process", |_, s| {
            s.pending_kind = Some((s.layout.focused(), fm_layout::PaneKind::Files));
        }),
        ("Unsaved work", |_, s| {
            s.unsaved_prompt = Some(fm_engine::workspace::UnsavedPrompt {
                after: fm_engine::workspace::AfterPrompt::Quit,
                names: vec!["Files".into()],
                ..Default::default()
            });
        }),
        ("Preferences", |_, s| s.preferences_open = true),
        ("About", |_, s| s.about_open = true),
        ("Licences", |_, s| s.licenses_open = true),
        ("Properties", |_, s| {
            send(s, "file.properties", json!({"sources": ["/dst/a.txt"]}));
        }),
        ("Find Files", |_, s| {
            send(s, "search.open", json!({"root": "/dst"}));
        }),
        ("Synchronize Folders", |_, s| {
            send(s, "sync.open", json!({}));
        }),
        ("Open With", |_, s| {
            s.open_with = Some(fm_engine::openwith_cmds::OpenWith::with_catalog(
                uri("/dst/a.txt"),
                fm_engine::openwith_cmds::AppCatalog {
                    apps: Vec::new(),
                    globs: Default::default(),
                    defaults: Default::default(),
                },
            ));
        }),
        ("Compare With", |_, s| {
            send(s, "file.compare_with", json!({"uri": "/dst/a.txt"}));
        }),
        ("Folder chooser", |_, s| {
            let params = json!({"purpose": "dialog.destination", "kind": "folder",
                "title": "Choose a folder", "start": "/dst"});
            send(s, "picker.open", params);
        }),
        ("Connect to Server", |_, s| {
            s.remote.sftp_prompt = Some(SftpPrompt::default());
        }),
        ("Network sign-in", |_, s| {
            send(s, "network.connect.dialog", json!({}));
        }),
        ("Host key changed", |_, s| {
            s.remote.host_key_alert = Some("The host key changed.".into());
        }),
        ("Pane Switcher", |_, s| {
            send(s, "pane.switcher", json!({}));
        }),
    ]
}

/// Files pane showing `/dst` (`a.txt`, `b.txt`) with the cursor on `a.txt`.
fn files_session() -> Session {
    let mem = fm_testkit::MemFs::new();
    mem.put_str("/dst/a.txt", b"old").expect("file");
    mem.put_str("/dst/b.txt", b"old").expect("file");
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem));
    show_dst(&mut s);
    s
}

fn show_dst(s: &mut Session) {
    let (pane, folder) = (s.layout.focused(), uri("/dst"));
    s.layout
        .state_mut(pane)
        .expect("pane")
        .navigate(folder.clone());
    s.ensure_read(folder.clone()).expect("read");
    wait(s, "listing", |s| s.dirs.state(&folder).is_ready());
    s.layout
        .state_mut(pane)
        .expect("pane")
        .listing
        .select_only(Some("a.txt"), 0);
}

fn wait(s: &mut Session, what: &str, done: impl Fn(&Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(s) {
        s.poll();
        assert!(Instant::now() < deadline, "{what}: {:?}", s.notice);
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The focused pane (`pane_ui`) with every window over it.
fn app(
    (dialogs, s): State,
    pane_ui: impl Fn(&mut egui::Ui, &mut Session, &Tokens) + 'static,
) -> Harness<'static, State> {
    let tokens = Tokens::dark();
    Harness::builder()
        .with_size(egui::vec2(1100.0, 850.0))
        .build_ui_state(
            move |ui, (dialogs, s): &mut State| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                pane_ui(ui, s, &tokens);
                windows(ui.ctx(), dialogs, s, &tokens);
            },
            (dialogs, s),
        )
}

/// [`app`] over a Files pane; rows it opens are recorded.
fn over_files(dialogs: Dialogs, s: Session) -> (Harness<'static, State>, Arc<Mutex<Vec<VfsUri>>>) {
    let pane = s.layout.focused();
    let opened: Arc<Mutex<Vec<VfsUri>>> = Arc::default();
    let seen = opened.clone();
    let h = app((dialogs, s), move |ui, s, tokens| {
        if let Some(uri) = fm_ui::listing::show(ui, s, pane, tokens, true)
            && let Ok(mut v) = seen.lock()
        {
            v.push(uri);
        }
    });
    (h, opened)
}

fn cursor(s: &Session) -> (usize, Vec<String>) {
    let listing = &s.layout.state(s.layout.focused()).expect("pane").listing;
    (listing.focused_row, listing.selection().cloned().collect())
}

fn type_text(h: &mut Harness<'_, State>, text: &str) {
    for c in text.chars() {
        h.event(Event::Text(c.to_string()));
        h.step();
    }
}

#[test]
fn no_key_reaches_the_files_pane_behind_any_dialog() {
    for (name, open) in every_dialog() {
        let mut state = (Dialogs::default(), files_session());
        open(&mut state.0, &mut state.1);
        let (mut h, opened) = over_files(state.0, state.1);
        h.run_steps(3);
        assert!(fm_ui::dialog_style::dialog_open(&h.ctx), "{name} is up");
        let before = cursor(&h.state().1);
        type_text(&mut h, "b");
        for key in [Key::ArrowDown, Key::End, Key::Delete, Key::Space] {
            h.key_press(key);
            h.step();
        }
        assert_eq!(cursor(&h.state().1), before, "{name}: the cursor moved");
        for key in [Key::Enter, Key::Escape] {
            h.key_press(key);
            h.step();
            assert!(
                opened.lock().expect("lock").is_empty(),
                "{name}: {key:?} opened a row"
            );
        }
    }
}

/// The checks above would pass on a pane that never takes keys.
#[test]
fn the_files_pane_takes_the_keys_without_a_dialog_and_beside_the_activity_panel() {
    for panel in [false, true] {
        let (mut h, opened) = over_files(Dialogs::default(), files_session());
        h.ctx
            .data_mut(|d| d.insert_temp(egui::Id::NULL.with("fm-jobs-open"), panel));
        h.run_steps(3);
        assert_eq!(h.query_by_label("Activity").is_some(), panel);
        let before = cursor(&h.state().1);
        h.key_press(Key::ArrowDown);
        h.run_steps(2);
        assert_ne!(cursor(&h.state().1), before, "panel {panel}");
        h.key_press(Key::Enter);
        h.run_steps(2);
        assert_eq!(opened.lock().expect("lock").len(), 1, "panel {panel}");
    }
}

/// Everything on the screen of the terminal in pane `pane`.
#[cfg(unix)]
fn screen(s: &Session, pane: fm_layout::PaneId) -> String {
    let snap = s.terminal_snapshot(pane).expect("terminal");
    snap.text_between((0, 0), (snap.rows - 1, snap.cols - 1))
}

/// A terminal echoes what it gets, so its screen shows whether a key arrived.
#[cfg(unix)]
#[test]
fn no_key_reaches_the_terminal_behind_any_dialog() {
    let mut s = files_session();
    let pane = s.layout.focused();
    s.layout.state_mut(pane).expect("pane").kind = fm_layout::PaneKind::Terminal;
    s.ensure_terminal(pane).expect("shell");
    let data = "clear; printf 'DO%sE' N; exec sleep 1000\n";
    send(&mut s, "term.input", json!({ "data": data }));
    wait(&mut s, "shell", |s| screen(s, pane).contains("DONE"));
    let mut h = app((Dialogs::default(), s), move |ui, s, tokens| {
        fm_ui::terminal::show(ui, s, pane, tokens, true);
    });
    h.run_steps(3);
    let settle = |h: &mut Harness<'_, State>| {
        for _ in 0..5 {
            std::thread::sleep(Duration::from_millis(10));
            h.state_mut().1.poll();
            h.step();
        }
    };
    for (name, open) in every_dialog() {
        let (dialogs, s) = h.state_mut();
        open(dialogs, s);
        h.run_steps(3);
        assert!(fm_ui::dialog_style::dialog_open(&h.ctx), "{name} is up");
        let before = screen(&h.state().1, pane);
        type_text(&mut h, "zq");
        for key in [Key::Backspace, Key::ArrowUp, Key::Delete, Key::Tab] {
            h.key_press(key);
            h.step();
        }
        settle(&mut h);
        assert_eq!(screen(&h.state().1, pane), before, "{name}");
        // Put it away without answering it.
        let (dialogs, s) = h.state_mut();
        *dialogs = Dialogs::default();
        close_all(s);
        h.run_steps(3);
        assert!(!fm_ui::dialog_style::dialog_open(&h.ctx), "{name} is gone");
    }
    let before = screen(&h.state().1, pane);
    type_text(&mut h, "zq");
    settle(&mut h);
    assert_ne!(screen(&h.state().1, pane), before, "typing works again");
}

#[cfg(unix)]
fn close_all(s: &mut Session) {
    s.pending_kind = None;
    s.unsaved_prompt = None;
    s.preferences_open = false;
    s.about_open = false;
    s.licenses_open = false;
    s.properties = None;
    s.search = None;
    s.open_with = None;
    s.compare = None;
    s.picker = None;
    s.remote.sftp_prompt = None;
    s.remote.login_prompt = None;
    s.remote.host_key_alert = None;
    s.pane_switcher = None;
    if s.sync.current_state().is_some() {
        send(s, "sync.close", json!({"discard": true}));
    }
}

/// A window built elsewhere would not have the keyboard. The two exceptions: the Equalizer is
/// a panel, and the Pane Switcher registers itself.
#[test]
fn every_window_is_built_by_dialog_style() {
    fn walk(dir: &std::path::Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(dir).expect("source folder") {
            let path = entry.expect("entry").path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = std::fs::read_to_string(&path).expect("source");
                if text.contains("Window::new(") || text.contains("Modal::new(") {
                    let name = path.file_name().expect("name");
                    found.push(name.to_string_lossy().into_owned());
                }
            }
        }
    }
    let ui = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let app = ui.join("../../../apps/fm-app/src");
    let mut found = Vec::new();
    walk(&ui, &mut found);
    walk(&app, &mut found);
    found.sort();
    assert_eq!(
        found,
        ["dialog_style.rs", "media_audio.rs", "pane_switcher.rs"]
    );
}

/// [`files_session`], while a copy waits on "File exists" for `a.txt`.
fn waiting_conflict() -> Session {
    let mem = fm_testkit::MemFs::new();
    mem.put_str("/src/a.txt", b"new").expect("source");
    mem.put_str("/dst/a.txt", b"old").expect("destination");
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem));
    show_dst(&mut s);
    let params = json!({"sources": ["/src/a.txt"], "dest": "/dst"});
    send(&mut s, "file.copy", params);
    wait(&mut s, "conflict", |s| {
        s.fileops.pending_conflict().is_some()
    });
    // The copy re-reads the folder; without its rows a pane takes no keys.
    wait(&mut s, "rows", |s| s.dirs.state(&uri("/dst")).is_ready());
    s
}

#[test]
fn enter_does_not_open_the_row_behind_file_exists() {
    let (mut h, opened) = over_files(Dialogs::default(), waiting_conflict());
    h.run_steps(3);
    assert!(h.query_by_label("Overwrite").is_some(), "the dialog is up");
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert!(
        opened.lock().expect("lock").is_empty(),
        "Enter opened the row behind the dialog"
    );
    let s = &h.state().1;
    let at = &s.layout.state(s.layout.focused()).expect("pane").location;
    assert_eq!(*at, uri("/dst"), "Enter went up behind the dialog");
    assert!(
        h.state().1.fileops.pending_conflict().is_some(),
        "still asks"
    );
}

#[test]
fn one_escape_closes_one_dialog() {
    let mut s = waiting_conflict();
    s.preferences_open = true;
    let (mut h, _) = over_files(Dialogs::default(), s);
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    let put_off = h.state().1.fileops.conflict_to_show().is_none();
    let closed = !h.state().1.preferences_open;
    assert!(
        put_off != closed,
        "one Esc: conflict put off {put_off}, Preferences closed {closed}"
    );
}

/// "Later" is for working on: the panes have the keyboard again.
#[test]
fn the_panes_have_the_keyboard_after_later() {
    let (mut h, opened) = over_files(Dialogs::default(), waiting_conflict());
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.query_by_label("Overwrite").is_none(), "it is gone");
    assert!(!fm_ui::dialog_style::dialog_open(&h.ctx));
    h.key_press(Key::Enter);
    h.run_steps(3);
    assert_eq!(opened.lock().expect("lock").len(), 1, "Enter opens it");
    assert!(h.query_by_label("Overwrite").is_none(), "and it stays away");
    assert!(h.state().1.question_waiting());
}

/// Preferences first, then a copy that finds an existing file.
fn question_behind_preferences() -> Harness<'static, State> {
    let mut s = files_session();
    s.preferences_open = true;
    let (mut h, _) = over_files(Dialogs::default(), s);
    h.run_steps(3);
    let s = &mut h.state_mut().1;
    // The same file twice: `/dst/a.txt` is there already.
    send(s, "file.mkdir", json!({"parent": "/dst", "name": "sub"}));
    wait(s, "folder", |s| {
        s.fileops.jobs().iter().all(|j| !j.state.is_running())
    });
    for _ in 0..2 {
        let params = json!({"sources": ["/dst/a.txt"], "dest": "/dst/sub"});
        send(s, "file.copy", params);
        wait(s, "copy", |s| {
            s.fileops.pending_conflict().is_some()
                || s.fileops.jobs().iter().all(|j| !j.state.is_running())
        });
    }
    assert!(s.fileops.pending_conflict().is_some(), "the copy asks");
    h.run_steps(3);
    h
}

#[test]
fn a_question_waits_for_preferences_and_opens_after_it() {
    let mut h = question_behind_preferences();
    assert!(h.query_by_label("Overwrite").is_none(), "it waits");
    h.key_press(Key::Escape);
    h.run_steps(3);
    let s = &h.state().1;
    assert!(!s.preferences_open, "Esc closes Preferences");
    assert!(s.fileops.pending_conflict().is_some(), "not cancelled");
    assert!(h.query_by_label("Overwrite").is_some(), "now it asks");
}

#[test]
fn a_waiting_question_shows_at_once_when_asked_for() {
    let mut h = question_behind_preferences();
    send(&mut h.state_mut().1, "job.question.show", json!(null));
    h.run_steps(3);
    assert!(h.query_by_label("Overwrite").is_some(), "on top");
    h.key_press(Key::Escape);
    h.run_steps(3);
    let s = &h.state().1;
    assert!(s.fileops.conflict_to_show().is_none(), "Esc puts it off");
    assert!(s.fileops.pending_conflict().is_some(), "without an answer");
    assert!(s.preferences_open, "and leaves Preferences open");
}

/// The status bar says a job waits; choosing it shows the question.
#[test]
fn the_status_bar_says_a_question_waits_and_shows_it() {
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(600.0, 60.0))
        .build_ui_state(
            move |ui, s: &mut Session| fm_ui::jobs::indicator(ui, s, &tokens),
            waiting_conflict(),
        );
    h.run_steps(2);
    h.get_by_label("Waiting for your answer: 1 file").click();
    h.run_steps(2);
    assert!(h.state().question_wanted);
}

#[test]
fn escape_closes_a_chooser_before_the_window_that_opened_it() {
    let mut s = files_session();
    send(&mut s, "search.open", json!({"root": "/dst"}));
    let (mut h, _) = over_files(Dialogs::default(), s);
    h.run_steps(3);
    let params = json!({"purpose": "search.root", "kind": "folder", "title": "Look in",
        "start": "/dst"});
    send(&mut h.state_mut().1, "picker.open", params);
    h.run_steps(3);
    h.key_press(Key::Escape);
    h.run_steps(3);
    assert!(h.state().1.picker.is_none(), "the chooser closed");
    assert!(h.state().1.search.is_some(), "Find Files stays");
}
