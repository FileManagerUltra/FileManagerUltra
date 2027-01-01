#![allow(clippy::expect_used)]

use egui::{Context, Id};
use egui_kittest::{
    Harness,
    kittest::{NodeT, Queryable},
};
use fm_engine::{Session, remote::SftpPrompt};
use fm_ui::{
    Tokens,
    dialogs::{Dialog, Dialogs},
};
use fm_vfs::VfsUri;
use serde_json::json;

fn drag<T>(h: &mut Harness<'_, T>, id: Id) {
    h.run_steps(3);
    // Background work (a folder count, an app scan) can resize the auto-sized, centred
    // window when it lands; a resize under the pointer loses the drag. Wait until the
    // window has kept its rect for 10 frames.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut last = None;
    let mut stable = 0;
    while stable < 10 && std::time::Instant::now() < deadline {
        h.run_steps(1);
        let rect = h.ctx.memory(|m| m.area_rect(id));
        if rect == last {
            stable += 1;
        } else {
            (last, stable) = (rect, 0);
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let before = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    assert!(
        before.center().distance(h.ctx.content_rect().center()) < 2.0,
        "initially centered: {before:?}"
    );
    let start = egui::pos2(before.center().x, before.top() + 16.0);
    let delta = egui::vec2(60.0, 35.0);
    h.hover_at(start);
    h.run_steps(3);
    h.drag_at(start);
    h.run_steps(3);
    h.hover_at(start + delta);
    h.run_steps(3);
    h.drop_at(start + delta);
    h.run_steps(3);
    let after = h.ctx.memory(|m| m.area_rect(id)).expect("dragged window");
    assert!(
        (after.min - before.min - delta).length() < 2.0,
        "{before:?} -> {after:?}"
    );
    h.run_steps(3);
    let settled = h.ctx.memory(|m| m.area_rect(id)).expect("settled window");
    assert!(
        (settled.min - after.min).length() < 1.0,
        "position persists"
    );
}

#[test]
fn operation_dialogs_drag_and_title_close_cancels_without_dispatch() {
    let root = VfsUri::root_file();
    for tokens in [Tokens::dark(), Tokens::light()] {
        for dialog in [
            Dialog::Mkdir {
                dir: root.clone(),
                name: "folder".into(),
            },
            Dialog::NewFile {
                dir: root.clone(),
                name: "file".into(),
            },
            Dialog::Rename {
                dir: root.clone(),
                current: "old".into(),
                name: "new".into(),
            },
            Dialog::RenameWorkspace {
                tab: 0,
                name: "new".into(),
            },
            Dialog::RenameBookmark {
                uri: "/".into(),
                name: "new".into(),
            },
            Dialog::Destination {
                command: "file.copy",
                sources: vec![root.clone()],
                dest: "/".into(),
            },
            Dialog::SelectPattern {
                pattern: "*".into(),
                mode: "replace",
            },
            Dialog::Playlist {
                save: false,
                path: "/music/list.m3u8".into(),
            },
            Dialog::Playlist {
                save: true,
                path: "/music/queue.m3u8".into(),
            },
            Dialog::ConfirmDelete {
                sources: vec![root.clone()],
            },
            Dialog::ConfirmRun {
                uri: root.clone(),
                name: "program".into(),
                editable: true,
            },
            Dialog::ConfirmArchiveDiscard {
                root: root.clone(),
                name: "site.zip".into(),
            },
            Dialog::ConfirmArchiveClose {
                root: root.clone(),
                name: "site.zip".into(),
                count: 2,
            },
        ] {
            let id = Id::NULL.with(match &dialog {
                Dialog::ConfirmDelete { .. } => "fm-confirm-delete",
                Dialog::ConfirmArchiveDiscard { .. } => "fm-confirm-archive-discard",
                Dialog::ConfirmArchiveClose { .. } => "fm-confirm-archive-close",
                Dialog::ConfirmRun { .. } => "fm-confirm-run",
                Dialog::SelectPattern { .. } => "fm-pattern-dialog",
                _ => "fm-name-dialog",
            });
            let mut dialogs = Dialogs::default();
            dialogs.request(dialog);
            let mut h = Harness::builder()
                .with_size(egui::vec2(1000.0, 800.0))
                .build_ui_state(
                    move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                        fm_ui::theme::apply_to(ui.ctx(), &tokens);
                        dialogs.show(ui.ctx(), s, &tokens);
                    },
                    (dialogs, Session::new().expect("session")),
                );
            drag(&mut h, id);
            h.get_by_label("Close window").click();
            h.key_press(egui::Key::Enter);
            h.run();
            assert!(!h.state().0.is_open());
            assert!(h.state().1.fileops.jobs().is_empty());
            assert!(h.state().1.running);
        }
    }
}

#[test]
fn key_file_browse_uses_the_shared_picker_and_fills_the_field() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let dir = tempfile::tempdir().expect("tmp");
        let key = dir.path().join("id_test");
        std::fs::write(&key, "k").expect("key");
        let mut s = Session::new().expect("session");
        s.remote.sftp_prompt = Some(SftpPrompt {
            host: "example.test".into(),
            key_path: key.to_string_lossy().to_string(),
            ..Default::default()
        });
        let both: fn(&Context, &mut Session, &Tokens) = |ctx, s, t| {
            s.poll();
            fm_ui::sftp_popup::sftp_prompt_dialog(ctx, s, t);
            fm_ui::picker::show(ctx, s, t);
        };
        let mut h = harness(tokens, s, both);
        h.get_by_label("Browse…").click();
        h.run_steps(3);
        assert_eq!(
            h.state().picker.as_ref().map(|p| p.purpose.clone()),
            Some("sftp.key".to_string())
        );
        // Escape closes the chooser, not the connection form.
        h.key_press(egui::Key::Escape);
        h.run_steps(3);
        assert!(h.state().picker.is_none());
        assert!(h.state().remote.sftp_prompt.is_some());
        h.get_by_label("Host");

        h.get_by_label("Browse…").click();
        for _ in 0..100 {
            h.run_steps(2);
            if h.query_by_label("id_test").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.get_by_label("id_test").click();
        h.run_steps(2);
        h.get_by_label("Choose file").click();
        h.run_steps(4);
        assert!(h.state().picker.is_none());
        let want = key.to_string_lossy().to_string();
        let has = h
            .query_all_by_role(egui::accesskit::Role::TextInput)
            .any(|n| n.accesskit_node().value().is_some_and(|v| v == want));
        assert!(has, "the key file field was not filled");
    }
}

#[test]
fn a_chooser_opened_from_the_sign_in_form_comes_to_the_front() {
    let tokens = Tokens::dark();
    let dir = tempfile::tempdir().expect("tmp");
    let start = dir.path().to_string_lossy().to_string();
    let mut s = Session::new().expect("session");
    s.dispatch(
        "picker.open",
        &json!({"purpose": "sync.left", "start": start}),
    )
    .expect("first");
    s.remote.sftp_prompt = Some(SftpPrompt {
        host: "example.test".into(),
        ..Default::default()
    });
    let both: fn(&Context, &mut Session, &Tokens) = |ctx, s, t| {
        s.poll();
        fm_ui::picker::show(ctx, s, t);
        fm_ui::sftp_popup::sftp_prompt_dialog(ctx, s, t);
    };
    let mut h = harness(tokens, s, both);
    h.run_steps(4);
    h.state_mut()
        .dispatch(
            "picker.open",
            &json!({"purpose": "sftp.key", "kind": "file", "start": start}),
        )
        .expect("second");
    h.run_steps(4);
    let popup = h
        .ctx
        .memory(|m| m.area_rect(Id::NULL.with("fm-sftp-prompt").with("window")))
        .expect("popup");
    let top = h.ctx.memory(|m| m.layer_id_at(popup.center()));
    assert_eq!(
        top.map(|l| l.id),
        Some(Id::NULL.with("fm-picker")),
        "the chooser stayed behind the sign-in form"
    );
    h.state_mut()
        .dispatch("picker.cancel", &json!({}))
        .expect("cancel");
    h.run_steps(4);
    let top = h.ctx.memory(|m| m.layer_id_at(popup.center()));
    assert_eq!(
        top.map(|l| l.id),
        Some(Id::NULL.with("fm-sftp-prompt").with("window")),
        "the earlier chooser covered the sign-in form"
    );
}

#[test]
fn a_sign_in_form_opened_by_a_chooser_appears_in_front_of_it() {
    let tokens = Tokens::dark();
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = Session::new().expect("session");
    let both: fn(&Context, &mut Session, &Tokens) = |ctx, s, t| {
        s.poll();
        fm_ui::sftp_popup::sftp_prompt_dialog(ctx, s, t);
        fm_ui::picker::show(ctx, s, t);
    };
    // The form was used before, so its layer already sits low in the stacking order.
    s.remote.sftp_prompt = Some(SftpPrompt {
        host: "example.test".into(),
        ..Default::default()
    });
    let mut h = harness(tokens, s, both);
    h.run_steps(4);
    h.state_mut().remote.sftp_prompt = None;
    h.run_steps(2);
    h.state_mut()
        .dispatch(
            "picker.open",
            &json!({"purpose": "sync.left", "start": dir.path().to_string_lossy()}),
        )
        .expect("picker");
    h.run_steps(4);
    let location = h
        .get_all_by_role(egui::accesskit::Role::TextInput)
        .next()
        .expect("location");
    location.click();
    h.run_steps(2);
    h.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    h.event(egui::Event::Text("sftp://me@nas.example/".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(6);
    assert!(h.state().remote.sftp_prompt.is_some(), "no sign-in form");
    let popup = h
        .ctx
        .memory(|m| m.area_rect(Id::NULL.with("fm-sftp-prompt").with("window")))
        .expect("popup");
    let top = h.ctx.memory(|m| m.layer_id_at(popup.center()));
    assert_eq!(
        top.map(|l| l.id),
        Some(Id::NULL.with("fm-sftp-prompt").with("window")),
        "the chooser covered the sign-in form"
    );
    assert_eq!(
        top.map(|l| l.order),
        Some(egui::Order::Foreground),
        "sign-in forms must live above the chooser layer"
    );
}

#[test]
fn playlist_dialog_from_media_dispatches_load_without_a_files_selection() {
    let fs = fm_testkit::MemFs::new();
    fs.mkdirs_str("/music").expect("folder");
    fs.put_str("/music/list.m3u8", b"song.mp3\n")
        .expect("playlist");
    fs.put_str("/music/song.mp3", b"song").expect("audio");
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs));
    s.layout.state_mut(s.layout.focused()).expect("pane").kind = fm_layout::PaneKind::Media;
    let mut dialog =
        fm_ui::dialogs::dialog_for("media.playlist.load", &s).expect("dialog from Media");
    if let Dialog::Playlist { path, .. } = &mut dialog {
        *path = "/music/list.m3u8".into();
    }
    let mut dialogs = Dialogs::default();
    dialogs.request(dialog);
    let mut h = Harness::builder().build_ui_state(
        |ui, (dialogs, s): &mut (Dialogs, Session)| {
            dialogs.show(ui.ctx(), s, &Tokens::dark());
        },
        (dialogs, s),
    );
    h.run();
    h.get_by_label("OK").click();
    h.run();
    assert!(!h.state().0.is_open());
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while h.state().1.media.queue.items().is_empty() {
        h.state_mut().1.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "playlist load timed out"
        );
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        h.state().1.media.queue.items()[0].file_name(),
        Some("song.mp3")
    );
}

type Show = fn(&Context, &mut Session, &Tokens);

#[test]
fn manual_smb_form_connects_with_a_unc_server_name() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.dispatch("network.connect.dialog", &json!(null))
            .expect("dialog");
        let mut h = harness(tokens, s, fm_ui::remote::login_dialog);
        for (label, text) in [
            ("Host", r"\\127.0.0.1"),
            ("Port", "1"),
            ("Username", "alice"),
        ] {
            h.get_by_label(label).click();
            h.run();
            h.get_by_label(label).type_text(text);
            h.run();
        }
        h.get_by_label("Connect").click();
        h.run();
        assert!(h.state().remote.login_prompt.is_none());
        let server = VfsUri::parse("smb://127.0.0.1:1/").expect("server");
        assert_eq!(
            h.state()
                .remote
                .state(fm_vfs::Scheme::Smb, server.authority()),
            Some(&fm_engine::remote::ConnState::Connecting)
        );
    }
}

#[test]
fn properties_title_close_cancels_the_background_count() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let fs = fm_testkit::MemFs::new();
        let mut s = Session::new().expect("session");
        s.backends.register(std::sync::Arc::new(fs));
        s.dispatch("file.properties", &json!({"sources": ["/"]}))
            .expect("properties");
        let mut h = harness(tokens, s, fm_ui::properties::show);
        drag(&mut h, Id::NULL.with("fm-properties"));
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().properties.is_none());
    }
}

/// A session with the Open With dialog over `apps` fake applications: the real scan
/// depends on what the machine has installed (CI runners have hundreds).
fn open_with_session(apps: usize) -> Session {
    use fm_engine::openwith_cmds::{App, AppCatalog, OpenWith};
    let catalog = AppCatalog {
        apps: (0..apps)
            .map(|i| App {
                id: format!("app{i}.desktop"),
                name: format!("Application {i}"),
                exec: format!("app{i} %f"),
                mime_types: if i % 3 == 0 {
                    vec!["text/plain".to_string()]
                } else {
                    Vec::new()
                },
            })
            .collect(),
        globs: [("txt".to_string(), "text/plain".to_string())].into(),
        defaults: Default::default(),
    };
    let mut s = Session::new().expect("session");
    s.open_with = Some(OpenWith::with_catalog(
        VfsUri::parse("/example.txt").expect("uri"),
        catalog,
    ));
    s
}

#[test]
fn open_with_window_keeps_its_size_with_many_applications() {
    let id = Id::NULL.with("fm-open-with");
    for apps in [3, 300] {
        let mut h = harness(
            Tokens::dark(),
            open_with_session(apps),
            fm_ui::open_with::show,
        );
        h.run_steps(5);
        let first = h.ctx.memory(|m| m.area_rect(id)).expect("window");
        h.run_steps(30);
        let later = h.ctx.memory(|m| m.area_rect(id)).expect("window");
        let screen = h.ctx.content_rect();
        assert!(
            (later.height() - first.height()).abs() < 1.0,
            "{apps} apps: the window keeps growing: {first:?} -> {later:?}"
        );
        assert!(
            later.height() <= 470.0 && screen.contains_rect(later),
            "{apps} apps: the list must scroll inside the default-sized window: {later:?} on {screen:?}"
        );
        assert!(
            h.query_by_label("Cancel").is_some(),
            "{apps} apps: the buttons stay reachable"
        );
    }
}

#[test]
fn open_with_title_close_does_not_launch_an_application() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut h = harness(tokens, open_with_session(300), fm_ui::open_with::show);
        drag(&mut h, Id::NULL.with("fm-open-with"));
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().open_with.is_none());
    }
}

fn harness(tokens: Tokens, session: Session, show: Show) -> Harness<'static, Session> {
    Harness::builder()
        .with_size(egui::vec2(1100.0, 850.0))
        .build_ui_state(
            move |ui, s| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                show(ui.ctx(), s, &tokens);
            },
            session,
        )
}

#[test]
fn terminal_line_spacing_slider_is_labelled_and_keyboard_operable() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.preferences_open = true;
        let mut h = harness(tokens, s, fm_ui::preferences::show);
        h.get_by_label("Terminal").click();
        h.run();
        // The caption and the slider share the name; the slider carries the value.
        let value = |h: &Harness<'_, Session>| {
            h.get_all_by_label("Line spacing")
                .find_map(|n| n.accesskit_node().numeric_value())
        };
        assert_eq!(value(&h), Some(130.0));
        let slider = h
            .get_all_by_label("Line spacing")
            .find(|n| n.accesskit_node().numeric_value().is_some())
            .expect("slider");
        slider.focus();
        h.run();
        h.key_press(egui::Key::ArrowRight);
        h.run();
        assert_eq!(h.state().prefs.terminal_line_spacing_pct, 135);
        h.key_press(egui::Key::ArrowLeft);
        h.run();
        h.key_press(egui::Key::ArrowLeft);
        h.run();
        assert_eq!(h.state().prefs.terminal_line_spacing_pct, 125);
        assert_eq!(value(&h), Some(125.0));
    }
}

/// Capability `theming`: the application's line spacing, and the terminal and the editor
/// following it or not, by name, value, state and keyboard.
#[test]
fn line_spacing_is_set_in_appearance_and_followed_on_request() {
    fn slider<'a>(h: &'a Harness<'_, Session>) -> egui_kittest::Node<'a> {
        h.get_all_by_label("Line spacing")
            .find(|n| n.accesskit_node().numeric_value().is_some())
            .expect("slider")
    }
    let state = |h: &Harness<'_, Session>| {
        let node = slider(h);
        let node = node.accesskit_node();
        (node.numeric_value(), node.is_disabled())
    };
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.preferences_open = true;
        let mut h = harness(tokens, s, fm_ui::preferences::show);
        h.get_by_label("Appearance").click();
        h.run();
        assert_eq!(state(&h), (Some(130.0), false));
        slider(&h).focus();
        h.run();
        for _ in 0..4 {
            h.key_press(egui::Key::ArrowRight);
            h.run();
        }
        assert_eq!(h.state().prefs.line_spacing_pct, 150);
        assert_eq!(state(&h), (Some(150.0), false));

        for (topic, followed, own) in [("Terminal", false, 130.0), ("Editor", true, 145.0)] {
            h.get_by_label(topic).click();
            h.run();
            let on = (Some(150.0), true);
            let off = (Some(own), false);
            assert_eq!(state(&h), if followed { on } else { off }, "{topic}");
            for expected in [!followed, followed] {
                h.get_by_label("Same as application").focus();
                h.run();
                h.key_press(egui::Key::Space);
                h.run();
                assert_eq!(state(&h), if expected { on } else { off }, "{topic}");
            }
        }
    }
}

#[test]
fn terminal_scroll_controls_are_labelled_and_keyboard_operable() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.preferences_open = true;
        let mut h = harness(tokens, s, fm_ui::preferences::show);
        h.get_by_label("Terminal").click();
        h.run();
        let slider = h
            .get_all_by_label("Scroll speed")
            .find(|n| n.accesskit_node().numeric_value().is_some())
            .expect("slider with a value");
        assert_eq!(slider.accesskit_node().numeric_value(), Some(100.0));
        slider.focus();
        h.run();
        h.key_press(egui::Key::ArrowRight);
        h.run();
        assert_eq!(h.state().prefs.terminal_scroll_speed_pct, 125);

        let checkbox = h.get_by_label("Accelerate the mouse wheel");
        assert_eq!(
            checkbox.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        checkbox.focus();
        h.run();
        h.key_press(egui::Key::Space);
        h.run();
        assert!(!h.state().prefs.terminal_wheel_acceleration);
        assert_eq!(
            h.get_by_label("Accelerate the mouse wheel")
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False)
        );
    }
}

#[test]
fn terminal_announce_output_checkbox_is_labelled_and_keyboard_operable() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.preferences_open = true;
        let mut h = harness(tokens, s, fm_ui::preferences::show);
        h.get_by_label("Terminal").click();
        h.run();
        let checkbox = h.get_by_label("Announce new output");
        assert_eq!(
            checkbox.accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        checkbox.focus();
        h.run();
        h.key_press(egui::Key::Space);
        h.run();
        assert!(!h.state().prefs.terminal_announce_output);
        assert_eq!(
            h.get_by_label("Announce new output")
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::False)
        );
    }
}

#[test]
fn preferences_connections_alerts_and_search_close_from_title_bar() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.preferences_open = true;
        let mut h = harness(tokens, s, fm_ui::preferences::show);
        drag(&mut h, Id::NULL.with("fm-preferences"));
        let before = h.state().prefs.check_updates;
        h.get_by_label("Check for updates at startup").click();
        h.run();
        h.get_by_label("Close window").click();
        h.run();
        assert!(!h.state().preferences_open);
        assert_eq!(h.state().prefs.check_updates, !before);

        let mut s = Session::new().expect("session");
        s.remote.sftp_prompt = Some(SftpPrompt {
            host: "example.test".into(),
            ..Default::default()
        });
        let mut h = harness(tokens, s, fm_ui::sftp_popup::sftp_prompt_dialog);
        drag(&mut h, Id::NULL.with("fm-sftp-prompt").with("window"));
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().remote.sftp_prompt.is_none());
        assert!(!h.state().remote.is_connecting());

        let mut s = Session::new().expect("session");
        s.dispatch("network.connect.dialog", &json!({}))
            .expect("SMB form");
        let mut h = harness(tokens, s, fm_ui::remote::login_dialog);
        drag(&mut h, Id::NULL.with("fm-login-dialog").with("window"));
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().remote.login_prompt.is_none());

        let mut s = Session::new().expect("session");
        s.remote.host_key_alert = Some("The host key changed.".into());
        let mut h = harness(tokens, s, fm_ui::remote::host_key_alert);
        drag(&mut h, Id::NULL.with("fm-hostkey-alert"));
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().remote.host_key_alert.is_none());

        let mut s = Session::new().expect("session");
        s.dispatch("search.open", &json!({"root": "/"}))
            .expect("search");
        let mut h = harness(tokens, s, fm_ui::search::show);
        drag(&mut h, Id::NULL.with("fm-search"));
        h.get_by_label("Minimize window").click();
        h.run();
        assert!(h.state().search.as_ref().expect("search").minimized);
        h.state_mut()
            .dispatch("search.restore", &json!(null))
            .expect("restore");
        h.run();
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().search.is_none());
    }
}

#[test]
fn closing_unsaved_prompt_does_not_quit_or_discard() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.unsaved_prompt = Some(fm_engine::workspace::UnsavedPrompt {
            after: fm_engine::workspace::AfterPrompt::Quit,
            names: vec!["Files".into()],
            ..Default::default()
        });
        let mut dialogs = Dialogs::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_ui_state(move |ui, s| dialogs.show(ui.ctx(), s, &tokens), s);
        drag(&mut h, Id::NULL.with("fm-unsaved-workspaces"));
        h.get_by_label("Close window").click();
        h.run();
        assert!(h.state().unsaved_prompt.is_none());
        assert!(h.state().running);
    }
}

#[test]
fn clear_all_keeps_the_activity_panel_still_under_the_pointer() {
    let s = Session::new().expect("session");
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 800.0))
        .build_ui_state(
            move |ui, s| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::jobs::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(2);
    // Messages that arrive while the app runs open the panel.
    for n in 0..3 {
        h.state_mut().messages.push(&format!("Message number {n}"));
    }
    h.run_steps(3);
    let id = Id::NULL.with("fm-jobs-panel");
    let before = h.ctx.memory(|m| m.area_rect(id)).expect("panel shown");
    h.get_by_label("Clear all").click();
    h.run_steps(4);
    assert!(h.state().messages.recent().next().is_none(), "cleared");
    let held = h.ctx.memory(|m| m.area_rect(id)).expect("panel");
    assert!(
        (held.top() - before.top()).abs() < 1.0,
        "the panel's top must not move under the pointer: {before:?} -> {held:?}"
    );
    h.hover_at(egui::pos2(5.0, 5.0));
    h.run_steps(4);
    if let Some(after) = h.ctx.memory(|m| m.area_rect(id)) {
        assert!(
            after.height() < before.height(),
            "shrinks once the pointer leaves"
        );
    }
}

fn busy(lines: &[&str]) -> fm_engine::workspace::UnsavedPrompt {
    fm_engine::workspace::UnsavedPrompt {
        busy: lines.iter().map(|l| (*l).to_string()).collect(),
        ..Default::default()
    }
}

/// Unsaved workspaces, PDFs and archives and running work share one prompt, never one
/// after another.
#[test]
fn one_prompt_lists_everything_quitting_would_lose() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.unsaved_prompt = Some(fm_engine::workspace::UnsavedPrompt {
            names: vec!["Work".into()],
            workspaces: vec![7],
            pdfs: vec![(1, "form.pdf".into())],
            archives: vec![(
                VfsUri::archive_root("00000000000000ab").expect("root"),
                "site.zip".into(),
            )],
            busy: vec!["Copying 3 items".into()],
            ..Default::default()
        });
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 800.0))
            .build_ui_state(
                move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                (Dialogs::default(), s),
            );
        h.run();
        assert!(h.query_by_label("Quit with unsaved changes?").is_some());
        for item in ["Work", "form.pdf", "site.zip", "Copying 3 items"] {
            assert!(h.query_by_label(&format!("  {item}")).is_some(), "{item}");
        }
        assert!(h.query_by_label("Save and quit").is_some());
        h.get_by_label("Cancel").click();
        h.run();
        assert!(h.state().1.unsaved_prompt.is_none() && h.state().1.running);
    }
}

#[test]
fn quitting_with_background_work_asks_first() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.unsaved_prompt = Some(busy(&["Keeping \u{201c}Photos\u{201d} in sync"]));
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 800.0))
            .build_ui_state(
                move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                (Dialogs::default(), s),
            );
        h.run();
        assert!(h.query_by_label("Quit while work is running?").is_some());
        assert!(h.query_by_label_contains("Photos").is_some());
        h.get_by_label("Keep running").click();
        h.run();
        assert!(h.state().1.unsaved_prompt.is_none() && h.state().1.running);
        h.state_mut().1.unsaved_prompt = Some(busy(&["Copying 3 items"]));
        h.run();
        h.get_by_label("Quit anyway").click();
        h.run();
        assert!(!h.state().1.running, "quits after confirming");
    }
}

/// Closing a pane whose terminal runs a program asks in closing words, not quitting ones.
#[test]
fn closing_a_pane_with_a_running_program_asks_first() {
    use fm_engine::workspace::AfterPrompt;
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.split.vertical", &json!({}))
            .expect("split");
        let pane = s.layout.focused();
        let ask = || fm_engine::workspace::UnsavedPrompt {
            after: AfterPrompt::ClosePane(pane),
            ..busy(&["\u{201c}cargo\u{201d} in a terminal"])
        };
        s.unsaved_prompt = Some(ask());
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 800.0))
            .build_ui_state(
                move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                (Dialogs::default(), s),
            );
        h.run();
        assert!(
            h.query_by_label("Close while a program is running?")
                .is_some()
        );
        assert!(h.query_by_label_contains("cargo").is_some());
        assert!(h.query_by_label("Quit anyway").is_none());
        h.get_by_label("Keep running").click();
        h.run();
        assert!(h.state().1.unsaved_prompt.is_none());
        assert!(h.state().1.layout.panes().contains(&pane), "kept open");
        h.state_mut().1.unsaved_prompt = Some(ask());
        h.run();
        h.get_by_label("Close anyway").click();
        h.run();
        assert!(!h.state().1.layout.panes().contains(&pane), "closed");
        assert!(h.state().1.running, "closing a pane never quits");
    }
}

#[test]
fn pane_back_forward_arrows_and_mouse_thumb_buttons_walk_the_history() {
    use egui_kittest::kittest::Queryable;
    let fs = fm_testkit::MemFs::new();
    fs.mkdirs_str("/h/a").expect("mkdirs");
    fs.mkdirs_str("/h/b").expect("mkdirs");
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs));
    s.dispatch("nav.open", &json!("/h/a")).expect("a");
    s.dispatch("nav.open", &json!("/h/b")).expect("b");
    let pane = s.layout.focused();
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(800.0, 400.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                s.poll();
                fm_ui::pane::show(ui, s, pane, &tokens);
            },
            s,
        );
    h.run();
    let at =
        |h: &Harness<'_, Session>| h.state().layout.state(pane).expect("pane").location.clone();
    let uri = |p: &str| VfsUri::parse(p).expect("uri");
    assert!(
        h.get_by_label("Forward").accesskit_node().is_disabled(),
        "nothing to go forward to yet"
    );
    h.get_by_label("Back").click();
    h.run();
    assert_eq!(at(&h), uri("/h/a"));

    // The mouse's forward button over the pane, then its back button.
    let over = egui::pos2(400.0, 250.0);
    for (button, expect) in [
        (egui::PointerButton::Extra2, "/h/b"),
        (egui::PointerButton::Extra1, "/h/a"),
    ] {
        h.event(egui::Event::PointerMoved(over));
        for pressed in [true, false] {
            h.event(egui::Event::PointerButton {
                pos: over,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            h.run();
        }
        assert_eq!(at(&h), uri(expect), "{button:?}");
    }
}

#[test]
fn unsaved_workspaces_dont_ask_again_remembers_the_answer() {
    use fm_engine::prefs::UnsavedWorkspaces;
    let tokens = Tokens::dark();
    let mut s = Session::new().expect("session");
    s.dispatch("workspace.new", &json!({})).expect("new");
    s.dispatch("workspace.save", &json!({"name": "Work"}))
        .expect("save");
    s.dispatch("pane.split.horizontal", &json!({}))
        .expect("edit");
    s.dispatch("app.quit", &json!({})).expect("quit");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 800.0))
        .build_ui_state(
            move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
            },
            (Dialogs::default(), s),
        );
    h.run();
    assert!(h.query_by_label("Quit with unsaved changes?").is_some());
    h.get_by_label("Don't ask again for workspaces").click();
    h.run();
    assert!(
        h.query_by_label_contains("Preferences › Workspaces")
            .is_some()
    );
    h.get_by_label("Quit without saving").click();
    h.run();
    let s = &h.state().1;
    assert!(!s.running, "quits");
    assert_eq!(s.prefs.unsaved_workspaces, UnsavedWorkspaces::Discard);
    assert!(s.unsaved_prompt.is_none());
}

#[test]
fn closing_jobs_hides_without_dismissing_update_and_indicator_reopens() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.updates.visible = true;
        s.updates.status = fm_engine::updates::UpdateStatus::Available {
            version: "0.2.0".into(),
            url: String::new(),
        };
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .build_ui_state(
                move |ui, s| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::jobs::indicator(ui, s, &tokens);
                    fm_ui::jobs::show(ui.ctx(), s, &tokens);
                },
                s,
            );
        h.get_by_label("Close window").click();
        h.run_steps(3);
        assert!(!fm_ui::jobs::panel_visible(&h.ctx, h.state()));
        assert!(h.state().updates.visible);
        h.get_by_label("Update available").click();
        h.run();
        assert_eq!(
            h.state().layout.dock.showing(),
            Some(fm_layout::DockTool::Jobs)
        );
        assert!(h.query_by_label("Close window").is_none(), "no window too");
    }
}

#[test]
fn connection_forms_keep_title_close_and_cancel_visible_in_small_windows() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        for smb in [false, true] {
            let mut s = Session::new().expect("session");
            let show: Show = if smb {
                s.dispatch("network.connect.dialog", &json!({}))
                    .expect("SMB form");
                fm_ui::remote::login_dialog
            } else {
                s.remote.sftp_prompt = Some(SftpPrompt::default());
                fm_ui::sftp_popup::sftp_prompt_dialog
            };
            let mut h = harness(tokens, s, show);
            h.set_size(egui::vec2(560.0, 320.0));
            h.run_steps(5);
            for label in ["Cancel", "Close window"] {
                assert!(
                    h.ctx
                        .content_rect()
                        .contains_rect(h.get_by_label(label).rect()),
                    "{label}"
                );
            }
        }
    }
}

#[test]
fn closing_the_question_puts_it_off() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let fs = fm_testkit::MemFs::new();
        fs.put_str("/src/a.txt", b"new").expect("source");
        fs.put_str("/dst/a.txt", b"old").expect("destination");
        let mut s = Session::new().expect("session");
        s.backends.register(std::sync::Arc::new(fs.clone()));
        s.dispatch(
            "file.copy",
            &json!({"sources": ["/src/a.txt"], "dest": "/dst"}),
        )
        .expect("copy");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while s.fileops.pending_conflict().is_none() {
            s.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut dialogs = Dialogs::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 800.0))
            .build_ui_state(move |ui, s| dialogs.show(ui.ctx(), s, &tokens), s);
        drag(&mut h, Id::NULL.with("fm-conflict-dialog"));
        h.get_by_label("Close window").click();
        h.run();
        let job = &h.state().fileops.jobs()[0];
        assert_eq!(job.state, fm_engine::OpState::Waiting, "not answered");
        assert!(h.query_by_label("Overwrite").is_none(), "put off");
        assert_eq!(fs.get_str("/dst/a.txt").expect("unchanged"), b"old");
    }
}

/// The second question must not look like the first one asked twice.
#[test]
fn a_file_that_changed_while_waiting_says_so() {
    let fs = fm_testkit::MemFs::new();
    fs.put_str("/src/a.txt", b"new").expect("source");
    fs.put_str("/dst/a.txt", b"old").expect("destination");
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs.clone()));
    let params = json!({"sources": ["/src/a.txt"], "dest": "/dst"});
    s.dispatch("file.copy", &params).expect("copy");
    let tokens = Tokens::dark();
    let mut dialogs = Dialogs::default();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 800.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
                fm_ui::jobs::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    let until = |h: &mut Harness<'_, Session>, label: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while h.query_by_label(label).is_none() {
            h.run_steps(1);
            assert!(std::time::Instant::now() < deadline, "no {label:?}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    until(&mut h, "This file already exists");
    h.run_steps(2);
    let said = "You or another program changed this file while the job waited, so it was not \
                overwritten.";
    assert!(h.query_by_label(said).is_none());
    fs.put_str("/dst/a.txt", b"edited").expect("edit");
    h.get_by_label("Overwrite").click();
    until(&mut h, said);
    h.run_steps(2);
    assert!(h.query_by_label("File exists").is_none());
    assert!(h.query_by_label("1 file changed while waiting").is_some());
    assert!(h.query_by_label_contains("Was 3 B").is_some());
    assert!(h.query_by_label("6 B").is_some());
    let status = "1 file needs your answer again: changed while waiting, so not overwritten";
    assert!(h.query_by_label(status).is_some());
    assert_eq!(fs.get_str("/dst/a.txt").expect("kept"), b"edited");
    h.get_by_label("Overwrite anyway").click();
    h.run_steps(2);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !h.state().fileops.jobs()[0].state.is_finished() {
        h.run_steps(1);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(fs.get_str("/dst/a.txt").expect("a"), b"new");
}

/// Three existing files and one new: the count, and what the last button says.
#[test]
fn existing_files_are_asked_about_one_by_one_at_the_end() {
    let fs = fm_testkit::MemFs::new();
    for n in ["a", "b", "c", "d"] {
        fs.put_str(&format!("/src/{n}"), b"new").expect("source");
    }
    for n in ["a", "b", "c"] {
        fs.put_str(&format!("/dst/{n}"), b"old")
            .expect("destination");
    }
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs.clone()));
    let params = json!({"sources": ["/src/a", "/src/b", "/src/c", "/src/d"], "dest": "/dst"});
    s.dispatch("file.copy", &params).expect("copy");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while s.fileops.pending_conflict().is_none() {
        s.poll();
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(fs.get_str("/dst/d").expect("the rest"), b"new");
    let tokens = Tokens::dark();
    let mut dialogs = Dialogs::default();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 800.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
                fm_ui::jobs::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    assert!(h.query_by_label("3 files already exist").is_some());
    assert!(h.query_by_label("1 of 3").is_some());
    let from = VfsUri::parse("/src").expect("uri");
    let from = fm_engine::item_cmds::display_path(&from);
    assert!(h.query_by_label(&from).is_some(), "where it comes from");
    assert!(h.query_by_label("3 files need your answer").is_some());
    h.get_by_label("Overwrite").click();
    h.run_steps(3);
    assert!(h.query_by_label("2 of 3").is_some());
    assert!(h.query_by_label("2 files need your answer").is_some());
    h.get_by_label("Apply to all").click();
    h.run_steps(2);
    h.get_by_label("Later").hover();
    h.run_steps(60);
    let tip = "Close this question and keep working";
    assert!(
        h.query_by_label_contains(tip).is_some(),
        "says what it does"
    );
    h.get_by_label("Later").click();
    h.run_steps(3);
    assert!(h.query_by_label("2 of 3").is_none(), "out of the way");
    assert!(h.query_by_label("2 files need your answer").is_some());
    h.get_by_label("Waiting for your answer").click();
    h.run_steps(3);
    assert!(h.query_by_label("2 of 3").is_some(), "back where it was");
    let all = Id::NULL.with("fm-conflict-all");
    let ticked = h.ctx.data(|d| d.get_temp::<bool>(all));
    assert_eq!(ticked, Some(false), "Apply to all is not remembered");
    h.get_by_label("Leave the rest").click();
    h.run_steps(2);
    while !h.state().fileops.jobs()[0].state.is_finished() {
        h.run_steps(1);
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let sum = h.state().fileops.jobs()[0].summary.clone();
    assert_eq!(sum.map(|x| (x.done, x.skipped)), Some((2, 2)));
    assert_eq!(fs.get_str("/dst/a").expect("a"), b"new");
    assert_eq!(fs.get_str("/dst/b").expect("b"), b"old");
    assert_eq!(fs.get_str("/dst/c").expect("c"), b"old");
}

#[test]
fn compare_with_lists_the_folder_picks_a_file_and_cancels() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::write(dir.path().join("a.txt"), "1\n").expect("write");
        std::fs::write(dir.path().join("b.txt"), "2\n").expect("write");
        std::fs::create_dir(dir.path().join("sub")).expect("mkdir");
        let a = VfsUri::parse(&dir.path().join("a.txt").to_string_lossy()).expect("uri");
        let b = VfsUri::parse(&dir.path().join("b.txt").to_string_lossy()).expect("uri");
        let mut s = Session::new().expect("session");
        s.dispatch("file.compare_with", &json!({"uri": a.to_string()}))
            .expect("compare with");
        let mut h = Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    s.poll();
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::compare_with::show(ui.ctx(), s, &tokens);
                },
                s,
            );
        // While the folder loads, a spinner keeps repainting: step instead of `run`, which
        // fails when the UI does not settle within a few frames (slow CI runners).
        for _ in 0..200 {
            h.run_steps(2);
            if h.query_by_label("b.txt").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        h.run();
        assert!(h.query_by_label("sub/").is_some());
        assert!(
            h.query_by_label("a.txt").is_none(),
            "the source is not offered"
        );
        h.get_by_label("b.txt").click();
        h.run();
        assert_eq!(
            h.state().compare.as_ref().and_then(|c| c.selected.clone()),
            Some(b)
        );
        h.get_by_label("Cancel").click();
        h.run();
        assert!(h.state().compare.is_none());
    }
}

#[test]
fn picker_opens_a_folder_enters_it_and_sets_the_sync_side() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let dir = tempfile::tempdir().expect("tmp");
        std::fs::create_dir(dir.path().join("photos")).expect("mkdir");
        std::fs::write(dir.path().join("note.txt"), "x").expect("write");
        let mut s = Session::new().expect("session");
        s.dispatch("sync.open", &json!({})).expect("open");
        s.dispatch(
            "picker.open",
            &json!({"purpose": "sync.left", "kind": "folder",
                    "start": dir.path().to_string_lossy()}),
        )
        .expect("picker");
        let mut h = Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    s.poll();
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::picker::show(ui.ctx(), s, &tokens);
                },
                s,
            );
        for _ in 0..200 {
            h.run_steps(2);
            if h.query_by_label("photos").is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        h.run();
        assert!(
            h.query_by_label("note.txt").is_none(),
            "a folder picker lists folders only"
        );
        h.get_by_label("photos").click();
        h.run();
        eprintln!(
            "DBG sel={:?}",
            h.state().picker.as_ref().map(|p| p.selected.clone())
        );
        h.get_by_label("Choose folder").click();
        h.run();
        assert!(
            h.state().picker.is_none(),
            "{:?} {:?}",
            h.state().notice,
            h.state().picker
        );
        let want = VfsUri::parse(&dir.path().join("photos").to_string_lossy()).expect("uri");
        let left = h
            .state()
            .sync
            .current_state()
            .map(|st| st.profile.left.clone());
        assert_eq!(left, Some(want.to_string()));
    }
}

#[test]
fn a_folder_made_in_the_picker_is_opened_and_can_be_chosen_at_once() {
    let dir = tempfile::tempdir().expect("tmp");
    let tokens = Tokens::dark();
    let mut s = Session::new().expect("session");
    s.dispatch("sync.open", &json!({})).expect("open");
    s.dispatch(
        "picker.open",
        &json!({"purpose": "sync.right", "start": dir.path().to_string_lossy()}),
    )
    .expect("picker");
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::picker::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    h.get_by_label("Create a folder in the open folder").click();
    h.run_steps(3);
    h.event(egui::Event::Text("backup".into()));
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    let want = VfsUri::parse(&dir.path().join("backup").to_string_lossy()).expect("uri");
    let hint = format!(
        "Will choose the open folder: {}",
        fm_engine::item_cmds::display_path(&want)
    );
    for _ in 0..200 {
        h.run_steps(2);
        if h.query_by_label(&hint).is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    let line = h.get_by_label(&hint);
    assert_eq!(
        line.accesskit_node().live(),
        egui::accesskit::Live::Polite,
        "read out by a screen reader"
    );
    h.get_by_label("Choose folder").click();
    h.run_steps(3);
    assert!(h.state().picker.is_none());
    let right = h
        .state()
        .sync
        .current_state()
        .map(|st| st.profile.right.clone());
    assert_eq!(right, Some(want.to_string()));
}

#[test]
fn sync_window_width_is_stable_across_frames() {
    for view in ["wizard", "advanced"] {
        let tokens = Tokens::dark();
        let mut s = Session::new().expect("session");
        s.dispatch("sync.open", &json!({})).expect("open");
        s.dispatch("sync.view", &json!({"mode": view}))
            .expect("view");
        let mut h = Harness::builder()
            .with_size(egui::vec2(1200.0, 800.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::sync::show(ui.ctx(), s, &tokens);
                },
                s,
            );
        let width = |h: &Harness<'_, Session>| {
            h.ctx
                .memory(|m| m.area_rect(Id::NULL.with("fm-sync")))
                .map(|r| r.width())
                .unwrap_or_default()
        };
        h.run_steps(5);
        let first = width(&h);
        h.run_steps(30);
        let last = width(&h);
        assert!(first > 0.0, "{view}: window missing");
        assert!((last - first).abs() < 1.0, "{view}: {first} grew to {last}");
    }
}

/// A large font on a small screen makes the page taller than the app window: the page then
/// scrolls instead, so the window (and its Minimize/Close title bar) stays on screen.
#[test]
fn sync_window_stays_on_screen_with_a_large_font_on_a_small_screen() {
    for (view, step) in [("wizard", 6), ("wizard", 0), ("advanced", 0)] {
        let mut tokens = Tokens::dark();
        tokens.font_size = 22.0;
        let mut s = sync_session(&[("a", "x.txt", 1)], "TwoWay");
        s.dispatch("sync.view", &json!({"mode": view}))
            .expect("view");
        if view == "wizard" {
            s.dispatch("sync.wizard.go", &json!({"step": step}))
                .expect("step");
        }
        let screen = egui::vec2(1000.0, 600.0);
        let mut h = Harness::builder().with_size(screen).build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
        h.run_steps(20);
        let rect = h
            .ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-sync")))
            .unwrap_or(egui::Rect::NOTHING);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, screen).expand(0.5);
        assert!(rect.is_positive(), "{view}/{step}: window missing");
        assert!(
            bounds.contains_rect(rect),
            "{view}/{step}: window {rect:?} leaves the screen"
        );
        h.get_by_label("Close window");
    }
}

#[test]
fn picker_size_is_stable_and_places_navigate() {
    let tokens = Tokens::dark();
    let dir = tempfile::tempdir().expect("tmp");
    // A path long enough to wrap the "Will choose" line if it were allowed to (Windows
    // temp paths are), so the window must not change height when the folder changes.
    let start = dir
        .path()
        .join("a-rather-long-folder-name-for-the-picker")
        .join("and-another-long-folder-name-below-it")
        .join("so-the-path-is-wider-than-the-column");
    std::fs::create_dir_all(&start).expect("mkdir");
    let mut s = Session::new().expect("session");
    s.dispatch(
        "picker.open",
        &json!({"purpose": "x", "start": start.to_string_lossy()}),
    )
    .expect("picker");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 800.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::picker::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    let size = |h: &Harness<'_, Session>| {
        h.ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-picker")))
            .map(|r| r.size())
            .unwrap_or_default()
    };
    h.run_steps(5);
    let first = size(&h);
    h.get_by_label("Servers").scroll_to_me();
    h.run_steps(3);
    h.get_by_label("Servers").click();
    h.run_steps(30);
    let last = size(&h);
    assert!(first.x > 0.0);
    assert!((last - first).length() < 1.0, "{first:?} -> {last:?}");
    let folder = h.state().picker.as_ref().map(|p| p.folder.to_string());
    assert_eq!(folder.as_deref(), Some("servers:///"));
}

#[test]
fn picker_new_folder_creates_it_and_escape_closes_the_row_first() {
    let tokens = Tokens::dark();
    let dir = tempfile::tempdir().expect("tmp");
    let mut s = Session::new().expect("session");
    s.dispatch(
        "picker.open",
        &json!({"purpose": "x", "start": dir.path().to_string_lossy()}),
    )
    .expect("picker");
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::picker::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(5);
    h.get_by_label("Create a folder in the open folder").click();
    h.run_steps(3);
    h.key_press(egui::Key::Escape);
    h.run_steps(3);
    assert!(h.state().picker.is_some(), "Esc closed the whole picker");
    h.get_by_label("Create a folder in the open folder").click();
    h.run_steps(3);
    h.event(egui::Event::Text("fresh".into()));
    h.run_steps(2);
    h.get_by_label("Create").click();
    for _ in 0..200 {
        h.run_steps(2);
        if dir.path().join("fresh").is_dir() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(dir.path().join("fresh").is_dir());
}

#[test]
fn a_minimised_search_shows_in_the_jobs_panel_and_comes_back() {
    let tmp = tempfile::tempdir().expect("tmp");
    std::fs::write(tmp.path().join("report.pdf"), b"x").expect("file");
    let root = tmp.path().to_str().expect("utf8").to_string();
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.dispatch("search.start", &json!({"root": root, "name": "*.pdf"}))
            .expect("start");
        s.dispatch("search.minimize", &json!(null))
            .expect("minimize");
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .build_ui_state(
                move |ui, s| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::dock::strip(ui, s, &tokens);
                    fm_ui::dock::show(ui, s, &tokens);
                    fm_ui::jobs::show(ui.ctx(), s, &tokens);
                    fm_ui::search::show(ui.ctx(), s, &tokens);
                },
                s,
            );
        // Wait for the walk to finish, then open the panel as the user would.
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while h
            .state()
            .search
            .as_ref()
            .is_some_and(|x| x.status().running)
        {
            assert!(std::time::Instant::now() < deadline);
            h.run_steps(2);
        }
        h.run();
        h.get_by_label("Jobs").click();
        h.run();
        h.get_by_label_contains("Find \"*.pdf\"");
        h.get_by_label_contains("1 match");
        assert!(
            h.query_by_label("Find Files").is_none(),
            "window hidden while minimised"
        );
        h.get_by_label("Show").click();
        h.run();
        assert!(!h.state().search.as_ref().expect("search").minimized);
        h.get_by_label("Find Files");
    }
}

#[test]
fn look_in_suggests_sub_folders_like_the_location_bar() {
    use egui_kittest::kittest::NodeT;
    let tmp = tempfile::tempdir().expect("tmp");
    for dir in ["alpha", "albums", "beta"] {
        std::fs::create_dir(tmp.path().join(dir)).expect("dir");
    }
    let root = tmp.path().to_str().expect("utf8").to_string();
    let mut s = Session::new().expect("session");
    s.dispatch("search.open", &json!({"root": root}))
        .expect("open");
    let mut h = harness(Tokens::dark(), s, fm_ui::search::show);
    h.run();
    let sep = std::path::MAIN_SEPARATOR;
    let field = |h: &Harness<'_, Session>| -> String {
        h.get_by_label("Look in")
            .accesskit_node()
            .value()
            .unwrap_or_default()
    };
    h.get_by_label("Look in").click();
    h.run();
    h.key_press(egui::Key::End);
    h.get_by_label("Look in").type_text(&format!("{sep}al"));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h
        .query_by_label(&format!("{root}{sep}alpha{sep}"))
        .is_none()
    {
        assert!(std::time::Instant::now() < deadline, "no suggestions");
        h.state_mut().poll();
        h.run_steps(2);
    }
    assert!(
        h.query_by_label(&format!("{root}{sep}albums{sep}"))
            .is_some()
    );
    assert!(
        h.query_by_label(&format!("{root}{sep}beta{sep}")).is_none(),
        "only names starting with al"
    );
    // Nothing longer in common: Tab highlights the first (albums), Down the next.
    h.key_press(egui::Key::Tab);
    h.run();
    assert_eq!(
        field(&h),
        format!("{root}{sep}al"),
        "nothing longer in common"
    );
    h.key_press(egui::Key::ArrowDown);
    h.key_press(egui::Key::Enter);
    h.run();
    assert_eq!(field(&h), format!("{root}{sep}alpha{sep}"));
    assert!(
        h.state()
            .search
            .as_ref()
            .is_some_and(|x| x.status().found == 0),
        "Enter took the suggestion, it did not search"
    );
    // Esc closes the list, not the window.
    for _ in 0.."alpha/".len() {
        h.key_press(egui::Key::Backspace);
    }
    h.run();
    assert!(
        h.query_by_label(&format!("{root}{sep}beta{sep}")).is_some(),
        "all sub-folders"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.state().search.is_some(), "the window stays open");
    assert!(
        h.query_by_label(&format!("{root}{sep}alpha{sep}"))
            .is_none()
    );
}

#[test]
fn found_files_sort_by_column_and_filter_by_name() {
    let tmp = tempfile::tempdir().expect("tmp");
    for (name, size) in [("b.pdf", 300), ("a10.pdf", 10), ("a9.pdf", 2000)] {
        std::fs::write(tmp.path().join(name), vec![b'x'; size]).expect("file");
    }
    let root = tmp.path().to_str().expect("utf8").to_string();
    let mut s = Session::new().expect("session");
    s.dispatch("search.start", &json!({"root": root, "name": "*.pdf"}))
        .expect("start");
    let mut h = harness(Tokens::dark(), s, fm_ui::search::show);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h
        .state()
        .search
        .as_ref()
        .is_some_and(|x| x.status().running)
    {
        assert!(std::time::Instant::now() < deadline);
        h.run_steps(2);
    }
    h.run();
    let order = |h: &Harness<'_, Session>| -> Vec<String> {
        let mut rows: Vec<(f32, String)> = ["a9.pdf", "a10.pdf", "b.pdf"]
            .into_iter()
            .filter_map(|n| h.query_by_label(n).map(|r| (r.rect().top(), n.to_string())))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        rows.into_iter().map(|(_, n)| n).collect()
    };
    h.get_by_label("Sort by Size").click();
    h.run();
    assert_eq!(order(&h), ["a10.pdf", "b.pdf", "a9.pdf"], "smallest first");
    h.get_by_label("Sort by Size").click();
    h.run();
    assert_eq!(
        order(&h),
        ["a9.pdf", "b.pdf", "a10.pdf"],
        "clicked again: largest first"
    );
    h.get_by_label("Sort by Name").click();
    h.run();
    assert_eq!(
        order(&h),
        ["a9.pdf", "a10.pdf", "b.pdf"],
        "names in natural order"
    );
    h.get_by_label("Filter results").click();
    h.run();
    h.get_by_label("Filter results").type_text("a*");
    h.run();
    assert_eq!(order(&h), ["a9.pdf", "a10.pdf"]);
    assert_eq!(h.state().search.as_ref().expect("search").filter, "a*");
    h.get_by_label("Filter results").type_text("zz");
    h.run();
    assert!(order(&h).is_empty());
    h.get_by_label_contains("No results match the filter");
}

/// A finished search for `*.pdf` below `root`, in a window of `size`.
fn finished_search(root: &str, size: egui::Vec2, font: f32) -> Harness<'static, Session> {
    let mut s = Session::new().expect("session");
    s.dispatch("search.start", &json!({"root": root, "name": "*.pdf"}))
        .expect("start");
    let mut tokens = Tokens::dark();
    tokens.font_size = font;
    let mut h = Harness::builder().with_size(size).build_ui_state(
        move |ui, s: &mut Session| {
            fm_ui::theme::apply_to(ui.ctx(), &tokens);
            fm_ui::search::show(ui.ctx(), s, &tokens);
        },
        s,
    );
    wait_for_search(&mut h);
    h
}

fn wait_for_search(h: &mut Harness<'_, Session>) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while h
        .state()
        .search
        .as_ref()
        .is_some_and(|x| x.status().running)
    {
        assert!(std::time::Instant::now() < deadline);
        h.run_steps(2);
    }
    h.run_steps(4);
}

const FOUND_ACTIONS: [&str; 3] = ["Open", "Show in Files", "Copy Path"];

fn found_actions_on(h: &Harness<'_, Session>) -> [bool; 3] {
    use egui_kittest::kittest::NodeT;
    FOUND_ACTIONS.map(|label| !h.get_by_label(label).accesskit_node().is_disabled())
}

/// The path last put on the clipboard.
fn copied(h: &mut Harness<'_, Session>) -> Option<String> {
    h.state_mut().clipboard_out.take()
}

/// Capability `file-search`: the buttons below the list act on the selected address, whatever
/// happens to the list.
#[test]
fn the_buttons_below_the_results_follow_the_selected_file() {
    let tmp = tempfile::tempdir().expect("tmp");
    for (dir, size) in [("one", 10), ("two", 2000), ("three", 300)] {
        std::fs::create_dir(tmp.path().join(dir)).expect("dir");
        std::fs::write(tmp.path().join(dir).join("same.pdf"), vec![b'x'; size]).expect("file");
    }
    std::fs::write(tmp.path().join("other.pdf"), b"x").expect("file");
    let root = tmp.path().to_str().expect("utf8").to_string();
    let mut h = finished_search(&root, egui::vec2(1000.0, 800.0), 14.0);
    assert_eq!(found_actions_on(&h), [false; 3], "nothing selected");
    for label in FOUND_ACTIONS {
        h.get_by_label(label).click();
        h.run_steps(2);
    }
    assert_eq!(copied(&mut h), None);
    // The largest of three files with the same name.
    for _ in 0..2 {
        h.get_by_label("Sort by Size").click();
        h.run_steps(3);
    }
    let rows = |h: &Harness<'_, Session>| -> Vec<egui::Rect> {
        let mut rows: Vec<_> = h.query_all_by_label("same.pdf").map(|n| n.rect()).collect();
        rows.sort_by(|a, b| a.top().total_cmp(&b.top()));
        rows
    };
    let click = |h: &mut Harness<'_, Session>, at: egui::Pos2, button| {
        for pressed in [true, false] {
            h.input_mut().events.extend([
                egui::Event::PointerMoved(at),
                egui::Event::PointerButton {
                    pos: at,
                    button,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            h.step();
        }
        h.run_steps(3);
    };
    let at = rows(&h).first().expect("row").center();
    click(&mut h, at, egui::PointerButton::Primary);
    assert_eq!(found_actions_on(&h), [true; 3]);
    let largest = tmp
        .path()
        .join("two")
        .join("same.pdf")
        .to_string_lossy()
        .to_string();
    for sort in ["Sort by Size", "Sort by Name", "Sort by Modified"] {
        h.get_by_label(sort).click();
        h.run_steps(3);
        h.get_by_label("Copy Path").click();
        h.run_steps(3);
        assert_eq!(copied(&mut h).as_deref(), Some(largest.as_str()), "{sort}");
    }
    // The menu of another row acts on that row.
    h.get_by_label("Sort by Size").click();
    h.run_steps(3);
    let smallest = tmp
        .path()
        .join("one")
        .join("same.pdf")
        .to_string_lossy()
        .to_string();
    let at = rows(&h).first().expect("row").center();
    click(&mut h, at, egui::PointerButton::Secondary);
    let menu = h
        .query_all_by_label("Copy Path")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("menu item");
    menu.click();
    h.run_steps(3);
    assert_eq!(copied(&mut h), Some(smallest));
    // Filtered out: off, and nothing happens. Listed again: on.
    for (filter, on) in [("other", false), ("same", true)] {
        h.state_mut()
            .dispatch("search.filter", &json!({ "text": filter }))
            .expect("filter");
        h.run_steps(3);
        assert_eq!(found_actions_on(&h), [on; 3], "{filter}");
    }
    // Another search, also one with the same results, starts without a selection.
    h.state_mut()
        .dispatch("search.start", &json!({"root": root, "name": "*.pdf"}))
        .expect("again");
    wait_for_search(&mut h);
    assert_eq!(found_actions_on(&h), [false; 3]);
}

/// A finished search for `code` in files with 1, 4 and 60 matches.
fn text_search(size: egui::Vec2, font: f32) -> (Harness<'static, Session>, tempfile::TempDir) {
    let tmp = tempfile::tempdir().expect("tmp");
    let filler = "nothing here\n".repeat(200);
    for (name, body) in [
        ("a_one.txt", format!("{filler}the Code\n{filler}")),
        (
            "b_four.rs",
            format!("code\n{filler}code\n{filler}let code = \"code\";\n"),
        ),
        ("c_many.txt", "code\n".repeat(60)),
    ] {
        std::fs::write(tmp.path().join(name), body).expect("file");
    }
    let mut s = Session::new().expect("session");
    let root = tmp.path().to_string_lossy().to_string();
    s.dispatch("search.start", &json!({"root": root, "content": "code"}))
        .expect("start");
    s.dispatch("search.sort", &json!({"key": "name"}))
        .expect("sort");
    let mut tokens = Tokens::dark();
    tokens.font_size = font;
    let mut h = Harness::builder().with_size(size).build_ui_state(
        move |ui, s: &mut Session| {
            s.poll();
            fm_ui::theme::apply_to(ui.ctx(), &tokens);
            fm_ui::search::show(ui.ctx(), s, &tokens);
        },
        s,
    );
    wait_for_search(&mut h);
    (h, tmp)
}

/// Wait until the file view has read `name`.
fn wait_for_view(h: &mut Harness<'_, Session>, name: &str) {
    use fm_engine::search_preview::View;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    loop {
        h.run_steps(1);
        let preview = &h.state().search.as_ref().expect("search").preview;
        let here = preview
            .selected()
            .is_some_and(|u| u.file_name() == Some(name));
        if here && !matches!(preview.view(), View::Loading) {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{name} not shown");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    h.run_steps(4);
}

/// Capability `file-search`: the selected file with its matches, by mouse and keyboard.
#[test]
fn a_text_search_shows_the_selected_file_and_steps_through_it() {
    use egui_kittest::kittest::NodeT;
    let (mut h, _tmp) = text_search(egui::vec2(1100.0, 900.0), 14.0);
    h.get_by_label("Select a file to see its matches");
    h.get_by_label_contains("3 files with matches");
    h.get_by_label("a_one.txt").click();
    wait_for_view(&mut h, "a_one.txt");
    h.get_by_label("1 of 1, line 201");
    h.get_by_label("Preview of a_one.txt, match 1 of 1, line 201");
    h.get_by_label("the Code");
    // Down moves on in the list, and the view along.
    h.key_press(egui::Key::ArrowDown);
    wait_for_view(&mut h, "b_four.rs");
    h.get_by_label("1 of 4, line 1");
    let window = h
        .ctx
        .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
        .expect("window");
    for want in ["2 of 4, line 202", "3 of 4, line 403", "4 of 4, line 403"] {
        h.key_press(egui::Key::F3);
        h.run_steps(6);
        h.get_by_label(want);
    }
    let line = h.get_by_label("let code = \"code\";").rect();
    assert!(window.contains_rect(line), "in view: {line:?}");
    h.get_by_label("Next match (F3)").click();
    h.run_steps(4);
    h.get_by_label("1 of 4, line 1");
    h.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F3);
    h.run_steps(4);
    h.get_by_label("4 of 4, line 403");
    // In a Content pane, with the file on its way there and its match after it.
    h.get_by_label("Open in Content").click();
    h.run_steps(4);
    let s = h.state();
    assert!(s.layout.panes().into_iter().any(|id| {
        s.layout
            .state(id)
            .is_some_and(|p| p.kind == fm_layout::PaneKind::Content)
    }));
    assert_eq!(s.notice, None);
    h.query_all_by_label("b_four.rs")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("row")
        .click();
    h.run_steps(2);
    // To the ends of the list.
    h.key_press(egui::Key::End);
    wait_for_view(&mut h, "c_many.txt");
    h.key_press(egui::Key::Home);
    wait_for_view(&mut h, "a_one.txt");
    // Hidden: the list gets the room and nothing is read.
    h.get_by_label("Hide the file view").click();
    h.run_steps(6);
    assert!(h.query_by_label("Next match (F3)").is_none());
    let preview = &h.state().search.as_ref().expect("search").preview;
    assert!(preview.selected().is_none());
    h.get_by_label("Show the selected file below the list")
        .click();
    wait_for_view(&mut h, "a_one.txt");
    // Filtered out: the view is empty.
    h.state_mut()
        .dispatch("search.filter", &json!({"text": "many"}))
        .expect("filter");
    h.run_steps(4);
    h.get_by_label("Select a file to see its matches");
    let sorted = h.get_by_label("Sort by Matches");
    assert!(!sorted.accesskit_node().is_disabled());
}

/// The window opens at a moderate size, follows its corner both ways and stays as dragged.
#[test]
fn the_find_window_can_be_made_smaller_and_larger() {
    for for_text in [true, false] {
        let (mut h, tmp) = text_search(egui::vec2(1600.0, 1300.0), 14.0);
        if for_text {
            // Long lines and names must not widen it.
            let name = format!("{}.txt", "long".repeat(50));
            std::fs::write(tmp.path().join(&name), "code ".repeat(5000)).expect("file");
            let root = tmp.path().to_string_lossy().to_string();
            h.state_mut()
                .dispatch("search.start", &json!({"root": root, "content": "code"}))
                .expect("again");
            wait_for_search(&mut h);
            let uri = VfsUri::parse(&tmp.path().join(&name).to_string_lossy());
            let row = h
                .state()
                .search
                .as_ref()
                .and_then(|x| x.position(&uri.expect("uri")));
            assert!(row.is_some());
            h.get_by_label("a_one.txt").click();
            h.run_steps(3);
            h.key_press(egui::Key::End);
            wait_for_view(&mut h, &name);
        } else {
            let root = tmp.path().to_string_lossy().to_string();
            h.state_mut()
                .dispatch("search.start", &json!({"root": root, "name": "*"}))
                .expect("again");
            wait_for_search(&mut h);
        }
        let window = |h: &Harness<'_, Session>| {
            h.ctx
                .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
                .expect("window")
        };
        h.run_steps(30);
        let start = window(&h);
        assert!(start.height() < 760.0 && start.width() < 860.0, "{start:?}");
        let mut last = start;
        for by in [
            egui::vec2(-120.0, -160.0),
            egui::vec2(200.0, 300.0),
            egui::vec2(-150.0, -350.0),
        ] {
            let corner = last.max - egui::vec2(3.0, 3.0);
            h.hover_at(corner);
            h.run_steps(2);
            h.drag_at(corner);
            h.run_steps(2);
            h.hover_at(corner + by);
            h.run_steps(3);
            h.drop_at(corner + by);
            h.run_steps(6);
            let now = window(&h);
            let off = now.size() - last.size() - by;
            assert!(
                off.length() < 6.0,
                "text {for_text} {by:?}: {last:?} -> {now:?}"
            );
            for label in FOUND_ACTIONS {
                assert!(now.contains_rect(h.get_by_label(label).rect()), "{label}");
            }
            h.run_steps(40);
            let still = window(&h).size() - now.size();
            assert!(still.length() < 1.0, "moves by itself: {still:?}");
            last = now;
        }
        // Dragged as small as it goes, the list and the buttons are still there.
        let corner = last.max - egui::vec2(3.0, 3.0);
        h.hover_at(corner);
        h.run_steps(2);
        h.drag_at(corner);
        h.run_steps(2);
        h.hover_at(last.min + egui::vec2(20.0, 20.0));
        h.run_steps(3);
        h.drop_at(last.min + egui::vec2(20.0, 20.0));
        h.run_steps(10);
        let least = window(&h);
        assert!(least.height() < 520.0, "{least:?}");
        for label in FOUND_ACTIONS {
            assert!(least.contains_rect(h.get_by_label(label).rect()), "{label}");
        }
    }
}

/// Enter opens the selected result, but not while typing in a field.
#[test]
fn enter_opens_the_selected_result_only_from_the_list() {
    let (mut h, _tmp) = text_search(egui::vec2(1100.0, 900.0), 14.0);
    let mut specs = fm_engine::commands::specs();
    for spec in &mut specs {
        if spec.id == "file.open" {
            // Starts no program: says what would open.
            spec.run = |s, p| {
                s.notice = Some(format!("opened {p}"));
                Ok(())
            };
        }
    }
    h.state_mut().registry = fm_engine::Registry::from_specs(specs).expect("registry");
    h.get_by_label("a_one.txt").click();
    wait_for_view(&mut h, "a_one.txt");
    h.get_by_label("Filter results").focus();
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert_eq!(h.state().notice, None, "Enter in a field");
    // The row; the name is above the file view too.
    h.query_all_by_label("a_one.txt")
        .min_by(|a, b| a.rect().top().total_cmp(&b.rect().top()))
        .expect("row")
        .click();
    h.run_steps(3);
    h.key_press(egui::Key::ArrowDown);
    h.run_steps(3);
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    let opened = h.state().notice.clone().unwrap_or_default();
    assert!(opened.contains("b_four.rs"), "{opened:?}");
}

#[test]
fn dragging_the_line_resizes_the_file_view_and_the_window_stays() {
    let (mut h, _tmp) = text_search(egui::vec2(1100.0, 900.0), 14.0);
    h.get_by_label("b_four.rs").click();
    wait_for_view(&mut h, "b_four.rs");
    let window = |h: &Harness<'_, Session>| {
        h.ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
            .expect("window")
    };
    let before = window(&h);
    let old = h.state().prefs.search_view_height;
    let at = h.get_by_label("Resize the file view").rect().center();
    let to = at + egui::vec2(0.0, 60.0);
    h.hover_at(at);
    h.run_steps(2);
    h.drag_at(at);
    h.run_steps(2);
    h.hover_at(to);
    h.run_steps(3);
    h.drop_at(to);
    h.run_steps(4);
    let new = h.state().prefs.search_view_height;
    assert!(new + 55 < old, "{old} -> {new}");
    let line = h.get_by_label("Resize the file view").rect().center();
    assert!((line.y - to.y).abs() < 3.0, "under the pointer");
    assert!((window(&h).size() - before.size()).length() < 1.0);
}

/// The file view gives way first; the list and the buttons stay on screen.
#[test]
fn the_file_view_fits_or_stays_away() {
    for (size, font, shown) in [
        ([1200.0, 1000.0], 14.0, true),
        ([900.0, 760.0], 14.0, true),
        ([640.0, 400.0], 14.0, false),
        ([1100.0, 700.0], 24.0, false),
    ] {
        let size = egui::Vec2::from(size);
        let (mut h, _tmp) = text_search(size, font);
        h.run_steps(10);
        let window = h
            .ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
            .expect("window");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
        assert!(screen.contains_rect(window), "{size} {font}: {window:?}");
        assert_eq!(
            h.query_by_label("Next match (F3)").is_some(),
            shown,
            "{size} {font}"
        );
        for label in FOUND_ACTIONS {
            let rect = h.get_by_label(label).rect();
            assert!(window.contains_rect(rect), "{size} {font} {label}");
        }
        h.run_steps(20);
        let later = h
            .ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
            .expect("window");
        assert!(
            (later.size() - window.size()).length() < 1.0,
            "{size} {font}"
        );
    }
}

/// Everything stays inside the window and the screen, from roomy to small with large text.
#[test]
fn the_find_window_keeps_its_buttons_in_view_when_small() {
    let tmp = tempfile::tempdir().expect("tmp");
    for n in 0..60 {
        std::fs::write(tmp.path().join(format!("f{n:02}.pdf")), b"x").expect("file");
    }
    let root = tmp.path().to_str().expect("utf8").to_string();
    for (size, font) in [
        ([1200.0, 900.0], 14.0),
        ([900.0, 700.0], 14.0),
        ([560.0, 700.0], 14.0),
        ([1000.0, 760.0], 20.0),
        // The smallest window the app allows: the form scrolls there.
        ([640.0, 400.0], 14.0),
    ] {
        let size = egui::Vec2::from(size);
        let mut h = finished_search(&root, size, font);
        h.run_steps(10);
        let window = h
            .ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
            .expect("window");
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
        assert!(screen.contains_rect(window), "{size} {font}: {window:?}");
        for label in [
            "Name",
            "Look in",
            "Containing",
            "Include hidden",
            "Recent",
            "Search",
        ]
        .into_iter()
        .filter(|_| size.y > 400.0)
        .chain(FOUND_ACTIONS)
        .chain(["Name", "Close window"])
        {
            for node in h.query_all_by_label(label) {
                let rect = node.rect();
                assert!(
                    window.contains_rect(rect),
                    "{size} {font} {label}: {rect:?}"
                );
            }
        }
        let top = |label: &str| h.get_by_label(label).rect().top();
        let first = h
            .query_all_by_label_contains(".pdf")
            .map(|n| n.rect().bottom())
            .fold(f32::MAX, f32::min);
        assert!(
            first > top("Name") && first < top("Open"),
            "{size} {font}: a result is in view, {first}"
        );
        h.run_steps(20);
        let later = h
            .ctx
            .memory(|m| m.area_rect(Id::NULL.with("fm-search")))
            .expect("window");
        assert!(
            (later.size() - window.size()).length() < 1.0,
            "keeps its size"
        );
    }
}

#[test]
fn right_clicking_a_found_file_opens_its_menu() {
    let tmp = tempfile::tempdir().expect("tmp");
    std::fs::write(tmp.path().join("report.pdf"), b"x").expect("file");
    let root = tmp.path().to_str().expect("utf8").to_string();
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = Session::new().expect("session");
        s.dispatch("search.start", &json!({"root": root, "name": "*.pdf"}))
            .expect("start");
        let mut h = harness(tokens, s, fm_ui::search::show);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while h
            .state()
            .search
            .as_ref()
            .is_some_and(|x| x.status().running)
        {
            assert!(std::time::Instant::now() < deadline);
            h.run_steps(2);
        }
        h.run();
        let pos = h.get_by_label("report.pdf").rect().center();
        for pressed in [true, false] {
            h.input_mut().events.extend([
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            h.step();
        }
        h.run();
        h.get_by_label("Open With…");
        h.get_by_label("Properties");
        h.get_by_label("Copy Name").click();
        h.run();
        assert!(h.query_by_label("Open With…").is_none(), "menu closes");
    }
}

#[test]
fn renaming_a_workspace_replaces_the_old_name_as_you_type() {
    let tokens = Tokens::dark();
    let s = Session::new().expect("session");
    let old = s
        .workspaces
        .tabs
        .first()
        .map(|t| t.name.clone())
        .expect("tab");
    let mut dialogs = Dialogs::default();
    dialogs.request(Dialog::RenameWorkspace {
        tab: 0,
        name: old.clone(),
    });
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 800.0))
        .build_ui_state(
            move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
            },
            (dialogs, s),
        );
    h.run();
    h.event(egui::Event::Text("Music".into()));
    h.run();
    h.key_press(egui::Key::Enter);
    h.run();
    assert!(!h.state().0.is_open());
    let name = h.state().1.workspaces.tabs.first().map(|t| t.name.clone());
    assert_eq!(name.as_deref(), Some("Music"), "old name was {old:?}");
}

fn sync_session(files: &[(&str, &str, u64)], mode: &str) -> Session {
    let fs = fm_testkit::MemFs::new();
    fs.mkdirs_str("/s/a").expect("mkdirs");
    fs.mkdirs_str("/s/b").expect("mkdirs");
    for (dir, name, secs) in files {
        let uri = VfsUri::parse(&format!("/s/{dir}/{name}")).expect("uri");
        let mtime = std::time::UNIX_EPOCH + std::time::Duration::from_secs(*secs);
        fs.put_file_at(&uri, name.as_bytes(), mtime).expect("put");
    }
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs));
    s.dispatch("sync.open", &json!({})).expect("open");
    s.dispatch("sync.view", &json!({"mode": "advanced"}))
        .expect("advanced");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"left": "/s/a", "right": "/s/b", "mode": mode}}),
    )
    .expect("set");
    s.dispatch("sync.compare", &json!({})).expect("compare");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while s
        .sync
        .current_state()
        .is_none_or(|st| st.busy() || st.plan.is_none())
    {
        s.poll();
        assert!(
            std::time::Instant::now() < deadline,
            "compare never finished"
        );
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    s
}

/// Changes held back while keeping in sync say why, and can be approved on the spot.
#[test]
fn held_back_changes_can_be_reviewed_and_applied() {
    let mut s = sync_session(
        &[("b", "x.txt", 1), ("b", "y.txt", 1), ("b", "z.txt", 1)],
        "Mirror",
    );
    s.dispatch("sync.watch.confirm", &json!({})).expect("start");
    // The first run asks; not answering leaves the changes waiting.
    s.dispatch("sync.confirm.dismiss", &json!({}))
        .expect("dismiss");
    s.dispatch("sync.wizard.go", &json!({"step": 6}))
        .expect("review");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    while s.sync.current_state().is_none_or(|st| st.busy()) {
        assert!(std::time::Instant::now() < deadline, "compare timed out");
        s.poll();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    s.dispatch("sync.confirm.dismiss", &json!({})).ok();
    s.dispatch("sync.view", &json!({"mode": "wizard"}))
        .expect("wizard");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 900.0))
        .build_ui_state(
            |ui, s: &mut Session| {
                let tokens = Tokens::dark();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(6);
    h.get_by_label_contains("Action required. This would delete ALL 3 items in");
    h.get_by_label("Action required");
    h.get_by_label("Stop syncing");
    h.get_by_label("Apply changes").click();
    h.run_steps(6);
    // The question about deletes, as for every other run.
    h.get_by_label("Delete ALL items?");
    h.get_by_label("Delete and synchronize");
    assert!(
        h.state()
            .sync
            .current_state()
            .is_some_and(|st| st.confirm && !st.busy() && st.watching())
    );
}

#[test]
fn sync_wizard_walks_through_the_questions_and_starts_the_sync() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let mut s = sync_session(
            &[("a", "x.txt", 2_000_000), ("b", "y.txt", 1_000_000)],
            "Update",
        );
        s.dispatch("sync.wizard.go", &json!({"step": 0}))
            .expect("first step");
        let mut h = harness(tokens, s, fm_ui::sync::show);
        h.run();
        h.get_by_label("Step 1 of 7: Folders");
        h.get_by_label("Next: Goal").click();
        h.run();
        h.get_by_label("Step 2 of 7: Goal");
        h.get_by_label("Merge both ways").click();
        h.run();
        let mode = h.state().sync.current_state().map(|st| st.profile.mode);
        assert_eq!(mode, Some(fm_sync::SyncMode::TwoWay));
        for next in ["Deleting", "Compare by", "Leave out", "Keep in sync"] {
            h.get_by_label(&format!("Next: {next}")).click();
            h.run();
        }
        h.get_by_label("Step 6 of 7: Keep in sync");
        h.get_by_label("Next: Review").click();
        for _ in 0..200 {
            h.state_mut().poll();
            h.run();
            if h.state()
                .sync
                .current_state()
                .is_some_and(|st| !st.busy() && st.plan.is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        h.get_by_label("Step 7 of 7: Review");
        h.get_by_label("Start: synchronize now").click();
        h.run_steps(3);
        for _ in 0..200 {
            h.state_mut().poll();
            h.run();
            if h.state()
                .sync
                .current_state()
                .is_some_and(|st| !st.busy() && st.report.is_some())
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let report = h
            .state()
            .sync
            .current_state()
            .and_then(|st| st.report.as_ref());
        assert!(report.is_some(), "the sync ran");
    }
}

#[test]
fn sync_window_changes_a_rows_action_through_its_menu() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let s = sync_session(
            &[("a", "x.txt", 2_000_000), ("b", "x.txt", 1_000_000)],
            "Update",
        );
        let mut h = harness(tokens, s, fm_ui::sync::show);
        h.run();
        h.get_by_label("x.txt: Copy to the right").click();
        h.run();
        h.get_by_label("Skip this item").click();
        h.run();
        let plan = h
            .state()
            .sync
            .current_state()
            .and_then(|st| st.plan.as_ref())
            .expect("plan");
        assert_eq!(plan.items[0].action, fm_sync::Action::Skip);
        h.get_by_label("x.txt: Skipped");
    }
}

#[test]
fn sync_grid_lays_out_only_visible_rows_of_a_huge_plan() {
    let names: Vec<String> = (0..100_000).map(|n| format!("f{n:06}.txt")).collect();
    let files: Vec<(&str, &str, u64)> = names.iter().map(|n| ("a", n.as_str(), 1)).collect();
    let s = sync_session(&files, "Update");
    let rows = s.sync.current_state().map_or(0, |st| st.rows.len());
    assert_eq!(rows, 100_000);
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    let laid_out = h
        .query_all_by_role(egui::accesskit::Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains(": Copy to the right"))
        })
        .count();
    assert!(laid_out > 0 && laid_out < 200, "{laid_out} rows laid out");
}

#[test]
fn sync_permanent_deletes_ask_in_their_own_dialog() {
    let mut s = sync_session(&[("b", "extra.txt", 1_000_000)], "Mirror");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"delete": "Permanent"}}),
    )
    .expect("permanent");
    s.dispatch("sync.compare", &json!({})).expect("compare");
    for _ in 0..1000 {
        s.poll();
        if s.sync.current_state().is_some_and(|st| !st.busy()) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    // Refused until confirmed: the state asks instead.
    let _ = s.dispatch("sync.run", &json!({}));
    assert!(s.sync.current_state().is_some_and(|st| st.confirm));
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Delete permanently?");
    h.get_by_label("Cancel").click();
    h.run();
    assert!(h.state().sync.current_state().is_some_and(|st| !st.confirm));
    assert!(h.query_by_label("Delete permanently?").is_none());
}

#[test]
fn advanced_offers_synchronize_now_after_keep_in_sync_was_stopped() {
    let mut s = sync_session(&[("a", "x.txt", 2_000_000)], "Update");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"watch": {"enabled": true, "poll_secs": 30}}}),
    )
    .expect("keep on");
    // Stopping leaves the profile's preference set, but the checkbox and the button follow
    // whether it is actually running.
    s.dispatch("sync.watch.stop", &json!({})).expect("stop");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Synchronize now");
    assert!(h.query_by_label("Start syncing").is_none());
}

#[test]
fn sync_grid_headers_sort_and_the_window_minimizes_to_the_status_bar() {
    let s = sync_session(
        &[("a", "small.txt", 1), ("a", "much-bigger-name.txt", 1)],
        "Update",
    );
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_all_by_label("Sort by Size")
        .next()
        .expect("header")
        .click();
    h.run();
    let st = h.state().sync.current_state().expect("state");
    assert_eq!(st.sort, fm_engine::sync_hub::SortKey::Size);
    assert!(!st.descending);

    h.state_mut()
        .dispatch("sync.watch.start", &json!({}))
        .expect("watch");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while h
        .state()
        .sync
        .current_state()
        .is_some_and(|st| st.arming != fm_engine::sync_hub::Arming::Confirm)
    {
        h.state_mut().poll();
        assert!(std::time::Instant::now() < deadline, "compare timed out");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    h.run();
    h.state_mut()
        .dispatch("sync.watch.confirm", &json!({}))
        .expect("confirm");
    h.get_by_label("Minimize to Jobs").click();
    h.run();
    assert!(h.state().sync.minimized);
    assert!(h.query_by_label("Synchronize Folders").is_none());
    assert!(fm_ui::jobs::indicator_text(h.state()).contains("New sync"));
}

#[test]
fn the_wizard_keeps_its_start_button_after_switching_views_and_stopping() {
    let mut s = sync_session(&[("a", "x.txt", 10)], "Update");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"watch": {"enabled": true, "poll_secs": 30}}}),
    )
    .expect("keep on");
    s.dispatch("sync.wizard.go", &json!({"step": 6}))
        .expect("review");
    let wait = |s: &mut Session, done: &dyn Fn(&fm_engine::sync_hub::SyncState) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !s.sync.current_state().is_some_and(done) {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "timed out");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    wait(&mut s, &|st| {
        st.arming == fm_engine::sync_hub::Arming::Confirm
    });
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Start and keep in sync");

    h.get_by_label("Advanced").click();
    h.run();
    h.get_by_label("Start syncing");
    h.get_by_label("Guided setup").click();
    h.run();
    h.get_by_label("Start and keep in sync");

    // Started, then stopped (as from the Activity card): Start comes back, not "already match".
    h.get_by_label("Start and keep in sync").click();
    h.run();
    wait(h.state_mut(), &|st| st.watching() && !st.busy());
    h.state_mut()
        .dispatch("sync.watch.stop", &json!({}))
        .expect("stop");
    h.run();
    h.get_by_label("Start and keep in sync");
    assert!(h.query_by_label("The folders already match.").is_none());
}

#[test]
fn the_guided_setup_hides_its_window_while_it_keeps_in_sync() {
    let mut s = sync_session(&[("a", "x.txt", 10)], "Update");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"watch": {"enabled": true, "poll_secs": 30}}}),
    )
    .expect("keep on");
    s.dispatch("sync.wizard.go", &json!({"step": 6}))
        .expect("review");
    let wait = |s: &mut Session, done: &dyn Fn(&fm_engine::sync_hub::SyncState) -> bool| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while !s.sync.current_state().is_some_and(done) {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "timed out");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    };
    wait(&mut s, &|st| {
        st.arming == fm_engine::sync_hub::Arming::Confirm
    });
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    assert!(
        h.query_by_label("Hide window").is_none(),
        "nothing runs yet"
    );
    h.get_by_label("Start and keep in sync").click();
    h.step();
    h.step();
    // There at once, also while the first changes are applied.
    h.get_by_label("Hide window");
    wait(h.state_mut(), &|st| st.watching() && !st.busy());
    h.run();
    h.get_by_label("Stop syncing");
    h.get_by_label("Hide window").click();
    h.run();
    assert!(h.state().sync.minimized);
    assert!(h.query_by_label("Synchronize Folders").is_none());
    assert!(
        h.query_by_label("Stop syncing").is_none(),
        "the window is gone"
    );
    assert!(
        h.state()
            .sync
            .current_state()
            .is_some_and(fm_engine::sync_hub::SyncState::watching),
        "it goes on"
    );
    assert_eq!(fm_ui::sync::activity(h.state()).len(), 1, "Jobs shows it");
    h.state_mut()
        .dispatch("sync.restore", &json!({}))
        .expect("restore");
    h.run();
    h.get_by_label("Hide window");
}

#[test]
fn waiting_for_start_syncing_is_not_an_activity_card_while_the_window_asks() {
    let mut s = sync_session(&[("a", "x.txt", 10)], "Update");
    s.dispatch("sync.watch.start", &json!({})).expect("watch");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while s
        .sync
        .current_state()
        .is_some_and(|st| st.arming != fm_engine::sync_hub::Arming::Confirm)
    {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "compare timed out");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    // The window shows Start syncing: no card, no status-bar text.
    assert!(fm_ui::sync::activity(&s).is_empty());
    assert!(!fm_ui::jobs::indicator_text(&s).contains("New sync"));

    // Minimised, the card stands in for the window: neutral, and says what it waits for.
    s.dispatch("sync.minimize", &json!({})).expect("minimize");
    let lines = fm_ui::sync::activity(&s);
    let [line] = lines.as_slice() else {
        panic!("one card, got {}", lines.len());
    };
    assert!(line.confirming && !line.attention);
    assert_eq!(line.text, "Waiting for Start syncing · 1 change");
    assert_eq!(
        fm_ui::jobs::indicator_text(&s),
        "Sync New sync: waiting for Start syncing"
    );
}

#[test]
fn wizard_leave_out_step_adds_and_removes_patterns_in_the_list_box() {
    use egui_kittest::kittest::Queryable;
    let tokens = Tokens::dark();
    let mut s = Session::new().expect("session");
    s.dispatch("sync.open", &json!({})).expect("open");
    s.dispatch("sync.view", &json!({"mode": "wizard"}))
        .expect("view");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"left": "/tmp/a", "right": "/tmp/b"}}),
    )
    .expect("folders");
    s.dispatch("sync.wizard.go", &json!({"step": 4}))
        .expect("step");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 900.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    let exclude = |h: &Harness<'_, Session>| {
        h.state()
            .sync
            .current_state()
            .map(|st| st.profile.filters.exclude.clone())
            .unwrap_or_default()
    };
    h.get_by_label("Add pattern").click();
    h.run_steps(3);
    let input = h.get_by_role(egui::accesskit::Role::TextInput);
    input.type_text("*.tmp");
    h.run_steps(2);
    h.key_press(egui::Key::Enter);
    h.run_steps(4);
    assert_eq!(exclude(&h), vec!["*.tmp".to_string()]);
    h.get_by_label("*.tmp").click();
    h.run_steps(3);
    h.get_by_label("Remove selected pattern").click();
    h.run_steps(4);
    assert!(exclude(&h).is_empty());
}

#[test]
fn wizard_back_button_stays_in_place_on_every_step() {
    let dir = tempfile::tempdir().expect("dir");
    std::fs::create_dir_all(dir.path().join("a")).expect("a");
    std::fs::create_dir_all(dir.path().join("b")).expect("b");
    std::fs::write(dir.path().join("a/x.txt"), "x").expect("file");
    use egui_kittest::kittest::Queryable;
    let tokens = Tokens::dark();
    let mut s = Session::new().expect("session");
    s.dispatch("sync.open", &json!({})).expect("open");
    s.dispatch("sync.view", &json!({"mode": "wizard"}))
        .expect("view");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"left": dir.path().join("a").to_str().unwrap_or(""), "right": dir.path().join("b").to_str().unwrap_or("")}}),
    )
    .expect("folders");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 900.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    let mut spots = Vec::new();
    for step in 0..=6 {
        h.state_mut()
            .dispatch("sync.wizard.go", &json!({"step": step}))
            .expect("step");
        h.run_steps(4);
        if step == 6 {
            // The review step compares first: wait for the result, not a fixed time.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            while !h
                .state()
                .sync
                .current_state()
                .is_some_and(|st| !st.busy() && st.plan.is_some())
            {
                assert!(
                    std::time::Instant::now() < deadline,
                    "compare never finished"
                );
                std::thread::sleep(std::time::Duration::from_millis(10));
                h.run_steps(2);
            }
            h.run_steps(4);
        }
        if step < 6 {
            spots.push(h.get_by_label("Back").rect().min);
        }
    }
    let start = h.get_by_label("Start: synchronize now").rect();
    let back = h.get_by_label("Back").rect();
    // Review has its own order: Start alone in the far corner. The row stays where it was.
    assert!(
        spots.iter().all(|s| (s.y - back.top()).abs() <= 1.01),
        "{spots:?} vs {back:?}"
    );
    assert!(
        start.right() > 1100.0 - 80.0 && start.left() - back.right() > 300.0,
        "Start belongs in the far corner: {start:?} vs {back:?}"
    );
    // Up to 1 px: under heavy parallel load the review step rarely lands one pixel higher
    // (777.1 vs 776.1, a rounding snap); a visible jump is many pixels.
    assert!(
        spots.windows(2).all(|w| (w[0] - w[1]).length() <= 1.01),
        "{spots:?}"
    );
}

/// The guided setup on `/s/a` and `/s/b`, with one file to copy, at `step`.
fn guided(step: u8, size: egui::Vec2, font: f32) -> Harness<'static, Session> {
    let mut s = sync_session(&[("a", "x.txt", 1)], "Update");
    s.dispatch("sync.wizard.go", &json!({ "step": step }))
        .expect("step");
    let mut tokens = Tokens::dark();
    tokens.font_size = font;
    // Steps short enough for a double click.
    let mut h = Harness::builder()
        .with_size(size)
        .with_step_dt(0.02)
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(12);
    h
}

fn sync_folders(h: &Harness<'_, Session>) -> (String, String) {
    let st = h.state().sync.current_state().expect("sync");
    (st.profile.left.clone(), st.profile.right.clone())
}

fn sync_step(h: &Harness<'_, Session>) -> u8 {
    h.state().sync.current_state().map_or(99, |st| st.step)
}

/// Capability `sync-ui`: swapped folders stay swapped, and moving about starts nothing.
#[test]
fn the_guided_setup_swaps_folders_and_goes_back_without_starting() {
    use egui_kittest::kittest::NodeT;
    let mut h = guided(0, egui::vec2(1200.0, 900.0), 14.0);
    let (left, right) = sync_folders(&h);
    h.get_by_label("Swap folders").click();
    h.run_steps(4);
    let swapped = (right, left);
    assert_eq!(sync_folders(&h), swapped);
    h.get_by_label("Next: Goal").click();
    h.run_steps(4);
    assert_eq!(sync_step(&h), 1);
    h.get_by_label("Back").click();
    h.run_steps(4);
    assert_eq!((sync_step(&h), sync_folders(&h)), (0, swapped.clone()));
    let current =
        |h: &Harness<'_, Session>, name: &str| h.get_by_label(name).accesskit_node().is_selected();
    assert_eq!(current(&h, "Step 1 of 7: Folders"), Some(true));
    // The list goes back to an answered step, never forward.
    h.get_by_label("Step 4 of 7: Compare by").click();
    h.run_steps(4);
    assert_eq!(sync_step(&h), 0);
    h.state_mut()
        .dispatch("sync.wizard.go", &json!({"step": 5}))
        .expect("step");
    h.run_steps(4);
    h.get_by_label("Step 2 of 7: Goal").click();
    h.run_steps(4);
    assert_eq!(sync_step(&h), 1);
    // To the other view and back: the same step and folders.
    h.get_by_label("Advanced").click();
    h.run_steps(4);
    h.get_by_label("Guided setup").click();
    h.run_steps(4);
    assert_eq!((sync_step(&h), sync_folders(&h)), (1, swapped));
    let st = h.state().sync.current_state().expect("sync");
    assert!(st.report.is_none() && !st.busy(), "nothing was started");
}

#[test]
fn a_blank_folder_keeps_the_guided_setup_on_the_first_step() {
    use egui_kittest::kittest::NodeT;
    let mut h = guided(0, egui::vec2(1200.0, 900.0), 14.0);
    h.state_mut()
        .dispatch("sync.profile.set", &json!({"patch": {"right": ""}}))
        .expect("blank");
    h.run_steps(4);
    assert!(h.get_by_label("Next: Goal").accesskit_node().is_disabled());
    for label in ["Next: Goal", "Step 2 of 7: Goal", "Step 7 of 7: Review"] {
        h.get_by_label(label).click();
        h.run_steps(4);
        assert_eq!(sync_step(&h), 0, "{label}");
    }
}

/// Next to Review sits where Start appears: a double click must not run the sync.
#[test]
fn a_double_click_on_next_does_not_start_the_sync() {
    let mut h = guided(6, egui::vec2(1200.0, 900.0), 14.0);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while h.query_by_label("Start: synchronize now").is_none() {
        assert!(std::time::Instant::now() < deadline);
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(2);
    }
    h.run_steps(4);
    let start = h.get_by_label("Start: synchronize now").rect().center();
    h.state_mut()
        .dispatch("sync.wizard.go", &json!({"step": 5}))
        .expect("back");
    h.run_steps(20);
    assert!(
        h.get_by_label("Next: Review").rect().contains(start),
        "the premise of this test"
    );
    let click = |h: &mut Harness<'_, Session>| {
        for pressed in [true, false] {
            h.input_mut().events.extend([
                egui::Event::PointerMoved(start),
                egui::Event::PointerButton {
                    pos: start,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            h.step();
        }
    };
    click(&mut h);
    // The comparison is done before the second click lands.
    let wait = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while h
        .state()
        .sync
        .current_state()
        .is_none_or(|st| st.busy() || st.plan.is_none())
    {
        assert!(std::time::Instant::now() < wait);
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.state_mut().poll();
    }
    h.step();
    click(&mut h);
    h.run_steps(10);
    let st = h.state().sync.current_state().expect("sync");
    assert_eq!(st.step, 6);
    assert!(
        st.report.is_none() && !st.busy(),
        "started by a double click"
    );
    // Meant: one click a moment later.
    h.run_steps(60);
    click(&mut h);
    let wait = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while h
        .state()
        .sync
        .current_state()
        .is_none_or(|st| st.report.is_none())
    {
        assert!(std::time::Instant::now() < wait, "Start works");
        std::thread::sleep(std::time::Duration::from_millis(5));
        h.run_steps(2);
    }
}

/// The step list gives way to one line where it would crowd the form; the buttons stay on
/// screen at every step.
#[test]
fn the_guided_setup_keeps_its_buttons_on_a_small_screen() {
    for (size, font, listed) in [
        ([1200.0, 900.0], 14.0, true),
        ([600.0, 700.0], 14.0, false),
        ([1000.0, 760.0], 20.0, true),
        ([900.0, 700.0], 24.0, false),
    ] {
        let size = egui::Vec2::from(size);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size).expand(0.5);
        for step in 0..6 {
            let mut h = guided(step, size, font);
            h.run_steps(20);
            let what = format!("{size} {font} step {step}");
            if listed {
                h.get_by_label("Step 7 of 7: Review");
            } else {
                assert!(h.query_by_label("Step 7 of 7: Review").is_none(), "{what}");
                h.get_by_label_contains(&format!("Step {} of 7", step + 1));
            }
            for label in ["Back", "Close window"] {
                let rect = h.get_by_label(label).rect();
                assert!(screen.contains_rect(rect), "{what}: {label} {rect:?}");
            }
            let next = h.get_by_label_contains("Next: ").rect();
            assert!(screen.contains_rect(next), "{what}: Next {next:?}");
        }
    }
}

#[test]
fn wizard_first_step_loads_a_saved_sync() {
    use egui_kittest::kittest::Queryable;
    let tokens = Tokens::dark();
    let mut s = Session::new().expect("session");
    s.dispatch("sync.open", &json!({})).expect("open");
    s.dispatch("sync.view", &json!({"mode": "wizard"}))
        .expect("view");
    s.dispatch(
        "sync.profile.set",
        &json!({"patch": {"name": "Holiday", "left": "/tmp/a", "right": "/tmp/b"}}),
    )
    .expect("set");
    s.dispatch("sync.profile.save", &json!({})).expect("save");
    s.dispatch("sync.profile.new", &json!({})).expect("new");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1200.0, 900.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    h.get_by_label("Open saved").click();
    h.run_steps(3);
    h.get_by_label("Holiday").click();
    h.run_steps(4);
    let left = h
        .state()
        .sync
        .current_state()
        .map(|st| st.profile.left.clone())
        .unwrap_or_default();
    assert!(left.contains("/tmp/a"), "{left}");
}

#[test]
fn sync_inputs_follow_a_folder_chosen_in_the_picker() {
    let dir = tempfile::tempdir().expect("tmp");
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    let want = dir.path().to_string_lossy().to_string();
    let st = h.state_mut();
    st.dispatch(
        "picker.open",
        &json!({"purpose": "sync.left", "kind": "folder", "start": want}),
    )
    .expect("open");
    st.dispatch("picker.accept", &json!({})).expect("accept");
    h.run();
    let has = h
        .query_all_by_role(egui::accesskit::Role::TextInput)
        .any(|n| {
            n.accesskit_node()
                .value()
                .is_some_and(|v| v.contains(&want))
        });
    assert!(has, "the input kept the old folder");
}

#[test]
fn escape_closes_the_sync_window() {
    let mut s = sync_session(&[("a", "x.txt", 1)], "Update");
    s.dispatch("sync.profile.save", &json!({})).expect("save");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    assert!(h.state().sync.current_state().is_some());
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.state().sync.current_state().is_none(),
        "a saved sync closes without asking"
    );
}

#[test]
fn closing_an_unsaved_compared_sync_asks_to_save_it() {
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Save this sync?").is_some(), "asks first");
    assert!(h.state().sync.current_state().is_some());
    // Escape (or Cancel) keeps the sync open, comparison and all.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Save this sync?").is_none());
    assert!(
        h.state()
            .sync
            .current_state()
            .is_some_and(|st| st.plan.is_some())
    );
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("Save and close").click();
    h.run();
    assert!(h.state().sync.current_state().is_none(), "saved and closed");
    assert_eq!(h.state().sync.profiles.len(), 1, "kept in the saved syncs");
}

#[test]
fn folding_a_folder_in_the_large_changes_window_does_not_move_it() {
    let s = sync_session(
        &[("a", "docs/one.txt", 1), ("a", "docs/two.txt", 1)],
        "Update",
    );
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Expand table").click();
    h.run_steps(6);
    let id = Id::NULL.with("fm-sync-large");
    let before = h.ctx.memory(|m| m.area_rect(id)).expect("large window");
    h.get_by_label("Collapse folder docs").click();
    h.run_steps(6);
    let after = h.ctx.memory(|m| m.area_rect(id)).expect("large window");
    assert!(
        (after.min - before.min).length() < 1.0 && (after.size() - before.size()).length() < 1.0,
        "the window moved or grew: {before:?} -> {after:?}"
    );
}

#[test]
fn close_without_saving_discards_the_sync() {
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.key_press(egui::Key::Escape);
    h.run();
    h.get_by_label("Close without saving").click();
    h.run();
    assert!(h.state().sync.current_state().is_none());
    assert!(h.state().sync.profiles.is_empty());
}

#[test]
fn the_sync_list_grows_with_a_taller_window_and_the_window_stays_put() {
    list_grows_with_the_window(false);
}

#[test]
fn the_guided_review_list_grows_with_a_taller_window() {
    list_grows_with_the_window(true);
}

fn list_grows_with_the_window(guided_review: bool) {
    let names: Vec<String> = (0..60).map(|n| format!("f{n:02}.txt")).collect();
    let files: Vec<(&str, &str, u64)> = names.iter().map(|n| ("a", n.as_str(), 1)).collect();
    let mut s = sync_session(&files, "Update");
    if guided_review {
        s.dispatch("sync.wizard.go", &json!({"step": 6}))
            .expect("review");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while s
            .sync
            .current_state()
            .is_none_or(|st| st.busy() || st.plan.is_none())
            && std::time::Instant::now() < deadline
        {
            s.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 1300.0))
        .build_ui_state(
            |ui, s: &mut Session| {
                let tokens = Tokens::dark();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    let id = Id::NULL.with("fm-sync");
    let rows = |h: &Harness<'_, Session>| {
        h.query_all_by_role(egui::accesskit::Role::Button)
            .filter(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.ends_with(": Copy to the right"))
            })
            .count()
    };
    h.run_steps(6);
    let before = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    let shown = rows(&h);
    h.run_steps(12);
    let still = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    assert!(
        (still.size() - before.size()).length() < 1.0,
        "the window must not grow by itself: {before:?} -> {still:?}"
    );
    // Drag the bottom-right resize corner 200 points down.
    let corner = before.max - egui::vec2(3.0, 3.0);
    h.hover_at(corner);
    h.run_steps(2);
    h.drag_at(corner);
    h.run_steps(2);
    h.hover_at(corner + egui::vec2(0.0, 200.0));
    h.run_steps(2);
    h.drop_at(corner + egui::vec2(0.0, 200.0));
    h.run_steps(6);
    let taller = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    assert!(
        taller.height() > before.height() + 150.0,
        "{before:?} -> {taller:?}"
    );
    assert!(
        rows(&h) >= shown + 5,
        "the list grew: {shown} -> {} rows",
        rows(&h)
    );
    let grown = rows(&h);
    h.run_steps(60);
    let settled = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    assert!(
        (settled.size() - taller.size()).length() < 1.0,
        "{taller:?} -> {settled:?}"
    );
    // The bottom row once took the rest of the window and counted as page height, so the
    // list shrank a little on every frame after a resize.
    assert_eq!(rows(&h), grown, "the list keeps its height");
}

/// Finding 12: with a row's path details showing, "Change settings" on a small screen made
/// the page taller than the list could give up, so the window grew off screen.
#[test]
fn change_settings_with_a_row_selected_keeps_the_window_size() {
    let names: Vec<String> = (0..60).map(|n| format!("f{n:02}.txt")).collect();
    let files: Vec<(&str, &str, u64)> = names.iter().map(|n| ("a", n.as_str(), 1)).collect();
    let s = sync_session(&files, "Update");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .build_ui_state(
            |ui, s: &mut Session| {
                let tokens = Tokens::dark();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::sync::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    let id = Id::NULL.with("fm-sync");
    h.run_steps(6);
    let initial = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    // Click the first row's name cell, left of its action button.
    let marker = h.get_by_label("f00.txt: Copy to the right").rect();
    let name = egui::pos2(marker.left() - 150.0, marker.center().y);
    h.hover_at(name);
    h.run_steps(2);
    h.drag_at(name);
    h.drop_at(name);
    h.run_steps(6);
    let details = |h: &Harness<'_, Session>| {
        h.query_all_by_role(egui::accesskit::Role::Label).any(|n| {
            let node = n.accesskit_node();
            [node.label(), node.value()]
                .into_iter()
                .flatten()
                .any(|t| t.starts_with("Left:"))
        })
    };
    assert!(details(&h), "details shown");

    h.get_by_label("Change settings").click();
    h.run_steps(12);
    assert!(h.query_by_label("Deleting").is_some(), "settings open");
    let after = h.ctx.memory(|m| m.area_rect(id)).expect("window");
    assert!(
        (after.size() - initial.size()).length() < 1.0,
        "the window keeps its size: {initial:?} -> {after:?}"
    );
    assert!(after.top() >= 0.0 && after.bottom() <= 900.0, "{after:?}");
    assert!(h.query_by_label("Synchronize now").is_some());
    assert!(!details(&h), "the details wait for room");
    h.get_by_label("Hide settings").click();
    h.run_steps(12);
    assert!(details(&h), "and come back with it");
}

#[test]
fn escape_closes_an_open_action_menu_before_the_sync_window() {
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, |ctx, s, tokens| {
        s.poll();
        fm_ui::sync::show(ctx, s, tokens);
    });
    h.run();
    h.get_by_label("x.txt: Copy to the right").click();
    h.run();
    assert!(
        h.query_by_label("Add to ignore list").is_some(),
        "menu open"
    );
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(
        h.query_by_label("Add to ignore list").is_none(),
        "menu closed"
    );
    assert!(
        h.state().sync.current_state().is_some(),
        "the first Escape must leave the sync window open"
    );
    // The next Escape closes the window, which first asks to save this unsaved sync.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("Save this sync?").is_some());
}

#[test]
fn sync_tree_folds_a_folder_and_shows_full_paths_for_the_selection() {
    let s = sync_session(
        &[("a", "docs/one.txt", 1), ("a", "docs/two.txt", 1)],
        "Update",
    );
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    let markers = |h: &Harness<'static, Session>| {
        h.query_all_by_role(egui::accesskit::Role::Button)
            .filter(|n| {
                n.accesskit_node()
                    .label()
                    .is_some_and(|l| l.starts_with("docs/one.txt:"))
            })
            .count()
    };
    assert_eq!(markers(&h), 1);
    h.get_by_label("Collapse folder docs").click();
    h.run();
    assert!(
        h.query_by_label("Expand folder docs").is_some(),
        "not toggled"
    );
    assert_eq!(markers(&h), 0);
    h.get_by_label("Expand folder docs").click();
    h.run();
    assert_eq!(markers(&h), 1);
}

#[test]
fn sync_settings_fold_after_compare_and_the_table_expands_into_its_own_window() {
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    assert!(h.query_by_label("Change settings").is_some());
    assert!(h.query_by_label("Deleting").is_none());
    h.get_by_label("Change settings").click();
    h.run();
    assert!(h.query_by_label("Deleting").is_some());

    h.get_by_label("Expand table").click();
    h.run();
    assert!(h.query_by_label("All changes").is_some());
    // Escape closes the large window first and leaves the sync window open.
    h.key_press(egui::Key::Escape);
    h.run();
    assert!(h.query_by_label("All changes").is_none());
    assert!(h.state().sync.current_state().is_some());
}

#[test]
fn a_rows_action_menu_adds_it_to_the_ignore_list() {
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, |ctx, s, tokens| {
        s.poll();
        fm_ui::sync::show(ctx, s, tokens);
    });
    h.run();
    h.get_by_label("x.txt: Copy to the right").click();
    h.run();
    h.get_by_label("Add to ignore list").click();
    h.run();
    let state = h.state().sync.current_state().expect("sync");
    assert_eq!(state.profile.filters.exclude, ["x.txt"]);
}

#[test]
fn the_action_header_filters_rows_by_action() {
    let s = sync_session(&[("a", "x.txt", 1)], "Update");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Filter by action").click();
    h.run();
    h.get_by_label("Skipped").click();
    h.run();
    let state = h.state().sync.current_state().expect("sync");
    assert_eq!(state.action_filter, Some(fm_sync::Action::Skip));
    assert!(state.rows.is_empty());
}

#[test]
fn sync_large_window_fills_its_table_with_rows() {
    let names: Vec<String> = (0..200).map(|n| format!("f{n:03}.txt")).collect();
    let files: Vec<(&str, &str, u64)> = names.iter().map(|n| ("a", n.as_str(), 1)).collect();
    let s = sync_session(&files, "Update");
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Expand table").click();
    h.run();
    h.run_steps(5);
    let rows = h
        .query_all_by_role(egui::accesskit::Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains(": Copy to the right"))
        })
        .count();
    let max_y = h
        .query_all_by_role(egui::accesskit::Role::Button)
        .filter(|n| {
            n.accesskit_node()
                .label()
                .is_some_and(|l| l.contains(": Copy to the right"))
        })
        .filter_map(|n| n.accesskit_node().bounding_box().map(|b| b.y1))
        .fold(0.0_f64, f64::max);
    assert!(rows >= 20 && max_y > 750.0, "{rows} rows, last at {max_y}");
}

#[test]
fn picker_hidden_button_lists_dot_folders() {
    let tokens = Tokens::dark();
    let dir = tempfile::tempdir().expect("tmp");
    std::fs::create_dir(dir.path().join(".secret")).expect("mkdir");
    std::fs::create_dir(dir.path().join("plain")).expect("mkdir");
    let mut s = Session::new().expect("session");
    s.dispatch(
        "picker.open",
        &json!({"purpose": "x", "start": dir.path().to_string_lossy()}),
    )
    .expect("picker");
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::picker::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    // The folder is read in the background: wait for it (a slow runner needs more frames).
    let wait_for = |h: &mut Harness<'_, Session>, label: &str| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
        while h.query_by_label(label).is_none() {
            assert!(std::time::Instant::now() < deadline, "{label} never listed");
            h.run_steps(1);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    };
    wait_for(&mut h, "plain");
    assert!(h.query_by_label(".secret").is_none());
    h.get_by_label("Show hidden files and folders").click();
    wait_for(&mut h, ".secret");
    assert!(h.query_by_label("plain").is_some());
}

#[test]
fn the_advanced_summary_says_keep_in_sync_on_while_waiting_for_start() {
    let mut s = sync_session(&[("a", "x.txt", 10)], "Update");
    s.dispatch("sync.watch.start", &json!({})).expect("watch");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
    while s
        .sync
        .current_state()
        .is_some_and(|st| st.arming != fm_engine::sync_hub::Arming::Confirm)
    {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "compare timed out");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    let mut h = harness(Tokens::dark(), s, fm_ui::sync::show);
    h.run();
    h.get_by_label("Advanced").click();
    h.run();
    // Ticked and compared, not started yet: the box, the button and the summary agree.
    h.get_by_label("Start syncing");
    h.get_by_label_contains("keep in sync on");
    assert!(h.query_by_label_contains("keep in sync off").is_none());
}

/// An archive that claims 3.75 GiB from 230 bytes parks its Extract job on a question;
/// Cancel in the dialog cancels the job and leaves no folder behind (add-archive-vfs 6.3).
#[test]
fn bomb_question_cancel_stops_the_extraction() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let dir = tempfile::tempdir().expect("tmp");
        let zip = dir.path().join("bomb.zip");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/bomb.zip"),
            &zip,
        )
        .expect("fixture");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&zip.to_string_lossy()).expect("uri");
        s.dispatch("archive.extract", &json!({"uri": uri.to_string()}))
            .expect("extract");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while s.fileops.pending_question().is_none() {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "no question");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        let mut dialogs = Dialogs::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                s,
            );
        h.run_steps(3);
        assert!(
            h.query_by_label_contains("decompression bomb").is_some(),
            "the question is shown"
        );
        h.get_by_label("Cancel").click();
        h.run();
        while h
            .state()
            .fileops
            .jobs()
            .iter()
            .any(|j| j.state.is_running())
        {
            h.state_mut().poll();
            assert!(std::time::Instant::now() < deadline, "job still running");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(matches!(
            h.state().fileops.jobs()[0].state,
            fm_engine::OpState::Cancelled
        ));
        assert!(!dir.path().join("bomb").exists(), "no folder left behind");
    }
}

/// Extract on an encrypted zip stops before writing and asks for the password in a
/// dialog; typing it and pressing Open runs the extraction again (add-archive-vfs 4.5).
#[test]
fn password_dialog_reruns_the_extraction() {
    for tokens in [Tokens::dark(), Tokens::light()] {
        let dir = tempfile::tempdir().expect("tmp");
        let zip = dir.path().join("locked.zip");
        std::fs::copy(
            concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/locked.zip"),
            &zip,
        )
        .expect("fixture");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&zip.to_string_lossy()).expect("uri");
        s.dispatch("archive.extract", &json!({"uri": uri.to_string()}))
            .expect("extract");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while s.archives.password_ask.is_none() {
            s.poll();
            assert!(std::time::Instant::now() < deadline, "no password ask");
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(!dir.path().join("locked").exists(), "nothing written yet");
        let mut dialogs = Dialogs::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                s,
            );
        h.run_steps(3);
        assert!(
            h.query_by_label_contains("locked.zip is encrypted")
                .is_some()
        );
        h.get_by_label("Password").type_text("pw");
        h.run();
        h.get_by_label("Open").click();
        h.run();
        while h.state().archives.password_ask.is_some()
            || h.state()
                .fileops
                .jobs()
                .iter()
                .any(|j| j.state.is_running())
        {
            h.state_mut().poll();
            assert!(
                std::time::Instant::now() < deadline,
                "extraction did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(
            std::fs::read(dir.path().join("locked/docs/secret.txt")).expect("extracted"),
            b"top secret\n"
        );
    }
}

/// Change Password asks for the new password twice; a match stages the change (Save
/// applies it), a mismatch says so and stages nothing (add-archive-vfs 5.6).
#[test]
fn the_archive_password_dialog_needs_the_password_twice() {
    let fs = fm_testkit::MemFs::new();
    fs.put_file_at(
        &VfsUri::parse("/home/alice/locked.zip").expect("uri"),
        include_bytes!("fixtures/locked.zip"),
        std::time::SystemTime::UNIX_EPOCH,
    )
    .expect("put");
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs));
    s.dispatch("archive.enter", &json!({"uri": "/home/alice/locked.zip"}))
        .expect("enter");
    let root = s
        .layout
        .state(s.layout.focused())
        .expect("pane")
        .location
        .clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !s.dirs.state(&root).is_ready() {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "listing");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 800.0))
        .build_ui_state(
            move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
            },
            (Dialogs::default(), s),
        );
    let ctx = h.ctx.clone();
    fm_ui::archive_lock::ask(&ctx, &h.state().1);
    h.run();
    assert!(
        h.query_by_label("Change password").is_some(),
        "an encrypted zip: change"
    );
    for (label, text) in [("Password", "one"), ("Type it again", "two")] {
        h.get_by_label(label).click();
        h.run();
        h.get_by_label(label).type_text(text);
        h.run();
    }
    h.get_by_label("Change").click();
    h.run();
    assert!(h.query_by_label("The passwords do not match").is_some());
    let dirty = |h: &Harness<'_, (Dialogs, Session)>| {
        let s = &h.state().1;
        s.archives.for_uri(&root).is_some_and(|m| m.is_dirty())
    };
    assert!(!dirty(&h));
    h.get_by_label("Type it again").click();
    h.run();
    for _ in 0..3 {
        h.key_press(egui::Key::Backspace);
        h.run();
    }
    h.get_by_label("Type it again").type_text("one");
    h.run();
    h.get_by_label("Change").click();
    h.run();
    assert!(dirty(&h), "staged");
    assert!(!fm_ui::dialog_style::dialog_open(&ctx));
}

/// The unsaved bar: Discard asks first (Keep leaves the changes), a second Discard drops
/// them; Save starts the save (add-archive-vfs 7.2/7.7).
#[test]
fn the_unsaved_bar_saves_and_discards() {
    let fs = fm_testkit::MemFs::new();
    let zip = VfsUri::parse("/home/alice/locked.zip").expect("uri");
    fs.put_file_at(
        &zip,
        include_bytes!("fixtures/locked.zip"),
        std::time::SystemTime::UNIX_EPOCH,
    )
    .expect("put");
    let mut s = Session::new().expect("session");
    s.backends.register(std::sync::Arc::new(fs));
    s.dispatch("archive.enter", &json!({"uri": zip.to_string()}))
        .expect("enter");
    let pane = s.layout.focused();
    let root = s.layout.state(pane).expect("pane").location.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !s.dirs.state(&root).is_ready() {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "listing");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    s.backends
        .require(&root)
        .expect("backend")
        .create_dir(&root.join("drafts").expect("uri"))
        .expect("mkdir");
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_accessibility_check(false)
        .with_size(egui::vec2(900.0, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                let _ = fm_ui::pane::show(ui, s, pane, &tokens);
            },
            s,
        );
    let dirty = |h: &Harness<'_, Session>| {
        h.state()
            .archives
            .opened_fs(&root)
            .is_some_and(|fs| fs.is_dirty())
    };
    h.run();
    assert!(h.query_by_label_contains("unsaved change").is_some());
    h.get_by_label("Discard").click();
    h.run();
    assert!(h.query_by_label_contains("Discard 1 unsaved").is_some());
    h.get_by_label("Keep").click();
    h.run();
    assert!(dirty(&h), "Keep leaves the changes staged");
    h.get_by_label("Discard").click();
    h.run();
    h.get_by_label("Discard").click();
    h.run();
    assert!(!dirty(&h), "a confirmed Discard drops them");
    assert!(h.query_by_label_contains("unsaved change").is_none());

    h.state()
        .backends
        .require(&root)
        .expect("backend")
        .create_dir(&root.join("again").expect("uri"))
        .expect("mkdir");
    h.run();
    h.get_by_label("Save").click();
    h.run();
    // The fixture is encrypted and no password was given: Save asks for one first.
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    while h.state().archives.password_ask.is_none() && h.state().fileops.jobs().is_empty() {
        h.state_mut().poll();
        assert!(std::time::Instant::now() < deadline, "Save did nothing");
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

#[test]
fn run_question_offers_edit_for_scripts_and_edit_opens_the_editor_without_running() {
    let dir = tempfile::tempdir().expect("tmp");
    let script = dir.path().join("go.sh");
    let marker = dir.path().join("ran");
    std::fs::write(&script, "#!/bin/sh\ntouch ran\n").expect("write");
    let uri = VfsUri::parse(&script.to_string_lossy()).expect("uri");
    for editable in [false, true] {
        let mut dialogs = Dialogs::default();
        dialogs.request(Dialog::ConfirmRun {
            uri: uri.clone(),
            name: "go.sh".into(),
            editable,
        });
        let mut h = Harness::builder()
            .with_size(egui::vec2(1000.0, 800.0))
            .build_ui_state(
                move |ui, (dialogs, s): &mut (Dialogs, Session)| {
                    s.poll();
                    fm_ui::theme::apply_to(ui.ctx(), &Tokens::dark());
                    dialogs.show(ui.ctx(), s, &Tokens::dark());
                },
                (dialogs, Session::new().expect("session")),
            );
        h.run();
        h.get_by_label("Run");
        h.get_by_label("Open");
        h.get_by_label("Cancel");
        if !editable {
            assert!(h.query_by_label("Edit").is_none(), "no Edit for a binary");
            continue;
        }
        h.get_by_label("Edit").click();
        h.run_steps(3);
        assert!(!h.state().0.is_open(), "the question closes");
        let s = &h.state().1;
        let pane = s.layout.focused();
        assert!(s.editor(pane).is_some(), "the script is open in the editor");
        assert!(s.notice.is_none(), "{:?}", s.notice);
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    assert!(!marker.exists(), "Edit never runs the program");
}

/// Two prompts for the same encrypted archive (two panes, or a Files and a Content pane):
/// the one the user clicks keeps the keyboard, and a paste lands in it.
#[test]
fn two_password_prompts_do_not_steal_focus_and_paste_reaches_the_clicked_one() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let tokens = Tokens::dark();
    let location = VfsUri::archive_root("0123456789abcdef").expect("uri");
    let mut h = Harness::builder()
        .with_size(egui::vec2(1000.0, 400.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                ui.columns(2, |cols| {
                    if let [left, right] = cols {
                        left.push_id("pane-1", |ui| {
                            fm_ui::archive_password::prompt(ui, s, &location, "", &tokens);
                        });
                        right.push_id("pane-2", |ui| {
                            fm_ui::archive_password::prompt(ui, s, &location, "", &tokens);
                        });
                    }
                });
            },
            Session::new().expect("session"),
        );
    h.run_steps(3);
    assert_eq!(h.query_all_by_label("Password").count(), 2);
    // Click the right-hand field; it must keep the keyboard over many frames.
    let right = h
        .query_all_by_label("Password")
        .max_by(|a, b| a.rect().left().total_cmp(&b.rect().left()))
        .expect("right field")
        .rect();
    h.get_all_by_label("Password")
        .find(|n| n.rect() == right)
        .expect("right")
        .click();
    h.run_steps(10);
    let focused = h
        .query_all_by_label("Password")
        .find(|n| n.accesskit_node().is_focused())
        .map(|n| n.rect());
    assert_eq!(
        focused,
        Some(right),
        "the clicked prompt keeps the keyboard"
    );
    // A paste goes into that field: only its Open button becomes enabled.
    h.event(egui::Event::Paste("s3cret".into()));
    h.run_steps(2);
    let enabled: Vec<egui::Rect> = h
        .query_all_by_label("Open")
        .filter(|n| !n.accesskit_node().is_disabled())
        .map(|n| n.rect())
        .collect();
    assert_eq!(enabled.len(), 1, "one field received the paste");
    assert!(
        enabled.iter().all(|r| r.left() > right.left() - 1.0),
        "the paste reached the clicked (right) field"
    );
}

/// Delete opens "Delete permanently" over a file list; Enter then confirms the dialog and
/// never reaches the list, where it would open the selected file (an archive was entered).
#[test]
fn enter_confirms_delete_permanently_and_does_not_open_the_selection() {
    use std::sync::{Arc, Mutex};
    let tokens = Tokens::dark();
    let mem = fm_testkit::MemFs::new();
    let folder = VfsUri::parse("/w").expect("uri");
    let zip = folder.join("a.zip").expect("zip");
    mem.mkdirs(&folder).expect("dir");
    mem.put_file(&zip, b"PK\x05\x06\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0")
        .expect("zip");
    mem.put_file(&folder.join("b.txt").expect("b"), b"b")
        .expect("b");
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem.clone()));
    let pane = s.layout.focused();
    s.layout
        .state_mut(pane)
        .expect("pane")
        .navigate(folder.clone());
    s.ensure_read(folder.clone()).expect("read");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !s.dirs.state(&folder).is_ready() {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "listing");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    s.layout
        .state_mut(pane)
        .expect("pane")
        .listing
        .select_only(Some("a.zip"), 0);
    let opened: Arc<Mutex<Vec<VfsUri>>> = Arc::default();
    let seen = opened.clone();
    let mut dialogs = Dialogs::default();
    dialogs.request(Dialog::ConfirmDelete {
        sources: vec![zip.clone()],
    });
    let mut h = Harness::builder()
        .with_size(egui::vec2(900.0, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                if let Some(uri) = fm_ui::listing::show(ui, s, pane, &tokens, true)
                    && let Ok(mut v) = seen.lock()
                {
                    v.push(uri);
                }
                dialogs.show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    assert!(h.query_by_label("Delete").is_some(), "the dialog is up");
    h.key_press(egui::Key::Enter);
    h.run_steps(3);
    assert!(
        opened.lock().expect("lock").is_empty(),
        "Enter did not open the selected archive"
    );
    assert!(h.query_by_label("Delete").is_none(), "Enter confirmed");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while fm_vfs::Vfs::stat(&mem, &zip).is_ok() {
        h.state_mut().poll();
        assert!(std::time::Instant::now() < deadline, "not deleted");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    assert_eq!(
        h.state().layout.state(pane).expect("pane").location,
        folder,
        "the pane stayed in its folder"
    );
}

/// Show Archive Changes from the archive's folder opens a window listing the staged
/// changes; Close hides it again and the changes stay staged.
#[test]
fn show_archive_changes_outside_the_archive_opens_a_window() {
    use std::sync::Arc;
    let tokens = Tokens::dark();
    let mem = fm_testkit::MemFs::new();
    mem.put_file(
        &VfsUri::parse("/home/alice/locked.zip").expect("uri"),
        include_bytes!("fixtures/locked.zip"),
    )
    .expect("put");
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem));
    s.dispatch("archive.enter", &json!({"uri": "/home/alice/locked.zip"}))
        .expect("enter");
    let root = s.layout.state(1).expect("pane").location.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !s.dirs.state(&root).is_ready() {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "listing");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let vfs = s.backends.require(&root).expect("backend");
    vfs.create_dir(&root.join("drafts").expect("d"))
        .expect("mkdir");
    s.dispatch("nav.open", &json!("/home/alice")).expect("up");
    s.dispatch("archive.changes", &json!({"uri": root.to_string()}))
        .expect("changes");
    let mut dialogs = Dialogs::default();
    let mut h = Harness::builder()
        .with_size(egui::vec2(800.0, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    assert!(h.query_by_label("Changes to locked.zip").is_some());
    assert!(h.query_by_label("New folder: drafts").is_some());
    h.get_by_label("Close").click();
    h.run_steps(3);
    assert!(h.query_by_label("Changes to locked.zip").is_none());
    assert!(h.state().archives.changes_shown.is_none());
    let mount = h.state().archives.for_uri(&root).cloned().expect("mount");
    assert!(mount.is_dirty(), "closing the list keeps the changes");
}

/// File › Close Archive inside an archive with staged changes asks first; Discard and
/// Close drops them and closes the archive.
#[test]
fn close_archive_with_changes_asks_and_discard_closes() {
    use std::sync::Arc;
    let tokens = Tokens::dark();
    let mem = fm_testkit::MemFs::new();
    mem.put_file(
        &VfsUri::parse("/home/alice/locked.zip").expect("uri"),
        include_bytes!("fixtures/locked.zip"),
    )
    .expect("put");
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem));
    s.dispatch("archive.enter", &json!({"uri": "/home/alice/locked.zip"}))
        .expect("enter");
    let root = s.layout.state(1).expect("pane").location.clone();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !s.dirs.state(&root).is_ready() {
        s.poll();
        assert!(std::time::Instant::now() < deadline, "listing");
        std::thread::sleep(std::time::Duration::from_millis(2));
    }
    let vfs = s.backends.require(&root).expect("backend");
    vfs.create_dir(&root.join("drafts").expect("d"))
        .expect("mkdir");
    let dialog = fm_ui::dialogs::dialog_for("archive.unmount", &s).expect("asks first");
    assert!(matches!(
        dialog,
        Dialog::ConfirmArchiveClose { count: 1, .. }
    ));
    let mut dialogs = Dialogs::default();
    dialogs.request(dialog);
    let mut h = Harness::builder()
        .with_size(egui::vec2(800.0, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                dialogs.show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run_steps(3);
    assert!(
        h.query_by_label("locked.zip has 1 unsaved change.")
            .is_some()
    );
    h.get_by_label("Discard and Close").click();
    h.run_steps(3);
    assert!(h.query_by_label("Discard and Close").is_none());
    let closed = h
        .state()
        .archives
        .for_uri(&root)
        .and_then(|m| m.opened())
        .is_none();
    assert!(closed, "the archive was closed without its changes");
}

/// A folder renamed from the tree (which also opens it in the pane) is renamed in its own
/// parent, not looked up inside itself.
#[test]
fn renaming_a_folder_from_the_tree_names_it_in_its_parent() {
    let mut s = Session::new().expect("session");
    let pane = s.layout.focused();
    let folder = VfsUri::parse("/code/project").expect("uri");
    let state = s.layout.state_mut(pane).expect("pane");
    state.location = folder.clone();
    state.tree.active = true;
    state.tree.focused = Some(folder);
    let dialog = fm_ui::dialogs::dialog_for("file.rename", &s).expect("rename dialog");
    let Dialog::Rename { dir, current, .. } = dialog else {
        panic!("not the rename dialog");
    };
    assert_eq!(dir, VfsUri::parse("/code").expect("uri"));
    assert_eq!(current, "project");
}

/// The "+" on the Servers row opens Connect to Server with "Connection N" filled in.
#[test]
fn saved_servers_plus_opens_connect_with_a_name() {
    let tokens = Tokens::dark();
    let mut s = Session::new().expect("session");
    let pane = s.layout.focused();
    s.open_servers(pane).expect("servers");
    let mut h = Harness::builder()
        .with_size(egui::vec2(400.0, 300.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                s.poll();
                fm_ui::theme::apply_to(ui.ctx(), &tokens);
                fm_ui::tree::show(ui, s, pane, &tokens);
            },
            s,
        );
    h.run_steps(3);
    h.get_by_label("Add saved server").click();
    h.run_steps(2);
    let prompt = h
        .state()
        .remote
        .sftp_prompt
        .as_ref()
        .expect("connect popup");
    assert!(
        prompt.save_as.starts_with("Connection "),
        "{}",
        prompt.save_as
    );
    assert!(!prompt.editing);
}

/// F2 and typing is enough: the old name is selected, a file keeps its extension.
#[test]
fn typing_in_the_rename_dialog_replaces_the_name() {
    for (name, folder, typed) in [
        ("notes.txt", false, "report.txt"),
        ("photos.2024", true, "report"),
    ] {
        let fs = fm_testkit::MemFs::new();
        if folder {
            fs.mkdirs_str(&format!("/d/{name}")).expect("folder");
        } else {
            fs.put_str(&format!("/d/{name}"), b"x").expect("file");
        }
        let mut s = Session::new().expect("session");
        s.backends.register(std::sync::Arc::new(fs.clone()));
        let dir = VfsUri::parse("/d").expect("uri");
        let pane = s.layout.focused();
        let state = s.layout.state_mut(pane).expect("pane");
        state.navigate(dir.clone());
        state.listing.select_only(Some(name), 0);
        s.ensure_read(dir.clone()).expect("read");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !s.dirs.state(&dir).is_ready() {
            s.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut dialogs = Dialogs::default();
        dialogs.request(fm_ui::dialogs::dialog_for("file.rename", &s).expect("dialog"));
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(egui::vec2(900.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    s.poll();
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                s,
            );
        h.run_steps(3);
        for c in "report".chars() {
            h.event(egui::Event::Text(c.to_string()));
            h.step();
        }
        h.key_press(egui::Key::Enter);
        h.run_steps(2);
        let new = VfsUri::parse(&format!("/d/{typed}")).expect("uri");
        while !fs.exists(&new) {
            h.run_steps(1);
            assert!(std::time::Instant::now() < deadline, "{name}: not {typed}");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}
