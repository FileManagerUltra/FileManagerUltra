//! Image snapshots of the pane widgets, dark and light (capability `panes`,
//! task 8.2). Snapshots skip (with a note) when no GPU adapter is available —
//! CI machines without wgpu must not fail the build.
//!
//! Update with `UPDATE_SNAPSHOTS=1 cargo test -p fm-ui --test snapshots`
//! (see `docs/development.md`).
#![allow(clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, SnapshotResults, wgpu::WgpuTestRenderer};
use fm_engine::Session;
use fm_testkit::MemFs;
use fm_ui::theme::{self, Tokens};
use fm_ui::{listing, pane, tree};
use fm_vfs::{Vfs, VfsUri};

const FIXED_MTIME: SystemTime = SystemTime::UNIX_EPOCH;

/// GPU adapters are a process-wide resource: serialize snapshot tests so
/// parallel test threads don't race adapter creation.
static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU.lock().unwrap_or_else(|p| p.into_inner())
}

fn wait_ready(s: &mut Session, uri: &VfsUri) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        s.poll();
        let state = s.dirs.state(uri);
        if state.is_ready() || matches!(state, fm_engine::DirState::Failed { .. }) {
            break;
        }
        assert!(Instant::now() < deadline, "read never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
    // The free space below the list comes from a job of its own: have the in-memory disk's
    // answer before the picture is taken.
    let known = s
        .backends
        .get_for(uri)
        .and_then(|b| b.space(uri).ok().flatten());
    while known.is_some_and(|k| k.total == 1 << 40) && s.free_space(uri).is_none() {
        s.poll();
        assert!(Instant::now() < deadline, "free space never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn fixture_session() -> Session {
    fixture_in(test_session())
}

fn fixture_in(mut s: Session) -> Session {
    let mem = MemFs::new();
    mem.mkdirs_str("/home/alice/docs").expect("mkdirs");
    mem.mkdirs_str("/home/alice/pics").expect("mkdirs");
    mem.put_file_at(
        &VfsUri::parse("/home/alice/notes.txt").expect("uri"),
        b"hello snapshot",
        FIXED_MTIME,
    )
    .expect("put");
    mem.put_file_at(
        &VfsUri::parse("/home/alice/big.bin").expect("uri"),
        &[0u8; 4096],
        FIXED_MTIME,
    )
    .expect("put");
    s.backends.register(Arc::new(mem));
    let uri = VfsUri::parse("/home/alice").expect("uri");
    s.layout.state_mut(1).expect("pane").location = uri.clone();
    s.submit_read(uri.clone()).expect("submit");
    wait_ready(&mut s, &uri);
    s
}

/// Places come from the machine's user folders; snapshots need the same list everywhere.
fn with_fixed_places(mut s: Session) -> Session {
    s.standard_places =
        fm_engine::places_cmds::StandardPlaces(vec![fm_engine::places_cmds::Place {
            name: "Home".to_string(),
            uri: VfsUri::parse("/home/alice").expect("uri"),
            bookmark: false,
            kind: fm_engine::places_cmds::PlaceKind::Home,
        }]);
    s
}

#[test]
fn audio_content_controls() {
    media_content_controls(false, false, false);
}

#[test]
fn media_audio_queue_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session.dispatch("media.enqueue", &serde_json::json!({
            "uris": ["/music/First track.mp3", "/music/Second track.flac", "/music/Third track.ogg"]
        })).expect("enqueue");
        // These snapshots show plain rows, not the just-added selection.
        session.media.reveal = None;
        let pane = session.media_pane().expect("media");
        session.media.queue.select(0).expect("current");
        session
            .media
            .queue
            .group_range(0, 2, "Album", None)
            .expect("folder");
        let album = session.media.queue.groups()[0].id;
        session
            .media
            .queue
            .set_group_locked(album, true)
            .expect("lock");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    fm_ui::media::show(ui, &mut session, pane, &tokens);
                });
            });
        harness.run();
        harness.snapshot(format!("media_audio_queue_{name}"));
        results.extend_harness(&mut harness);
    }
}

/// The Media pane at 144% pane zoom: player buttons, seek bar, cover, clock and playlist rows
/// (numbers, folder header, lock, current-track mark) all scale together.
#[test]
fn media_zoomed_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session.dispatch("media.enqueue", &serde_json::json!({
            "uris": ["/music/First track.mp3", "/music/Second track.flac", "/music/Third track.ogg"]
        })).expect("enqueue");
        session.media.reveal = None;
        let pane = session.media_pane().expect("media");
        session.media.queue.select(0).expect("current");
        session
            .media
            .queue
            .group_range(0, 2, "Album", None)
            .expect("folder");
        let album = session.media.queue.groups()[0].id;
        session
            .media
            .queue
            .set_group_locked(album, true)
            .expect("lock");
        session.layout.state_mut(pane).expect("pane").view_scale = 1.44;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(760.0, 560.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    let _ = pane::show(ui, &mut session, pane, &tokens);
                });
            });
        harness.run();
        harness.snapshot(format!("media_zoomed_{name}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn media_status_bar_time_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session
            .media
            .queue
            .enqueue(VfsUri::parse("/music/one.mp3").expect("uri"))
            .expect("enqueue");
        session.media.queue.select(0).expect("current");
        session.media.position = 83.0;
        session.media.info = Some(Arc::new(fm_media::AudioInfo {
            format: fm_media::AudioFormat::new(44_100, 2).expect("format"),
            duration: Some(296.0),
            tags: fm_media::AudioTags::default(),
            encoder_delay: 0,
            encoder_padding: 0,
        }));
        let mut harness = Harness::builder()
            .with_size(egui::vec2(360.0, 48.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        fm_ui::media::indicator(ui, &mut session, &tokens);
                    });
                });
            });
        harness.run();
        harness.snapshot(format!("media_status_bar_time_{name}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn video_content_controls() {
    media_content_controls(true, false, false);
}

#[test]
fn media_video_fullscreen() {
    media_content_controls(true, true, true);
}

#[test]
fn media_video_controls() {
    media_content_controls(true, true, false);
}

#[test]
fn media_equalizer_window() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session
            .dispatch("pane.kind.set", &serde_json::json!({"kind": "media"}))
            .expect("media");
        let pane = session.layout.focused();
        session
            .dispatch("media.eq", &serde_json::json!({"preset": "Rock"}))
            .expect("preset");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 420.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                ui.data_mut(|d| d.insert_temp(egui::Id::NULL.with("media-eq-window-open"), true));
                egui::CentralPanel::default().show(ui, |ui| {
                    fm_ui::media::show(ui, &mut session, pane, &tokens);
                });
            });
        harness.run();
        harness.snapshot(format!("media_equalizer_{name}"));
        results.extend_harness(&mut harness);
    }
}

fn media_content_controls(video: bool, in_media: bool, fullscreen: bool) {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session
            .dispatch("pane.kind.set", &serde_json::json!({"kind": "content"}))
            .expect("content");
        let mut pane = session.layout.focused();
        session.poll();
        session
            .slot_fixture(pane)
            .body(fm_engine::content_cmds::Body::Static(Arc::new(
                fm_content::Content::Meta(fm_content::MetaDoc {
                    rows: vec![
                        ("Title".into(), "Sample track".into()),
                        ("Artist".into(), "Example artist".into()),
                    ],
                    hint: None,
                    poster: None,
                    video: video.then(|| fm_content::VideoInfo {
                        path: "/sample/movie.mkv".into(),
                        range: None,
                        width: 640,
                        height: 360,
                        fps: 25.0,
                        duration: 215.0,
                        audio: None,
                        audio_delay: 0.0,
                        tracks: Default::default(),
                    }),
                    audio: (!video).then(|| fm_content::audio::AudioDoc {
                        path: "/sample/track.flac".into(),
                        duration: Some(215.0),
                    }),
                }),
            )));
        session.poll();
        if video {
            session
                .dispatch("content.video.play", &serde_json::json!({"on": false}))
                .expect("pause");
            let state = session.slot_fixture(pane).video().expect("video");
            state.frame = Some(Arc::new(fm_content::player::Frame::new(
                32,
                18,
                vec![128; 32 * 18 * 4],
                1,
            )));
            state.hint = Some("Playing silently: no audio output device.".into());
        }
        if in_media {
            let mut state = session.slot_fixture(pane).take_video().expect("video");
            state.pos = 42.0;
            session
                .dispatch(
                    "media.enqueue",
                    &serde_json::json!({
                        "uris": ["/sample/movie.mkv", "/sample/next.mp4"]
                    }),
                )
                .expect("queue video");
            session.media.reveal = None;
            session.media.queue.select(0).expect("current");
            session.media.position = 42.0;
            if fullscreen {
                let track = |label: &str| fm_content::AudioTrack {
                    label: label.into(),
                    format: None,
                    delay: 0.0,
                };
                state.info.tracks = fm_content::Tracks {
                    audio: vec![track("English"), track("Commentary")],
                    subtitles: vec![fm_content::SubtitleTrack {
                        label: "English".into(),
                        text: true,
                        language: Some("eng".into()),
                    }],
                    selected_audio: 0,
                };
            }
            session.media.video = Some(state);
            pane = session.media_pane().expect("media");
            if fullscreen {
                // A cue on screen at 42 s, drawn with the default subtitle style.
                let cues = fm_media::parse_subtitles(
                    b"00:00:41,000 --> 00:00:44,000\nSubtitles look the same\nfor every format.\n",
                )
                .expect("cues");
                session.media.subtitles.cues = Some(Arc::new(cues));
                session.media.subtitles.selected =
                    Some(fm_engine::media_subtitle_cmds::SubtitleSource::Embedded(0));
                session
                    .dispatch("media.fullscreen", &serde_json::Value::Null)
                    .expect("fullscreen");
            }
        }
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, if video { 560.0 } else { 360.0 }))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    if in_media {
                        fm_ui::media::show(ui, &mut session, pane, &tokens);
                    } else {
                        fm_ui::content::show(ui, &mut session, pane, &tokens);
                    }
                });
            });
        harness.run();
        let kind = if video { "video" } else { "audio" };
        let view = match (in_media, fullscreen) {
            (true, true) => "media_fullscreen",
            (true, false) => "media",
            _ => "content",
        };
        harness.snapshot(format!("{view}_{kind}_{name}"));
        results.extend_harness(&mut harness);
    }
}

/// A paused video that has not decoded a frame yet (autoplay off, or the file was just opened
/// in another player): the poster sits centred where the picture will be, controls below it.
#[test]
fn video_content_poster_before_the_first_frame() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session.prefs.content_video_autoplay = false;
        session
            .dispatch("pane.kind.set", &serde_json::json!({"kind": "content"}))
            .expect("content");
        let pane = session.layout.focused();
        session.poll();
        // A 16:9 poster with a lighter band, so its placement shows in the picture.
        let (w, h) = (160u32, 90u32);
        let rgba: Vec<u8> = (0..w * h)
            .flat_map(|i| {
                let y = i / w;
                let v = if (30..60).contains(&y) { 200 } else { 90 };
                [v, v, v, 255]
            })
            .collect();
        session
            .slot_fixture(pane)
            .body(fm_engine::content_cmds::Body::Static(Arc::new(
                fm_content::Content::Meta(fm_content::MetaDoc {
                    rows: vec![("Duration".into(), "3:35".into())],
                    hint: None,
                    poster: Some(Box::new(fm_content::ImageDoc {
                        width: w,
                        height: h,
                        frames: vec![(rgba, 0)],
                        original: (w, h),
                        format: "JPEG",
                    })),
                    video: Some(fm_content::VideoInfo {
                        path: "/sample/movie.mkv".into(),
                        range: None,
                        width: 1280,
                        height: 720,
                        fps: 25.0,
                        duration: 215.0,
                        audio: None,
                        audio_delay: 0.0,
                        tracks: Default::default(),
                    }),
                    audio: None,
                }),
            )));
        session.poll();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 560.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                egui::CentralPanel::default().show(ui, |ui| {
                    fm_ui::content::show(ui, &mut session, pane, &tokens);
                });
            });
        harness.run();
        harness.snapshot(format!("content_video_poster_{name}"));
        results.extend_harness(&mut harness);
    }
}

fn test_session() -> Session {
    with_fixed_places(Session::default())
}

fn renderer_or_skip() -> Option<WgpuTestRenderer> {
    match std::panic::catch_unwind(WgpuTestRenderer::new) {
        Ok(renderer) => Some(renderer),
        Err(_) => {
            eprintln!("skipping snapshot: no wgpu adapter available");
            None
        }
    }
}

#[test]
fn one_pane_empty_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        let mut s = test_session();
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        wait_ready(&mut s, &uri);
        let mut session = s;
        let name = format!("one_pane_empty_{theme}");
        match renderer_or_skip() {
            Some(renderer) => {
                let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    let _ = pane::show(ui, &mut session, 1, &tokens);
                });
                harness.set_size(egui::vec2(640.0, 400.0));
                harness.run();
                harness.snapshot(&name);
                results.extend_harness(&mut harness);
            }
            None => return,
        }
    }
}

/// A zoomed Files pane (144%) with its header zoom controls open below the magnifier.
#[test]
fn pane_zoom_popup_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mut session = fixture_session();
        session.layout.state_mut(1).expect("pane").view_scale = 1.44;
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(640.0, 400.0));
        harness.run();
        harness.get_by_label("Zoom, 144%").click();
        harness.run();
        harness.get_by_label("Reset pane zoom (144%)");
        harness.snapshot(format!("pane_zoom_popup_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn one_pane_populated_selected_dark() {
    let _gpu = lock_gpu();
    let tokens = Tokens::dark();
    let mut session = fixture_session();
    {
        let state = session.layout.state_mut(1).expect("pane");
        state.listing.select_only(Some("notes.txt"), 2);
    }
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
        theme::apply_to(ui.ctx(), &tokens);
        let _ = pane::show(ui, &mut session, 1, &tokens);
    });
    harness.set_size(egui::vec2(640.0, 400.0));
    harness.run();
    harness.snapshot("one_pane_populated_selected_dark");
}

/// A camera dump: many short names, the case List view is for.
fn photo_dump_session() -> Session {
    let mem = MemFs::new();
    mem.mkdirs_str("/home/alice/photos/raw").expect("mkdirs");
    for i in 0..60 {
        mem.put_file_at(
            &VfsUri::parse(&format!("/home/alice/photos/P11403{i:02}.JPG")).expect("uri"),
            &vec![0u8; 1000 + i * 37],
            FIXED_MTIME,
        )
        .expect("put");
    }
    let mut s = test_session();
    s.backends.register(Arc::new(mem));
    let uri = VfsUri::parse("/home/alice/photos").expect("uri");
    s.layout.state_mut(1).expect("pane").location = uri.clone();
    s.submit_read(uri.clone()).expect("submit");
    wait_ready(&mut s, &uri);
    s
}

#[test]
fn listing_view_modes_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (view, mode) in [
            (fm_layout::ListingView::List, "list"),
            (fm_layout::ListingView::Details, "details"),
        ] {
            let mut session = photo_dump_session();
            {
                let state = session.layout.state_mut(1).expect("pane");
                state.view = Some(view);
                state.listing.select_only(Some("P1140305.JPG"), 6);
            }
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let name = format!("listing_{mode}_{theme}");
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                let _ = pane::show(ui, &mut session, 1, &tokens);
            });
            harness.set_size(egui::vec2(760.0, 400.0));
            harness.run();
            harness.snapshot(&name);
            results.extend_harness(&mut harness);
        }
    }
}

/// Capability `theming`: file list and folder tree at the closest and widest line spacing.
#[test]
fn listing_line_spacing_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        for pct in [100, 200] {
            let mut session = fixture_session();
            session.prefs.line_spacing_pct = pct;
            session.prefs.theme = if dark {
                fm_engine::ThemePreference::Dark
            } else {
                fm_engine::ThemePreference::Light
            };
            let tokens = Tokens::resolve_with(&session.prefs, dark);
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let _ = pane::show(ui, &mut session, 1, &tokens);
            });
            harness.set_size(egui::vec2(760.0, 460.0));
            harness.run();
            harness.snapshot(format!("listing_spacing_{pct}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// Details with photo columns (values seeded as if read), the column chooser beside the listing,
/// searching, with the presets open, with a row's Move buttons, and over a narrow one, a
/// header being dragged, and the sort menu.
#[test]
fn listing_details_menus_dark_light() {
    use fm_layout::{ColumnId, ColumnPref, DetailsColumns};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for shot in [
            "exif", "chooser", "search", "presets", "move", "narrow", "drag", "sort",
        ] {
            let mut session = photo_dump_session();
            session.registry = Session::new().expect("session").registry;
            let view = if shot == "sort" {
                fm_layout::ListingView::List
            } else {
                fm_layout::ListingView::Details
            };
            {
                let state = session.layout.state_mut(1).expect("pane");
                state.view = Some(view);
                state.details = DetailsColumns::new(
                    [
                        ColumnId::DateTaken,
                        ColumnId::CameraModel,
                        ColumnId::ExposureTime,
                        ColumnId::FNumber,
                        ColumnId::Iso,
                    ]
                    .into_iter()
                    .map(|id| ColumnPref { id, width: 0.0 })
                    .collect(),
                )
                .expect("columns");
            }
            let uri = VfsUri::parse("/home/alice/photos").expect("uri");
            let entries = session.dirs.entries(&uri).expect("entries");
            for (i, e) in entries.iter().enumerate() {
                let exif = fm_content::props::ExifProps {
                    date_taken: Some(format!("2024-05-{:02} 14:{:02}:00", 1 + i % 28, i % 60)),
                    model: Some("DMC-GX80".into()),
                    exposure_time: Some(1.0 / [60.0, 125.0, 250.0, 500.0][i % 4]),
                    f_number: Some([1.7, 2.8, 4.0, 5.6][i % 4]),
                    iso: Some([200, 400, 800, 1600][i % 4]),
                    ..Default::default()
                };
                let props = fm_content::props::ImageProps {
                    width: Some(5184),
                    height: Some(3888),
                    bit_depth: Some(24),
                    exif,
                };
                fm_engine::props::seed_image(&session, e, props);
            }
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let name = format!("listing_details_{shot}_{theme}");
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let _ = pane::show(ui, &mut session, 1, &tokens);
            });
            let width = if shot == "narrow" { 520.0 } else { 1000.0 };
            harness.set_size(egui::vec2(width, 420.0));
            harness.run();
            match shot {
                "chooser" | "search" | "narrow" | "presets" | "move" => {
                    harness.get_by_label("Columns").click();
                    harness.run_steps(4);
                    if shot == "search" {
                        harness.event(egui::Event::Text("date".into()));
                        harness.run_steps(4);
                    }
                    if shot == "presets" {
                        harness
                            .get_by_role_and_label(egui::accesskit::Role::ComboBox, "Preset")
                            .click();
                        harness.run_steps(4);
                    }
                    if shot == "move" {
                        harness.event(egui::Event::Text("taken".into()));
                        harness.run_steps(4);
                        harness.get_by_label("Date taken").hover();
                        harness.run_steps(4);
                    }
                }
                "drag" => {
                    let header = harness.get_by_label("Column headers").rect();
                    let from = header.right_center() - egui::vec2(20.0, 0.0);
                    harness.event(egui::Event::PointerMoved(from));
                    harness.run_steps(1);
                    harness.event(egui::Event::PointerButton {
                        pos: from,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    });
                    harness.run_steps(1);
                    for x in [40.0, 330.0] {
                        harness.event(egui::Event::PointerMoved(from - egui::vec2(x, 0.0)));
                        harness.run_steps(1);
                    }
                }
                "sort" => {
                    harness.get_by_label_contains("Sort:").click();
                    harness.run();
                }
                _ => {}
            }
            harness.snapshot(&name);
            results.extend_harness(&mut harness);
        }
    }
}

/// Capability `listing-view-modes`: the same folder at each density a pane can choose.
#[test]
fn listing_density_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for density in [
            fm_layout::PaneDensity::Compact,
            fm_layout::PaneDensity::Standard,
            fm_layout::PaneDensity::Comfortable,
        ] {
            let mut session = photo_dump_session();
            {
                let state = session.layout.state_mut(1).expect("pane");
                state.view = Some(fm_layout::ListingView::Details);
                state.density = density;
                state.listing.select_only(Some("P1140305.JPG"), 6);
            }
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let _ = pane::show(ui, &mut session, 1, &tokens);
            });
            harness.set_size(egui::vec2(760.0, 400.0));
            harness.run();
            harness.snapshot(format!("listing_density_{}_{theme}", density.as_str()));
            results.extend_harness(&mut harness);
        }
    }
}

/// The workspace tabs: all fitting with one hovered (its close button shows), and a narrow
/// window with the active tab in view and the rest behind "N more".
#[test]
fn workspace_tabs_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (shot, width) in [("wide", 1100.0), ("overflow", 560.0)] {
            let mut session = Session::new().expect("session");
            for name in [
                "FileViewer",
                "SFTP Space",
                "Network test",
                "Media",
                "Sync",
                "PimCore",
            ] {
                session
                    .dispatch("workspace.new", &serde_json::json!({ "name": name }))
                    .expect("new");
            }
            let n = if shot == "wide" { 2 } else { 6 };
            session
                .dispatch("workspace.switch", &serde_json::json!({ "n": n }))
                .expect("switch");
            if let Some(tab) = session.workspaces.tabs.get_mut(4) {
                tab.dirty = true;
            }
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut dialogs = fm_ui::dialogs::Dialogs::default();
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::workspaces::tab_bar(ui, &mut session, &tokens, &mut dialogs);
            });
            harness.set_size(egui::vec2(width, 60.0));
            harness.run_steps(3);
            if shot == "wide" {
                let tab = harness.get_by_label("3 SFTP Space").rect();
                harness.hover_at(tab.left_center() + egui::vec2(8.0, 0.0));
                harness.run_steps(3);
            }
            harness.snapshot(format!("workspace_tabs_{shot}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// The strip in the status bar with the dock open below a Files pane, and the workspace list.
#[test]
fn workspace_dock_and_list_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for shot in ["git", "jobs", "list"] {
            let mut session = with_fixed_places(fixture_in(Session::new().expect("session")));
            for name in ["AI workspace", "Server", "Media", "Sync", "Photos"] {
                session
                    .dispatch("workspace.new", &serde_json::json!({ "name": name }))
                    .expect("new");
            }
            session
                .dispatch("workspace.switch", &serde_json::json!({ "n": 1 }))
                .expect("first");
            session
                .dispatch("workspace.pin", &serde_json::json!({ "tab": 0 }))
                .expect("pin");
            match shot {
                "git" => session.dispatch("dock.git", &serde_json::Value::Null),
                "jobs" => {
                    session.notice = Some("Cannot open notes.txt: permission denied".into());
                    session
                        .dispatch("dock.jobs", &serde_json::Value::Null)
                        .and_then(|()| session.dispatch("dock.pin", &serde_json::Value::Null))
                }
                _ => Ok(()),
            }
            .expect("dock");
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut dialogs = fm_ui::dialogs::Dialogs::default();
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let _ = session.poll();
                egui::Panel::top("workspace_tabs").show(ui, |ui| {
                    fm_ui::workspaces::tab_bar(ui, &mut session, &tokens, &mut dialogs);
                });
                egui::Panel::bottom("status_bar").show(ui, |ui| {
                    ui.horizontal(|ui| fm_ui::dock::strip(ui, &mut session, &tokens));
                });
                fm_ui::dock::show(ui, &mut session, &tokens);
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        pane::show(ui, &mut session, 1, &tokens);
                    });
                fm_ui::jobs::show(ui.ctx(), &mut session, &tokens);
            });
            let width = if shot == "list" { 460.0 } else { 900.0 };
            harness.set_size(egui::vec2(width, 560.0));
            harness.run_steps(3);
            if shot == "git" {
                // The folder is looked up in the background.
                std::thread::sleep(Duration::from_millis(300));
                harness.run_steps(3);
            }
            if shot == "list" {
                harness.get_by_label_contains("more workspace").click();
                harness.run_steps(4);
            }
            harness.snapshot(format!("workspace_dock_{shot}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn tree_expanded_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mut session = fixture_session();
        {
            let state = session.layout.state_mut(1).expect("pane");
            state
                .tree
                .expand(VfsUri::parse("/home/alice/docs").expect("uri"));
        }
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let name = format!("tree_expanded_{theme}");
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let _ = tree::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(320.0, 240.0));
        harness.run();
        harness.snapshot(&name);
        results.extend_harness(&mut harness);
    }
}

/// Two Files panes with their own path, sidebar and status line: a deep path cut from its
/// start beside one with its sidebar collapsed; wide and narrow.
#[test]
fn dual_files_headers_and_status_lines_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (width, size) in [(1500.0, "wide"), (736.0, "narrow")] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mem = MemFs::new();
            let deep = VfsUri::parse("/home/alice/projects/website/assets/images").expect("uri");
            let short = VfsUri::parse("/home/alice").expect("uri");
            mem.mkdirs_str(&deep.to_string()).expect("mkdirs");
            for name in ["logo.svg", "header.png"] {
                let file = deep.join(name).expect("join");
                mem.put_file_at(&file, &[b'x'; 2048], FIXED_MTIME)
                    .expect("put");
            }
            let mut s = test_session();
            s.backends.register(Arc::new(mem));
            let right = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            for (pane, uri) in [(1, &deep), (right, &short)] {
                *s.layout.state_mut(pane).expect("pane") =
                    fm_layout::PaneState::new_rooted(uri.clone(), VfsUri::root_file());
                s.submit_read(uri.clone()).expect("submit");
                wait_ready(&mut s, uri);
            }
            let state = s.layout.state_mut(1).expect("pane");
            state.listing.select_only(Some("logo.svg"), 1);
            s.layout.state_mut(right).expect("pane").show_sidebar(false);
            s.layout.focus_pane(1).expect("focus");
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    s.poll();
                    let area = ui.available_rect_before_wrap();
                    let (left, rest) = area.split_left_right_at_fraction(0.5);
                    for (rect, pane) in [(left.shrink(2.0), 1), (rest.shrink(2.0), right)] {
                        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(rect));
                        let _ = pane::show(&mut child, &mut s, pane, &tokens);
                    }
                });
            harness.set_size(egui::vec2(width, 480.0));
            harness.run_steps(12);
            harness.snapshot(format!("dual_files_{size}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn two_pane_split_dark() {
    let _gpu = lock_gpu();
    let tokens = Tokens::dark();
    let mut session = fixture_session();
    session
        .layout
        .split(1, fm_layout::Axis::Horizontal, 0.5)
        .expect("split");
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
        theme::apply_to(ui.ctx(), &tokens);
        // Mirror the app's split renderer: `ui.horizontal` alone gives the row
        // only `interact_size.y` of height, so each cell must be told to take
        // the full available height or the panes collapse into a strip.
        ui.horizontal_top(|ui| {
            let cell_w = ((ui.available_width() - 6.0) / 2.0).max(0.0);
            for id in [1, 2] {
                ui.allocate_ui_with_layout(
                    egui::vec2(cell_w, ui.available_height()),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        let _ = pane::show(ui, &mut session, id, &tokens);
                    },
                );
            }
        });
    });
    harness.set_size(egui::vec2(800.0, 400.0));
    harness.run();
    harness.snapshot("two_pane_split_dark");
}

#[test]
fn loading_state_dark() {
    let _gpu = lock_gpu();
    let tokens = Tokens::dark();
    let mut session = test_session();
    // No read submitted: the listing shows the loading affordance.
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
        theme::apply_to(ui.ctx(), &tokens);
        let _ = pane::show(ui, &mut session, 1, &tokens);
    });
    harness.set_size(egui::vec2(640.0, 400.0));
    harness.run();
    harness.snapshot("loading_state_dark");
}

#[test]
fn error_with_retry_dark() {
    let _gpu = lock_gpu();
    let tokens = Tokens::dark();
    let mut session = test_session();
    // Synthesize a failed read with a stable message (real paths would make
    // the snapshot machine-dependent).
    let uri = VfsUri::parse("/denied-fixture").expect("uri");
    session.layout.state_mut(1).expect("pane").location = uri.clone();
    session.dirs.begin_load(uri.clone(), 1);
    session.dirs.apply(
        &uri,
        1,
        fm_engine::ReadOutcome::Err("Permission denied (fixture)".to_string()),
    );
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
        theme::apply_to(ui.ctx(), &tokens);
        let _ = pane::show(ui, &mut session, 1, &tokens);
    });
    harness.set_size(egui::vec2(640.0, 400.0));
    harness.run();
    harness.snapshot("error_with_retry_dark");
}

// Keep listing/tree public API referenced so refactors that change signatures
// fail this module's compile even if snapshots are skipped.
#[test]
fn widgets_are_reachable() {
    let _gpu = lock_gpu();
    let tokens = Tokens::light();
    let mut session = test_session();
    let ctx = egui::Context::default();
    theme::apply_to(&ctx, &tokens);
    let mut output = ctx.run_ui(egui::RawInput::default(), |ctx| {
        egui::CentralPanel::default().show(ctx, |ui| {
            let _ = listing::show(ui, &mut session, 1, &tokens, true);
        });
    });
    output.textures_delta.clear();
}

#[test]
fn dialogs_dark_light() {
    use fm_ui::dialogs::{Dialog, Dialogs};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let dir = VfsUri::parse("/home/alice").expect("uri");
    let cases = [
        (
            "mkdir_invalid",
            Dialog::Mkdir {
                dir: dir.clone(),
                name: "docs".to_string(),
            },
        ),
        (
            "rename",
            Dialog::Rename {
                dir: dir.clone(),
                current: "notes.txt".to_string(),
                name: "notes.md".to_string(),
            },
        ),
        (
            "confirm_delete",
            Dialog::ConfirmDelete {
                sources: vec![dir.join("notes.txt").expect("uri")],
            },
        ),
        (
            "destination",
            Dialog::Destination {
                command: "file.copy",
                sources: vec![dir.join("notes.txt").expect("uri")],
                dest: "/home/alice/docs".to_string(),
            },
        ),
        (
            "select_pattern",
            Dialog::SelectPattern {
                pattern: "*.txt".to_string(),
                mode: "add",
            },
        ),
        (
            "rename_bookmark",
            Dialog::RenameBookmark {
                uri: "/home/alice/docs".to_string(),
                name: "Docs".to_string(),
            },
        ),
        (
            "confirm_run",
            Dialog::ConfirmRun {
                uri: dir.join("install.sh").expect("uri"),
                name: "install.sh".to_string(),
                editable: true,
            },
        ),
    ];
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, dialog) in &cases {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut session = fixture_session();
            let mut dialogs = Dialogs::default();
            dialogs.request(dialog.clone());
            let mut harness = Harness::builder()
                .with_size(egui::vec2(480.0, 260.0))
                .renderer(renderer)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    dialogs.show(ui.ctx(), &mut session, &tokens);
                });
            harness.run();
            harness.run_steps(3);
            harness.snapshot(format!("dialog_{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// Existing files a copy set aside: the question with its count, and the Activity entry.
#[test]
fn file_exists_dark_light() {
    // Longer than a card is wide.
    const DST: &str = "/home/alice/code/personal/projects/samples/text (2)";
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let at = std::time::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    let themes = [(Tokens::dark(), "dark"), (Tokens::light(), "light")];
    let cases = themes
        .into_iter()
        .flat_map(|t| [(t, "exists"), (t, "changed"), (t, "narrow")]);
    for ((tokens, theme), case) in cases {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let fs = MemFs::new();
        for name in ["notes.txt", "photo.jpg", "plan.md"] {
            for (dir, bytes) in [("/src", &b"a newer one"[..]), (DST, b"older")] {
                fs.mkdirs_str(dir).expect("folder");
                let uri = VfsUri::parse(&format!("{dir}/{name}")).expect("uri");
                fs.put_file_at(&uri, bytes, at).expect("put");
            }
        }
        let mut session = Session::new().expect("session");
        session.backends.register(Arc::new(fs.clone()));
        let sources = ["/src/notes.txt", "/src/photo.jpg", "/src/plan.md"];
        session
            .dispatch(
                "file.copy",
                &serde_json::json!({"sources": sources, "dest": DST}),
            )
            .expect("copy");
        let deadline = Instant::now() + Duration::from_secs(10);
        while session.fileops.pending_conflict().is_none() {
            session.poll();
            assert!(Instant::now() < deadline, "never asked");
            std::thread::sleep(Duration::from_millis(2));
        }
        if case == "changed" {
            let uri = VfsUri::parse(&format!("{DST}/notes.txt")).expect("uri");
            let later = at + Duration::from_secs(600);
            fs.put_file_at(&uri, b"edited", later).expect("edit");
            let id = session.fileops.jobs()[0].id;
            let params =
                serde_json::json!({"job": id, "choice": "overwrite", "apply_to_all": true});
            session
                .dispatch("job.resolve_conflict", &params)
                .expect("answer");
            while session.fileops.pending_conflict().is_none() {
                session.poll();
                assert!(Instant::now() < deadline, "never asked again");
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        let width = if case == "narrow" { 480.0 } else { 800.0 };
        let mut dialogs = fm_ui::dialogs::Dialogs::default();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(width, 1040.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                dialogs.show(ui.ctx(), &mut session, &tokens);
                fm_ui::jobs::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run_steps(6);
        harness.snapshot(format!("dialog_file_{case}_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn about_dialog_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        // About alone; the Third-party Licences window; the same with the ELK text open.
        for case in ["closed", "licenses", "licence"] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let about = case == "closed";
            let mut harness = Harness::builder()
                .with_size(egui::vec2(760.0, 820.0))
                .renderer(renderer)
                .build_ui_state(
                    move |ui, licenses: &mut bool| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        let mut open = about;
                        fm_ui::about::dialog_with_version(
                            ui.ctx(),
                            &tokens,
                            &mut open,
                            licenses,
                            "Version 9.9.9 · build fixture",
                        );
                        let mut shown = !about;
                        fm_ui::about::licenses_dialog(ui.ctx(), &tokens, &mut shown);
                    },
                    false,
                );
            harness.run_steps(3);
            if case == "licence" {
                // The ELK row by its place in the notices, not the last row (bzip2 came
                // after it).
                let elk = fm_content::notices::NOTICES
                    .iter()
                    .position(|n| n.licence == "EPL-2.0")
                    .expect("ELK notice");
                harness
                    .get_all_by_label("View licence")
                    .nth(elk)
                    .expect("ELK row")
                    .scroll_to_me();
                harness.run();
                harness
                    .get_all_by_label("View licence")
                    .nth(elk)
                    .expect("ELK row")
                    .click();
                harness.run();
                harness.get_by_label_contains("Eclipse Public License - v 2.0");
            }
            let name = if case == "licenses" {
                format!("dialog_licenses_{theme}")
            } else {
                format!("dialog_about_{case}_{theme}")
            };
            harness.snapshot(name);
            if about {
                harness.get_by_label("Third-party licences…").click();
                harness.run_steps(2);
                assert!(*harness.state(), "the About button opens the licences");
            }
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn preferences_dialog_dark_light() {
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.preferences_open = true;
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let hosts_dir = tempfile::tempdir().expect("known-host directory");
        std::fs::write(
            hosts_dir.path().join(fm_engine::remote::KNOWN_HOSTS_FILE),
            json!({
                "hosts": [
                    {
                        "host": "192.168.0.50:22",
                        "algorithm": "ssh-ed25519",
                        "fingerprint": "SHA256:fixture",
                        "openssh": "AAAAC3NzaC1lZDI1NTE5AAAAfixture"
                    },
                    {
                        "host": "files.example.test:22",
                        "algorithm": "ssh-ed25519",
                        "fingerprint": "SHA256:fixture",
                        "openssh": "AAAAC3NzaC1lZDI1NTE5AAAAfixture"
                    }
                ]
            })
            .to_string(),
        )
        .expect("known hosts");
        session.remote.set_config_dir(hosts_dir.path().into());
        for name in ["Files", "Remote work", "Logs"] {
            session
                .dispatch("workspace.new", &json!({"name": name}))
                .expect("new");
            session
                .dispatch("workspace.save", &json!({}))
                .expect("save");
        }
        // A fixed location keeps the Advanced page independent of the machine's home.
        session.prefs.thumb_cache_dir = Some("/home/user/.cache/fm".to_string());
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 650.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                // Whether 7-Zip or unrar is installed differs per machine.
                ui.ctx().data_mut(|d| {
                    d.insert_temp(egui::Id::NULL.with("fm-rar-tool-found"), None::<String>)
                });
                fm_ui::preferences::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_preferences_{theme}"));
        for topic in [
            "Appearance",
            "Files",
            "Copy and move",
            "Content",
            "Editor",
            "Media",
            "Terminal",
            "Connections",
            "Workspaces",
            "Keyboard shortcuts",
            "Advanced",
        ] {
            harness.get_by_label(topic).click();
            harness.run();
            harness.run_steps(3);
            // The Media page's ffmpeg section names this machine's ffmpeg: only its
            // subtitle sections are snapshotted below.
            if topic != "Media" {
                harness.snapshot(format!(
                    "dialog_preferences_{}_{theme}",
                    topic.to_lowercase().replace(' ', "_")
                ));
            }
            if topic == "Appearance" {
                // Keyboard focus is ringed: Tab from the topic list to the Theme row.
                harness.key_press(egui::Key::Tab);
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_keyboard_{theme}"));
            }
            if topic == "Keyboard shortcuts" {
                harness.get_by_label("Search shortcuts").click();
                harness
                    .get_by_label("Search shortcuts")
                    .type_text("terminal pane");
                harness.run_steps(3);
                harness.get_by_label("Terminal pane");
                assert!(
                    harness
                        .query_by_label("Application and appearance")
                        .is_none()
                );
                harness.snapshot(format!("dialog_preferences_shortcuts_filtered_{theme}"));
                harness.set_size(egui::vec2(560.0, 320.0));
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_shortcuts_narrow_{theme}"));
                harness.set_size(egui::vec2(900.0, 650.0));
                harness.run_steps(3);
            }
            if topic == "Media" {
                // Only the top of the page: further down it names this machine's ffmpeg.
                harness.set_size(egui::vec2(900.0, 420.0));
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_media_open_{theme}"));
                harness.set_size(egui::vec2(900.0, 650.0));
                harness.run_steps(3);
                harness.get_by_label("Subtitle preview").scroll_to_me();
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_subtitles_{theme}"));
                harness.get_by_label("Yellow on black").click();
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_subtitles_preset_{theme}"));
                harness
                    .get_by_label("Reset subtitle appearance")
                    .scroll_to_me();
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_subtitles_controls_{theme}"));
                harness.get_by_label("Reset subtitle appearance").click();
                harness.run_steps(3);
            }
            if topic == "Appearance" {
                harness.get_by_label("Text size").scroll_to_me();
                harness
                    .get_by_label_contains("For file lists, trees")
                    .scroll_to_me();
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_line_spacing_{theme}"));
            }
            if topic == "Editor" {
                harness.get_by_label("Opening files").scroll_to_me();
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_editor_open_{theme}"));
            }
            if topic == "Content" {
                harness
                    .get_by_label("Filename patterns for Logs")
                    .scroll_to_me();
                harness.run();
                harness.snapshot(format!("dialog_preferences_file_filters_{theme}"));
                harness.get_by_label("Images").click();
                harness.run_steps(3);
                harness.get_by_label("*.gif").click();
                harness.run_steps(3);
                harness.get_by_label("*.gif").click();
                harness.run_steps(3);
                harness.snapshot(format!("dialog_preferences_file_filters_open_{theme}"));
                // Enter on an unchanged edit ends it without saving.
                harness.key_press(egui::Key::Enter);
                harness.run_steps(3);
                harness
                    .get_by_label("Restore default file types")
                    .scroll_to_me();
                harness.run();
                harness.snapshot(format!("dialog_preferences_file_filters_bottom_{theme}"));
            }
        }
        results.extend_harness(&mut harness);
    }
}

#[test]
fn update_notification_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, status) in [
            (
                "available",
                fm_engine::updates::UpdateStatus::Available {
                    version: "0.2.0".into(),
                    url: "https://github.com/releases".into(),
                },
            ),
            (
                "failed",
                fm_engine::updates::UpdateStatus::Failed(
                    "Cannot check for updates: network unavailable".into(),
                ),
            ),
        ] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut session = fixture_session();
            session.updates.status = status;
            session.updates.visible = true;
            session.registry =
                fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
            let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                egui::CentralPanel::default().show(ui, |ui| {
                    ui.label("The file manager remains usable.");
                });
                fm_ui::jobs::show(ui.ctx(), &mut session, &tokens);
            });
            harness.set_size(egui::vec2(820.0, 360.0));
            harness.run();
            harness.snapshot(format!("update_{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn media_open_hint_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_size(egui::vec2(820.0, 360.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("song.mp3 opened in the default app.");
                    });
                    fm_ui::jobs::show(ui.ctx(), session, &tokens);
                },
                fixture_session(),
            );
        harness.run();
        // The panel opens for messages that arrive while the app runs.
        let song = VfsUri::parse("/music/song.mp3").expect("uri");
        harness.state_mut().offer_media_open_hint(&song);
        harness.run();
        harness.snapshot(format!("media_open_hint_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Every Activity entry shares one card design: a tip and an error side by side.
#[test]
fn activity_panel_cards_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_size(egui::vec2(820.0, 480.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("Activity cards");
                    });
                    fm_ui::jobs::show(ui.ctx(), session, &tokens);
                },
                fixture_session(),
            );
        harness.run();
        harness
            .state_mut()
            .messages
            .push("Cannot copy notes.txt: the disk is full (2 MiB free, 14 MiB needed).");
        let song = VfsUri::parse("/music/song.mp3").expect("uri");
        harness.state_mut().offer_media_open_hint(&song);
        harness.run();
        harness.snapshot(format!("activity_cards_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// 1×1 RGBA PNG (the same fixture the preview unit tests use).
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9c, 0x63, 0x60, 0x64, 0x62, 0xfe, 0xf, 0, 0, 2, 0, 1, 0xe2, 0x21, 0xbc, 0x33, 0, 0, 0,
    0, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Session with a Content pane showing `name` (a MemFs file with `bytes`).
///
/// With `vanish`, the file is removed after the directory read: the preview job then
/// fails and the pane renders its error card — a deterministic fixture for that state.
fn content_fixture(name: &str, bytes: &[u8], vanish: bool) -> (Session, u64) {
    content_fixture_with(name, bytes, vanish, &[])
}

fn content_fixture_with(
    name: &str,
    bytes: &[u8],
    vanish: bool,
    extra: &[(&str, &[u8])],
) -> (Session, u64) {
    let mem = MemFs::new();
    mem.mkdirs_str("/home/alice").expect("mkdirs");
    for (n, b) in extra {
        mem.put_str(&format!("/home/alice/{n}"), b).expect("put");
    }
    mem.put_str(&format!("/home/alice/{name}"), bytes)
        .expect("put");
    let mem = Arc::new(mem);
    let mut s = with_fixed_places(Session::new().expect("session"));
    s.backends.register(mem.clone());
    let dir = VfsUri::parse("/home/alice").expect("uri");
    {
        let st = s.layout.state_mut(1).expect("pane");
        st.location = dir.clone();
        st.listing.on_parent = false;
        st.listing.focused_row = 0;
    }
    s.submit_read(dir.clone()).expect("submit");
    wait_ready(&mut s, &dir);
    s.dispatch("view.content.toggle", &serde_json::json!({}))
        .expect("toggle");
    let pane = *s.layout.panes().last().expect("panes");
    if vanish {
        mem.remove(&VfsUri::parse(&format!("/home/alice/{name}")).expect("uri"))
            .expect("remove");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        s.poll();
        let settled = s.content_slot(pane).is_some_and(|slot| {
            matches!(
                slot.body(),
                fm_engine::content_cmds::Body::Static(_)
                    | fm_engine::content_cmds::Body::Log(_)
                    | fm_engine::content_cmds::Body::Table(_)
            )
        });
        if settled {
            break;
        }
        assert!(Instant::now() < deadline, "preview never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
    (s, pane)
}

#[test]
fn text_and_markdown_select_all_copy_includes_offscreen_rows() {
    for (name, source, expected) in [
        (
            "all.txt",
            (0..100)
                .map(|n| format!("row-{n:03}"))
                .collect::<Vec<_>>()
                .join("\n"),
            (0..100)
                .map(|n| format!("row-{n:03}"))
                .collect::<Vec<_>>()
                .join("\n"),
        ),
        (
            "all.md",
            "# Heading\n\nHello **world**.\n\nLast paragraph.".into(),
            "Heading\nHello world.\nLast paragraph.".into(),
        ),
    ] {
        let (mut s, pane) = content_fixture(name, source.as_bytes(), false);
        s.layout.focus_pane(pane).expect("focus preview");
        let ctx = egui::Context::default();
        let tokens = Tokens::light();
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(600.0, 180.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ui| {
                    fm_ui::content::show(ui, s, pane, &tokens);
                    fm_ui::preferences::show(ui.ctx(), s, &tokens);
                },
            );
            out.textures_delta.clear();
        };
        // A file's text is copied from the file, read in the background.
        let copied = |s: &mut Session| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while s.clipboard_out.is_none() && Instant::now() < deadline {
                s.poll();
                std::thread::sleep(Duration::from_millis(5));
            }
            s.clipboard_out.take().expect("copied text")
        };
        frame(&mut s, vec![]);
        frame(
            &mut s,
            vec![egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        assert!(fm_engine::content_text_cmds::selected(&s, pane));
        s.preferences_open = true;
        frame(&mut s, vec![]);
        frame(&mut s, vec![egui::Event::Copy]);
        for _ in 0..20 {
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(s.clipboard_out.is_none(), "Preferences owns copy");
        s.preferences_open = false;
        frame(&mut s, vec![]);
        frame(&mut s, vec![egui::Event::Copy]);
        assert_eq!(copied(&mut s), expected);
        frame(
            &mut s,
            vec![egui::Event::Key {
                key: egui::Key::C,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            }],
        );
        assert_eq!(copied(&mut s), expected);
    }
}

/// Wrap set by hand is for the shown file: on another one the button shows the preference.
#[test]
fn the_wrap_button_follows_the_preference_again_on_another_file() {
    use egui::accesskit::{Role, Toggled};
    use egui_kittest::kittest::{NodeT, Queryable};
    for (tokens, preference) in [(Tokens::dark(), false), (Tokens::light(), true)] {
        let (mut s, pane) =
            content_fixture_with("a.txt", b"first\n", false, &[("b.txt", b"second\n")]);
        s.prefs.content_wrap = preference;
        s.layout.focus_pane(pane).expect("focus preview");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 300.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    s.poll();
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        let on = |h: &Harness<'_, Session>| {
            h.get_by_role_and_label(Role::Button, "Wrap")
                .accesskit_node()
                .toggled()
                == Some(Toggled::True)
        };
        harness.run_steps(3);
        assert_eq!(on(&harness), preference);
        harness.get_by_role_and_label(Role::Button, "Wrap").click();
        harness.run_steps(3);
        assert_eq!(on(&harness), !preference, "set by hand");

        harness
            .state_mut()
            .layout
            .state_mut(1)
            .expect("files")
            .listing
            .select_only(Some("b.txt"), 1);
        let deadline = Instant::now() + Duration::from_secs(10);
        while harness
            .state()
            .content_slot(pane)
            .and_then(|slot| slot.single_subject())
            .is_none_or(|e| e.name != "b.txt")
        {
            assert!(Instant::now() < deadline, "b.txt is not shown");
            harness.step();
            std::thread::sleep(Duration::from_millis(5));
        }
        harness.run_steps(3);
        assert_eq!(on(&harness), preference, "another file");
    }
}

#[test]
fn content_find_navigates_offscreen_text_and_keeps_keyboard_in_the_query() {
    use egui_kittest::kittest::Queryable;
    for (tokens, wrap) in [(Tokens::dark(), false), (Tokens::light(), true)] {
        let body = (0..180)
            .map(|row| {
                if row == 155 {
                    format!("row {row}: {}needle", "long-line ".repeat(30))
                } else if row == 5 {
                    format!("row {row}: needle")
                } else {
                    format!("row {row}: ordinary text")
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        let (mut s, pane) = content_fixture("find.txt", body.as_bytes(), false);
        s.layout.focus_pane(pane).expect("focus preview");
        s.slot_fixture(pane).wrap(wrap);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(850.0, 360.0))
            .build_ui_state(
                move |ui, (s, offset, horizontal): &mut (Session, f32, f32)| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                    let id = ui
                        .make_persistent_id(egui::IdSalt::new("pv-body"))
                        .with(egui::IdSalt::new(("pv-text", pane)));
                    let scroll = egui::scroll_area::State::load(ui.ctx(), id)
                        .expect("scroll")
                        .clamped_offset();
                    *offset = scroll.y;
                    *horizontal = scroll.x;
                },
                (s, 0.0, 0.0),
            );
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
        harness.run();
        harness.get_by_label("Find in content").type_text("needle");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            harness.run_steps(2);
            if harness
                .state()
                .0
                .content_slot(pane)
                .expect("slot")
                .find()
                .matches
                .is_some()
            {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        harness.run_steps(3);
        assert_eq!(
            harness
                .state()
                .0
                .content_slot(pane)
                .expect("slot")
                .find()
                .matches
                .as_ref()
                .expect("matches")
                .hits
                .len(),
            2
        );
        let first = harness.state().1;
        harness.key_press(egui::Key::Enter);
        harness.run_steps(4);
        assert_eq!(
            harness
                .state()
                .0
                .content_slot(pane)
                .expect("slot")
                .find()
                .current,
            1
        );
        assert!(
            harness.state().1 > first + 1000.0,
            "jump to offscreen match"
        );
        if !wrap {
            assert!(
                harness.state().2 > 1000.0,
                "reveal a match beyond the right edge"
            );
        }
        assert_eq!(
            harness.ctx.memory(|m| m.focused()),
            Some(egui::Id::NULL.with(("pv-find-query", pane)))
        );
        harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F3);
        harness.run_steps(4);
        assert_eq!(
            harness
                .state()
                .0
                .content_slot(pane)
                .expect("slot")
                .find()
                .current,
            0
        );
        assert!(harness.state().1 < first + 50.0, "jump back");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert!(
            !harness
                .state()
                .0
                .content_slot(pane)
                .expect("slot")
                .find()
                .open
        );
        assert!(
            harness
                .state()
                .0
                .layout
                .state(1)
                .expect("files")
                .listing
                .filter
                .is_none()
        );
    }
}

#[test]
fn content_find_logs_focuses_existing_filters_and_preserves_them_on_escape() {
    use egui_kittest::kittest::Queryable;
    let (mut s, pane) = content_fixture(
        "find.log",
        b"2026-10-30T12:00:00Z INFO ready\n2026-10-30T12:00:01Z ERROR broken\n",
        false,
    );
    s.layout.focus_pane(pane).expect("focus preview");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(1000.0, 450.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::content::show(ui, s, pane, &Tokens::dark());
            },
            s,
        );
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::F);
    harness.run();
    assert_eq!(
        harness.ctx.memory(|m| m.focused()),
        Some(egui::Id::NULL.with(("pv-log-query", pane)))
    );
    harness
        .get_by_label("Search log records")
        .type_text("broken");
    harness.run_steps(4);
    assert_eq!(
        harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .log()
            .expect("log")
            .filter
            .query,
        "broken"
    );
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Search log records").is_none());
    assert_eq!(
        harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .log()
            .expect("log")
            .filter
            .query,
        "broken"
    );
}

/// Find draws an overview strip beside the preview with a tick per match at its place,
/// for rows drawn only in sight (plain text), wrapped text and Markdown; a click scrolls.
#[test]
fn content_find_shows_matches_on_an_overview_strip() {
    let mut text = String::new();
    for i in 0..300 {
        if [40, 120, 260].contains(&i) {
            text.push_str(&format!("NEEDLE {i}\n"));
        } else {
            text.push_str(&format!("line {i}\n"));
        }
    }
    let markdown: String = (0..300)
        .map(|i| {
            if [40, 120, 260].contains(&i) {
                format!("NEEDLE paragraph {i}\n\n")
            } else {
                format!("Paragraph {i}\n\n")
            }
        })
        .collect();
    for (name, bytes, wrap) in [
        ("long.txt", text.as_bytes(), false),
        ("long.txt", text.as_bytes(), true),
        ("long.md", markdown.as_bytes(), false),
    ] {
        let (mut s, pane) = content_fixture(name, bytes, false);
        s.layout.focus_pane(pane).expect("focus preview");
        if wrap {
            s.dispatch("content.toggle_wrap", &serde_json::json!({"pane": pane}))
                .expect("wrap");
        }
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 500.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run_steps(3);
        assert!(
            harness.query_by_label_contains("Find overview").is_none(),
            "{name}: no strip while Find is closed"
        );
        harness
            .state_mut()
            .dispatch("content.find.open", &serde_json::Value::Null)
            .expect("open");
        harness
            .state_mut()
            .dispatch("content.find.set", &serde_json::json!({"query": "NEEDLE"}))
            .expect("query");
        let deadline = Instant::now() + Duration::from_secs(5);
        while harness.query_by_label_contains("Find overview").is_none() {
            assert!(Instant::now() < deadline, "{name}: no strip");
            fm_engine::content_find_cmds::prepare(harness.state_mut(), pane);
            harness.run_steps(2);
        }
        let strip = harness
            .get_by_label_contains("Find overview: 3 matches")
            .rect();
        let ticks: Vec<f32> = harness
            .output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Rect(r)
                    if r.fill == tokens.text
                        && strip.contains(r.rect.center())
                        && r.rect.height() <= 1.5 =>
                {
                    Some((r.rect.center().y - strip.top()) / strip.height())
                }
                _ => None,
            })
            .collect();
        assert_eq!(ticks.len(), 3, "{name} wrap {wrap}: {ticks:?}");
        for (at, line) in ticks.iter().zip([40.0, 120.0, 260.0]) {
            assert!(
                (at - line / 300.0).abs() < 0.04,
                "{name} wrap {wrap}: line {line} at {at}"
            );
        }
        // A click near the bottom of the strip scrolls to the end.
        let before = harness.output().shapes.len();
        let at = egui::pos2(strip.center().x, strip.bottom() - 2.0);
        harness.drag_at(at);
        harness.run_steps(2);
        harness.drop_at(at);
        harness.run_steps(3);
        let end = if name.ends_with(".md") {
            "Paragraph 299"
        } else {
            "line 299"
        };
        assert!(
            harness.query_by_label_contains(end).is_some(),
            "{name} wrap {wrap}: scrolled to the end ({before} shapes before)"
        );
    }
}

#[test]
fn content_find_markdown_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, palette) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (mut s, pane) = content_fixture("find.md", b"# Finding **needles**\n\nA needle spans **needle** formatting.\n\n> A quoted needle.\n\n```rust\nlet needle = \"needle\";\n```\n\n| Item | Result |\n| --- | --- |\n| needle | found |\n", false);
        s.layout.focus_pane(pane).expect("focus preview");
        s.dispatch("content.find.open", &serde_json::Value::Null)
            .expect("open");
        s.dispatch(
            "content.find.set",
            &serde_json::json!({"query": "needle", "whole_word": true}),
        )
        .expect("query");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            fm_engine::content_find_cmds::prepare(&mut s, pane);
            if s.content_slot(pane).expect("slot").find().matches.is_some() {
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(
            s.content_slot(pane)
                .expect("slot")
                .find()
                .matches
                .as_ref()
                .expect("matches")
                .hits
                .len(),
            6
        );
        let mut harness = Harness::builder()
            .with_size(egui::vec2(800.0, 700.0))
            .renderer(renderer)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run_steps(4);
        harness.snapshot(format!("content_find_markdown_{palette}"));
        for expected in [1, 2, 3, 4, 5, 0] {
            harness.key_press(egui::Key::F3);
            harness.run_steps(3);
            let find = harness.state().content_slot(pane).expect("slot").find();
            assert_eq!(find.current, expected);
            let reveal = harness
                .ctx
                .data(|d| d.get_temp::<u64>(egui::Id::NULL.with(("pv-find-reveal", pane))));
            assert_eq!(
                reveal,
                Some(find.reveal),
                "active Markdown match was rendered and revealed"
            );
        }
        results.extend_harness(&mut harness);
    }
}

#[test]
fn content_find_options_recompute_and_report_invalid_regex() {
    use egui_kittest::kittest::Queryable;
    let (mut s, pane) = content_fixture("find-options.txt", b"Needle needle needles", false);
    s.layout.focus_pane(pane).expect("focus preview");
    s.dispatch("content.find.open", &serde_json::Value::Null)
        .expect("open");
    let mut harness = Harness::builder()
        .with_size(egui::vec2(850.0, 400.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                fm_ui::content::show(ui, s, pane, &Tokens::dark());
            },
            s,
        );
    harness.get_by_label("Find in content").type_text("needle");
    for (toggle, expected) in [(None, 3), (Some("Match case"), 2), (Some("Whole words"), 1)] {
        if let Some(toggle) = toggle {
            harness.get_by_label(toggle).click();
        }
        harness.run_steps(2);
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            harness.run_steps(2);
            let find = harness.state().content_slot(pane).expect("slot").find();
            if !find.busy
                && let Some(matches) = &find.matches
            {
                assert_eq!(matches.hits.len(), expected);
                break;
            }
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    harness.get_by_label("Regular expression").click();
    harness.run_steps(2);
    harness.get_by_label("Find in content").click();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.get_by_label("Find in content").type_text("[");
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        harness.run_steps(2);
        if harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .find()
            .error
            .is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(
        harness.state().content_text_selection.is_none(),
        "query Ctrl+A must not select the document"
    );
}

#[test]
fn markdown_document_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, width, scale, selected) in [
            ("document", 850.0, 1.0, false),
            ("narrow", 400.0, 1.0, false),
            ("zoomed", 850.0, 1.44, false),
            ("selected", 850.0, 1.0, true),
            ("source", 850.0, 1.0, false),
        ] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (mut s, pane) =
                content_fixture("document.md", include_bytes!("fixtures/markdown.md"), false);
            s.layout.focus_pane(pane).expect("focus");
            s.slot_fixture(pane).scale(scale);
            if selected {
                s.dispatch("content.text.select_all", &serde_json::Value::Null)
                    .expect("select");
            }
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, 1150.0))
                .renderer(renderer)
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, s, pane, &tokens);
                    },
                    s,
                );
            harness.run_steps(4);
            if case == "source" {
                use egui_kittest::kittest::Queryable;
                harness.get_by_label("Source").click();
                harness.run_steps(4);
                assert!(
                    harness
                        .state()
                        .content_slot(pane)
                        .is_some_and(|slot| slot.file().source)
                );
            }
            harness.snapshot(format!("markdown_{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// RTF documents in the Markdown view (change `add-rtf-preview`): a Word-style letter with
/// headings, a list, a table and a link; code pages; pictures (a bitmap metafile, a vector
/// one with its placeholder, an object's result) and the Source view.
#[test]
fn rtf_documents_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, file, bytes) in [
            (
                "letter",
                "Letter.rtf",
                &include_bytes!("../../content/tests/fixtures/rtf/letter.rtf")[..],
            ),
            (
                "layout",
                "layout.rtf",
                &include_bytes!("../../content/tests/fixtures/rtf/layout.rtf")[..],
            ),
            (
                "codepages",
                "codepages.rtf",
                &include_bytes!("../../content/tests/fixtures/rtf/codepages.rtf")[..],
            ),
            (
                "pictures",
                "picture.rtf",
                &include_bytes!("../../content/tests/fixtures/rtf/picture.rtf")[..],
            ),
            (
                "source",
                "picture.rtf",
                &include_bytes!("../../content/tests/fixtures/rtf/picture.rtf")[..],
            ),
        ] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (mut s, pane) = content_fixture(file, bytes, false);
            s.layout.focus_pane(pane).expect("focus");
            assert!(
                matches!(
                    s.content_slot(pane).map(|slot| slot.body()),
                    Some(fm_engine::content_cmds::Body::Static(p))
                        if matches!(&**p, fm_content::Content::Markdown(m) if m.source.lang == "rtf")
                ),
                "{case} previews as an RTF document"
            );
            let mut harness = Harness::builder()
                .with_size(egui::vec2(700.0, 760.0))
                .renderer(renderer)
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, s, pane, &tokens);
                    },
                    s,
                );
            let end = Instant::now() + Duration::from_secs(10);
            loop {
                harness.run_steps(2);
                harness.state_mut().poll();
                if !harness.state().md_images.is_busy() || Instant::now() > end {
                    break;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            harness.run_steps(4);
            if case == "source" {
                use egui_kittest::kittest::Queryable;
                harness.get_by_label("Source").click();
                harness.run_steps(4);
            }
            harness.snapshot(format!("rtf_{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// Drawn diagram with subgroups, the first-frame placeholder, a failed block with its
/// reason, and the preference off (change `markdown-mermaid`).
#[test]
fn markdown_mermaid_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for case in ["drawn", "pending", "off", "source"] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (mut s, pane) =
                content_fixture("diagrams.md", include_bytes!("fixtures/mermaid.md"), false);
            s.layout.focus_pane(pane).expect("focus");
            s.prefs.content_mermaid = case != "off";
            if case == "source" {
                s.dispatch(
                    "content.md_diagrams.toggle_source",
                    &serde_json::json!({"block": 0}),
                )
                .expect("show source");
            }
            let mut harness = Harness::builder()
                .with_size(egui::vec2(850.0, 1000.0))
                .renderer(renderer)
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, s, pane, &tokens);
                    },
                    s,
                );
            if case == "pending" {
                harness.step();
                assert_eq!(
                    harness.get_all_by_label("Mermaid diagram, drawing").count(),
                    2,
                    "both diagrams wait in a placeholder on the first frame"
                );
            } else {
                harness.run_steps(2);
                let deadline = Instant::now() + Duration::from_secs(20);
                while harness.state().md_diagrams.is_busy() {
                    assert!(Instant::now() < deadline, "diagrams never finished");
                    std::thread::sleep(Duration::from_millis(5));
                }
                harness.run_steps(4);
            }
            match case {
                "drawn" => {
                    harness.get_by_label("Mermaid diagram, flowchart");
                    harness.get_by_label_contains("Diagram not drawn:");
                }
                "source" => {
                    assert!(
                        harness
                            .query_by_label("Mermaid diagram, flowchart")
                            .is_none()
                    );
                    harness.get_by_label("Show diagram");
                }
                "off" => {
                    assert!(harness.query_by_label("Show source").is_none());
                    assert!(
                        harness
                            .query_by_label("Mermaid diagram, flowchart")
                            .is_none()
                    );
                    assert!(
                        harness
                            .query_by_label_contains("Diagram not drawn")
                            .is_none()
                    );
                }
                _ => {}
            }
            harness.snapshot(format!("markdown_mermaid_{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn mermaid_copy_copies_the_source_and_document_copy_keeps_it() {
    use egui_kittest::kittest::Queryable;
    let (mut s, pane) =
        content_fixture("diagrams.md", include_bytes!("fixtures/mermaid.md"), false);
    s.layout.focus_pane(pane).expect("focus");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(850.0, 1000.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, s, pane, &tokens);
            },
            s,
        );
    harness.run_steps(2);
    let deadline = Instant::now() + Duration::from_secs(20);
    while harness.state().md_diagrams.is_busy() {
        assert!(Instant::now() < deadline, "diagrams never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    harness.run_steps(4);
    harness.get_by_label("Copy diagram source").click();
    harness.run();
    let copied = harness.state_mut().clipboard_out.take().expect("copied");
    assert!(copied.starts_with("flowchart TB") && copied.contains("tag deploy"));
    // The failed block is ordinary code with its own copy control.
    harness.get_by_label("Copy code block").click();
    harness.run();
    let copied = harness.state_mut().clipboard_out.take().expect("copied");
    assert!(copied.contains("A[[[ --> }}}"));
    harness
        .state_mut()
        .dispatch("content.text.select_all", &serde_json::Value::Null)
        .expect("select all");
    harness
        .state_mut()
        .dispatch("content.text.copy", &serde_json::Value::Null)
        .expect("copy document");
    let all = harness.state_mut().clipboard_out.take().expect("document");
    assert!(all.contains("flowchart TB") && all.contains("The end."));

    // Copy as image hands an opaque picture of the drawn diagram to the app.
    harness.get_by_label("Copy diagram as image").click();
    harness.run();
    let image = harness
        .state_mut()
        .clipboard_image
        .take()
        .expect("image copied");
    assert!(image.width > 100 && image.rgba.as_chunks::<4>().0.iter().all(|px| px[3] == 255));

    // Show source turns the diagram into its code; Show diagram draws it again.
    harness.get_by_label("Show source").click();
    harness.run_steps(3);
    assert!(
        harness
            .query_by_label("Mermaid diagram, flowchart")
            .is_none()
    );
    assert_eq!(harness.get_all_by_label("Copy code block").count(), 2);
    harness.get_by_label_contains("flowchart TB");
    harness.get_by_label("Show diagram").click();
    harness.run_steps(3);
    harness.get_by_label("Mermaid diagram, flowchart");
    assert!(
        harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .diagram_sources()
            .is_empty()
    );
}

#[test]
fn markdown_code_copy_button_and_document_copy_exclude_chrome() {
    use egui_kittest::kittest::Queryable;
    for tokens in [Tokens::dark(), Tokens::light()] {
        for scale in [0.5, 1.0, 2.0] {
            let source = b"# Example\n\n```rust\nlet code = \"copy me\";\n```\n\nAfter.";
            let (mut s, pane) = content_fixture("copy.md", source, false);
            s.layout.focus_pane(pane).expect("focus preview");
            s.slot_fixture(pane).scale(scale);
            let mut harness = Harness::builder()
                .with_size(egui::vec2(850.0, 700.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        fm_ui::content::show(ui, s, pane, &tokens);
                    },
                    s,
                );
            harness.run();
            let start = harness.get_by_label("Example").rect().left_center() + egui::vec2(0.5, 0.0);
            let end = harness.get_by_label("After.").rect().right_center() - egui::vec2(0.5, 0.0);
            harness.hover_at(start);
            harness.run();
            harness.drag_at(start);
            harness.run();
            harness.hover_at(end);
            harness.run();
            harness.drop_at(end);
            harness.run();
            harness.input_mut().events.push(egui::Event::Copy);
            harness.step();
            let copied = harness
                .output()
                .platform_output
                .commands
                .iter()
                .find_map(|command| match command {
                    egui::OutputCommand::CopyText(text) => Some(text.as_str()),
                    _ => None,
                })
                .expect("drag-selection copy");
            assert!(copied.contains("let code") && copied.contains("After."));
            assert!(!copied.contains("Copy") && !copied.contains("rust"));
            harness.get_by_label("Copy code block").click();
            harness.run();
            assert_eq!(
                harness.state_mut().clipboard_out.take().as_deref(),
                Some("let code = \"copy me\";")
            );
            harness.input_mut().events.push(egui::Event::Key {
                key: egui::Key::A,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::COMMAND,
            });
            harness.run();
            harness.input_mut().events.push(egui::Event::Copy);
            harness.run();
            assert_eq!(
                harness.state_mut().clipboard_out.take().as_deref(),
                Some("Example\nlet code = \"copy me\";\nAfter.")
            );
        }
    }
}

#[test]
fn markdown_code_buttons_in_nested_blocks_and_multi_file_cards() {
    use egui_kittest::kittest::Queryable;
    for grid in [false, true] {
        let tokens = Tokens::dark();
        let source = b"```\nfirst\n```\n\n> ```\n> second\n> ```";
        let (mut s, pane) = content_fixture("nested.md", source, false);
        s.layout.focus_pane(pane).expect("focus preview");
        if grid {
            let doc = Arc::new(fm_content::Content::Markdown(fm_content::markdown::MdDoc {
                blocks: fm_content::markdown::parse("```\ngrid code\n```"),
                source: Default::default(),
                truncated: false,
                total_bytes: 0,
            }));
            let entry = fm_vfs::Entry::new(
                VfsUri::parse("/grid.md").expect("uri"),
                fm_vfs::EntryKind::File,
            );
            let slot = s.content_slot(pane).expect("slot");
            let fm_engine::content_cmds::Body::Static(first) = slot.body() else {
                panic!("static")
            };
            let first = first.clone();
            s.slot_fixture(pane)
                .body(fm_engine::content_cmds::Body::Grid(vec![
                    (
                        fm_vfs::Entry::new(
                            VfsUri::parse("/first.md").expect("uri"),
                            fm_vfs::EntryKind::File,
                        ),
                        first,
                    ),
                    (entry, doc),
                ]));
        }
        let mut harness = Harness::builder()
            .with_size(egui::vec2(850.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run();
        let target = if grid { 2 } else { 1 };
        harness
            .get_all_by_label("Copy code block")
            .nth(target)
            .expect("target button")
            .click();
        harness.run();
        assert_eq!(
            harness.state_mut().clipboard_out.take().as_deref(),
            Some(if grid { "grid code" } else { "second" })
        );
    }
}

#[test]
fn markdown_code_copy_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let source = b"```rust\nfn main() {\n    println!(\"Copy just this code\");\n}\n```";
        let (s, pane) = content_fixture("copy.md", source, false);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(550.0, 300.0))
            .renderer(renderer)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run();
        harness.snapshot(format!("markdown_code_copy_idle_{theme}"));
        let pos = harness.get_by_label("Copy code block").rect().center();
        harness
            .input_mut()
            .events
            .push(egui::Event::PointerMoved(pos));
        harness.run();
        harness.snapshot(format!("markdown_code_copy_hover_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn markdown_tables_have_aligned_rows_and_natural_text() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, width, scale) in [
            ("", 720.0, 1.0),
            ("_narrow", 360.0, 1.0),
            ("_zoomed", 720.0, 1.44),
        ] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (mut s, pane) = content_fixture(
                "table.md",
                include_bytes!("fixtures/markdown-table.md"),
                false,
            );
            s.slot_fixture(pane).scale(scale);
            let mut harness = Harness::builder()
                .with_size(egui::vec2(width, 900.0))
                .renderer(renderer)
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, s, pane, &tokens);
                    },
                    s,
                );
            harness.run_steps(4);
            let mut previous_bottom = None;
            for (left, right) in [
                ("Symptom", "Cause / fix"),
                (
                    "Dashboard still says \"isn't eligible\"",
                    "Wrong source selected in the dashboard header, or the dashboard's time range predates the first scrape. Widen to 24h.",
                ),
                (
                    "node_* absent from Extract metrics",
                    "Vector isn't scraping: ss -tnp '( dport = :9100 )', then journalctl -u vector and grep -i prometheus.",
                ),
                (
                    "connection refused in Vector logs",
                    "node_exporter not running: systemctl status prometheus-node-exporter.",
                ),
            ] {
                let a = harness.get_by_label(left).rect();
                let b = harness.get_by_label(right).rect();
                assert!(
                    (a.top() - b.top()).abs() < 1.0,
                    "{left}: table cells must share a top edge"
                );
                assert!(a.right() < b.left(), "columns must not overlap");
                if let Some(bottom) = previous_bottom {
                    assert!(
                        a.top() > bottom,
                        "next row must clear the tallest previous cell"
                    );
                }
                previous_bottom = Some(a.bottom().max(b.bottom()));
            }
            harness.snapshot(format!("markdown_table{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn content_zoom_shortcuts_scale_each_renderer_without_changing_ui() {
    fn largest_font(shape: &egui::Shape) -> f32 {
        match shape {
            egui::Shape::Text(text) => text
                .galley
                .job
                .sections
                .iter()
                .map(|s| s.format.font_id.size)
                .fold(0.0, f32::max),
            egui::Shape::Vec(shapes) => shapes.iter().map(largest_font).fold(0.0, f32::max),
            _ => 0.0,
        }
    }
    fn largest_image(shape: &egui::Shape) -> f32 {
        match shape {
            egui::Shape::Rect(rect) if rect.brush.is_some() => rect.rect.width(),
            egui::Shape::Mesh(mesh) if mesh.texture_id != egui::TextureId::Managed(0) => {
                mesh.calc_bounds().width()
            }
            egui::Shape::Vec(shapes) => shapes.iter().map(largest_image).fold(0.0, f32::max),
            _ => 0.0,
        }
    }
    for (name, bytes) in [
        ("all.txt", b"first\nsecond".as_slice()),
        ("all.md", b"# Heading\n\nParagraph".as_slice()),
        ("all.json", b"{\"a\":1}".as_slice()),
        ("all.bin", b"\0\x01\x02\x03".as_slice()),
        ("all.log", b"2026-01-01 INFO first\n".as_slice()),
        ("all.meta", b"metadata fixture".as_slice()),
        ("all.video", b"video fixture".as_slice()),
        (
            "all.png",
            include_bytes!("../../brand/assets/icon-256.png").as_slice(),
        ),
    ] {
        let (mut s, pane) = content_fixture(name, bytes, false);
        s.layout.focus_pane(pane).expect("focus");
        if matches!(name, "all.meta" | "all.video") {
            let video = (name == "all.video").then(|| fm_content::VideoInfo {
                path: "/nonexistent-content-test.mp4".into(),
                range: None,
                width: 640,
                height: 360,
                fps: 24.0,
                duration: 42.0,
                audio: None,
                audio_delay: 0.0,
                tracks: Default::default(),
            });
            s.slot_fixture(pane)
                .body(fm_engine::content_cmds::Body::Static(Arc::new(
                    fm_content::Content::Meta(fm_content::MetaDoc {
                        rows: vec![("Name".into(), name.into())],
                        hint: None,
                        poster: None,
                        video,
                        audio: None,
                    }),
                )));
            // Initialise state before the UI supplies a decode width; no decoder is spawned.
            s.poll();
            if name == "all.video" {
                let video = s.slot_fixture(pane).video().expect("video state");
                video.playing = false;
                video.frame = Some(Arc::new(fm_content::player::Frame::new(
                    32,
                    18,
                    vec![128; 32 * 18 * 4],
                    1,
                )));
            }
        }
        let ctx = egui::Context::default();
        let global_zoom = s.prefs.zoom;
        let frame = |s: &mut Session, key: Option<egui::Key>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(650.0, 440.0),
                    )),
                    events: key
                        .map(|key| egui::Event::Key {
                            key,
                            physical_key: None,
                            pressed: true,
                            repeat: false,
                            modifiers: egui::Modifiers::COMMAND,
                        })
                        .into_iter()
                        .collect(),
                    ..Default::default()
                },
                |ui| {
                    let before = ui.style().text_styles.clone();
                    fm_ui::content::show(ui, s, pane, &Tokens::light());
                    assert_eq!(
                        before,
                        ui.style().text_styles,
                        "zoom must not leak into other widgets"
                    );
                    fm_ui::preferences::show(ui.ctx(), s, &Tokens::light());
                },
            );
            let font = out
                .shapes
                .iter()
                .map(|shape| largest_font(&shape.shape))
                .fold(0.0, f32::max);
            let image = out
                .shapes
                .iter()
                .map(|shape| largest_image(&shape.shape))
                .fold(0.0, f32::max);
            out.textures_delta.clear();
            (font, image)
        };
        frame(&mut s, None);
        let before = frame(&mut s, None);
        let after = frame(&mut s, Some(egui::Key::Equals));
        if name != "all.video" {
            assert!(
                after.0 > before.0 * 1.1,
                "{name}: rendered body fonts must grow ({before:?} -> {after:?})"
            );
        }
        if matches!(name, "all.png" | "all.video") {
            assert!(
                after.1 > before.1 * 1.1,
                "{name}: actual image dimensions must grow ({before:?} -> {after:?})"
            );
        }
        assert_eq!(
            s.content_slot(pane).expect("slot").pane().scale,
            1.2,
            "{name}"
        );
        assert_eq!(s.prefs.zoom, global_zoom);
        assert_eq!(ctx.zoom_factor(), 1.0);
        s.preferences_open = true;
        frame(&mut s, None);
        frame(&mut s, Some(egui::Key::Equals));
        assert_eq!(
            s.content_slot(pane).expect("slot").pane().scale,
            1.2,
            "Preferences owns keyboard"
        );
        s.preferences_open = false;
        frame(&mut s, None);
        frame(&mut s, Some(egui::Key::Minus));
        assert!((s.content_slot(pane).expect("slot").pane().scale - 1.0).abs() < 0.001);
        frame(&mut s, Some(egui::Key::Equals));
        frame(&mut s, Some(egui::Key::Num0));
        assert_eq!(s.content_slot(pane).expect("slot").pane().scale, 1.0);
        assert!(s.notice.is_none(), "{name}: {:?}", s.notice);
    }
}

fn multi_content_fixture(files: &[(&str, &[u8])]) -> (Session, u64) {
    let fs = MemFs::new();
    fs.mkdirs_str("/logs").expect("mkdir");
    for (name, data) in files {
        fs.put_str(&format!("/logs/{name}"), data).expect("put");
    }
    let mut session = with_fixed_places(Session::new().expect("session"));
    session.backends.register(Arc::new(fs));
    let uri = VfsUri::parse("/logs").expect("uri");
    let state = session.layout.state_mut(1).expect("pane");
    state.location = uri.clone();
    state.listing.on_current = false;
    state.listing.on_parent = false;
    for (index, (name, _)) in files.iter().enumerate() {
        state.listing.toggle(name, index);
    }
    session.submit_read(uri.clone()).expect("read");
    wait_ready(&mut session, &uri);
    session
        .dispatch("view.content.toggle", &serde_json::json!({}))
        .expect("content");
    let pane = *session.layout.panes().last().expect("pane");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        session.poll();
        if session.content_slot(pane).is_some_and(|s| {
            matches!(
                s.body(),
                fm_engine::content_cmds::Body::Log(_) | fm_engine::content_cmds::Body::Grid(_)
            )
        }) {
            return (session, pane);
        }
        assert!(Instant::now() < deadline, "combined preview never settled");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn selected_logs_dark_light_and_copy_excludes_filename_gutter() {
    use egui_kittest::kittest::Queryable;

    let _gpu = lock_gpu();
    let first = "2024-05-01 11:00:00 ERROR first";
    let last = "2024-05-01 10:00:00 ERROR last";
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (session, pane) = multi_content_fixture(&[
            ("a.log", format!("{first}\n#0 stack\n").as_bytes()),
            ("b.log", format!("{last}\n").as_bytes()),
        ]);
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(1050.0, 420.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    session.poll();
                    fm_ui::content::show(ui, session, pane, &tokens);
                },
                session,
            );
        harness.get_by_label("Expand").click();
        harness.run();
        harness.snapshot(format!("selected_logs_concatenated_{theme}"));
        let start = harness.get_by_label(first).rect().left_center() + egui::vec2(0.5, 0.0);
        let end = harness.get_by_label(last).rect().right_center() - egui::vec2(0.5, 0.0);
        harness.hover_at(start);
        harness.run();
        harness.drag_at(start);
        harness.run();
        harness.hover_at(end);
        harness.run();
        harness.drop_at(end);
        harness.run();
        harness.input_mut().events.push(egui::Event::Copy);
        harness.step();
        let copied = harness
            .output()
            .platform_output
            .commands
            .iter()
            .find_map(|command| match command {
                egui::OutputCommand::CopyText(text) => Some(text.as_str()),
                _ => None,
            })
            .expect("copied text");
        assert_eq!(copied, format!("{first}\n#0 stack\n{last}"));
        assert!(!copied.contains("a.log") && !copied.contains("b.log"));
        harness
            .state_mut()
            .dispatch(
                "content.log.order",
                &serde_json::json!({
                    "mode": "chronological", "pane": pane
                }),
            )
            .expect("order");
        let deadline = Instant::now() + Duration::from_secs(5);
        while harness
            .state()
            .content_slot(pane)
            .and_then(|s| s.log())
            .is_none_or(|v| v.filtered.is_none())
        {
            harness.run();
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        harness.run();
        harness.snapshot(format!("selected_logs_chronological_{theme}"));
        assert!(harness.get_by_label(last).rect().top() < harness.get_by_label(first).rect().top());
        results.extend_harness(&mut harness);
    }
}

#[test]
fn selected_images_and_mixed_cards_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for mixed in [false, true] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let icon = include_bytes!("../../brand/assets/icon-256.png").as_slice();
            let (mut session, pane) = multi_content_fixture(&[
                ("a.png", icon),
                (
                    if mixed { "b.txt" } else { "b.png" },
                    if mixed {
                        b"Some text\nAnother line\n"
                    } else {
                        icon
                    },
                ),
            ]);
            assert!(matches!(
                session.content_slot(pane).expect("slot").body(),
                fm_engine::content_cmds::Body::Grid(items) if matches!(&*items[0].1, fm_content::Content::Image(_))
            ));
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .with_size(egui::vec2(750.0, 450.0))
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, &mut session, pane, &tokens);
                });
            harness.snapshot(format!(
                "selected_{}_{theme}",
                if mixed { "mixed" } else { "images" }
            ));
            results.extend_harness(&mut harness);
        }
    }
}

/// Text, image and error renderers in both palettes (capability `preview-pane`).
#[test]
fn content_cards_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let cases: [(&str, &str, &[u8], bool); 3] = [
        (
            "text",
            "main.rs",
            b"fn main() {\n    println!(\"hello, preview\");\n}\n",
            false,
        ),
        ("image", "pic.png", TINY_PNG, false),
        ("error", "gone.txt", b"gone", true),
    ];
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, name, bytes, vanish) in cases {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (mut session, pane) = content_fixture(name, bytes, vanish);
            // egui's ComboBox exposes its value but no accessible *name*, so the
            // generic accessibility check cannot pass for any preview toolbar.
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, &mut session, pane, &tokens);
                });
            harness.set_size(egui::vec2(560.0, 400.0));
            harness.run();
            harness.snapshot(format!("content_{case}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// PDF: rendered pages with the PDF toolbar, the password card of an encrypted file, and
/// Fill & Sign over a form. Page text uses the fonts bundled with the renderer, so the
/// snapshots do not depend on the machine's fonts.
#[test]
fn pdf_content_pages_password_and_fill_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    // (case, file, commands dispatched once the PDF is shown: id and fit/colour mode)
    type Commands = &'static [(&'static str, &'static str)];
    let cases: [(&str, Vec<u8>, Commands); 4] = [
        ("pdf_pages", fm_pdf::fixtures::text_pages(3), &[]),
        (
            "pdf_dark_outline",
            fm_pdf::fixtures::text_pages(3),
            &[
                ("content.pdf.colors", "dark"),
                ("content.pdf.outline.toggle", ""),
            ],
        ),
        ("pdf_locked", fm_pdf::fixtures::encrypted("pw"), &[]),
        (
            "pdf_fill",
            fm_pdf::fixtures::form(),
            &[("pdf.form.edit", "")],
        ),
    ];
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, bytes, commands) in &cases {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (session, pane) = content_fixture("doc.pdf", bytes, false);
            let mut h = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .with_size(egui::vec2(720.0, 560.0))
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, session, pane, &tokens);
                    },
                    session,
                );
            h.run_steps(3);
            for (id, mode) in commands.iter() {
                let params = if mode.is_empty() {
                    serde_json::json!({"pane": pane})
                } else {
                    serde_json::json!({"pane": pane, "mode": mode})
                };
                h.state_mut().dispatch(id, &params).expect(id);
            }
            let deadline = Instant::now() + Duration::from_secs(20);
            let mut quiet = 0;
            while quiet < 5 {
                h.state_mut().poll();
                h.step();
                std::thread::sleep(Duration::from_millis(10));
                let s = h.state();
                let opening = s
                    .pdf_view(pane)
                    .and_then(|v| v.fill.as_ref())
                    .is_some_and(|f| f.state == fm_engine::pdf_form_cmds::FillState::Opening);
                quiet = if s.pdf.is_busy() || opening {
                    0
                } else {
                    quiet + 1
                };
                assert!(Instant::now() < deadline, "PDF preview never settled");
            }
            h.run_steps(3);
            h.snapshot(format!("content_{case}_{theme}"));
            results.extend_harness(&mut h);
        }
    }
}

/// A PDF without form fields has Fill & Sign in the preview bar, not on the pages.
#[test]
fn pdf_fill_and_sign_in_bar_on_plain_pdf() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let (session, pane) = content_fixture("doc.pdf", &fm_pdf::fixtures::text_pages(2), false);
    let tokens = Tokens::light();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .with_size(egui::vec2(720.0, 560.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(egui::Theme::Light);
                fm_ui::content::show(ui, session, pane, &tokens);
            },
            session,
        );
    let deadline = Instant::now() + Duration::from_secs(20);
    while h.query_by_label("Fill & Sign").is_none() {
        h.state_mut().poll();
        h.step();
        assert!(Instant::now() < deadline, "bar button never shown");
        std::thread::sleep(Duration::from_millis(10));
    }
    let button = h.get_by_label("Fill & Sign").rect();
    assert!(
        button.max.y < 40.0 && button.height() < 40.0,
        "plain PDFs get Fill & Sign in the bar, not on the pages: {button:?}"
    );
    h.get_by_label("Fill & Sign").click();
    h.run_steps(1);
    assert!(
        h.state().pdf_view(pane).is_some_and(|v| v.fill.is_some()),
        "the bar button starts Fill & Sign"
    );
}

/// A broken signature shows a square on the pages, left of the Fill & Sign button of a
/// form; it opens the Signatures panel and then steps aside.
#[test]
fn pdf_broken_signature_shows_alert_square() {
    signature_square("Signature broken", true, "content_pdf_sig_broken_light");
}

/// An intact signature shows the same kind of square, in the valid colour.
#[test]
fn pdf_intact_signature_shows_square() {
    signature_square("Signature intact", false, "content_pdf_sig_intact_light");
}

fn signature_square(label: &str, tamper: bool, snapshot: &str) {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let p12 = fm_pdf::fixtures::certs::p12(&fm_pdf::fixtures::certs::P12Spec::default());
    let signer =
        fm_pdf::cert::load_pkcs12(&p12, &fm_pdf::Secret::new("test-pass"), SystemTime::now())
            .expect("signer");
    let mut bytes = fm_pdf::sign::sign(
        &fm_pdf::fixtures::form(),
        None,
        &signer,
        &fm_pdf::sign::Request::default(),
    )
    .expect("sign");
    if tamper {
        // Change a byte of page content inside the signed range.
        let at = fm_pdf::doc::find(&bytes, b"Application form").expect("text");
        *bytes.get_mut(at).expect("text byte") = b'X';
    }
    let (session, pane) = content_fixture("signed.pdf", &bytes, false);
    let tokens = Tokens::light();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .with_size(egui::vec2(720.0, 560.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(egui::Theme::Light);
                fm_ui::content::show(ui, session, pane, &tokens);
            },
            session,
        );
    let deadline = Instant::now() + Duration::from_secs(20);
    while h.query_by_label(label).is_none() {
        h.state_mut().poll();
        h.step();
        assert!(Instant::now() < deadline, "alert never shown");
        std::thread::sleep(Duration::from_millis(10));
    }
    let mut quiet = 0;
    while quiet < 5 {
        h.state_mut().poll();
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        quiet = if h.state().pdf.is_busy() {
            0
        } else {
            quiet + 1
        };
        assert!(Instant::now() < deadline, "PDF preview never settled");
    }
    h.run_steps(2);
    let alert = h.get_by_label(label).rect();
    let fill = h.get_by_label("Fill & Sign").rect();
    assert!(
        alert.max.x <= fill.min.x && alert.max.y > 40.0,
        "alert on the pages, left of Fill & Sign: {alert:?} {fill:?}"
    );
    h.snapshot(snapshot);
    h.get_by_label(label).click();
    h.run_steps(2);
    assert!(
        h.state().pdf_view(pane).is_some_and(|v| v.signatures_open),
        "the alert opens the Signatures panel"
    );
    assert!(
        h.query_by_label(label).is_none(),
        "the alert steps aside while the panel shows the details"
    );
    if tamper {
        assert!(
            h.query_by_label("Document content does not match the signature.")
                .is_some(),
            "a broken signature says why"
        );
        assert!(
            h.query_by_label("Signed by: Test Signer").is_some(),
            "a broken signature still shows its signer"
        );
    }
}

/// A form with scripts says in one short line to use a PDF application.
#[test]
fn pdf_scripted_form_advises_a_full_pdf_application() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let (session, pane) = content_fixture("form.pdf", &fm_pdf::fixtures::scripted_form(), false);
    let tokens = Tokens::light();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .with_size(egui::vec2(720.0, 560.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(egui::Theme::Light);
                fm_ui::content::show(ui, session, pane, &tokens);
            },
            session,
        );
    h.run_steps(3);
    h.state_mut()
        .dispatch("pdf.form.edit", &serde_json::json!({ "pane": pane }))
        .expect("edit");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        h.state_mut().poll();
        h.step();
        let ready = h
            .state()
            .pdf_view(pane)
            .and_then(|v| v.fill.as_ref())
            .is_some_and(|f| f.state == fm_engine::pdf_form_cmds::FillState::Ready);
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "Fill & Sign never opened");
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run_steps(2);
    assert!(
        h.state()
            .pdf_view(pane)
            .and_then(|v| v.fill.as_ref())
            .is_some_and(|f| f.scripts),
        "the fixture's script is detected"
    );
    h.get_by_label_contains("Use a PDF app for this form");
}

/// The large Fill & Sign button on the pages starts filling, then heads the action tiles.
#[test]
fn pdf_fill_and_sign_button_starts_filling() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut results = SnapshotResults::new();
    let (session, pane) = content_fixture("form.pdf", &fm_pdf::fixtures::form(), false);
    let tokens = Tokens::light();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .with_size(egui::vec2(720.0, 560.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(egui::Theme::Light);
                fm_ui::content::show(ui, session, pane, &tokens);
            },
            session,
        );
    h.run_steps(3);
    h.get_by_label("Fill & Sign").click();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        h.state_mut().poll();
        h.step();
        let ready = h
            .state()
            .pdf_view(pane)
            .and_then(|v| v.fill.as_ref())
            .is_some_and(|f| f.editing && f.state == fm_engine::pdf_form_cmds::FillState::Ready);
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "Fill & Sign never opened");
        std::thread::sleep(Duration::from_millis(10));
    }
    h.run_steps(2);
    // The button now heads the action tiles; it folds them away and back.
    for tile in ["Signature", "Save copy", "Save as…", "Replace", "Close"] {
        h.get_by_label(tile);
    }
    assert!(
        h.query_by_label("Place").is_none(),
        "Place needs a signature first"
    );
    h.get_by_label("Fill & Sign").click();
    h.run_steps(2);
    assert!(h.query_by_label("Save copy").is_none(), "tiles folded");
    h.get_by_label("Fill & Sign").click();
    h.run_steps(2);
    h.get_by_label("Save copy");
    // Replace asks in the strip under the toolbar before anything is written.
    h.state_mut()
        .dispatch(
            "pdf.form.set",
            &serde_json::json!({"field": "name", "value": "Jane", "pane": pane}),
        )
        .expect("set");
    // Wait for the filled preview to be built and drawn.
    let mut quiet = 0;
    for _ in 0..2000 {
        h.state_mut().poll();
        h.step();
        let built = h
            .state()
            .pdf_view(pane)
            .and_then(|v| v.fill.as_ref())
            .is_some_and(|f| f.built.is_some());
        quiet = if built && !h.state().pdf.is_busy() {
            quiet + 1
        } else {
            0
        };
        if quiet >= 5 {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(quiet >= 5, "the filled preview never settled");
    h.run_steps(3);
    // Changed: the save tiles light up in their colours.
    h.snapshot("content_pdf_fill_changed_light");
    h.get_by_label("Replace").click();
    h.run_steps(2);
    h.get_by_label_contains("Replace the original file");
    results.extend_harness(&mut h);
}

/// SVG: the drawing over the checkerboard, its source after Preview is turned off, and the
/// error line above the source for a broken file. No text in the drawing: snapshots must not
/// depend on the fonts installed on the machine running them.
#[test]
fn svg_content_picture_source_and_error_dark_light() {
    use egui_kittest::kittest::Queryable;
    const DRAWING: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="40" viewBox="0 0 64 40"><rect x="2" y="2" width="36" height="36" rx="6" fill="none" stroke="#000" stroke-width="3"/><circle cx="46" cy="20" r="14" fill="#2a7de1" fill-opacity="0.8"/></svg>"##;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (case, bytes) in [("svg", DRAWING), ("svg_error", &b"<svg><g>"[..])] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (session, pane) = content_fixture("drawing.svg", bytes, false);
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .with_size(egui::vec2(820.0, 420.0))
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, session, pane, &tokens);
                    },
                    session,
                );
            harness.run();
            harness.snapshot(format!("content_{case}_{theme}"));
            if case == "svg" {
                harness.get_by_label("SVG background").click();
                harness.run();
                harness.get_by_label("50% grey").click();
                harness.run();
                assert_eq!(
                    harness.state().prefs.svg_background,
                    fm_engine::prefs::SvgBackground::Grey
                );
                harness.snapshot(format!("content_svg_grey_{theme}"));
                harness.get_by_label("SVG background").click();
                harness.run();
                harness.get_by_label("Checkered").click();
                harness.run();
                harness.get_by_label("Fit");
                harness.get_by_label("Source").click();
                harness.run();
                assert!(
                    harness
                        .state()
                        .content_slot(pane)
                        .expect("slot")
                        .file()
                        .source
                );
                assert!(harness.query_by_label("Fit").is_none(), "no zoom on source");
                harness.get_by_label("Pretty").click();
                harness.run();
                assert!(
                    harness
                        .state()
                        .content_slot(pane)
                        .expect("slot")
                        .file()
                        .pretty
                );
                harness.snapshot(format!("content_svg_source_{theme}"));
                harness.get_by_label("Source").click();
                harness.run();
                let slot = harness.state().content_slot(pane).expect("slot");
                assert!(
                    !slot.file().source && !slot.file().pretty,
                    "back to the drawing"
                );
                // Narrow: the picker lives in the View options menu and still works there.
                harness.set_size(egui::vec2(320.0, 300.0));
                harness.run();
                harness.get_by_label("View options").click();
                harness.run();
                harness.get_by_label("SVG background").click();
                harness.run();
                harness.get_by_label("Black").click();
                harness.run();
                assert_eq!(
                    harness.state().prefs.svg_background,
                    fm_engine::prefs::SvgBackground::Black
                );
            } else {
                harness.get_by_label_contains("Cannot draw this SVG");
            }
            results.extend_harness(&mut harness);
        }
    }
}

/// The first pane on `path` in Thumbnails view.
fn in_thumbnails(session: &mut Session, path: &str) -> fm_layout::PaneId {
    let pane = session.layout.focused();
    let dir = VfsUri::parse(path).expect("uri");
    session
        .layout
        .state_mut(pane)
        .expect("pane")
        .navigate(dir.clone());
    session.submit_read(dir.clone()).expect("submit");
    wait_ready(session, &dir);
    session
        .dispatch("view.mode.thumbnails", &serde_json::json!({"pane": pane}))
        .expect("thumbnails");
    pane
}

/// Draw until every one of `entries` has its small picture.
fn pictures_ready(h: &mut Harness<'_, Session>, entries: &[fm_vfs::Entry]) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let small = fm_content::thumbs::EDGES[0];
    while !entries.iter().all(|e| {
        matches!(
            h.state().thumbs.get(e, small),
            fm_engine::thumbs::ThumbState::Ready(_)
        )
    }) {
        h.state_mut().poll();
        h.step();
        std::thread::sleep(Duration::from_millis(5));
        assert!(Instant::now() < deadline, "thumbnails never arrived");
    }
}

/// A landscape in one colour, so tiles differ.
fn photo(hue: usize) -> Vec<u8> {
    format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="120" height="80"><path d="M0 0h120v80H0z" fill="hsl({hue},60%,70%)"/><path d="M0 80L40 30 70 60 90 40 120 80z" fill="hsl({hue},45%,35%)"/></svg>"##
    )
    .into_bytes()
}

/// Thumbnails view of a Files pane: with subfolders under headings and as one run, in a
/// wide and a narrow pane, and on a server.
#[test]
fn gallery_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (width, size) in [(900.0, "wide"), (300.0, "narrow")] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mem = MemFs::new();
            let files = [
                "Holiday/cover.svg",
                "Holiday/France/Paris/IMG_1.svg",
                "Holiday/France/Paris/IMG_2.svg",
                "Holiday/France/Provence/IMG_1.svg",
                "Holiday/Italy/IMG_7.svg",
            ];
            let mut entries = Vec::new();
            for (i, name) in files.iter().enumerate() {
                let uri = VfsUri::parse(&format!("/home/alice/{name}")).expect("uri");
                mem.put_file(&uri, &photo(i * 60)).expect("put");
                entries.push(mem.stat(&uri).expect("stat"));
            }
            mem.put_str("/home/alice/Holiday/Italy/notes.txt", b"x")
                .expect("put");
            let mut session = with_fixed_places(Session::new().expect("session"));
            session.backends.register(Arc::new(mem));
            let pane = in_thumbnails(&mut session, "/home/alice/Holiday");
            session
                .dispatch("content.thumbs.recursive", &serde_json::json!({"on": true}))
                .expect("subfolders");
            let deadline = Instant::now() + Duration::from_secs(10);
            while session.gallery_scanning(pane)
                || session.gallery_view(pane).is_none_or(|v| v.files < 6)
            {
                session.poll();
                assert!(Instant::now() < deadline, "search never ended");
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut h = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .with_size(egui::vec2(width, 700.0))
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        let _ = listing::show(ui, session, pane, &tokens, true);
                    },
                    session,
                );
            h.run_steps(3);
            // Whatever the width, the choice to include subfolders is on screen.
            let option = h.get_by_label("Include subfolders").rect();
            assert!(option.left() >= 0.0 && option.right() <= width, "{option}");
            h.get_by_label("Choose view mode");
            if size == "wide" {
                pictures_ready(&mut h, &entries);
                let picked = VfsUri::parse("/home/alice/Holiday/France/Paris/IMG_2.svg");
                h.state_mut()
                    .gallery_select_uri(pane, &picked.expect("uri"));
            }
            h.run_steps(4);
            h.snapshot(format!("gallery_grouped_{size}_{theme}"));
            h.state_mut()
                .dispatch("content.thumbs.group", &serde_json::json!({"on": false}))
                .expect("one run");
            h.run_steps(4);
            assert!(h.query_by_label("This folder, 1 file").is_none());
            h.snapshot(format!("gallery_flat_{size}_{theme}"));
            results.extend_harness(&mut h);
        }
    }
}

/// Folder thumbnails draw SVG and SVGZ files over the chosen SVG background.
#[test]
fn svg_thumbnails_dark_light() {
    use egui_kittest::kittest::{NodeT, Queryable};
    const OUTLINE: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><path d="M4 4h16v16H4z" fill="none" stroke="#000" stroke-width="2"/></svg>"##;
    const DOT: &[u8] = br##"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"><circle cx="12" cy="12" r="9" fill="#e8710a"/></svg>"##;
    let gz = |data: &[u8]| {
        use std::io::Write;
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        enc.write_all(data).expect("gzip");
        enc.finish().expect("gzip")
    };
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/icons").expect("mkdirs");
        mem.put_str("/home/alice/icons/outline.svg", OUTLINE)
            .expect("put");
        mem.put_str("/home/alice/icons/dot.svgz", &gz(DOT))
            .expect("put");
        let entries: Vec<_> = ["dot.svgz", "outline.svg"]
            .iter()
            .map(|n| {
                mem.stat(&VfsUri::parse(&format!("/home/alice/icons/{n}")).expect("uri"))
                    .expect("stat")
            })
            .collect();
        let mem = Arc::new(mem);
        let mut session = with_fixed_places(Session::new().expect("session"));
        session.backends.register(mem);
        let pane = in_thumbnails(&mut session, "/home/alice/icons");
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(900.0, 650.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    let focused = session.layout.focused() == pane;
                    let _ = listing::show(ui, session, pane, &tokens, focused);
                    fm_ui::preferences::show(ui.ctx(), session, &tokens);
                },
                session,
            );
        pictures_ready(&mut h, &entries);
        h.run_steps(4);
        assert!(h.query_by_label("…").is_none(), "no placeholders left");
        h.snapshot(format!("svg_thumbnails_{theme}"));
        h.state_mut()
            .dispatch(
                "content.svg.background",
                &serde_json::json!({"value": "white"}),
            )
            .expect("white");
        h.run_steps(4);
        h.snapshot(format!("svg_thumbnails_white_{theme}"));

        // Arrow keys reach the grid while nothing else is open...
        let picked = move |s: &Session| fm_engine::file_cmds::selection_uris(s, pane);
        h.key_press(egui::Key::ArrowRight);
        h.run_steps(3);
        let before = picked(h.state());
        assert!(!before.is_empty(), "the grid takes arrow keys on its own");
        // ...but not while Preferences is open: there they move the File types selection.
        h.state_mut()
            .dispatch("app.preferences", &serde_json::Value::Null)
            .expect("preferences");
        h.run_steps(3);
        h.get_by_label("Content").click();
        h.run_steps(3);
        h.get_by_label("Filename patterns for Logs").scroll_to_me();
        h.run_steps(3);
        h.get_by_label("*.log").click();
        h.run_steps(3);
        for _ in 0..2 {
            h.key_press(egui::Key::ArrowDown);
            h.run_steps(3);
        }
        assert_eq!(
            h.get_by_label("*.log.[0-9]*").accesskit_node().toggled(),
            Some(egui::accesskit::Toggled::True),
            "Down moved the pattern selection twice"
        );
        // Left goes to the types list, where Down picks the next type.
        h.key_press(egui::Key::ArrowLeft);
        h.run_steps(3);
        h.key_press(egui::Key::ArrowDown);
        h.run_steps(3);
        h.get_by_label("Filename patterns for Images");
        assert_eq!(picked(h.state()), before, "the grid ignored every key");
        results.extend_harness(&mut h);
    }
}

/// A file longer than the pane must fill it down to the bottom edge.
#[test]
fn content_long_text_fills_the_pane() {
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let tokens = Tokens::dark();
    let body: String = (1..=200).map(|i| format!("line {i}\n")).collect();
    let (mut session, pane) = content_fixture("long.txt", body.as_bytes(), false);
    let mut harness = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            fm_ui::content::show(ui, &mut session, pane, &tokens);
        });
    harness.set_size(egui::vec2(400.0, 300.0));
    harness.run();
    harness.snapshot("content_text_long_dark");
}

/// A line longer than 4 000 characters is shown whole as several rows: the gutter numbers
/// its first row and marks the others as continued.
#[test]
fn content_long_line_rows_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let long: String = "0123456789".repeat(900);
        let body = format!("first\n{long}\nlast\n");
        let (mut session, pane) = content_fixture("long-line.txt", body.as_bytes(), false);
        session.slot_fixture(pane).wrap(false);
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, &mut session, pane, &tokens);
            });
        harness.set_size(egui::vec2(420.0, 220.0));
        harness.run();
        assert_eq!(
            harness.query_all_by_label("continued").count(),
            2,
            "9 000 characters: one numbered row and two continuations"
        );
        harness.snapshot(format!("content_long_line_rows_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn content_page_keys_scroll_only_the_focused_body() {
    use egui_kittest::{Harness, kittest::Queryable};

    for (name, body, salt, at_tail) in [
        (
            "pages.txt",
            (0..400)
                .map(|i| format!("line {i} {}\n", "wide ".repeat(80)))
                .collect::<String>(),
            "pv-text",
            false,
        ),
        (
            "pages.log",
            (0..400)
                .map(|i| format!("2024-05-01 10:00:00 INFO line {i} {}\n", "wide ".repeat(80)))
                .collect::<String>(),
            "pv-log",
            true,
        ),
    ] {
        let (mut session, pane) = content_fixture(name, body.as_bytes(), false);
        session.layout.focus_pane(pane).expect("focus preview");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1000.0, 400.0))
            .with_max_steps(16)
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (session, offset, horizontal): &mut (Session, f32, f32)| {
                    fm_ui::content::show(ui, session, pane, &Tokens::dark());
                    // A file's text is drawn in the body's own child Ui (see
                    // `with_find_strip`); a log is drawn straight in the pane.
                    let id = if at_tail {
                        ui.make_persistent_id(egui::IdSalt::new((salt, pane)))
                    } else {
                        ui.make_persistent_id(egui::IdSalt::new("pv-body"))
                            .with(egui::IdSalt::new((salt, pane)))
                    };
                    let state = egui::scroll_area::State::load(ui.ctx(), id)
                        .expect("scroll state")
                        .clamped_offset();
                    *offset = state.y;
                    *horizontal = state.x;
                },
                (session, 0.0, 0.0),
            );
        let initial = harness.state().1;
        harness.key_press(if at_tail {
            egui::Key::PageUp
        } else {
            egui::Key::PageDown
        });
        harness.run();
        let paged = harness.state().1;
        assert!(
            (paged - initial).abs() > 200.0,
            "{name}: must move by a page"
        );
        assert!((paged - initial).abs() < 360.0, "{name}: keep some overlap");
        harness.key_press(if at_tail {
            egui::Key::PageDown
        } else {
            egui::Key::PageUp
        });
        harness.run();
        assert!(
            (harness.state().1 - initial).abs() < 1.0,
            "{name}: reverse paging"
        );
        let horizontal = harness.state().2;
        harness.key_press(egui::Key::ArrowRight);
        harness.run();
        assert!(
            harness.state().2 > horizontal + 5.0,
            "{name}: Right scrolls horizontally"
        );
        assert!(
            (harness.state().1 - initial).abs() < 1.0,
            "{name}: Right preserves vertical offset"
        );
        harness.key_press(egui::Key::ArrowLeft);
        harness.run();
        assert!(
            (harness.state().2 - horizontal).abs() < 1.0,
            "{name}: Left restores horizontal offset"
        );
        harness.key_press(if at_tail {
            egui::Key::ArrowUp
        } else {
            egui::Key::ArrowDown
        });
        harness.run();
        let moved = (harness.state().1 - initial).abs();
        assert!(
            moved > 5.0 && moved < 40.0,
            "{name}: arrow scrolls one line"
        );
        assert_eq!(
            harness.state().2,
            horizontal,
            "{name}: no sideways movement"
        );
        harness.key_press(if at_tail {
            egui::Key::ArrowDown
        } else {
            egui::Key::ArrowUp
        });
        harness.run();
        assert!(
            (harness.state().1 - initial).abs() < 1.0,
            "{name}: reverse arrow"
        );
        harness
            .state_mut()
            .0
            .layout
            .focus_pane(1)
            .expect("focus files");
        harness.key_press(if at_tail {
            egui::Key::PageUp
        } else {
            egui::Key::PageDown
        });
        harness.run();
        assert!(
            (harness.state().1 - initial).abs() < 1.0,
            "{name}: inactive preview"
        );
        if at_tail {
            harness
                .state_mut()
                .0
                .layout
                .focus_pane(pane)
                .expect("focus preview");
            harness.run();
            let filtered_row_offset = harness.state().1;
            harness
                .get_by_role(egui::accesskit::Role::TextInput)
                .click();
            harness.run();
            harness.key_press(egui::Key::PageUp);
            harness.run();
            harness.key_press(egui::Key::ArrowUp);
            harness.run();
            harness.key_press(egui::Key::Home);
            harness.run();
            harness.key_press(egui::Key::End);
            harness.run();
            harness.key_press(egui::Key::ArrowRight);
            harness.run();
            assert!(
                (harness.state().1 - filtered_row_offset).abs() < 1.0,
                "search keeps keyboard input"
            );
            harness.get_by_label("Time").click();
            harness.run();
            harness.key_press(egui::Key::PageUp);
            harness.run();
            harness.key_press(egui::Key::Home);
            harness.run();
            assert!(
                (harness.state().1 - filtered_row_offset).abs() < 1.0,
                "time picker keeps keyboard input"
            );
            harness.get_by_label("Cancel").click();
            harness.run();
            harness
                .state_mut()
                .0
                .dispatch(
                    "content.log.follow",
                    &serde_json::json!({
                        "pane": pane, "on": true
                    }),
                )
                .expect("enable live tail");
            harness.key_press(egui::Key::PageUp);
            harness.run();
            assert!(
                harness.state().1 < filtered_row_offset - 200.0,
                "page up leaves the tail"
            );
            assert!(
                !harness
                    .state()
                    .0
                    .content_slot(pane)
                    .expect("slot")
                    .log()
                    .expect("log")
                    .follow
            );
        } else {
            harness
                .state_mut()
                .0
                .layout
                .focus_pane(pane)
                .expect("focus preview");
            for _ in 0..40 {
                harness.key_press(egui::Key::PageDown);
                harness.run();
            }
            let bottom = harness.state().1;
            assert!(bottom > 5000.0, "page down reaches the end");
            harness.key_press(egui::Key::Home);
            harness.run();
            assert_eq!(harness.state().1, 0.0, "Home jumps to top");
            // Row heights are estimated until shown, so the end can move a little once reached.
            harness.key_press(egui::Key::End);
            harness.run();
            harness.key_press(egui::Key::End);
            harness.run();
            assert!(
                (harness.state().1 - bottom).abs() < 1.0,
                "End jumps to bottom: {} vs {bottom}",
                harness.state().1
            );
            harness.key_press(egui::Key::PageDown);
            harness.run();
            assert_eq!(harness.state().1, bottom, "offset clamps at the end");
            for _ in 0..40 {
                harness.key_press(egui::Key::PageUp);
                harness.run();
            }
            assert_eq!(harness.state().1, 0.0, "offset clamps at the beginning");
        }
        harness.key_press(egui::Key::End);
        harness.run();
        let bottom = harness.state().1;
        assert!(bottom > 5000.0, "{name}: End reaches bottom");
        harness.key_press(egui::Key::Home);
        harness.run();
        assert_eq!(harness.state().1, 0.0, "{name}: Home reaches top");
        harness.key_press(egui::Key::End);
        harness.run();
        assert!(
            (harness.state().1 - bottom).abs() < 1.0,
            "{name}: End returns exactly"
        );
    }
}

#[test]
fn selected_contents_offer_reload_only_after_source_changes() {
    use egui_kittest::kittest::Queryable;

    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for grid in [false, true] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let second = if grid {
                ("b.png", TINY_PNG)
            } else {
                ("b.log", b"2024-05-01 10:00:00 INFO second\n".as_slice())
            };
            let (mut session, pane) = multi_content_fixture(&[
                ("a.log", b"2024-05-01 11:00:00 ERROR original\n"),
                second,
            ]);
            assert!(
                !session
                    .content_slot(pane)
                    .expect("slot")
                    .updates_available()
            );
            let fs = MemFs::new();
            fs.mkdirs_str("/logs").expect("mkdir");
            fs.put_str(
                "/logs/a.log",
                b"2024-05-01 11:00:00 ERROR changed-content\n",
            )
            .expect("changed source");
            fs.put_str(&format!("/logs/{}", second.0), second.1)
                .expect("other source");
            session.backends.register(Arc::new(fs));
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_size(egui::vec2(1000.0, 420.0))
                .with_accessibility_check(false)
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        session.poll();
                        fm_ui::content::show(ui, session, pane, &tokens);
                    },
                    session,
                );
            assert!(harness.query_by_label("Reload").is_none());
            if !grid {
                harness.get_by_label("Refresh");
                assert!(harness.query_by_label("Live tail").is_none());
            }
            harness
                .state_mut()
                .refresh_read(VfsUri::parse("/logs").expect("uri"))
                .expect("refresh");
            let deadline = Instant::now() + Duration::from_secs(5);
            while !harness
                .state()
                .content_slot(pane)
                .expect("slot")
                .updates_available()
            {
                harness.run();
                assert!(Instant::now() < deadline, "change notification");
                std::thread::sleep(Duration::from_millis(5));
            }
            harness.run();
            harness.get_by_label("2024-05-01 11:00:00 ERROR original");
            harness.snapshot(format!("content_reload_{grid}_{theme}"));
            harness
                .get_by_label(if grid { "Reload" } else { "Refresh" })
                .click();
            harness.run();
            while harness
                .query_by_label("2024-05-01 11:00:00 ERROR changed-content")
                .is_none()
            {
                harness.run();
                assert!(Instant::now() < deadline, "reloaded content");
                std::thread::sleep(Duration::from_millis(5));
            }
            assert!(harness.query_by_label("Reload").is_none());
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn selected_logs_refresh_without_notification_preserves_options() {
    use egui_kittest::kittest::Queryable;
    use serde_json::json;

    let (mut session, pane) = multi_content_fixture(&[
        ("a.log", b"2024-05-01 11:00:00 ERROR original a\n"),
        ("b.log", b"2024-05-01 10:00:00 ERROR original b\n"),
    ]);
    for (id, params) in [
        (
            "content.log.search",
            json!({"query": "ERROR", "regex": true}),
        ),
        (
            "content.log.time_range",
            json!({"from": "2024-05-01 09:00", "to": ""}),
        ),
        ("content.log.level", json!({"level": "error"})),
        ("content.log.order", json!({"mode": "chronological"})),
        ("content.log.fold", json!({"mode": "expand"})),
    ] {
        session.dispatch(id, &params).expect("option");
    }
    let deadline = Instant::now() + Duration::from_secs(5);
    while session
        .content_slot(pane)
        .and_then(|s| s.log())
        .is_none_or(|v| v.is_busy())
    {
        session.poll();
        assert!(Instant::now() < deadline, "filter settled");
        std::thread::sleep(Duration::from_millis(5));
    }
    let filter = session
        .content_slot(pane)
        .expect("slot")
        .log()
        .expect("log")
        .filter
        .clone();
    let fs = MemFs::new();
    fs.mkdirs_str("/logs").expect("mkdir");
    for (name, text) in [
        ("a.log", "2024-05-01 11:30:00 ERROR refreshed a\n"),
        ("b.log", "2024-05-01 11:15:00 ERROR refreshed b\n"),
    ] {
        fs.put_str(&format!("/logs/{name}"), text.as_bytes())
            .expect("changed source");
    }
    session.backends.register(Arc::new(fs));
    let mut h = Harness::builder()
        .with_size(egui::vec2(1050.0, 500.0))
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, session: &mut Session| {
                session.poll();
                fm_ui::content::show(ui, session, pane, &Tokens::dark());
            },
            session,
        );
    assert!(
        !h.state()
            .content_slot(pane)
            .expect("slot")
            .updates_available()
    );
    assert!(h.query_by_label("Live tail").is_none());
    h.get_by_label("Refresh").click();
    h.run();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        h.run();
        let view = h.state().content_slot(pane).expect("slot").log();
        if view.is_some_and(|v| {
            !v.is_busy()
                && v.filtered.is_some()
                && v.doc
                    .read()
                    .expect("doc")
                    .records
                    .iter()
                    .all(|r| r.text.contains("refreshed"))
        }) {
            break;
        }
        assert!(Instant::now() < deadline, "refresh finished");
        std::thread::sleep(Duration::from_millis(5));
    }
    let v = h
        .state()
        .content_slot(pane)
        .expect("slot")
        .log()
        .expect("log");
    assert_eq!(v.filter, filter);
    assert!(v.chronological && v.expand_all && !v.follow);
    assert_eq!(v.filtered.as_ref().expect("filtered").len(), 2);
    assert_eq!(v.sources.len(), 2);
    assert!(
        h.get_by_label("2024-05-01 11:15:00 ERROR refreshed b")
            .rect()
            .top()
            < h.get_by_label("2024-05-01 11:30:00 ERROR refreshed a")
                .rect()
                .top()
    );
    h.get_by_label("Refresh");
}

#[test]
fn selected_contents_page_the_outer_document_or_grid() {
    let log: String = (0..400)
        .map(|i| format!("2024-05-01 10:00:00 INFO line {i}\n"))
        .collect();
    for grid in [false, true] {
        let files: Vec<_> = (0..9)
            .map(|i| {
                if grid && i > 0 {
                    (format!("{i}.png"), TINY_PNG)
                } else {
                    (format!("{i}.log"), log.as_bytes())
                }
            })
            .collect();
        let entries: Vec<_> = files
            .iter()
            .map(|(name, bytes)| (name.as_str(), *bytes))
            .collect();
        let (mut session, pane) = multi_content_fixture(&entries);
        session.layout.focus_pane(pane).expect("focus preview");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1000.0, 400.0))
            .with_max_steps(16)
            .with_accessibility_check(false)
            .build_ui_state(
                |ui, (session, offset): &mut (Session, f32)| {
                    fm_ui::content::show(ui, session, pane, &Tokens::dark());
                    let salt = if grid { "pv-multi-grid" } else { "pv-log" };
                    let id = ui.make_persistent_id(egui::IdSalt::new((salt, pane)));
                    *offset = egui::scroll_area::State::load(ui.ctx(), id)
                        .expect("outer scroll state")
                        .clamped_offset()
                        .y;
                },
                (session, 0.0),
            );
        let initial = harness.state().1;
        harness.key_press(if grid {
            egui::Key::PageDown
        } else {
            egui::Key::PageUp
        });
        harness.run();
        assert!(
            (harness.state().1 - initial).abs() > 200.0,
            "page outer content, grid={grid}"
        );
        harness.key_press(if grid {
            egui::Key::PageUp
        } else {
            egui::Key::PageDown
        });
        harness.run();
        assert!(
            (harness.state().1 - initial).abs() < 1.0,
            "reverse paging, grid={grid}"
        );
        harness.key_press(egui::Key::Home);
        harness.run();
        assert_eq!(
            harness.state().1,
            0.0,
            "Home reaches outer top, grid={grid}"
        );
        harness.key_press(egui::Key::End);
        harness.run();
        assert!(
            harness.state().1 > 300.0,
            "End reaches outer bottom, grid={grid}"
        );
    }
}

#[test]
fn content_toolbar_keeps_controls_on_one_row_and_logs_search_through_find() {
    use egui_kittest::kittest::Queryable;
    for tokens in [Tokens::dark(), Tokens::light()] {
        for width in [1000.0, 360.0, 220.0] {
            for log in [false, true] {
                let (mut s, pane) = if log {
                    content_fixture(
                        "long-log-filename.log",
                        b"2026-10-30T12:00:00Z INFO ready\n",
                        false,
                    )
                } else {
                    content_fixture(
                        "very-long-markdown-preview-filename.md",
                        b"# Title\n\nText",
                        false,
                    )
                };
                s.slot_fixture(pane).scale(1.44);
                let mut harness = Harness::builder()
                    .with_size(egui::vec2(width, 420.0))
                    .with_accessibility_check(false)
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            theme::apply_to(ui.ctx(), &tokens);
                            fm_ui::content::show(ui, s, pane, &tokens);
                        },
                        s,
                    );
                harness.run();
                let source = harness.get_by_label_contains("Follows focus").rect();
                // Wrap, Find and Edit are always on the bar, at the same spots.
                for name in ["Wrap", "Find", "Edit"] {
                    let r = harness.get_by_label(name).rect();
                    assert!(
                        (r.center().y - source.center().y).abs() < 2.0,
                        "{name} on the row at {width}, log {log}: {r:?} beside {source:?}"
                    );
                    assert!(r.right() <= width, "{name} within the toolbar");
                }
                assert!(
                    harness.query_by_label("Filter").is_none(),
                    "logs search through Find"
                );
                // The zoom (− 100% +) moved to the pane header.
                assert!(harness.query_by_label("Reset content zoom").is_none());
                if width == 1000.0 {
                    if !log {
                        let find = harness.get_by_label("Find").rect();
                        assert!((find.center().y - source.center().y).abs() < 2.0);
                        harness.get_by_label("Find").click();
                        harness.run();
                        harness.get_by_label("Find in content");
                    }
                } else {
                    // Narrow toolbars fold into "View options" when they do not fit.
                    if let Some(menu) = harness.query_by_label("View options") {
                        let menu = menu.rect();
                        assert!((menu.center().y - source.center().y).abs() < 2.0);
                        assert!(
                            menu.right() <= width,
                            "overflow stays within narrow toolbar"
                        );
                        harness.get_by_label("View options").click();
                        harness.run();
                        assert!(harness.query_by_label("Reset content zoom").is_none());
                    }
                    if !log {
                        // Menu actions may leave the menu open.
                        if harness.query_by_label("Find").is_none() {
                            harness.get_by_label("View options").click();
                            harness.run();
                        }
                        let find = harness.get_by_label("Find").rect();
                        assert!(find.right() <= width, "Find stays within the toolbar");
                        harness.get_by_label("Find").click();
                        harness.run();
                        harness.get_by_label("Find in content");
                    }
                }
            }
        }
    }
}

/// The shown file's name is in the pane header, where a Files pane shows its path.
#[test]
fn content_header_shows_the_file_name_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (mut session, pane) = content_fixture(
            "a-very-long-preview-filename-with-many-characters.md",
            b"# Preview\n\nThe toolbar identifies this file's folder.",
            false,
        );
        session
            .slot_fixture(pane).uri(VfsUri::parse(
            "/home/alice/Pictures/Screenshots/a-very-long-preview-filename-with-many-characters.md",
        )
        .expect("uri"));
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                pane::show(ui, &mut session, pane, &tokens);
            });
        for width in [1400, 800, 360] {
            harness.set_size(egui::vec2(width as f32, 180.0));
            harness.run();
            harness.snapshot(format!("content_header_name_{width}_{theme}"));
        }
        results.extend_harness(&mut harness);
    }
}

#[test]
fn content_toolbar_collapses_into_a_menu_when_narrow() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (mut session, pane) = content_fixture("main.rs", b"fn main() {}\n", false);
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, &mut session, pane, &tokens);
            });
        harness.set_size(egui::vec2(220.0, 200.0));
        harness.run();
        harness.snapshot(format!("content_narrow_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn content_filter_row_toggles_and_preserves_settings_dark_light() {
    use egui_kittest::kittest::{NodeT, Queryable};

    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for width in [1000, 300] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (session, pane) = multi_content_fixture(&[
                ("a.log", b"2024-05-01 10:00:00 INFO started\n"),
                ("b.log", b"2024-05-01 11:00:00 ERROR failed\n"),
            ]);
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_size(egui::vec2(width as f32, 420.0))
                .with_accessibility_check(false)
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, session, pane, &tokens);
                    },
                    session,
                );
            assert_eq!(
                harness.query_all_by_label(".*").count(),
                1,
                "initially shown"
            );
            harness.get_by_label("Find").click();
            harness.run();
            assert_eq!(harness.query_all_by_label(".*").count(), 0);
            harness.snapshot(format!("content_filters_closed_{width}_{theme}"));
            harness.get_by_label("Find").click();
            harness.run();
            let button = harness.get_by_label("Find").rect();
            let selector = harness
                .get_all_by_role(egui::accesskit::Role::ComboBox)
                .next()
                .expect("panel selector")
                .rect();
            assert!(
                button.left() >= selector.right() && button.right() <= width as f32,
                "Find sits right of the panel selector, within the bar"
            );
            let clear = harness.get_by_label("Clear").rect();
            let mark = harness.get_by_label("Mark").rect();
            assert!(
                clear.top() > mark.top()
                    || (clear.top() == mark.top() && clear.left() > mark.left()),
                "Clear is the last control"
            );
            assert!(
                button.right() <= width as f32,
                "Filter button stays visible"
            );
            for label in [
                "Content order",
                "Minimum severity",
                ".*",
                "Time",
                "Expand",
                "Mark",
            ] {
                let rect = harness.get_by_label(label).rect();
                assert!(
                    rect.top() >= button.bottom(),
                    "{label} belongs below the main toolbar"
                );
                assert!(rect.right() <= width as f32, "{label} fits narrow panes");
            }
            harness.get_by_label(".*").click();
            harness.run();
            assert!(
                harness
                    .state()
                    .content_slot(pane)
                    .expect("slot")
                    .log()
                    .expect("log")
                    .filter
                    .regex
            );
            harness.snapshot(format!("content_filters_open_{width}_{theme}"));
            harness.get_by_label("Find").click();
            harness.run();
            assert_eq!(harness.query_all_by_label(".*").count(), 0);
            assert!(
                harness
                    .state()
                    .content_slot(pane)
                    .expect("slot")
                    .log()
                    .expect("log")
                    .filter
                    .regex
            );
            harness.get_by_label("Find").click();
            harness.run();
            assert_eq!(
                harness.get_by_label(".*").accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::True)
            );
            harness
                .get_by_role(egui::accesskit::Role::TextInput)
                .type_text("failed");
            harness.run();
            for (command, params) in [
                (
                    "content.log.level",
                    serde_json::json!({"pane": pane, "level": "error"}),
                ),
                (
                    "content.log.time_range",
                    serde_json::json!({"pane": pane, "from": "2024-05-01 10:30:00", "to": "2024-05-01 12:00:00"}),
                ),
            ] {
                harness
                    .state_mut()
                    .dispatch(command, &params)
                    .expect("configure filters");
            }
            harness.run();
            harness.get_by_label("Clear").click();
            harness.run();
            assert!(
                harness
                    .state()
                    .content_slot(pane)
                    .expect("slot")
                    .log()
                    .expect("log")
                    .filter
                    .is_empty()
            );
            assert_eq!(
                harness.get_by_label(".*").accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::False)
            );
            assert!(harness.get_by_label("Clear").accesskit_node().is_disabled());
            assert!(
                harness
                    .get_by_role(egui::accesskit::Role::TextInput)
                    .accesskit_node()
                    .value()
                    .unwrap_or_default()
                    .is_empty()
            );
            harness.get_by_label(".*").click();
            harness.run();
            harness
                .state_mut()
                .dispatch(
                    "content.log.clear_filters",
                    &serde_json::json!({"pane": pane}),
                )
                .expect("menu clear");
            harness.run();
            assert_eq!(
                harness.get_by_label(".*").accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::False)
            );
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn log_time_picker_dark_light() {
    use egui_kittest::kittest::{NodeT, Queryable};

    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (session, pane) = content_fixture(
            "app.log",
            b"[2024-05-01 10:00:00] main.INFO: started\n[2024-05-02 11:30:45] main.ERROR: failed\n",
            false,
        );
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_size(egui::vec2(1000.0, 860.0))
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    ui.set_max_width(300.0);
                    fm_ui::content::show(ui, session, pane, &tokens);
                },
                session,
            );
        harness.get_by_label("Time").click();
        harness.run();
        harness.run_steps(3);
        harness.get_by_label("From").click();
        harness.run();
        harness.get_by_label("To").click();
        harness.run();
        harness.get_by_label("From time").click();
        harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
        harness.run();
        harness.get_by_label("From time").type_text("09:00");
        harness.key_press(egui::Key::Enter);
        harness.run();
        harness.get_by_label("Log time range");
        harness.snapshot(format!("log_time_picker_{theme}"));
        harness
            .get_all_by_label("Calendar")
            .next()
            .expect("From calendar")
            .click();
        harness.run();
        harness.get_by_label("Save");
        harness.snapshot(format!("log_time_calendar_{theme}"));
        harness.get_by_label("Save").click();
        harness.run();
        harness.get_by_label("Apply").click();
        harness.run();
        let filter = &harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .log()
            .expect("log")
            .filter;
        assert_eq!(
            filter.from,
            fm_content::log::parse_bound("2024-05-01 09:00:00")
        );
        assert_eq!(
            filter.to,
            fm_content::log::parse_bound("2024-05-02 11:30:45")
        );
        harness.get_by_label("Time").click();
        harness.run();
        for label in ["From", "To"] {
            assert_eq!(
                harness.get_by_label(label).accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::True)
            );
        }
        harness
            .get_by_label("Log time range")
            .get_by_label("Clear")
            .click();
        harness.run();
        let filter = &harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .log()
            .expect("log")
            .filter;
        assert!(filter.from.is_none() && filter.to.is_none());
        results.extend_harness(&mut harness);
    }
}

#[test]
fn saved_servers_pane_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.prefs.profiles.push(fm_engine::prefs::Profile {
            name: "nas".into(),
            host: "nas.local".into(),
            port: 22,
            user: "alice".into(),
            key_path: None,
            start_dir: None,
            protocol: fm_engine::prefs::Protocol::Sftp,
            domain: None,
            share: None,
        });
        session.prefs.profiles.push(fm_engine::prefs::Profile {
            name: "build box".into(),
            host: "10.0.0.5".into(),
            port: 2222,
            user: "ci".into(),
            key_path: Some("/home/alice/.ssh/id_ed25519".into()),
            start_dir: None,
            protocol: fm_engine::prefs::Protocol::Sftp,
            domain: None,
            share: None,
        });
        // Found on the network: `nas` is the saved nas.local and stays hidden; `pi` is new.
        let hosts = fm_discovery::HostList::new();
        for (name, ip) in [("nas", "192.168.1.20"), ("pi", "192.168.1.44")] {
            hosts.upsert(
                name,
                name,
                ip.parse().expect("ip"),
                fm_discovery::Service::Sftp,
                22,
            );
        }
        session
            .backends
            .register_network(Arc::new(fm_discovery::NetworkFs::fixed(hosts)));
        session.layout.state_mut(1).expect("pane").kind = fm_layout::PaneKind::Sftp;
        session.open_servers(1).expect("servers");
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            session.poll();
            if let fm_engine::DirState::Ready { entries, .. } =
                session.dirs.state(&VfsUri::servers())
                && entries.len() == 3
            {
                break;
            }
            assert!(Instant::now() < deadline, "found host never listed");
            std::thread::sleep(Duration::from_millis(5));
        }
        let edit = std::rc::Rc::new(std::cell::Cell::new(false));
        let start = edit.clone();
        let look = std::rc::Rc::new(std::cell::Cell::new(false));
        let enter = look.clone();
        let (answer, wait) = std::sync::mpsc::channel::<()>();
        let wait = std::sync::Mutex::new(wait);
        session.reach.set_probe(move |host, _| {
            if !host.ends_with(".local") {
                let _ = wait.lock().map(|w| w.recv());
            }
            Err(fm_engine::reach::Unreachable::UnknownName)
        });
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            theme::apply_to(ui.ctx(), &tokens);
            if start.take() {
                session.path_edit = Some(fm_engine::goto_cmds::PathEdit::new(1, "sftp://".into()));
            }
            if enter.take() {
                let commit = fm_engine::goto_cmds::commit();
                (commit.run)(
                    &mut session,
                    &serde_json::json!({"path": "sftp://unknown123"}),
                )
                .expect("looks for it");
            }
            if session.reach.is_busy() {
                session.poll();
            }
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(640.0, 460.0));
        harness.run();
        harness.snapshot(format!("pane_saved_servers_{theme}"));
        // The address field with its suggestions: addresses, names beside them.
        edit.set(true);
        harness.run();
        harness.snapshot(format!("pane_saved_servers_address_{theme}"));
        // Enter: the server is looked for, right under the address.
        look.set(true);
        harness.run_steps(3);
        harness.snapshot(format!("pane_saved_servers_looking_{theme}"));
        // Not found: the reason takes its place.
        answer.send(()).expect("still looking");
        let deadline = Instant::now() + Duration::from_secs(10);
        while harness.query_by_label_contains("No server named").is_none() {
            assert!(Instant::now() < deadline, "no reason shown");
            std::thread::sleep(Duration::from_millis(5));
            harness.run_steps(1);
        }
        harness.run();
        harness.snapshot(format!("pane_saved_servers_unreachable_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sftp_popup_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.remote.sftp_prompt = Some(fm_engine::remote::SftpPrompt {
            navigate: true,
            host: "nas.local".into(),
            user: "alice".into(),
            key_path: "~/.ssh/id_rsa".into(),
            ..Default::default()
        });
        let mut harness = Harness::builder()
            .with_size(egui::vec2(480.0, 480.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::sftp_popup::sftp_prompt_dialog(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("sftp_popup_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sftp_unreachable_popup_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.remote.sftp_prompt = Some(fm_engine::remote::SftpPrompt {
            host: "192.168.0.50".into(),
            user: "alice".into(),
            error: Some("Cannot reach the SFTP server. Check the server address, network or VPN, and firewall.".into()),
            ..Default::default()
        });
        let mut harness = Harness::builder()
            .with_size(egui::vec2(540.0, 480.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::sftp_popup::sftp_prompt_dialog(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("sftp_unreachable_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn login_dialog_dark_light() {
    use fm_engine::network::LoginPrompt;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.remote.login_prompt = Some(LoginPrompt {
            uri: VfsUri::parse("smb://nas.local/").expect("uri"),
            host: "nas.local".to_string(),
            port: None,
            error: Some("Login failed. Check the user name, domain and password.".to_string()),
            user: "alice".to_string(),
            domain: "WORKGROUP".to_string(),
            navigate: false,
            manual: false,
        });
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 400.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::remote::login_dialog(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("login_dialog_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn manual_connect_dialog_dark_light() {
    use fm_engine::network::LoginPrompt;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.remote.login_prompt = Some(LoginPrompt {
            uri: VfsUri::parse("network:///").expect("uri"),
            host: String::new(),
            port: None,
            error: None,
            user: String::new(),
            domain: "WORKGROUP".to_string(),
            navigate: false,
            manual: true,
        });
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 600.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::remote::login_dialog(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("network_connect_dialog_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn network_pane_dark_light() {
    use fm_discovery::{HostList, NetworkFs, Service};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let hosts = HostList::new();
        for (name, ip, svc, port) in [
            ("nas", "192.168.1.20", Service::Smb, 445),
            ("nas", "192.168.1.20", Service::Sftp, 22),
            ("media-pc", "192.168.1.31", Service::Smb, 445),
        ] {
            hosts.upsert(name, name, ip.parse().expect("ip"), svc, port);
        }
        let mut session = test_session();
        session.backends.register(Arc::new(NetworkFs::fixed(hosts)));
        let net = VfsUri::network();
        {
            let st = session.layout.state_mut(1).expect("pane");
            st.kind = fm_layout::PaneKind::Network;
            st.tree = fm_layout::TreeState::new(net.clone());
            st.navigate(net.clone());
        }
        session.submit_read(net.clone()).expect("submit");
        wait_ready(&mut session, &net);
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(640.0, 360.0));
        harness.run();
        harness.snapshot(format!("pane_network_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn trash_pane_dark_light() {
    use fm_engine::trash_cmds::{TrashEntry, TrashListing};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = test_session();
        session.trash.loaded = true;
        session.trash.listing = TrashListing {
            entries: ["report.pdf", "old-notes.txt", "backup"]
                .iter()
                .enumerate()
                .map(|(i, name)| TrashEntry {
                    id: format!("id{i}"),
                    name: (*name).to_string(),
                    original_parent: "/home/alice/Documents".to_string(),
                    deleted: 1_782_393_780 - i as i64 * 86_400,
                    is_dir: *name == "backup",
                })
                .collect(),
            truncated: false,
        };
        session
            .trash
            .selected_children
            .insert(("id2".to_string(), vec!["notes.txt".to_string()]));
        let child = |name: &str, is_dir: bool| fm_engine::trash_cmds::TrashChild {
            name: name.to_string(),
            is_dir,
            size: 2048,
        };
        session.trash.expanded.insert(
            fm_engine::trash_cmds::child_key("id2", &[]),
            fm_engine::trash_cmds::Children::Ready(fm_engine::trash_cmds::TrashChildren {
                entries: vec![child("photos", true), child("notes.txt", false)],
                truncated: false,
            }),
        );
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::trash::show(ui, &mut session, 1, &tokens);
            });
        harness.set_size(egui::vec2(560.0, 300.0));
        harness.run();
        harness.snapshot(format!("pane_trash_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sftp_pane_badge_and_stale_banner_dark_light() {
    use fm_engine::remote::ConnState;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = test_session();
        let uri = VfsUri::parse("sftp://alice@nas.local/home/alice").expect("uri");
        session.layout.state_mut(1).expect("pane").location = uri.clone();
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let states = [
                ConnState::Ready,
                ConnState::Connecting,
                ConnState::Failed("connection reset by peer".to_string()),
            ];
            for state in states {
                session
                    .remote
                    .set_state_for_tests(uri.scheme(), uri.authority(), state);
                for focused in [true, false] {
                    egui::Frame::NONE
                        .fill(tokens.panel)
                        .inner_margin(4.0)
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.label("pane");
                                fm_ui::remote::badge(ui, &mut session, 1, &tokens, focused);
                            });
                        });
                }
                fm_ui::remote::stale_banner(ui, &mut session, 1, &tokens);
                ui.add_space(8.0);
            }
        });
        harness.set_size(egui::vec2(480.0, 360.0));
        harness.run();
        harness.snapshot(format!("pane_sftp_badge_stale_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// The icons of a connected SFTP pane are one group before Disconnect and Connect, and `…`, the
/// pane type and close have the corner, as in every pane. The other pane is at rest.
#[test]
fn sftp_header_keeps_its_icons_together_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = test_session();
        let other = session
            .layout
            .split(1, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        let uri = VfsUri::parse("sftp://alice@nas.local/home/alice").expect("uri");
        for pane in [1, other] {
            let state = session.layout.state_mut(pane).expect("pane");
            state.kind = fm_layout::PaneKind::Sftp;
            state.location = uri.clone();
        }
        session.layout.focus_pane(1).expect("focus");
        session.remote.set_state_for_tests(
            uri.scheme(),
            uri.authority(),
            fm_engine::remote::ConnState::Ready,
        );
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            for pane in [1, other] {
                ui.allocate_ui(egui::vec2(840.0, 150.0), |ui| {
                    pane::show(ui, &mut session, pane, &tokens);
                });
            }
        });
        harness.set_size(egui::vec2(860.0, 320.0));
        harness.run_steps(4);
        let row = |name: &str| -> Vec<egui::Rect> {
            let mut all: Vec<_> = harness.get_all_by_label(name).map(|n| n.rect()).collect();
            all.sort_by(|a, b| a.top().total_cmp(&b.top()));
            all
        };
        let first = |name: &str| *row(name).first().expect("shown");
        let order = [
            "Show current folder in the tree",
            "Maximize pane",
            "View mode: Regular",
            "Choose view mode",
            "Zoom",
            "Find files in this folder",
            "Disconnect",
            "Pane actions",
            "SFTP   ",
            "Close pane",
        ];
        for pair in order.windows(2) {
            let [a, b] = pair else { continue };
            assert!(first(a).right() <= first(b).left() + 0.5, "{a} before {b}");
        }
        for pair in order.get(..6).expect("the icons").windows(2) {
            let [a, b] = pair else { continue };
            assert!(first(b).left() - first(a).right() <= 12.0, "{a} beside {b}");
        }
        // At rest the corner and search are where they are in the active pane, the rest is gone.
        for name in ["Find files in this folder", "SFTP   ", "Close pane"] {
            let both = row(name);
            assert_eq!(both.len(), 2, "{name}");
            assert_eq!(
                both.first().map(|r| r.x_range()),
                both.last().map(|r| r.x_range())
            );
        }
        for name in order.get(..5).expect("the ones that hide") {
            assert_eq!(row(name).len(), 1, "{name}");
        }
        harness.snapshot(format!("pane_sftp_header_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// A server that can prove its identity only with SHA-1: plain words, Cancel focused.
#[test]
fn outdated_server_warning_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        let answer = session
            .remote
            .ask_outdated_for_tests(fm_engine::remote::HostKeyInfo {
                host: "nas.local".into(),
                port: 22,
                algorithm: "ssh-rsa".into(),
                fingerprint: "SHA256:aaaa".into(),
                openssh: "ssh-rsa AAAA".into(),
            });
        let mut harness = Harness::builder()
            .with_size(egui::vec2(640.0, 480.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::remote::outdated_dialog(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        let cancel = harness.get_by_label_contains("Cancel. This server uses outdated security");
        assert!(cancel.is_focused(), "Cancel has the keyboard");
        assert!(
            harness.query_by_label_contains("SHA-1").is_none(),
            "no jargon until Technical details is opened"
        );
        harness.snapshot(format!("dialog_outdated_server_{theme}"));
        harness.get_by_label("Technical details").click();
        harness.run();
        harness.get_by_label_contains("ssh-rsa (SHA-1)");
        harness.key_press(egui::Key::Escape);
        harness.run();
        assert_eq!(answer.try_recv(), Ok(false), "Escape is Cancel");
        results.extend_harness(&mut harness);
    }
}

/// With very large text both answers stay on screen in a small window.
#[test]
fn outdated_server_warning_fits_with_large_text() {
    let mut session = Session::new().expect("session");
    let _answer = session
        .remote
        .ask_outdated_for_tests(fm_engine::remote::HostKeyInfo {
            host: "a-rather-long-server-name.home.example".into(),
            port: 22,
            algorithm: "ssh-rsa".into(),
            fingerprint: "SHA256:aaaa".into(),
            openssh: "ssh-rsa AAAA".into(),
        });
    let mut tokens = Tokens::dark();
    tokens.font_size *= 1.6;
    let size = egui::vec2(700.0, 620.0);
    let mut harness = Harness::builder().with_size(size).build_ui(move |ui| {
        theme::apply_to(ui.ctx(), &tokens);
        fm_ui::remote::outdated_dialog(ui.ctx(), &mut session, &tokens);
    });
    harness.run_steps(6);
    let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, size);
    for name in ["Cancel. This server", "Connect anyway"] {
        let rect = harness.get_by_label_contains(name).rect();
        assert!(screen.contains_rect(rect), "{name}: {rect:?}");
    }
}

#[test]
fn changed_host_key_card_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        session.remote.host_key_alert = Some(
            "the host key of nas.local:22 changed (trusted SHA256:aaaa, presented SHA256:bbbb); \
             refusing to connect — this may be an attack"
                .to_string(),
        );
        let mut harness = Harness::builder()
            .with_size(egui::vec2(560.0, 360.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::remote::host_key_alert(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_hostkey_changed_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// The fixture plus the command registry, for tests that dispatch.
fn commanded_fixture() -> Session {
    let mut s = fixture_session();
    s.registry = fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
    s
}

fn wait_until(s: &mut Session, mut done: impl FnMut(&Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !done(s) {
        s.poll();
        assert!(Instant::now() < deadline, "background work never finished");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn filter_bar_and_places_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = commanded_fixture();
        session
            .dispatch(
                "bookmark.add",
                &serde_json::json!({"uri": "/home/alice/docs", "name": "Docs"}),
            )
            .expect("bookmark");
        session
            .dispatch("view.filter", &serde_json::json!({"text": "o"}))
            .expect("filter");
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(640.0, 400.0));
        harness.run();
        harness.snapshot(format!("pane_filter_places_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn volume_content_dark_light() {
    use egui_kittest::kittest::Queryable;
    use fm_content::Content;
    use fm_engine::content_cmds::Body;
    use fm_engine::devices::{Device, Removal};

    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for width in [420, 280] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let filename = "A descriptive filename that should wrap inside the preview.txt";
            let (mut session, pane) = content_fixture(filename, b"example", false);
            let fs = MemFs::new();
            fs.mkdirs_str("/home/alice").expect("root");
            fs.put_str(&format!("/home/alice/{filename}"), b"example")
                .expect("file");
            for name in [
                "Projects",
                "Photos",
                "A long subfolder name that should stay on one line",
            ] {
                fs.mkdirs_str(&format!("/home/alice/{name}"))
                    .expect("folder");
                fs.put_str(&format!("/home/alice/{name}/sample.txt"), b"sample")
                    .expect("child");
            }
            session.backends.register(Arc::new(fs));
            session.prefs.recursive_content = true;
            session
                .layout
                .state_mut(1)
                .expect("files pane")
                .listing
                .on_current = true;
            let volume = Device {
                name: "USB backup".into(),
                mount: VfsUri::parse("/home/alice").expect("mount"),
                filesystem: "exfat".into(),
                total: Some(128 << 30),
                free: Some(96 << 30),
                identity: "usb-42".into(),
                removal: Removal::Eject,
                image: None,
            };
            session.volumes.replace(vec![
                Device {
                    name: "Outer volume".into(),
                    mount: VfsUri::parse("/home").expect("outer mount"),
                    ..volume.clone()
                },
                volume.clone(),
            ]);
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                session.poll();
                if session.content_slot(pane).is_some_and(|slot| {
                    matches!(slot.body(), Body::Static(p) if matches!(&**p, Content::Dir(d) if !d.scanning))
                }) {
                    break;
                }
                assert!(Instant::now() < deadline, "directory preview never settled");
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut h = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .with_size(egui::vec2(width as f32, 900.0))
                .build_ui_state(
                    move |ui, session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, session, pane, &tokens);
                    },
                    session,
                );
            h.run();
            h.get_by_label("Volume");
            h.get_by_label("USB backup");
            assert!(h.query_by_label("Outer volume").is_none());
            // Once in the volume card; the folder of the title is in the pane header.
            // Shown the platform's way (`\home\alice` on Windows).
            let mount = fm_engine::item_cmds::display_path(&volume.mount);
            assert_eq!(h.query_all_by_label(&mount).count(), 1, "{mount}");
            h.get_by_label("96.0 GiB");
            h.get_by_label("Folder summary");
            h.get_by_label_contains("Sort by subfolders");
            for name in [
                "Projects/",
                "Photos/",
                "A long subfolder name that should stay on one line/",
            ] {
                let row = h.get_by_label_contains(name).rect();
                assert!(row.height() <= tokens.font_size * 4.0, "{}", row.height());
                assert!(row.right() <= width as f32, "{name}: {row}");
            }
            h.snapshot(format!("volume_content_{width}_{theme}"));
            let mut unknown = volume;
            unknown.free = None;
            h.state_mut().volumes.replace(vec![unknown]);
            h.run();
            h.get_by_label("Unavailable");
            h.state_mut().volumes.replace(Vec::new());
            h.run();
            assert!(h.query_by_label("Volume").is_none());
            h.get_by_label("Folder summary");
            let before = h.get_by_label("Folder summary").rect().height();
            let global = h.state().prefs.zoom;
            // The zoom control is in the pane header, not drawn by the preview itself.
            h.state_mut()
                .dispatch("content.scale.in", &serde_json::json!({"pane": pane}))
                .expect("zoom");
            h.run();
            assert!(h.get_by_label("Folder summary").rect().height() > before * 1.1);
            assert_eq!(h.state().prefs.zoom, global);
            h.state_mut()
                .dispatch("content.scale.in", &serde_json::json!({"pane": pane}))
                .expect("zoom");
            h.run();
            assert!(h.state().content_slot(pane).expect("slot").pane().scale > 1.4);
            assert_eq!(h.state().prefs.zoom, global);
            results.extend_harness(&mut h);
        }
    }
}

#[test]
fn devices_section_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let pale_accent = fm_engine::Prefs {
        theme: fm_engine::ThemePreference::Light,
        accent: Some("#68b7dc".into()),
        ..Default::default()
    };
    for (tokens, theme) in [
        (Tokens::dark(), "dark"),
        (Tokens::light(), "light"),
        (
            Tokens::resolve_with(&pale_accent, false),
            "light_pale_accent",
        ),
    ] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = commanded_fixture();
        session.volumes.replace(vec![
            fm_engine::devices::Device {
                name: "USB backup".into(),
                mount: VfsUri::parse("/media/Backup").expect("uri"),
                filesystem: "exfat".into(),
                total: Some(128 << 30),
                free: Some(96 << 30),
                identity: "usb-42".into(),
                removal: fm_engine::devices::Removal::Eject,
                image: None,
            },
            fm_engine::devices::Device {
                name: "Private files".into(),
                mount: VfsUri::parse("/media/veracrypt1").expect("uri"),
                filesystem: "ext4".into(),
                total: Some(16 << 30),
                free: Some(8 << 30),
                identity: "virtual-42".into(),
                removal: fm_engine::devices::Removal::Unsupported(
                    "Dismount this volume in VeraCrypt".into(),
                ),
                image: None,
            },
        ]);
        let mut h = Harness::builder()
            .with_size(egui::vec2(400.0, 900.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let _ = fm_ui::places::show(ui, &mut session, 1, &tokens);
            });
        h.run_steps(3);
        h.snapshot(format!("devices_section_{theme}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn the_filter_bar_takes_typing_and_esc_clears_it() {
    let tokens = Tokens::dark();
    let mut fixture = commanded_fixture();
    fixture
        .dispatch("view.filter", &serde_json::Value::Null)
        .expect("open the bar");
    let session = std::rc::Rc::new(std::cell::RefCell::new(fixture));
    let shared = session.clone();
    let mut harness = Harness::builder().build_ui(move |ui| {
        let _ = pane::show(ui, &mut shared.borrow_mut(), 1, &tokens);
    });
    harness.set_size(egui::vec2(640.0, 400.0));
    harness.run();
    harness.event(egui::Event::Text("no".to_string()));
    harness.run();
    let filter = |s: &Session| s.layout.state(1).and_then(|p| p.listing.filter.clone());
    assert_eq!(filter(&session.borrow()).as_deref(), Some("no"));
    let (_, ix) = session.borrow_mut().pane_view(1).expect("view");
    assert_eq!(ix.order.len(), 1, "only notes.txt matches");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(filter(&session.borrow()), None);
}

#[test]
fn typing_in_the_listing_opens_the_filter_and_keeps_typing_there() {
    let tokens = Tokens::dark();
    let fixture = commanded_fixture();
    let session = std::rc::Rc::new(std::cell::RefCell::new(fixture));
    let shared = session.clone();
    let mut harness = Harness::builder().build_ui(move |ui| {
        let _ = pane::show(ui, &mut shared.borrow_mut(), 1, &tokens);
    });
    harness.set_size(egui::vec2(640.0, 400.0));
    harness.run();
    let filter = |s: &Session| s.layout.state(1).and_then(|p| p.listing.filter.clone());
    // A lone space keeps its listing meaning and opens nothing.
    harness.event(egui::Event::Text(" ".to_string()));
    harness.run();
    assert_eq!(filter(&session.borrow()), None);
    harness.event(egui::Event::Text("n".to_string()));
    harness.run();
    assert_eq!(filter(&session.borrow()).as_deref(), Some("n"));
    // The next letters go into the now-focused field, after the first one.
    harness.event(egui::Event::Text("o".to_string()));
    harness.run();
    assert_eq!(filter(&session.borrow()).as_deref(), Some("no"));
    let (_, ix) = session.borrow_mut().pane_view(1).expect("view");
    assert_eq!(ix.order.len(), 1, "only notes.txt matches");
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(filter(&session.borrow()), None);
}

/// The dialog on a folder: General, Storage and Permissions, on a roomy and a small screen.
#[test]
fn properties_window_counts_a_folder_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (size, suffix) in [((760.0, 760.0), ""), ((400.0, 460.0), "_small")] {
            let mut session = commanded_fixture();
            session
                .volumes
                .set_local_volumes(vec![fm_engine::devices::Volume {
                    name: "Home".into(),
                    mount: VfsUri::parse("/").expect("uri"),
                    filesystem: "ext4".into(),
                    total: Some(465 << 30),
                    free: Some(120 << 30),
                }]);
            session
                .dispatch(
                    "file.properties",
                    &serde_json::json!({"sources": ["/home/alice"]}),
                )
                .expect("properties");
            wait_until(&mut session, |s| {
                s.properties.as_ref().is_some_and(|p| p.info().done)
            });
            let info = session.properties.as_ref().expect("open").info();
            assert_eq!((info.files, info.dirs, info.bytes), (2, 2, 14 + 4096));
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut harness = Harness::builder()
                .with_size(egui::vec2(size.0, size.1))
                .renderer(renderer)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::properties::show(ui.ctx(), &mut session, &tokens);
                });
            harness.run();
            harness.run_steps(3);
            let window = |h: &Harness<'_>| {
                egui::AreaState::load(&h.ctx, egui::Id::NULL.with("fm-properties"))
                    .map(|s| s.rect())
                    .expect("window")
            };
            let (outer, close) = (window(&harness), harness.get_by_label("Close").rect());
            assert!(
                outer.right() <= size.0 && outer.bottom() <= size.1,
                "{outer}"
            );
            harness.snapshot(format!("dialog_properties{suffix}_{theme}"));
            for (tab, name) in [("Storage", "storage"), ("Permissions", "permissions")] {
                harness.get_by_label(tab).click();
                harness.run();
                harness.run_steps(3);
                assert_eq!(window(&harness), outer, "{tab} keeps the size");
                assert_eq!(harness.get_by_label("Close").rect(), close);
                harness.snapshot(format!("dialog_properties_{name}{suffix}_{theme}"));
            }
            results.extend_harness(&mut harness);
        }
    }
}

/// A count on a server stands still while a copy runs there, and says why (capability
/// `remote-connections`).
#[test]
fn properties_paused_count_dark_light() {
    use std::sync::atomic::{AtomicBool, Ordering};
    const PAUSED: &str = "Paused while a job runs on this server";
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let at = VfsUri::parse("sftp://me@nas/photos").expect("uri");
        let file = at.join("a.bin").expect("uri");
        let mem = MemFs::new().with_scheme(fm_vfs::Scheme::Sftp);
        mem.mkdirs(&at.join("sub").expect("uri")).expect("dirs");
        mem.put_file(&file, b"12345").expect("file");
        let fs = fm_testkit::FaultFs::new(mem);
        let gate = Arc::new(AtomicBool::new(false));
        let open = gate.clone();
        fs.faults().read_hook = Some(Arc::new(move || {
            let deadline = Instant::now() + Duration::from_secs(60);
            while !open.load(Ordering::Relaxed) && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(5));
            }
        }));
        let mut session = commanded_fixture();
        session.backends.register_at(at.authority(), Arc::new(fs));
        session
            .dispatch(
                "file.copy",
                &serde_json::json!({
                    "sources": [file.to_string()],
                    "dest": at.join("sub").expect("uri").to_string(),
                }),
            )
            .expect("copy");
        wait_until(&mut session, |s| s.scans_paused(&at));
        session
            .dispatch(
                "file.properties",
                &serde_json::json!({"sources": [at.to_string()]}),
            )
            .expect("properties");
        wait_until(&mut session, |s| {
            s.properties
                .as_ref()
                .is_some_and(|p| p.info().stat.is_some())
        });
        let Some(renderer) = renderer_or_skip() else {
            gate.store(true, Ordering::Relaxed);
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(760.0, 760.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                session.poll();
                fm_ui::properties::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run_steps(6);
        harness.get_by_label(PAUSED);
        harness.snapshot(format!("dialog_properties_paused_{theme}"));
        harness.get_by_label("Storage").click();
        harness.run_steps(6);
        harness.get_by_label(PAUSED);
        harness.snapshot(format!("dialog_properties_paused_storage_{theme}"));
        gate.store(true, Ordering::Relaxed);
        results.extend_harness(&mut harness);
    }
}

/// Keeping in sync, with deletes that wait for approval: the row in Jobs and the Review page.
#[test]
fn sync_waits_for_approval_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.mkdirs_str("/s/source").expect("mkdirs");
        mem.mkdirs_str("/s/target").expect("mkdirs");
        let old = std::time::UNIX_EPOCH;
        for path in [
            "/s/target/COMMIT_EDITMSG",
            "/s/target/config",
            "/s/target/description",
        ] {
            let uri = VfsUri::parse(path).expect("uri");
            mem.put_file_at(&uri, b"same", old).expect("put");
        }
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        session.backends.register(Arc::new(mem));
        let step = |s: &mut Session, id: &str, params: serde_json::Value| {
            s.dispatch(id, &params).expect(id);
            wait_until(s, |s| s.sync.current_state().is_some_and(|x| !x.busy()));
        };
        step(&mut session, "sync.open", serde_json::json!({}));
        for held in [false, true] {
            // The source is empty: first nothing to do, then all of the target to delete.
            let mode = if held { "Mirror" } else { "Update" };
            step(
                &mut session,
                "sync.profile.set",
                serde_json::json!({"patch": {
                    "name": "Backup", "left": "/s/source", "right": "/s/target", "mode": mode,
                    "watch": {"enabled": true},
                }}),
            );
            step(
                &mut session,
                "sync.wizard.go",
                serde_json::json!({"step": 6}),
            );
            step(&mut session, "sync.watch.confirm", serde_json::json!({}));
            if held {
                step(&mut session, "sync.confirm.dismiss", serde_json::json!({}));
            }
            assert_eq!(
                session
                    .sync
                    .current_state()
                    .and_then(|x| x.held())
                    .is_some(),
                held
            );
            if session.layout.dock.showing() != Some(fm_layout::DockTool::Jobs) {
                step(&mut session, "dock.jobs", serde_json::Value::Null);
            }
            for (part, size) in [
                ("jobs", egui::vec2(900.0, 420.0)),
                ("review", egui::vec2(1150.0, 860.0)),
            ] {
                let Some(renderer) = renderer_or_skip() else {
                    return;
                };
                let mut harness = Harness::builder()
                    .with_size(size)
                    .renderer(renderer)
                    .build_ui_state(
                        move |ui, session: &mut Session| {
                            theme::apply_to(ui.ctx(), &tokens);
                            ui.ctx().set_theme(if tokens.dark {
                                egui::Theme::Dark
                            } else {
                                egui::Theme::Light
                            });
                            if part == "jobs" {
                                egui::Panel::bottom("status_bar").show(ui, |ui| {
                                    ui.horizontal(|ui| fm_ui::dock::strip(ui, session, &tokens));
                                });
                                fm_ui::dock::show(ui, session, &tokens);
                                egui::CentralPanel::default().show(ui, |_| {});
                            } else {
                                fm_ui::sync::show(ui.ctx(), session, &tokens);
                            }
                        },
                        session,
                    );
                harness.run_steps(8);
                let state = if held { "waiting" } else { "in_sync" };
                harness.snapshot(format!("sync_{state}_{part}_{theme}"));
                if held && part == "review" {
                    harness.get_by_label("Apply changes").click();
                    harness.run_steps(8);
                    harness.snapshot(format!("sync_waiting_question_{theme}"));
                }
                results.extend_harness(&mut harness);
                session = std::mem::replace(harness.state_mut(), test_session());
            }
            step(&mut session, "sync.watch.stop", serde_json::json!({}));
        }
    }
}

#[test]
fn find_files_shows_the_selected_file_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/site").expect("mkdirs");
        let old = SystemTime::UNIX_EPOCH;
        for (path, body) in [
            (
                "/home/alice/site/grumphp.yml",
                "# Check the code before every commit\ngrumphp:\n  tasks:\n    phpstan:\n      level: 5\n\n# Configure your Jira project codes as pipe-separated value:\n#  git_commit_message.jira_projects: 'ABC|DEF'\n\n# Or to disable the ticket number in the message:\n  git_commit_message.jira_matcher: '/.*/'\n  source_code: true\n",
            ),
            ("/home/alice/site/readme.md", "The code is in src.\n"),
            ("/home/alice/site/build.sh", "echo code; echo code\n"),
        ] {
            mem.put_file_at(&VfsUri::parse(path).expect("uri"), body.as_bytes(), old)
                .expect("put");
        }
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        session.backends.register(Arc::new(mem));
        for (id, params) in [
            (
                "search.start",
                serde_json::json!({"root": "/home/alice", "content": "code"}),
            ),
            (
                "search.sort",
                serde_json::json!({"key": "matches", "dir": "desc"}),
            ),
        ] {
            session.dispatch(id, &params).expect(id);
        }
        wait_until(&mut session, |s| {
            s.search.as_ref().is_some_and(|x| !x.status().running)
        });
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 800.0))
            .renderer(renderer)
            .build_ui_state(
                move |ui, session: &mut Session| {
                    session.poll();
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::search::show(ui.ctx(), session, &tokens);
                },
                session,
            );
        harness.run_steps(6);
        harness.get_by_label("grumphp.yml").click();
        let deadline = Instant::now() + Duration::from_secs(20);
        while harness.query_by_label("1 of 3, line 1").is_none() {
            assert!(Instant::now() < deadline, "file not shown");
            std::thread::sleep(Duration::from_millis(5));
            harness.run_steps(1);
        }
        harness.get_by_label("Next match (F3)").click();
        harness.run_steps(6);
        harness.snapshot(format!("dialog_find_text_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn find_files_window_lists_results_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mut session = commanded_fixture();
        session
            .dispatch("search.open", &serde_json::json!({"root": "/home/alice"}))
            .expect("open");
        session
            .dispatch("search.start", &serde_json::json!({"name": "*.txt; *.bin"}))
            .expect("start");
        wait_until(&mut session, |s| {
            s.search.as_ref().is_some_and(|x| !x.status().running)
        });
        assert_eq!(session.search.as_ref().expect("open").status().found, 2);
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 640.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::search::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        // One selected, so the buttons below the list are on.
        harness.get_by_label("notes.txt").click();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_find_files_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sync_window_shows_actions_and_conflicts_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.mkdirs_str("/s/a/docs").expect("mkdirs");
        mem.mkdirs_str("/s/b/docs").expect("mkdirs");
        let at = |secs: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        for (path, body, secs) in [
            ("/s/a/new.txt", &b"only left"[..], 1_700_000_000),
            ("/s/a/newer.txt", &b"left is newer"[..], 1_700_100_000),
            ("/s/b/newer.txt", &b"old"[..], 1_700_000_000),
            ("/s/a/same.txt", &b"same"[..], 1_700_000_000),
            ("/s/b/same.txt", &b"same"[..], 1_700_000_000),
            ("/s/b/only-right.bin", &b"extra"[..], 1_700_000_000),
        ] {
            mem.put_file_at(&VfsUri::parse(path).expect("uri"), body, at(secs))
                .expect("put");
        }
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        session.backends.register(Arc::new(mem));
        session
            .dispatch("sync.open", &serde_json::json!({}))
            .expect("open");
        session
            .dispatch("sync.view", &serde_json::json!({"mode": "advanced"}))
            .expect("advanced");
        session
            .dispatch(
                "sync.profile.set",
                &serde_json::json!({"patch": {
                    "name": "Photos", "left": "/s/a", "right": "/s/b", "mode": "Update"}}),
            )
            .expect("set");
        session
            .dispatch("sync.compare", &serde_json::json!({}))
            .expect("compare");
        wait_until(&mut session, |s| {
            s.sync
                .current_state()
                .is_some_and(|st| !st.busy() && st.plan.is_some())
        });
        session
            .dispatch(
                "sync.set_action",
                &serde_json::json!({"rel": "newer.txt", "action": "skip"}),
            )
            .expect("action");
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(960.0, 800.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::sync::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_sync_{theme}"));
        harness.get_by_label("Expand table").click();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_sync_large_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sync_keep_in_sync_asks_for_confirmation_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.mkdirs_str("/s/a").expect("mkdirs");
        mem.mkdirs_str("/s/b").expect("mkdirs");
        let at = |secs: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
        for (path, body, secs) in [
            ("/s/a/new.txt", &b"only left"[..], 1_700_000_000),
            ("/s/a/same.txt", &b"same"[..], 1_700_000_000),
            ("/s/b/same.txt", &b"same"[..], 1_700_000_000),
            ("/s/b/only-right.bin", &b"extra"[..], 1_700_000_000),
        ] {
            mem.put_file_at(&VfsUri::parse(path).expect("uri"), body, at(secs))
                .expect("put");
        }
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        session.backends.register(Arc::new(mem));
        session
            .dispatch("sync.open", &serde_json::json!({}))
            .expect("open");
        session
            .dispatch("sync.view", &serde_json::json!({"mode": "advanced"}))
            .expect("advanced");
        session
            .dispatch(
                "sync.profile.set",
                &serde_json::json!({"patch": {
                    "name": "Photos", "left": "/s/a", "right": "/s/b", "mode": "TwoWay"}}),
            )
            .expect("set");
        session
            .dispatch("sync.watch.start", &serde_json::json!({}))
            .expect("start");
        wait_until(&mut session, |s| {
            s.sync
                .current_state()
                .is_some_and(|st| st.arming == fm_engine::sync_hub::Arming::Confirm)
        });
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(960.0, 560.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::sync::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_sync_confirm_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sync_permanent_delete_dialog_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.mkdirs_str("/s/a").expect("mkdirs");
        mem.mkdirs_str("/s/b").expect("mkdirs");
        let at = SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000);
        mem.put_file_at(&VfsUri::parse("/s/b/extra.txt").expect("uri"), b"x", at)
            .expect("put");
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        session.backends.register(Arc::new(mem));
        for (id, params) in [
            ("sync.open", serde_json::json!({})),
            ("sync.view", serde_json::json!({"mode": "advanced"})),
            (
                "sync.profile.set",
                serde_json::json!({"patch": {
                    "name": "Photos", "left": "/s/a", "right": "/s/b",
                    "mode": "Mirror", "delete": "Permanent"}}),
            ),
            ("sync.compare", serde_json::json!({})),
        ] {
            session.dispatch(id, &params).expect(id);
        }
        wait_until(&mut session, |s| {
            s.sync
                .current_state()
                .is_some_and(|st| !st.busy() && st.plan.is_some())
        });
        let _ = session.dispatch("sync.run", &serde_json::json!({}));
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(960.0, 560.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::sync::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_sync_delete_confirm_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn sync_wizard_folders_goal_and_review_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (step, name) in [(0u8, "folders"), (1, "goal"), (6, "review")] {
            let mem = MemFs::new();
            mem.mkdirs_str("/s/a").expect("mkdirs");
            mem.mkdirs_str("/s/b").expect("mkdirs");
            let at = |secs: u64| SystemTime::UNIX_EPOCH + Duration::from_secs(secs);
            for (path, body, secs) in [
                ("/s/a/new.txt", &b"new"[..], 1_700_000_100),
                ("/s/a/same.txt", &b"same"[..], 1_700_000_000),
                ("/s/b/same.txt", &b"same"[..], 1_700_000_000),
            ] {
                mem.put_file_at(&VfsUri::parse(path).expect("uri"), body, at(secs))
                    .expect("put");
            }
            let mut session = test_session();
            session.registry =
                fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
            session.backends.register(Arc::new(mem));
            for (id, params) in [
                ("sync.open", serde_json::json!({})),
                (
                    "sync.profile.set",
                    serde_json::json!({"patch": {
                        "name": "Photos", "left": "/s/a", "right": "/s/b", "mode": "Update"}}),
                ),
                ("sync.wizard.go", serde_json::json!({"step": step})),
            ] {
                session.dispatch(id, &params).expect(id);
            }
            wait_until(&mut session, |s| {
                s.sync
                    .current_state()
                    .is_some_and(|st| !st.busy() && (step < 6 || st.plan.is_some()))
            });
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut harness = Harness::builder()
                .with_size(egui::vec2(960.0, 800.0))
                .renderer(renderer)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::sync::show(ui.ctx(), &mut session, &tokens);
                });
            harness.run();
            harness.run_steps(3);
            harness.snapshot(format!("dialog_sync_wizard_{name}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn sync_open_saved_menu_lists_syncs_clearly_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        for (name, left, right, mode) in [
            (
                "Holiday photos",
                "/home/me/Pictures",
                "/mnt/backup/Pictures",
                "Update",
            ),
            (
                "Work documents",
                "/home/me/Documents",
                "sftp://nas/share/Documents",
                "Mirror",
            ),
            (
                "Phone and laptop",
                "/home/me/Music",
                "/media/phone/Music",
                "TwoWay",
            ),
        ] {
            for (id, params) in [
                ("sync.profile.new", serde_json::json!({})),
                (
                    "sync.profile.set",
                    serde_json::json!({"patch": {
                        "name": name, "left": left, "right": right, "mode": mode}}),
                ),
                ("sync.profile.save", serde_json::json!({})),
            ] {
                session.dispatch(id, &params).expect(id);
            }
        }
        session
            .dispatch("sync.view", &serde_json::json!({"mode": "wizard"}))
            .expect("view");
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(960.0, 760.0))
            .renderer(renderer)
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::sync::show(ui.ctx(), session, &tokens);
                },
                session,
            );
        harness.run_steps(3);
        harness.get_by_label("Open saved").click();
        harness.run_steps(4);
        harness.snapshot(format!("dialog_sync_open_saved_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn content_diff_split_and_unified_dark_light() {
    use fm_engine::diff_cmds::DiffStatus;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let dir = tempfile::tempdir().expect("tmp");
    let d = dir.path();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(d)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    let file = d.join("main.rs");
    std::fs::write(
        &file,
        "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n    old();\n}\n",
    )
    .expect("old");
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "i"]);
    std::fs::write(
        &file,
        "fn main() {\n    let x = 2;\n    println!(\"{x}\");\n    added();\n    more();\n}\n",
    )
    .expect("new");
    let dir_uri = VfsUri::parse(&d.to_string_lossy()).expect("uri");
    let file_uri = VfsUri::parse(&file.to_string_lossy()).expect("uri");
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for mode in ["split", "unified"] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut session = with_fixed_places(Session::new().expect("session"));
            let files = session.layout.focused();
            session
                .layout
                .state_mut(files)
                .expect("pane")
                .navigate(dir_uri.clone());
            session.ensure_read(dir_uri.clone()).expect("read");
            wait_ready(&mut session, &dir_uri);
            session
                .dispatch(
                    "content.open",
                    &serde_json::json!({"uri": file_uri.to_string()}),
                )
                .expect("open");
            let pane = session
                .layout
                .panes()
                .into_iter()
                .find(|p| session.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
                .expect("content");
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                session.poll();
                // From a Files pane the preview comes first: choose Diff, as the user would.
                if session.pane_diff(pane).is_some_and(|d| d.shown.is_none()) {
                    session
                        .dispatch(
                            "content.diff.toggle",
                            &serde_json::json!({"pane": pane, "show": true}),
                        )
                        .expect("diff");
                }
                if session.pane_diff(pane).is_some_and(|d| d.active)
                    && matches!(
                        session.diff_view(pane).map(|v| &v.status),
                        Some(DiffStatus::Ready(_))
                    )
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            session
                .dispatch("content.diff.mode", &serde_json::json!({"mode": mode}))
                .expect("mode");
            // The toolbar must not snapshot the random temporary repository path.
            session
                .slot_fixture(pane)
                .uri(VfsUri::parse("/home/alice/project/main.rs").expect("uri"));
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    egui::Frame::NONE.fill(tokens.panel).show(ui, |ui| {
                        fm_ui::content::show(ui, &mut session, pane, &tokens);
                    });
                });
            harness.set_size(egui::vec2(900.0, 260.0));
            harness.run();
            {
                use egui_kittest::kittest::{NodeT, Queryable};
                assert!(
                    !harness.get_by_label("Edit").accesskit_node().is_disabled(),
                    "a changed file can be edited from its diff"
                );
            }
            harness.snapshot(format!("content_diff_{mode}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// Long lines in a diff wrap with the Content pane's Wrap button: split and unified, both
/// palettes. The shorter side of a row is padded; continuation lines carry a wrap mark.
#[test]
fn content_diff_wrapped_dark_light() {
    use egui_kittest::kittest::{NodeT, Queryable};
    use fm_engine::diff_cmds::DiffStatus;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let dir = tempfile::tempdir().expect("tmp");
    let d = dir.path();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(d)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    let file = d.join("notes.md");
    std::fs::write(
        &file,
        "# Notes\n\nThe database copy is made on production and restored on acceptance.\n\nSteps:\n1. Dump\n",
    )
    .expect("old");
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "i"]);
    std::fs::write(
        &file,
        "# Notes\n\nThe database copy is made on production, sanitized so that it holds no personal \
         data and no production credentials, and then restored on the acceptance environment.\n\n\
         Steps:\n1. Dump\n",
    )
    .expect("new");
    let dir_uri = VfsUri::parse(&d.to_string_lossy()).expect("uri");
    let file_uri = VfsUri::parse(&file.to_string_lossy()).expect("uri");
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for mode in ["split", "unified"] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut session = with_fixed_places(Session::new().expect("session"));
            let files = session.layout.focused();
            session
                .layout
                .state_mut(files)
                .expect("pane")
                .navigate(dir_uri.clone());
            session.ensure_read(dir_uri.clone()).expect("read");
            wait_ready(&mut session, &dir_uri);
            session
                .dispatch(
                    "content.open",
                    &serde_json::json!({"uri": file_uri.to_string()}),
                )
                .expect("open");
            let pane = session
                .layout
                .panes()
                .into_iter()
                .find(|p| session.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
                .expect("content");
            let deadline = Instant::now() + Duration::from_secs(10);
            while Instant::now() < deadline {
                session.poll();
                // From a Files pane the preview comes first: choose Diff, as the user would.
                if session.pane_diff(pane).is_some_and(|d| d.shown.is_none()) {
                    session
                        .dispatch(
                            "content.diff.toggle",
                            &serde_json::json!({"pane": pane, "show": true}),
                        )
                        .expect("diff");
                }
                if session.pane_diff(pane).is_some_and(|d| d.active)
                    && matches!(
                        session.diff_view(pane).map(|v| &v.status),
                        Some(DiffStatus::Ready(_))
                    )
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
            session
                .dispatch("content.diff.mode", &serde_json::json!({"mode": mode}))
                .expect("mode");
            session
                .slot_fixture(pane)
                .uri(VfsUri::parse("/home/alice/project/notes.md").expect("uri"));
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        egui::Frame::NONE.fill(tokens.panel).show(ui, |ui| {
                            fm_ui::content::show(ui, session, pane, &tokens);
                        });
                    },
                    session,
                );
            harness.set_size(egui::vec2(900.0, 300.0));
            harness.run();
            let wrap = harness.get_by_label("Wrap");
            assert!(
                !wrap.accesskit_node().is_disabled(),
                "Wrap applies to a text diff"
            );
            assert_ne!(
                wrap.accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::True)
            );
            wrap.click();
            harness.run();
            harness.run();
            assert_eq!(
                harness.get_by_label("Wrap").accesskit_node().toggled(),
                Some(egui::accesskit::Toggled::True),
                "Wrap reports that it is on"
            );
            harness.snapshot(format!("content_diff_wrapped_{mode}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

/// A Content pane showing the diff of a committed file and its changed text.
fn diff_session(
    dir: &std::path::Path,
    old: &str,
    new: &str,
    mode: &str,
) -> (Session, fm_layout::PaneId) {
    use fm_engine::diff_cmds::DiffStatus;
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(dir)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    let file = dir.join("main.rs");
    std::fs::write(&file, old).expect("old");
    git(&["add", "."]);
    git(&["commit", "-q", "--allow-empty", "-m", "i"]);
    std::fs::write(&file, new).expect("new");
    let dir_uri = VfsUri::parse(&dir.to_string_lossy()).expect("uri");
    let file_uri = VfsUri::parse(&file.to_string_lossy()).expect("uri");
    let mut session = with_fixed_places(Session::new().expect("session"));
    let files = session.layout.focused();
    session
        .layout
        .state_mut(files)
        .expect("pane")
        .navigate(dir_uri.clone());
    session.ensure_read(dir_uri.clone()).expect("read");
    wait_ready(&mut session, &dir_uri);
    session
        .dispatch(
            "content.open",
            &serde_json::json!({"uri": file_uri.to_string()}),
        )
        .expect("open");
    let pane = session
        .layout
        .panes()
        .into_iter()
        .find(|p| session.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
        .expect("content");
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        session.poll();
        if session.pane_diff(pane).is_some_and(|d| d.shown.is_none()) {
            session
                .dispatch(
                    "content.diff.toggle",
                    &serde_json::json!({"pane": pane, "show": true}),
                )
                .expect("diff");
        }
        if session.pane_diff(pane).is_some_and(|d| d.active)
            && matches!(
                session.diff_view(pane).map(|v| &v.status),
                Some(DiffStatus::Ready(_))
            )
        {
            break;
        }
        assert!(Instant::now() < deadline, "the diff was not ready in 10 s");
        std::thread::sleep(Duration::from_millis(10));
    }
    session
        .dispatch("content.diff.mode", &serde_json::json!({"mode": mode}))
        .expect("mode");
    // The toolbar must not snapshot the random temporary repository path.
    session
        .slot_fixture(pane)
        .uri(VfsUri::parse("/home/alice/project/main.rs").expect("uri"));
    (session, pane)
}

/// Capability `theming`: text, Markdown and diffs at the closest and widest line spacing.
#[test]
fn line_spacing_extremes_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (pct, spacing) in [(100, 1.0), (200, 2.0)] {
            for view in ["text", "markdown", "diff"] {
                let Some(renderer) = renderer_or_skip() else {
                    return;
                };
                let dir = tempfile::tempdir().expect("tmp");
                let (session, pane) = match view {
                    "text" => content_fixture(
                        "main.rs",
                        b"fn main() {\n    let gypsy = \"jq\";\n\n    println!(\"{gypsy}\");\n}\n",
                        false,
                    ),
                    "markdown" => content_fixture(
                        "read.md",
                        b"# Heading\n\nA paragraph with `inline code` and **bold** text, long enough to wrap onto a second line in this pane.\n\n- one\n- two\n- [x] done\n\n```rust\nlet a = 1;\n\nlet b = 2;\n```\n\n| Item | Result |\n| --- | --- |\n| a | b |\n",
                        false,
                    ),
                    _ => diff_session(
                        dir.path(),
                        "fn main() {\n    let x = 1;\n    old();\n}\n",
                        "fn main() {\n    let x = 2;\n    added();\n    more();\n}\n",
                        "split",
                    ),
                };
                let mut look = tokens;
                look.line_spacing = spacing;
                let mut harness = Harness::builder()
                    .with_size(egui::vec2(640.0, 460.0))
                    .renderer(renderer)
                    .build_ui_state(
                        move |ui, s: &mut Session| {
                            theme::apply_to(ui.ctx(), &look);
                            ui.ctx().set_theme(if look.dark {
                                egui::Theme::Dark
                            } else {
                                egui::Theme::Light
                            });
                            fm_ui::content::show(ui, s, pane, &look);
                        },
                        session,
                    );
                harness.run_steps(5);
                harness.snapshot(format!("line_spacing_{view}_{pct}_{theme}"));
                results.extend_harness(&mut harness);
            }
        }
    }
}

/// A match far down a long file is shown at every line spacing: rows, Find and scrolling
/// agree on the height of a line.
#[test]
fn find_reaches_a_far_match_at_any_line_spacing() {
    let text: String = (0..5000)
        .map(|n| {
            if n == 4321 {
                "a needle here\n".into()
            } else {
                format!("row {n}\n")
            }
        })
        .collect();
    for spacing in [1.0, 1.3, 2.0] {
        let (mut s, pane) = content_fixture("far.txt", text.as_bytes(), false);
        s.layout.focus_pane(pane).expect("focus preview");
        s.dispatch("content.find.open", &serde_json::Value::Null)
            .expect("open");
        s.dispatch("content.find.set", &serde_json::json!({"query": "needle"}))
            .expect("query");
        let deadline = Instant::now() + Duration::from_secs(5);
        while s.content_slot(pane).expect("slot").find().matches.is_none() {
            fm_engine::content_find_cmds::prepare(&mut s, pane);
            assert!(Instant::now() < deadline);
            std::thread::sleep(Duration::from_millis(5));
        }
        let mut look = Tokens::dark();
        look.line_spacing = spacing;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 500.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &look);
                    fm_ui::content::show(ui, s, pane, &look);
                },
                s,
            );
        harness.run_steps(4);
        harness.key_press(egui::Key::F3);
        harness.run_steps(6);
        let y = harness.output().shapes.iter().find_map(|c| match &c.shape {
            egui::Shape::Text(t) if t.galley.text() == "a needle here" => Some(t.pos.y),
            _ => None,
        });
        let y = y.unwrap_or_else(|| panic!("the match is not drawn at {spacing}"));
        assert!((40.0..480.0).contains(&y), "{spacing}: {y}");
    }
}

fn settle_diff_find(harness: &mut Harness<'_, Session>, pane: fm_layout::PaneId) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        harness.step();
        if harness.state().diffs_find(pane).is_some_and(|f| !f.busy) {
            break;
        }
        assert!(Instant::now() < deadline, "the search took over 10 s");
        std::thread::sleep(Duration::from_millis(5));
    }
    harness.run_steps(3);
}

/// Find in a diff has the preview's options, each named for screen readers.
#[test]
fn content_diff_find_options_dark_light() {
    use egui_kittest::kittest::{NodeT, Queryable};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let dir = tempfile::tempdir().expect("tmp");
        let (mut session, pane) = diff_session(
            dir.path(),
            "fn main() {\n    let opts = JAVA_OPTS;\n    old(OPTSX);\n}\n",
            "fn main() {\n    let opts = OPTS;\n    added(OPTSX);\n    more();\n}\n",
            "split",
        );
        session
            .dispatch("content.find.open", &serde_json::json!({"pane": pane}))
            .expect("open");
        session
            .dispatch(
                "content.find.set",
                &serde_json::json!({"pane": pane, "query": "OPTS"}),
            )
            .expect("query");
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, session: &mut Session| {
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    theme::apply_to(ui.ctx(), &tokens);
                    egui::Frame::NONE.fill(tokens.panel).show(ui, |ui| {
                        fm_ui::content::show(ui, session, pane, &tokens);
                    });
                },
                session,
            );
        harness.set_size(egui::vec2(900.0, 260.0));
        settle_diff_find(&mut harness, pane);
        harness.get_by_label("opts, 1 of 6");
        harness.get_by_label("Whole words").click();
        harness.step();
        settle_diff_find(&mut harness, pane);
        harness.get_by_label("opts, 1 of 4");
        assert_eq!(
            harness
                .get_by_label("Whole words")
                .accesskit_node()
                .toggled(),
            Some(egui::accesskit::Toggled::True)
        );
        // Only what switches on and off has a state; an arrow is not "not pressed".
        for (name, state) in [
            ("Next match (Enter, F3)", None),
            ("Close (Esc)", None),
            ("Edit", None),
            ("Side by side (click for one column)", None),
            ("Find", Some(egui::accesskit::Toggled::True)),
            ("Wrap", Some(egui::accesskit::Toggled::False)),
            (
                "Ignore line endings - treat CRLF and LF as equal",
                Some(egui::accesskit::Toggled::False),
            ),
        ] {
            assert_eq!(
                harness.get_by_label(name).accesskit_node().toggled(),
                state,
                "{name}"
            );
        }
        harness.snapshot(format!("content_diff_find_words_{theme}"));
        harness.get_by_label("Regular expression").click();
        harness.step();
        harness
            .state_mut()
            .dispatch(
                "content.find.set",
                &serde_json::json!({"pane": pane, "query": "("}),
            )
            .expect("pattern");
        settle_diff_find(&mut harness, pane);
        assert!(
            harness
                .get_by_label("Next match (Enter, F3)")
                .accesskit_node()
                .is_disabled(),
            "nothing to step to"
        );
        harness.snapshot(format!("content_diff_find_invalid_{theme}"));
        harness
            .state_mut()
            .dispatch(
                "content.find.set",
                &serde_json::json!({"pane": pane, "query": "(old|added)"}),
            )
            .expect("pattern");
        harness.set_size(egui::vec2(460.0, 260.0));
        settle_diff_find(&mut harness, pane);
        harness.get_by_label("old(OPTSX);, 1 of 2");
        harness.snapshot(format!("content_diff_find_narrow_{theme}"));
        harness.get_by_label("Find").click();
        harness.run_steps(2);
        let open = harness.state().diffs_find(pane).is_some_and(|f| f.open);
        assert!(!open, "a second click closes it");
        results.extend_harness(&mut harness);
    }
}

#[test]
fn diff_find_reaches_the_last_of_many_matches_in_both_views() {
    use egui_kittest::kittest::Queryable;
    let lines = "x\n".repeat(12_000);
    for mode in ["split", "unified"] {
        let dir = tempfile::tempdir().expect("tmp");
        let (mut session, pane) =
            diff_session(dir.path(), "x\n", &format!("{lines}the end\n"), mode);
        session
            .dispatch("content.find.open", &serde_json::json!({"pane": pane}))
            .expect("open");
        session
            .dispatch(
                "content.find.set",
                &serde_json::json!({"pane": pane, "query": "x"}),
            )
            .expect("query");
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, session, pane, &tokens);
                },
                session,
            );
        harness.set_size(egui::vec2(900.0, 300.0));
        settle_diff_find(&mut harness, pane);
        harness.get_by_label("x, 1 of 12000");
        harness
            .get_by_label("Previous match (Shift+Enter, Shift+F3)")
            .click();
        harness.step();
        settle_diff_find(&mut harness, pane);
        harness.get_by_label("x, 12000 of 12000");
        let find = harness.state().diffs_find(pane).expect("find");
        assert_eq!(find.current_hit().map(|h| h.row), Some(11_999), "{mode}");
    }
}

#[test]
fn git_markers_in_listing_dark_light() {
    use fm_engine::git::Mark;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let dir = tempfile::tempdir().expect("tmp");
    let d = dir.path();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(d)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    for f in ["clean.txt", "edited.txt", "removed.txt"] {
        std::fs::write(d.join(f), "1\n").expect("write");
    }
    std::fs::create_dir(d.join("src")).expect("dir");
    std::fs::write(d.join("src/lib.rs"), "1\n").expect("write");
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "i"]);
    std::fs::write(d.join("edited.txt"), "2\n").expect("write");
    std::fs::write(d.join("src/lib.rs"), "2\n").expect("write");
    std::fs::remove_file(d.join("removed.txt")).expect("rm");
    std::fs::write(d.join("new.txt"), "n\n").expect("write");
    std::fs::write(d.join("staged.txt"), "s\n").expect("write");
    git(&["add", "staged.txt"]);
    for entry in std::fs::read_dir(d).expect("dir").flatten() {
        let path = entry.path();
        // Windows only changes times through a handle with write access, and opens a
        // folder only with FILE_FLAG_BACKUP_SEMANTICS; a read-only handle failed silently.
        let mut open = std::fs::OpenOptions::new();
        if path.is_dir() {
            open.read(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt as _;
                open.write(true).custom_flags(0x0200_0000);
            }
        } else {
            open.write(true);
        }
        let set = open
            .open(&path)
            .and_then(|f| f.set_modified(FIXED_MTIME + Duration::from_secs(86_400 * 365)));
        assert!(set.is_ok(), "fixed time for {}: {set:?}", path.display());
    }
    let uri = VfsUri::parse(&d.to_string_lossy()).expect("uri");
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = with_fixed_places(Session::new().expect("session"));
        session.layout.state_mut(1).expect("pane").location = uri.clone();
        session.submit_read(uri.clone()).expect("submit");
        wait_ready(&mut session, &uri);
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            session.poll();
            if session
                .git_view(&uri)
                .is_some_and(|st| st.mark_abs(&d.join("edited.txt")) == Some(Mark::Modified))
            {
                break;
            }
            assert!(Instant::now() < deadline, "git status never arrived");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                egui::Frame::NONE.fill(tokens.panel).show(ui, |ui| {
                    listing::show(ui, &mut session, 1, &tokens, true);
                });
            });
        harness.set_size(egui::vec2(640.0, 300.0));
        harness.run();
        harness.snapshot(format!("listing_git_markers_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn the_content_pin_names_what_it_shows_and_pins_it() {
    use egui_kittest::kittest::Queryable;
    let tokens = Tokens::dark();
    let (s, pane) = content_fixture("a.md", b"# Title", false);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(600.0, 420.0))
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, s, pane, &tokens);
            },
            s,
        );
    harness.run();
    harness
        .get_by_label_contains("Follows focus, now Files:")
        .click();
    harness.run();
    harness.run();
    harness.get_by_label_contains("Pinned to Files:");
    assert!(matches!(
        harness
            .state()
            .layout
            .state(pane)
            .expect("state")
            .content_source,
        fm_layout::ContentSource::Pane(_)
    ));
}

/// Hovering a Content pane's pin marks the pane it shows (and would pin) with an accent
/// outline and a large pin in its middle.
#[test]
fn hovering_the_content_pin_marks_its_pane_with_a_large_pin_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let (s, content) = content_fixture("a.md", b"# Title", false);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 420.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.columns(2, |cols| {
                            if let [left, right] = cols {
                                let _ = pane::show(left, s, 1, &tokens);
                                let _ = pane::show(right, s, content, &tokens);
                            }
                        });
                    });
                },
                s,
            );
        harness.run();
        harness
            .get_by_label_contains("Follows focus, now Files:")
            .hover();
        harness.run();
        harness.run();
        harness.snapshot(format!("content_pin_hover_{name}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn markdown_images_load_and_replace_their_placeholders() {
    use egui_kittest::kittest::Queryable;
    let doc = "![logo](l.svg)\n\n![hero](p.webp#gh-dark-mode-only)\n\n| a |\n|---|\n| ![cell](p.webp) |\n";
    let (mut s, pane) = content_fixture_with(
        "doc.md",
        doc.as_bytes(),
        false,
        &[
            (
                "p.webp",
                include_bytes!("../../../docs/screenshots/network-dark.webp"),
            ),
            ("l.svg", include_bytes!("../../../packaging/logo.svg")),
        ],
    );
    s.layout.focus_pane(pane).expect("focus");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(600.0, 400.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, s, pane, &tokens);
            },
            s,
        );
    let end = Instant::now() + Duration::from_secs(10);
    loop {
        harness.run_steps(2);
        let placeholders = harness.query_all_by_label_contains("[Image").count();
        if placeholders == 0 || Instant::now() > end {
            assert_eq!(
                placeholders,
                0,
                "images still placeholders; notice {:?}",
                harness.state().notice
            );
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn markdown_html_pictures_follow_the_theme() {
    use egui_kittest::kittest::Queryable;
    let doc = "<h1 align=\"center\">Centered Title</h1>\n\n<picture>\n  <source media=\"(prefers-color-scheme: dark)\" srcset=\"p.webp\">\n  <img src=\"missing-light.webp\" alt=\"hero\">\n</picture>\n\n<table>\n  <tr>\n    <td>\n      <picture>\n        <source media=\"(prefers-color-scheme: dark)\" srcset=\"p.webp\">\n        <img src=\"missing-light.webp\" alt=\"cell\" width=\"120\">\n      </picture>\n    </td>\n  </tr>\n</table>\n";
    let run = |tokens: Tokens, settle: bool| {
        let (mut s, pane) = content_fixture_with(
            "doc.md",
            doc.as_bytes(),
            false,
            &[(
                "p.webp",
                include_bytes!("../../../docs/screenshots/network-dark.webp"),
            )],
        );
        s.layout.focus_pane(pane).expect("focus");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(600.0, 500.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        let start = Instant::now();
        loop {
            harness.run_steps(2);
            let placeholders = harness.query_all_by_label_contains("[Image").count();
            let settled = if settle {
                start.elapsed() > Duration::from_millis(1500)
            } else {
                placeholders == 0 || start.elapsed() > Duration::from_secs(10)
            };
            if settled {
                return (
                    placeholders,
                    harness
                        .query_all_by_label_contains("Centered Title")
                        .count(),
                );
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    };
    let (dark_placeholders, title) = run(Tokens::dark(), false);
    assert_eq!(title, 1, "centered heading text is rendered, not markup");
    assert_eq!(dark_placeholders, 0, "dark theme loads the dark source");
    let (light_placeholders, _) = run(Tokens::light(), true);
    assert_eq!(
        light_placeholders, 2,
        "light theme uses the missing fallback"
    );
}

#[test]
fn markdown_html_readme_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let doc = "<p align=\"center\">\n  <img src=\"l.svg\" alt=\"logo\" width=\"96\">\n</p>\n\n<h1 align=\"center\">Product</h1>\n\n<p align=\"center\">\n  A multi-pane file manager.<br>\n  Native <code>egui</code> UI.\n</p>\n\n<p align=\"center\">\n  <a href=\"a.md\">Website</a> &middot;\n  <a href=\"b.md\">Download</a>\n</p>\n\n<picture>\n  <source media=\"(prefers-color-scheme: dark)\" srcset=\"n-dark.webp\">\n  <img src=\"n-light.webp\" alt=\"hero\">\n</picture>\n\n<table>\n  <tr>\n    <td>\n      <picture>\n        <source media=\"(prefers-color-scheme: dark)\" srcset=\"n-dark.webp\">\n        <img src=\"n-light.webp\" alt=\"one\">\n      </picture>\n    </td>\n    <td>\n      <picture>\n        <source media=\"(prefers-color-scheme: dark)\" srcset=\"n-dark.webp\">\n        <img src=\"n-light.webp\" alt=\"two\">\n      </picture>\n    </td>\n  </tr>\n</table>\n";
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (mut s, pane) = content_fixture_with(
            "a-readme.md",
            doc.as_bytes(),
            false,
            &[
                (
                    "n-dark.webp",
                    include_bytes!("../../../docs/screenshots/network-dark.webp"),
                ),
                (
                    "n-light.webp",
                    include_bytes!("../../../docs/screenshots/network-light.webp"),
                ),
                ("l.svg", include_bytes!("../../../packaging/logo.svg")),
            ],
        );
        s.layout.focus_pane(pane).expect("focus");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 1000.0))
            .renderer(renderer)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        let end = Instant::now() + Duration::from_secs(10);
        loop {
            harness.run_steps(2);
            use egui_kittest::kittest::Queryable;
            let placeholders = harness.query_all_by_label_contains("[Image").count();
            if placeholders == 0 || Instant::now() > end {
                break;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(4);
        harness.snapshot(format!("markdown_html_readme_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Files dragged over the Media pane: the player says "Play now", the playlist "Add to
/// playlist" (change `media-open-and-play-ux`, task 4.2a).
#[test]
fn media_drop_zones_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for zone in ["player", "playlist"] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut s = Session::new().expect("session");
            s.dispatch(
                "media.enqueue",
                &serde_json::json!({"uris": ["/music/One.mp3", "/music/Two.mp3", "/music/Three.mp3"]}),
            )
            .expect("enqueue");
            s.media.reveal = None;
            let pane = s.media_pane().expect("media");
            let mut harness = Harness::builder()
                .with_size(egui::vec2(640.0, 480.0))
                .renderer(renderer)
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        egui::CentralPanel::default()
                            .show(ui, |ui| fm_ui::media::show(ui, s, pane, &tokens));
                        let rect = ui.max_rect();
                        fm_ui::dnd::finish_media(ui.ctx(), s, rect, &tokens);
                    },
                    s,
                );
            harness.run();
            let away = egui::pos2(320.0, 470.0);
            harness.hover_at(away);
            harness.drag_at(away);
            harness.run();
            egui::DragAndDrop::set_payload(
                &harness.ctx,
                fm_ui::dnd::DragPayload {
                    sources: vec![VfsUri::parse("/music/New.mp3").expect("uri")],
                    origin: 1,
                },
            );
            let at = match zone {
                "player" => egui::pos2(320.0, 40.0),
                _ => harness.get_by_label("Two").rect().center(),
            };
            harness.hover_at(at);
            harness.run();
            harness.run();
            harness.snapshot(format!("media_drop_{zone}_{theme}"));
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn dialog_picker_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        for dir in ["/s/Documents", "/s/Music", "/s/Photos"] {
            mem.mkdirs_str(dir).expect("mkdirs");
        }
        let mut session = test_session();
        session.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        session.backends.register(Arc::new(mem));
        session
            .dispatch(
                "picker.open",
                &serde_json::json!({"purpose": "sync.left", "kind": "folder",
                    "title": "Choose the source folder", "start": "/s"}),
            )
            .expect("picker");
        session
            .dispatch("picker.navigate", &serde_json::json!({"uri": "/s"}))
            .expect("navigate");
        session
            .dispatch("picker.select", &serde_json::json!({"uri": "/s/Photos"}))
            .expect("select");
        wait_until(&mut session, |s| {
            s.picker.as_ref().is_some_and(|p| {
                matches!(s.dirs.state(&p.folder), fm_engine::DirState::Ready { .. })
            })
        });
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(960.0, 640.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::picker::show(ui.ctx(), &mut session, &tokens);
            });
        harness.run();
        harness.run_steps(3);
        harness.snapshot(format!("dialog_picker_{theme}"));
        results.extend_harness(&mut harness);
    }
}

const TABLE_CSV: &[u8] = b"Code,Country,Rate,Note\n\"NL-high\",NL,21.0000,\"standard\"\n\"NL-low\",NL,9.0000,\"food\nbooks\"\nBE,BE,21.0000,\nDE,DE,19.0000,\"Mehrwertsteuer\"\nAT,AT,20.0000,\nFR,FR,20.0000,\"TVA normal\"\n";

/// Poll until the table's background work (index, view job, rows) settles.
fn settle_table(h: &mut Harness<'_, Session>, pane: u64) {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut quiet = 0;
    while quiet < 4 {
        h.state_mut().poll();
        h.step();
        std::thread::sleep(Duration::from_millis(10));
        let busy = h
            .state()
            .content_slot(pane)
            .and_then(|slot| slot.table())
            .is_none_or(|t| t.is_busy());
        quiet = if busy { 0 } else { quiet + 1 };
        assert!(Instant::now() < deadline, "table never settled");
    }
    h.run_steps(2);
}

/// CSV opens as a table: header, row numbers, right-aligned numbers, a multi-line cell
/// marker and the filter bar, in both themes.
#[test]
fn table_content_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (session, pane) = content_fixture("rates.csv", TABLE_CSV, false);
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(760.0, 360.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, session, pane, &tokens);
                },
                session,
            );
        settle_table(&mut h, pane);
        h.state_mut()
            .dispatch(
                "content.table.select",
                &serde_json::json!({ "pane": pane, "row": 1, "column": 3 }),
            )
            .expect("select");
        settle_table(&mut h, pane);
        results.add(h.try_snapshot(format!("content_table_{theme}")));
    }
}

/// Clicking a header sorts; the filter bar's conditions narrow the rows; the Record
/// panel shows the selected row in full.
#[test]
fn table_header_sorts_and_record_shows_the_row() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let (session, pane) = content_fixture("rates.csv", TABLE_CSV, false);
    let tokens = Tokens::light();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .with_size(egui::vec2(900.0, 420.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(egui::Theme::Light);
                fm_ui::content::show(ui, session, pane, &tokens);
            },
            session,
        );
    settle_table(&mut h, pane);
    let table = |h: &Harness<'_, Session>| {
        let slot = h.state().content_slot(pane).expect("slot");
        let t = slot.table().expect("table");
        (t.sort.clone(), t.row_count(), t.record, t.selected)
    };
    h.get_by_label("Sort by Rate").click();
    settle_table(&mut h, pane);
    let (sort, rows, _, _) = table(&h);
    assert_eq!(sort.len(), 1);
    assert_eq!((sort[0].column, sort[0].descending), (2, false));
    assert_eq!(rows, 6);
    h.get_by_label("Sort by Rate").click();
    settle_table(&mut h, pane);
    assert!(table(&h).0[0].descending);
    let first = h
        .state()
        .content_slot(pane)
        .and_then(|s| s.table())
        .and_then(|t| t.row(0))
        .map(|(_, r)| r.cell(0).to_string());
    assert!(
        matches!(first.as_deref(), Some("NL-high" | "BE")),
        "{first:?}"
    );
    h.get_by_label("Sort by Rate").click();
    settle_table(&mut h, pane);
    assert!(table(&h).0.is_empty(), "third click returns to file order");
    h.state_mut()
        .dispatch(
            "content.table.condition.add",
            &serde_json::json!({ "pane": pane, "column": 2, "op": "greater", "value": "20" }),
        )
        .expect("condition");
    settle_table(&mut h, pane);
    assert_eq!(table(&h).1, 2);
    h.get_by_label_contains("Rate greater than 20");
    h.get_by_label_contains("Rate greater than 20").click();
    settle_table(&mut h, pane);
    assert_eq!(table(&h).1, 6, "the chip removes its condition");
    // Double-click a cell: it is selected and the Record panel opens.
    let rect = h.get_by_label("Sort by Note").rect();
    let at = egui::pos2(rect.center().x, rect.max.y + 30.0);
    h.input_mut().events.push(egui::Event::PointerMoved(at));
    for _ in 0..2 {
        for pressed in [true, false] {
            h.input_mut().events.push(egui::Event::PointerButton {
                pos: at,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
        }
    }
    settle_table(&mut h, pane);
    let (_, _, record, selected) = table(&h);
    assert!(record, "double-click opens the Record panel");
    assert_eq!(selected.map(|(_, c)| c), Some(3));
    h.get_by_label_contains("Row ");
}

/// Dragging over cells selects a block, the row numbers select whole rows, Ctrl+A selects
/// everything and Ctrl+C copies the block as tab-separated text.
#[test]
fn table_drag_selects_a_block_and_copies_it() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (session, pane) = content_fixture("rates.csv", TABLE_CSV, false);
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(760.0, 360.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, session, pane, &tokens);
                },
                session,
            );
        settle_table(&mut h, pane);
        let sel = |h: &Harness<'_, Session>| {
            h.state()
                .content_slot(pane)
                .and_then(|s| s.table())
                .and_then(|t| t.sel)
        };
        let code = h.get_by_label("Sort by Code").rect();
        let country = h.get_by_label("Sort by Country").rect();
        let from = egui::pos2(code.center().x, code.max.y + 12.0);
        let to = egui::pos2(country.center().x, code.max.y + 12.0 + 46.0);
        h.drag_at(from);
        h.run();
        h.hover_at(to);
        h.run();
        h.drop_at(to);
        settle_table(&mut h, pane);
        let block = sel(&h).expect("a block is selected");
        assert!(block.r1 > block.r0 && block.c1 > block.c0, "{block:?}");
        settle_table(&mut h, pane);
        results.add(h.try_snapshot(format!("content_table_block_{theme}")));

        h.state_mut().layout.focus_pane(pane).expect("focus");
        h.run_steps(3);
        h.input_mut().events.push(egui::Event::Copy);
        settle_table(&mut h, pane);
        let copied = h.state_mut().clipboard_out.take().expect("copied text");
        assert_eq!(copied.lines().count() as u64, block.r1 - block.r0 + 1);
        assert!(copied.lines().all(|l| l.contains('\t')), "{copied:?}");

        h.state_mut()
            .dispatch(
                "content.table.select",
                &serde_json::json!({ "whole": "all" }),
            )
            .expect("all");
        assert!(sel(&h).is_some_and(|s| s.whole_rows() && s.whole_columns()));
    }
}

/// Finding 13: a filter that leaves few rows from far down the file keeps the row-number
/// column wide enough for those numbers ("1,195"), so they are not cut on the left.
#[test]
fn filtered_table_row_numbers_keep_their_width() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut csv = String::from("id,name\n");
    for i in 1..=1200 {
        csv.push_str(&format!("{i},item {i}\n"));
    }
    let (session, pane) = content_fixture("many.csv", csv.as_bytes(), false);
    let tokens = Tokens::light();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .with_size(egui::vec2(700.0, 360.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(egui::Theme::Light);
                fm_ui::content::show(ui, session, pane, &tokens);
            },
            session,
        );
    settle_table(&mut h, pane);
    let data_left = |h: &Harness<'_, Session>| h.get_by_label("Sort by id").rect().min.x;
    let unfiltered = data_left(&h);
    h.state_mut()
        .dispatch(
            "content.table.condition.add",
            &serde_json::json!({ "pane": pane, "column": 0, "op": "greater", "value": "1190" }),
        )
        .expect("condition");
    settle_table(&mut h, pane);
    let rows = h
        .state()
        .content_slot(pane)
        .and_then(|s| s.table())
        .map(|t| t.row_count());
    assert_eq!(rows, Some(10));
    let filtered = data_left(&h);
    assert!(
        filtered >= unfiltered - 0.5,
        "row numbers narrowed from {unfiltered} to {filtered}"
    );
}

/// Inside an encrypted zip: the two encrypted files carry a padlock, the plain one none
/// (add-archive-vfs 7.6/7.7).
#[test]
fn encrypted_zip_listing_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.put_file_at(
            &VfsUri::parse("/home/alice/locked.zip").expect("uri"),
            include_bytes!("fixtures/locked.zip"),
            FIXED_MTIME,
        )
        .expect("put");
        let mut s = with_fixed_places(Session::new().expect("session"));
        s.backends.register(Arc::new(mem));
        s.dispatch(
            "archive.enter",
            &serde_json::json!({"uri": "/home/alice/locked.zip"}),
        )
        .expect("enter");
        let root = s.layout.state(1).expect("pane").location.clone();
        wait_ready(&mut s, &root);
        let docs = root.join("docs").expect("docs");
        s.dispatch("nav.open", &serde_json::json!(docs.to_string()))
            .expect("docs");
        wait_ready(&mut s, &docs);
        let mut session = s;
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(640.0, 260.0));
        harness.run();
        harness.snapshot(format!("archive_encrypted_listing_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Inside an archive with staged changes: the unsaved bar with its list of changes above
/// the listing (add-archive-vfs D8).
#[test]
fn archive_unsaved_bar_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.put_file_at(
            &VfsUri::parse("/home/alice/locked.zip").expect("uri"),
            include_bytes!("fixtures/locked.zip"),
            FIXED_MTIME,
        )
        .expect("put");
        let mut s = with_fixed_places(Session::new().expect("session"));
        s.backends.register(Arc::new(mem));
        s.dispatch(
            "archive.enter",
            &serde_json::json!({"uri": "/home/alice/locked.zip"}),
        )
        .expect("enter");
        let root = s.layout.state(1).expect("pane").location.clone();
        wait_ready(&mut s, &root);
        let vfs = s.backends.require(&root).expect("backend");
        vfs.create_dir(&root.join("drafts").expect("d"))
            .expect("mkdir");
        vfs.remove(
            &root
                .join("docs")
                .and_then(|d| d.join("notes.txt"))
                .expect("n"),
        )
        .expect("rm");
        s.dispatch(
            "archive.changes",
            &serde_json::json!({"uri": root.to_string()}),
        )
        .expect("changes");
        // The listing of docs/ (zip times only; a new folder would show today's date).
        let docs = root.join("docs").expect("docs");
        s.dispatch("nav.open", &serde_json::json!(docs.to_string()))
            .expect("docs");
        wait_ready(&mut s, &docs);
        let mut session = s;
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(640.0, 300.0));
        harness.run();
        harness.snapshot(format!("archive_unsaved_bar_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// A folder with a split 7z and a spanned zip: every part in the archive colour, later
/// parts naming their part number (add-archive-vfs 7.6/7.7).
#[test]
fn split_archive_parts_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        for name in [
            "backup.7z.001",
            "backup.7z.002",
            "backup.7z.003",
            "site.z01",
            "site.zip",
            "notes.txt",
        ] {
            mem.put_file_at(
                &VfsUri::parse(&format!("/home/alice/{name}")).expect("uri"),
                &[0u8; 2048],
                FIXED_MTIME,
            )
            .expect("put");
        }
        let mut s = test_session();
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/home/alice").expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("submit");
        wait_ready(&mut s, &uri);
        let mut session = s;
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let _ = pane::show(ui, &mut session, 1, &tokens);
        });
        harness.set_size(egui::vec2(900.0, 360.0));
        harness.run();
        harness.snapshot(format!("archive_split_parts_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// An encrypted zip selected in the Content pane: the archive card (add-archive-vfs 7.5/7.7).
#[test]
fn archive_content_card_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let (session, pane) =
            content_fixture("locked.zip", include_bytes!("fixtures/locked.zip"), false);
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(520.0, 340.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::content::show(ui, session, pane, &tokens);
                },
                session,
            );
        h.run();
        h.run_steps(3);
        h.snapshot(format!("archive_content_card_{theme}"));
        results.extend_harness(&mut h);
    }
}

/// Compress To… with a password, hidden names and parts of a given size
/// (add-archive-vfs 7.7).
#[test]
fn compress_dialog_password_and_split_dark_light() {
    use fm_ui::dialogs::{Dialog, Dialogs};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let dir = VfsUri::parse("/home/alice").expect("uri");
        let mut form = fm_ui::compress_dialog::CompressForm::new(vec![
            dir.join("notes.txt").expect("uri"),
            dir.join("docs").expect("uri"),
        ])
        .expect("form");
        form.format = 1;
        form.encrypt = true;
        form.split = true;
        form.part_mib = "650".into();
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = fixture_session();
        let mut dialogs = Dialogs::default();
        dialogs.request(Dialog::Compress(Box::new(form)));
        let mut h = Harness::builder()
            .with_accessibility_check(false)
            .with_size(egui::vec2(520.0, 480.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                dialogs.show(ui.ctx(), &mut session, &tokens);
            });
        h.run();
        h.run_steps(3);
        h.snapshot(format!("dialog_compress_password_split_{theme}"));
        results.extend_harness(&mut h);
    }
}

/// The password card an Extract job parks on (add-archive-vfs 7.7).
#[test]
fn archive_password_dialog_dark_light() {
    use fm_ui::dialogs::Dialogs;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let dir = tempfile::tempdir().expect("tmp");
        let zip = dir.path().join("locked.zip");
        std::fs::write(&zip, include_bytes!("fixtures/locked.zip")).expect("fixture");
        let mut s = Session::new().expect("session");
        let uri = VfsUri::parse(&zip.to_string_lossy()).expect("uri");
        s.dispatch(
            "archive.extract",
            &serde_json::json!({"uri": uri.to_string()}),
        )
        .expect("extract");
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.archives.password_ask.is_none() {
            s.poll();
            assert!(Instant::now() < deadline, "no password ask");
            std::thread::sleep(Duration::from_millis(2));
        }
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut dialogs = Dialogs::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(480.0, 240.0))
            .renderer(renderer)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    dialogs.show(ui.ctx(), s, &tokens);
                },
                s,
            );
        h.run();
        h.run_steps(3);
        h.snapshot(format!("dialog_archive_password_{theme}"));
        results.extend_harness(&mut h);
    }
}

#[test]
fn edit_is_enabled_for_rendered_text_contents_and_off_for_pictures() {
    use egui_kittest::kittest::{NodeT, Queryable};
    for (name, bytes, editable) in [
        ("notes.md", &b"# Title\n\nText"[..], true),
        ("hwinfo.lo.CSV", &b"a,b\n1,2\n3,4\n"[..], true),
        ("app.log", &b"2026-10-30T12:00:00Z INFO ready\n"[..], true),
        ("plain.txt", &b"words"[..], true),
        ("pixel.png", &b"\x89PNG\r\n\x1a\n"[..], false),
    ] {
        let (s, pane) = content_fixture(name, bytes, false);
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(1000.0, 420.0))
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run();
        let disabled = harness.get_by_label("Edit").accesskit_node().is_disabled();
        assert_eq!(!disabled, editable, "{name}: Edit enabled = {editable}");
    }
}

/// Back in the folder of an archive with staged changes: the archive file is marked in
/// the editing colour with a dot, and Show Archive Changes (from its context menu) opens
/// the list in a window, since no unsaved bar is on screen.
#[test]
fn archive_unsaved_file_and_changes_window_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let mem = MemFs::new();
        mem.put_file_at(
            &VfsUri::parse("/home/alice/locked.zip").expect("uri"),
            include_bytes!("fixtures/locked.zip"),
            FIXED_MTIME,
        )
        .expect("put");
        let mut s = with_fixed_places(Session::new().expect("session"));
        s.backends.register(Arc::new(mem));
        s.dispatch(
            "archive.enter",
            &serde_json::json!({"uri": "/home/alice/locked.zip"}),
        )
        .expect("enter");
        let root = s.layout.state(1).expect("pane").location.clone();
        wait_ready(&mut s, &root);
        let vfs = s.backends.require(&root).expect("backend");
        vfs.create_dir(&root.join("drafts").expect("d"))
            .expect("mkdir");
        let home = VfsUri::parse("/home/alice").expect("home");
        s.dispatch("nav.open", &serde_json::json!(home.to_string()))
            .expect("up");
        wait_ready(&mut s, &home);
        // The tree reaches the archive's row too (marked as unsaved there as well).
        for dir in ["/", "/home"] {
            let dir = VfsUri::parse(dir).expect("dir");
            s.ensure_read(dir.clone()).expect("read");
            wait_ready(&mut s, &dir);
        }
        s.dispatch(
            "archive.changes",
            &serde_json::json!({"uri": root.to_string()}),
        )
        .expect("changes");
        let mut session = s;
        let mut dialogs = fm_ui::dialogs::Dialogs::default();
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            let _ = pane::show(ui, &mut session, 1, &tokens);
            dialogs.show(ui.ctx(), &mut session, &tokens);
        });
        harness.set_size(egui::vec2(900.0, 520.0));
        harness.run();
        // Let the window's fade-in finish.
        for _ in 0..30 {
            harness.step();
        }
        harness.snapshot(format!("archive_unsaved_file_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Every file-kind glyph at list, tile and large-tile sizes: one drawing language at all sizes.
#[test]
fn file_kind_glyphs_dark_light() {
    use fm_ui::filetype::{Kind, paint};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            let rect = ui.max_rect();
            ui.painter().rect_filled(rect, 0.0, tokens.bg);
            let kinds = [
                Kind::Folder,
                Kind::Image,
                Kind::Audio,
                Kind::Video,
                Kind::Code,
                Kind::Document,
                Kind::Data,
                Kind::Archive,
                Kind::Other,
            ];
            for (row, size) in [14.0_f32, 24.0, 48.0, 80.0].into_iter().enumerate() {
                let y = rect.top() + [20.0, 56.0, 110.0, 195.0][row];
                for (col, kind) in kinds.into_iter().enumerate() {
                    let x = rect.left() + 50.0 + col as f32 * 100.0;
                    paint(
                        ui.painter(),
                        kind,
                        egui::pos2(x, y),
                        size,
                        tokens.kind.of(kind),
                    );
                }
            }
        });
        harness.set_size(egui::vec2(950.0, 260.0));
        harness.run();
        harness.snapshot(format!("file_kind_glyphs_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// By default long file names wrap under their tiles instead of ending in an ellipsis.
#[test]
fn thumbnail_full_names_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/docs/a-quite-long-folder-name-for-a-tile")
            .expect("mkdirs");
        for name in [
            "short.txt",
            "2026-02-27-categories-export-for-akeneo-final.xlsx",
            "archive-2026-backup.zip",
        ] {
            mem.put_str(&format!("/home/alice/docs/{name}"), b"x")
                .expect("put");
        }
        let mut session = with_fixed_places(Session::new().expect("session"));
        session.backends.register(Arc::new(mem));
        let pane = in_thumbnails(&mut session, "/home/alice/docs");
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(700.0, 420.0))
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    let _ = listing::show(ui, session, pane, &tokens, true);
                },
                session,
            );
        h.run_steps(6);
        h.snapshot(format!("thumbnail_full_names_{theme}"));
        results.extend_harness(&mut h);
    }
}

/// The Console panel: an info row, a warning, an error with an expanded detail, filters visible.
#[test]
fn console_panel_dark_light() {
    use fm_engine::console::{Level, Source};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        session.file_time_zone = jiff::tz::TimeZone::UTC;
        let t0 = jiff::Timestamp::from_second(1_764_750_000).expect("time");
        let log = &mut session.console;
        log.push_at(
            t0,
            Source::Job,
            Level::Info,
            "Copy 3 items to /work/out: 3 done, 0 skipped, 0 failed",
            None,
        );
        log.push_at(
            t0,
            Source::Sync,
            Level::Info,
            "Sync Photos finished: 12 copied, 0 failed",
            Some("copied to right: 2026/a.jpg\ncopied to right: 2026/b.jpg".into()),
        );
        log.push_at(
            t0,
            Source::Sftp,
            Level::Warn,
            "Connection to sftp://me@host was lost",
            None,
        );
        log.push_at(
            t0,
            Source::Sftp,
            Level::Error,
            "Could not connect to sftp://me@host: host key changed",
            None,
        );
        log.open = true;
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 240.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::console::panel(ui, &mut session, &tokens);
            });
        harness.run();
        harness.snapshot(format!("console_panel_{name}"));
        results.extend_harness(&mut harness);
    }
}

/// The status-bar Console icon, closed and open, dark and light.
#[test]
fn console_button_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (name, tokens) in [("dark", Tokens::dark()), ("light", Tokens::light())] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = Session::new().expect("session");
        let mut harness = Harness::builder()
            .with_size(egui::vec2(90.0, 30.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                ui.horizontal(|ui| {
                    session.console.open = false;
                    fm_ui::console::status_button(ui, &mut session, &tokens);
                    session.console.open = true;
                    fm_ui::console::status_button(ui, &mut session, &tokens);
                });
            });
        harness.run();
        harness.snapshot(format!("console_button_{name}"));
        results.extend_harness(&mut harness);
    }
}

/// A repository with a staged edit, an edit not yet staged, and new files in two folders.
fn git_fixture() -> (tempfile::TempDir, Session, u64) {
    git_fixture_with(|_| {})
}

/// [`git_fixture`], with `branches` run (as git argument lists) right after the first commit.
fn git_fixture_with(branches: impl FnOnce(&dyn Fn(&[&str]))) -> (tempfile::TempDir, Session, u64) {
    let dir = tempfile::tempdir().expect("tmp");
    let root = dir.path();
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(root)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::create_dir_all(root.join("src/ui")).expect("dirs");
    std::fs::write(root.join("README.md"), "one\n").expect("write");
    std::fs::write(root.join("src/main.rs"), "fn main() {}\n").expect("write");
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    branches(&git);
    std::fs::write(root.join("README.md"), "two\n").expect("write");
    git(&["add", "README.md"]);
    std::fs::write(root.join("src/main.rs"), "fn main() { run(); }\n").expect("write");
    std::fs::write(root.join("src/ui/panel.rs"), "// new\n").expect("write");
    std::fs::write(root.join("notes.txt"), "todo\n").expect("write");

    let mut session = Session::new().expect("session");
    let files = session.layout.focused();
    let uri = VfsUri::parse(&root.to_string_lossy()).expect("uri");
    session.layout.state_mut(files).expect("pane").navigate(uri);
    session
        .dispatch("git.panel.show", &serde_json::Value::Null)
        .expect("show");
    let pane = session.layout.focused();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        session.poll();
        if let fm_engine::git_panel::Target::Repo(repo) = session.git_panel_target(pane)
            && session
                .git_panel_status(&repo)
                .is_some_and(|st| st.changes.len() >= 4)
        {
            session.poll();
            break;
        }
        assert!(Instant::now() < deadline, "repository never loaded");
        std::thread::sleep(Duration::from_millis(10));
    }
    (dir, session, pane)
}

/// A file moved outside git is one Renamed row under Changes, with its old path after the
/// arrow, instead of a deletion plus an unversioned file.
#[test]
fn git_pane_shows_a_moved_file_as_one_row() {
    let _gpu = lock_gpu();
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let (dir, mut session, pane) = git_fixture();
    let root = std::fs::canonicalize(dir.path()).expect("canonical");
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(["-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&root)
            .output()
            .expect("git runs");
        assert!(out.status.success(), "git {args:?}");
    };
    std::fs::write(root.join("LICENSE"), "Permission is granted.\n".repeat(20)).expect("write");
    git(&["add", "LICENSE"]);
    git(&["commit", "-q", "-m", "licence"]);
    std::fs::create_dir_all(root.join("docs")).expect("mkdir");
    std::fs::rename(root.join("LICENSE"), root.join("docs/LICENSE")).expect("move");
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        session
            .dispatch("git.refresh", &serde_json::json!({}))
            .expect("refresh");
        session.poll();
        if session.git_panel_status(&root).is_some_and(|st| {
            st.changes
                .iter()
                .any(|c| &*c.path == "docs/LICENSE" && c.from.as_deref() == Some("LICENSE"))
        }) {
            session.poll();
            break;
        }
        assert!(Instant::now() < deadline, "the move never showed");
        std::thread::sleep(Duration::from_millis(20));
    }
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            ui.ctx().set_theme(egui::Theme::Dark);
            fm_ui::git_panel::show(ui, &mut session, pane, &tokens);
        });
    harness.set_size(egui::vec2(420.0, 480.0));
    harness.run();
    harness.snapshot("pane_git_moved_file");
    drop(dir);
}

/// The Git pane: grouped changes with some rows ticked, one selected, and the commit box.
#[test]
fn git_pane_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane) = git_fixture();
        let repo = std::fs::canonicalize(dir.path()).expect("canonical");
        let repo = repo.to_string_lossy().to_string();
        session
            .dispatch(
                "git.check",
                &serde_json::json!({"repo": repo, "group": "changes", "paths": ["src/main.rs"]}),
            )
            .expect("check");
        session
            .dispatch(
                "git.select",
                &serde_json::json!({"repo": repo, "group": "staged", "path": "README.md"}),
            )
            .expect("select");
        *session.git_panel.message_mut(std::path::Path::new(&repo)) = "Wire the panel".to_string();
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::git_panel::show(ui, &mut session, pane, &tokens);
            });
        harness.set_size(egui::vec2(420.0, 480.0));
        harness.run();
        harness.snapshot(format!("pane_git_{theme}"));
        results.extend_harness(&mut harness);
        drop(dir);
    }
}

/// The Ignored group unfolded, each row with the rule that ignores it, and the question
/// when an ignored file is about to be staged.
#[test]
fn git_pane_ignored_files_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane) = git_fixture();
        let root = std::fs::canonicalize(dir.path()).expect("canonical");
        std::fs::write(root.join(".gitignore"), "# build output\n/build/\n*.log\n").expect("w");
        std::fs::create_dir_all(root.join("build")).expect("mkdir");
        std::fs::write(root.join("build/app.bin"), "x").expect("w");
        std::fs::write(root.join("src/debug.log"), "l").expect("w");
        let repo = root.to_string_lossy().to_string();
        let deadline = Instant::now() + Duration::from_secs(20);
        while session
            .git_panel_status(&root)
            .is_none_or(|st| st.ignored.len() < 2)
        {
            let _ = session.dispatch("git.refresh", &serde_json::json!({"repo": repo}));
            session.poll();
            assert!(Instant::now() < deadline, "ignored files never listed");
            std::thread::sleep(Duration::from_millis(20));
        }
        session.poll();
        session
            .dispatch(
                "git.collapse",
                &serde_json::json!({"group": "ignored", "on": false}),
            )
            .expect("unfold");
        // The other groups folded, so the Ignored rows are in the picture.
        for group in ["staged", "changes", "unversioned"] {
            session
                .dispatch(
                    "git.collapse",
                    &serde_json::json!({"group": group, "on": true}),
                )
                .expect("fold");
        }
        session
            .dispatch(
                "git.check",
                &serde_json::json!({"repo": repo, "group": "ignored", "paths": ["src/debug.log"]}),
            )
            .expect("check");
        session
            .dispatch("git.stage", &serde_json::json!({"repo": repo}))
            .expect("stage");
        assert!(matches!(
            session.git_panel.get(&root).and_then(|p| p.confirm.clone()),
            Some(fm_engine::git_panel::Confirm::StageIgnored { .. })
        ));
        git_pane_snapshot(
            session,
            pane,
            tokens,
            renderer,
            format!("pane_git_ignored_{theme}"),
            &mut results,
        );
        drop(dir);
    }
}

/// Ticking a row and pressing Stage goes through the commands and moves it to Staged.
#[test]
fn git_pane_ticks_and_stages_through_commands() {
    use egui_kittest::kittest::Queryable;
    let (dir, session, pane) = git_fixture();
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder().build_ui_state(
        move |ui, session: &mut Session| {
            theme::apply_to(ui.ctx(), &tokens);
            session.poll();
            fm_ui::git_panel::show(ui, session, pane, &tokens);
        },
        session,
    );
    harness.set_size(egui::vec2(420.0, 480.0));
    harness.run();
    harness.get_by_label("Select notes.txt").click();
    harness.run();
    assert!(
        harness
            .state()
            .git_panel
            .get(&repo)
            .is_some_and(|p| p.is_checked(fm_engine::git_panel::Group::Unversioned, "notes.txt"))
    );
    harness.get_by_label("Stage").click();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.run();
        let staged = harness
            .state_mut()
            .git_panel_status(&repo)
            .is_some_and(|st| {
                st.changes
                    .iter()
                    .any(|c| &*c.path == "notes.txt" && c.staged.is_some())
            });
        if staged {
            break;
        }
        assert!(Instant::now() < deadline, "notes.txt was never staged");
        std::thread::sleep(Duration::from_millis(20));
    }
    // The result shows in a bar above the commit box.
    harness.run();
    harness.get_by_label_contains("Staged 1 file");
}

/// Typing in the focused Git pane opens its filter: only matching paths stay, a group's
/// checkbox ticks only what it shows, checked files the filter hides stay checked and are
/// counted above the commit buttons, and Esc brings every row back.
#[test]
fn git_pane_filter_narrows_rows_and_keeps_checks() {
    use egui_kittest::kittest::Queryable;
    use fm_engine::git_panel::Group;
    let (dir, mut session, pane) = git_fixture();
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    let repo_arg = repo.to_string_lossy().to_string();
    session
        .dispatch(
            "git.check",
            &serde_json::json!({"repo": repo_arg, "group": "changes", "paths": ["src/main.rs"]}),
        )
        .expect("check");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder().build_ui_state(
        move |ui, session: &mut Session| {
            theme::apply_to(ui.ctx(), &tokens);
            session.poll();
            fm_ui::git_panel::show(ui, session, pane, &tokens);
        },
        session,
    );
    harness.set_size(egui::vec2(420.0, 480.0));
    harness.run();
    assert!(
        harness.query_by_label("Filter").is_none(),
        "no bar until typed"
    );
    // A leading space does not open the filter.
    harness.event(egui::Event::Text(" ".into()));
    harness.run();
    assert!(harness.query_by_label("Filter").is_none());
    harness.event(egui::Event::Text("not".into()));
    harness.run_steps(3);
    assert_eq!(
        harness
            .state()
            .layout
            .state(pane)
            .expect("pane")
            .git
            .filter
            .as_deref(),
        Some("not")
    );
    use egui_kittest::kittest::NodeT as _;
    // What a screen reader gets: a text field named Filter, and a count it says as it changes.
    assert_eq!(
        harness.get_by_label("Filter").accesskit_node().role(),
        egui::accesskit::Role::TextInput
    );
    assert_eq!(
        harness
            .get_by_label_contains("1 shown")
            .accesskit_node()
            .live(),
        egui::accesskit::Live::Polite
    );
    assert!(harness.query_by_label("Select notes.txt").is_some());
    assert!(
        harness.query_by_label("Select src/main.rs").is_none(),
        "src/main.rs is hidden"
    );
    harness.get_by_label("Unversioned Files, 1 of 2");
    harness.get_by_label_contains("1 checked file is hidden by the filter");
    // The group's checkbox ticks only the row it shows.
    harness.get_by_label("Select Unversioned Files").click();
    harness.run();
    {
        let panel = harness.state().git_panel.get(&repo).expect("panel");
        assert!(panel.is_checked(Group::Unversioned, "notes.txt"));
        assert!(!panel.is_checked(Group::Unversioned, "src/ui/"));
        assert!(
            panel.is_checked(Group::Changes, "src/main.rs"),
            "hidden check kept"
        );
    }
    // Nothing matches: says so.
    harness
        .state_mut()
        .dispatch("view.filter", &serde_json::json!({"text": "zzz"}))
        .expect("filter");
    harness.run();
    harness.get_by_label("No changes match the filter.");
    // Esc in the field closes the bar; every row is back, the checks unchanged.
    harness
        .state_mut()
        .dispatch(
            "view.filter",
            &serde_json::json!({"text": "not", "focus": true}),
        )
        .expect("filter");
    harness.run_steps(2);
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(
        harness
            .state()
            .layout
            .state(pane)
            .expect("pane")
            .git
            .filter
            .is_none()
    );
    assert!(harness.query_by_label("Filter").is_none());
    harness.get_by_label("Select src/main.rs");
    harness.get_by_label("Unversioned Files");
    let panel = harness.state().git_panel.get(&repo).expect("panel");
    assert!(panel.is_checked(Group::Changes, "src/main.rs"));
    assert!(panel.is_checked(Group::Unversioned, "notes.txt"));
    drop(dir);
}

/// The Git pane filtered by `src`: the filter bar, "N of M" headers and the note about a
/// checked file the filter hides.
#[test]
fn git_pane_filter_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane) = git_fixture();
        let repo = std::fs::canonicalize(dir.path()).expect("canonical");
        let repo = repo.to_string_lossy().to_string();
        for (group, path) in [("staged", "README.md"), ("changes", "src/main.rs")] {
            session
                .dispatch(
                    "git.check",
                    &serde_json::json!({"repo": repo, "group": group, "paths": [path]}),
                )
                .expect("check");
        }
        session
            .dispatch("view.filter", &serde_json::json!({"text": "src"}))
            .expect("filter");
        git_pane_snapshot(
            session,
            pane,
            tokens,
            renderer,
            format!("pane_git_filter_{theme}"),
            &mut results,
        );
        drop(dir);
    }
}

/// In a short pane the tree gets only the room above the commit box and scrolls there: no
/// row is drawn over Amend or the message.
#[test]
fn git_pane_short_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, session, pane) = git_fixture();
        git_pane_snapshot_sized(
            (session, pane),
            tokens,
            renderer,
            egui::vec2(460.0, 240.0),
            format!("pane_git_short_{theme}"),
            &mut results,
        );
        drop(dir);
    }
}

/// Right-clicking a Git row selects it and offers Show in Files, which jumps to the
/// file in the Files pane, and the copy commands.
#[test]
fn git_pane_rows_copy_their_paths_and_show_in_files() {
    use egui_kittest::kittest::Queryable;
    let (dir, session, pane) = git_fixture();
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    let files = session
        .layout
        .panes()
        .into_iter()
        .find(|p| *p != pane)
        .expect("a Files pane");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder().build_ui_state(
        move |ui, session: &mut Session| {
            theme::apply_to(ui.ctx(), &tokens);
            session.poll();
            fm_ui::git_panel::show(ui, session, pane, &tokens);
        },
        session,
    );
    harness.set_size(egui::vec2(420.0, 480.0));
    harness.run();
    harness.get_by_label("notes.txt").click_secondary();
    harness.run();
    assert!(
        harness
            .state()
            .git_panel
            .get(&repo)
            .and_then(|p| p.selected.clone())
            .is_some_and(|(staged, path)| !staged && &*path == "notes.txt"),
        "a right-click selects the row"
    );
    harness.get_by_label("Copy Relative Path").click();
    harness.run();
    assert_eq!(
        harness.state_mut().clipboard_out.take().as_deref(),
        Some("notes.txt")
    );
    harness.get_by_label("notes.txt").click_secondary();
    harness.run();
    harness.get_by_label("Copy Full Path").click();
    harness.run();
    let full = harness.state_mut().clipboard_out.take().expect("copied");
    assert!(
        full.ends_with("notes.txt") && full.len() > "notes.txt".len(),
        "{full}"
    );

    harness.get_by_label("notes.txt").click_secondary();
    harness.run();
    harness.get_by_label("Show in Files").click();
    harness.run();
    let s = harness.state();
    assert_eq!(s.layout.focused(), files, "the Files pane takes focus");
    assert_eq!(
        s.layout
            .state(files)
            .and_then(|st| st.listing.reveal.as_deref()),
        Some("notes.txt")
    );
}

/// "Add to Git" on an unversioned row tracks it without staging: it moves to Changes.
#[test]
fn git_pane_add_moves_an_unversioned_file_to_changes() {
    use egui_kittest::kittest::Queryable;
    let (dir, session, pane) = git_fixture();
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder().build_ui_state(
        move |ui, session: &mut Session| {
            theme::apply_to(ui.ctx(), &tokens);
            session.poll();
            fm_ui::git_panel::show(ui, session, pane, &tokens);
        },
        session,
    );
    harness.set_size(egui::vec2(420.0, 480.0));
    harness.run();
    harness.get_by_label("notes.txt").click_secondary();
    harness.run();
    harness.get_by_label("Add to Git").click();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.run();
        let st = harness.state_mut().git_panel_status(&repo);
        let notes = st.as_ref().and_then(|st| {
            st.changes
                .iter()
                .find(|c| &*c.path == "notes.txt")
                .map(|c| (c.staged, c.unstaged))
        });
        if let Some((staged, Some(unstaged))) = notes
            && unstaged != fm_engine::git::Mark::Untracked
        {
            assert!(staged.is_none(), "added, not staged");
            break;
        }
        assert!(Instant::now() < deadline, "notes.txt was never added");
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run();
    harness.get_by_label_contains("Added 1 file to git");
}

/// "Add to .gitignore" on an unversioned row writes the rule and the file moves to Ignored.
#[test]
fn git_pane_ignore_moves_an_unversioned_file_to_ignored() {
    use egui_kittest::kittest::Queryable;
    let (dir, session, pane) = git_fixture();
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder().build_ui_state(
        move |ui, session: &mut Session| {
            theme::apply_to(ui.ctx(), &tokens);
            session.poll();
            fm_ui::git_panel::show(ui, session, pane, &tokens);
        },
        session,
    );
    harness.set_size(egui::vec2(420.0, 480.0));
    harness.run();
    harness.get_by_label("notes.txt").click_secondary();
    harness.run();
    harness.get_by_label("Add to .gitignore").click();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.run();
        let ignored = harness
            .state_mut()
            .git_panel_status(&repo)
            .is_some_and(|st| st.ignored.iter().any(|c| &*c.path == "notes.txt"));
        if ignored {
            break;
        }
        assert!(Instant::now() < deadline, "notes.txt was never ignored");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(
        std::fs::read_to_string(repo.join(".gitignore")).expect("read"),
        "/notes.txt\n"
    );
    harness.run();
    harness.get_by_label_contains("Added 1 rule to .gitignore");
}

/// The result bar above the commit box after an action.
#[test]
fn git_pane_result_bar_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane) = git_fixture();
        let repo = std::fs::canonicalize(dir.path()).expect("canonical");
        session
            .dispatch(
                "git.stage",
                &serde_json::json!({"repo": repo.to_string_lossy(), "paths": ["notes.txt"]}),
            )
            .expect("stage");
        let deadline = Instant::now() + Duration::from_secs(20);
        while session
            .git_panel
            .get(&repo)
            .is_none_or(|p| p.outcome.is_none())
        {
            session.poll();
            assert!(Instant::now() < deadline, "stage never finished");
            std::thread::sleep(Duration::from_millis(10));
        }
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::git_panel::show(ui, &mut session, pane, &tokens);
            });
        harness.set_size(egui::vec2(420.0, 480.0));
        harness.run();
        harness.snapshot(format!("pane_git_result_{theme}"));
        results.extend_harness(&mut harness);
        drop(dir);
    }
}

/// Branches for the switch tests: `feature/login` changes src/main.rs (so the unstaged edit
/// collides), `fix` and `release/1.0` are plain copies of main.
fn switch_fixture() -> (tempfile::TempDir, Session, u64, std::path::PathBuf) {
    let (dir, session, pane) = git_fixture_with(|git| {
        git(&["branch", "fix"]);
        git(&["branch", "release/1.0"]);
    });
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    // Give feature/login its own src/main.rs without touching the working tree.
    let run = |args: &[&str], input: Option<&str>| -> String {
        use std::io::Write;
        let mut child = std::process::Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(args)
            .current_dir(&repo)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .expect("git");
        if let Some(text) = input {
            child
                .stdin
                .take()
                .expect("stdin")
                .write_all(text.as_bytes())
                .expect("write");
        }
        let out = child.wait_with_output().expect("git");
        assert!(out.status.success(), "git {args:?}");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    };
    let blob = run(
        &["hash-object", "-w", "--stdin"],
        Some("fn main() { login(); }\n"),
    );
    let readme = run(&["rev-parse", "HEAD:README.md"], None);
    let tree = run(
        &["mktree"],
        Some(&format!(
            "100644 blob {readme}\tREADME.md\n040000 tree {}\tsrc\n",
            run(&["mktree"], Some(&format!("100644 blob {blob}\tmain.rs\n")))
        )),
    );
    let commit = run(&["commit-tree", &tree, "-p", "HEAD", "-m", "login"], None);
    run(&["update-ref", "refs/heads/feature/login", &commit], None);
    (dir, session, pane, repo)
}

fn wait_idle(session: &mut Session, repo: &std::path::Path) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while session.git_panel.get(repo).is_none_or(|p| p.busy.is_some()) {
        session.poll();
        assert!(Instant::now() < deadline, "git never finished");
        std::thread::sleep(Duration::from_millis(10));
    }
    session.poll();
}

fn git_pane_snapshot(
    session: Session,
    pane: u64,
    tokens: Tokens,
    renderer: WgpuTestRenderer,
    name: String,
    results: &mut SnapshotResults,
) {
    git_pane_snapshot_sized(
        (session, pane),
        tokens,
        renderer,
        egui::vec2(460.0, 520.0),
        name,
        results,
    );
}

/// [`git_pane_snapshot`] at another size.
fn git_pane_snapshot_sized(
    (session, pane): (Session, u64),
    tokens: Tokens,
    renderer: WgpuTestRenderer,
    size: egui::Vec2,
    name: String,
    results: &mut SnapshotResults,
) {
    let mut harness = Harness::builder()
        .renderer(renderer)
        .with_accessibility_check(false)
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                session.poll();
                fm_ui::git_panel::show(ui, session, pane, &tokens);
            },
            session,
        );
    harness.set_size(size);
    harness.run();
    harness.snapshot(name);
    results.extend_harness(&mut harness);
}

/// A branch name longer than the pane is cut; its full name stays available to assistive
/// technology, and the pin, the counts and Refresh stay inside the pane and work.
#[test]
fn git_pane_long_branch_name_leaves_the_pin_and_refresh_in_reach() {
    use egui_kittest::kittest::NodeT;
    let long = format!("feature/{}", "a-very-long-branch-name-".repeat(5));
    let (_dir, session, pane) = git_fixture_with(|git| git(&["checkout", "-q", "-b", &long]));
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(300.0, 420.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                session.poll();
                fm_ui::git_panel::show(ui, session, pane, &tokens);
            },
            session,
        );
    h.run_steps(4);
    let branch = h.get_by_label(&format!("Branch {long}")).rect();
    let pin = h.get_by_label("Follows the Files panes").rect();
    let refresh = h.get_by_label("Refresh the changes").rect();
    let count = h.get_by_label("4 changed").rect();
    assert!(pin.right() <= refresh.left() && refresh.right() - pin.right() <= 36.0);
    assert!(refresh.right() <= branch.left() && branch.right() <= count.left());
    assert!(count.right() <= 300.0);
    for rect in [pin, refresh] {
        assert!(rect.width() >= 24.0 && rect.height() >= 24.0, "{rect:?}");
    }
    h.get_by_label("Refresh the changes").click();
    h.run_steps(4);
    assert!(h.state().notice.is_none());
    h.get_by_label("Follows the Files panes").click();
    h.run_steps(4);
    let pinned = h.get_by_label("Pinned to this repository");
    assert_eq!(
        pinned.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True)
    );
    assert_eq!(pinned.rect(), pin, "same place");
}

/// The branch picker of the Git pane, the question when local changes are in the way, and
/// the Conflicts group after a stash that did not go back cleanly.
#[test]
fn git_pane_branch_switch_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        // The picker, open, with the typed text offering a new branch.
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane, repo) = switch_fixture();
        let r = repo.to_string_lossy().to_string();
        session
            .dispatch(
                "git.branches",
                &serde_json::json!({"repo": r, "open": true}),
            )
            .expect("open");
        let deadline = Instant::now() + Duration::from_secs(20);
        while session
            .git_panel
            .get(&repo)
            .is_none_or(|p| p.refs.is_none())
        {
            session.poll();
            assert!(Instant::now() < deadline, "branches never listed");
            std::thread::sleep(Duration::from_millis(10));
        }
        git_pane_snapshot(
            session,
            pane,
            tokens,
            renderer,
            format!("pane_git_branches_{theme}"),
            &mut results,
        );
        drop(dir);

        // The question, then the conflicts.
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane, repo) = switch_fixture();
        let r = repo.to_string_lossy().to_string();
        session
            .dispatch(
                "git.switch",
                &serde_json::json!({"repo": r, "branch": "feature/login"}),
            )
            .expect("switch");
        wait_idle(&mut session, &repo);
        assert!(matches!(
            session.git_panel.get(&repo).and_then(|p| p.confirm.clone()),
            Some(fm_engine::git_panel::Confirm::SwitchStash { .. })
        ));
        git_pane_snapshot(
            session,
            pane,
            tokens,
            renderer,
            format!("pane_git_switch_stash_{theme}"),
            &mut results,
        );
        drop(dir);

        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let (dir, mut session, pane, repo) = switch_fixture();
        let r = repo.to_string_lossy().to_string();
        session
            .dispatch(
                "git.switch",
                &serde_json::json!({"repo": r, "branch": "feature/login", "stash": true}),
            )
            .expect("switch");
        wait_idle(&mut session, &repo);
        let deadline = Instant::now() + Duration::from_secs(20);
        while session
            .git_panel
            .get(&repo)
            .is_none_or(|p| p.group(fm_engine::git_panel::Group::Conflicts).is_empty())
        {
            session.poll();
            let _ = session.git_panel_status(&repo);
            assert!(Instant::now() < deadline, "conflicts never showed");
            std::thread::sleep(Duration::from_millis(20));
        }
        // The result text fades after a few seconds; keep it for the picture.
        if let Some(p) = session.git_panel.get(&repo)
            && let Some(o) = &p.outcome
        {
            assert!(o.text.contains("Conflicts"), "{}", o.text);
        }
        git_pane_snapshot(
            session,
            pane,
            tokens,
            renderer,
            format!("pane_git_conflicts_{theme}"),
            &mut results,
        );
        drop(dir);
    }
}

/// Clicking the branch name opens the picker; clicking a branch switches to it.
#[test]
fn git_pane_branch_button_switches_through_the_picker() {
    use egui_kittest::kittest::Queryable;
    let (dir, session, pane, repo) = switch_fixture();
    let tokens = Tokens::dark();
    let mut harness = Harness::builder().build_ui_state(
        move |ui, session: &mut Session| {
            theme::apply_to(ui.ctx(), &tokens);
            session.poll();
            fm_ui::git_panel::show(ui, session, pane, &tokens);
        },
        session,
    );
    harness.set_size(egui::vec2(460.0, 520.0));
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Branch main")
        .click();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.run();
        if harness
            .state()
            .git_panel
            .get(&repo)
            .is_some_and(|p| p.picker && p.refs.is_some())
        {
            break;
        }
        assert!(Instant::now() < deadline, "picker never filled");
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run();
    harness.get_by_label("fix").click();
    harness.run();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        harness.run();
        let head = std::process::Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(&repo)
            .output()
            .expect("git");
        if String::from_utf8_lossy(&head.stdout).trim() == "fix" {
            break;
        }
        assert!(Instant::now() < deadline, "never switched");
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(
        harness
            .state()
            .git_panel
            .get(&repo)
            .is_some_and(|p| !p.picker)
    );
    drop(dir);
}

/// The Pane Switcher (Ctrl+Shift+Tab): pane kinds with letters on the left, open
/// workspaces with digits and the New Workspace row on the right, in both themes, with
/// one workspace and with three, and at a large interface zoom.
#[test]
fn pane_switcher_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    // A registry-backed session; every pane shows the same fixed folder in the footer.
    let fixed = |mut s: Session| {
        let home = VfsUri::parse("/home/alice").expect("uri");
        for id in s.layout.panes() {
            if let Some(state) = s.layout.state_mut(id) {
                state.location = home.clone();
            }
        }
        with_fixed_places(s)
    };
    let three = || {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.open", &serde_json::json!({ "kind": "git" }))
            .expect("git");
        for name in ["photos", "server"] {
            s.dispatch("workspace.new", &serde_json::json!({ "name": name }))
                .expect("new workspace");
        }
        s.dispatch("pane.open", &serde_json::json!({ "kind": "content" }))
            .expect("content");
        s.dispatch("workspace.switch", &serde_json::json!({ "n": 1 }))
            .expect("back to the first");
        fixed(s)
    };
    let cases: [(Tokens, &str, bool); 5] = [
        (Tokens::dark(), "dark", true),
        (Tokens::light(), "light", true),
        (Tokens::dark(), "single_dark", false),
        (Tokens::light(), "single_light", false),
        (Tokens::dark().scaled(1.5), "zoomed_dark", true),
    ];
    for (tokens, name, many) in cases {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = if many {
            three()
        } else {
            fixed(Session::new().expect("session"))
        };
        session
            .dispatch("pane.switcher", &serde_json::Value::Null)
            .expect("open");
        if many {
            // Show a selection in the workspace column too.
            session.pane_switcher = Some(fm_engine::pane_open_cmds::PaneSwitcher {
                column: fm_engine::pane_open_cmds::SwitcherColumn::Workspaces,
                row: 1,
            });
        }
        let size = if name.starts_with("zoomed") {
            egui::vec2(1100.0, 760.0)
        } else {
            egui::vec2(820.0, 520.0)
        };
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(size)
            .build_ui_state(
                move |ui, session: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::pane_switcher::show(ui.ctx(), session, &tokens);
                },
                session,
            );
        h.run();
        results.add(h.try_snapshot(format!("pane_switcher_{name}")));
    }
}

/// While a commit runs (here held up by a slow hook) the pane shows what is running, the
/// hook's latest line and Cancel; Cancel stops it and the pane reports it.
#[cfg(unix)]
#[test]
fn git_pane_shows_live_output_and_cancels_a_slow_hook() {
    use egui_kittest::kittest::Queryable;
    use std::os::unix::fs::PermissionsExt;
    let (dir, mut session, pane) = git_fixture();
    let repo = std::fs::canonicalize(dir.path()).expect("canonical");
    let hook = repo.join(".git/hooks/pre-commit");
    std::fs::write(
        &hook,
        "#!/bin/sh\necho 'clippy: checking 12 crates'\nsleep 30\n",
    )
    .expect("hook");
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    let repo_s = repo.to_string_lossy().to_string();
    *session.git_panel.message_mut(&repo) = "Slow hook".to_string();
    session
        .dispatch("git.commit", &serde_json::json!({ "repo": repo_s }))
        .expect("commit starts");
    let deadline = Instant::now() + Duration::from_secs(10);
    while session
        .git_panel
        .get(&repo)
        .and_then(|p| p.live_line())
        .is_none()
    {
        assert!(Instant::now() < deadline, "no live output");
        session.poll();
        std::thread::sleep(Duration::from_millis(10));
    }
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(420.0, 480.0))
        .build_ui_state(
            move |ui, session: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::git_panel::show(ui, session, pane, &tokens);
            },
            session,
        );
    // A slow CI runner may need more than a frame or two; on failure, say what the pane had.
    let shown = Instant::now();
    while h
        .query_by_label_contains("clippy: checking 12 crates")
        .is_none()
    {
        if shown.elapsed() > Duration::from_secs(5) {
            let s = h.state_mut();
            let status = s.git_panel_status(&repo).map(|st| st.changes.len());
            let error = s.git_panel_error(&repo);
            let panel = s.git_panel.get(&repo);
            panic!(
                "live line not shown: status changes {status:?}, error {error:?}, busy {:?}, live {:?}, target {:?}",
                panel.and_then(|p| p.busy),
                panel.and_then(fm_engine::git_panel::RepoPanel::live_line),
                s.git_panel_target(pane),
            );
        }
        h.state_mut().poll();
        h.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    h.get_by_label("Cancel").click();
    h.run_steps(2);
    let started = Instant::now();
    loop {
        h.state_mut().poll();
        h.step();
        if h.state()
            .git_panel
            .get(&repo)
            .is_some_and(|p| p.busy.is_none())
        {
            break;
        }
        assert!(
            started.elapsed() < Duration::from_secs(5),
            "cancel did not stop the hook"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    let outcome = h
        .state()
        .git_panel
        .get(&repo)
        .and_then(|p| p.outcome.clone())
        .expect("outcome");
    assert!(
        !outcome.ok && outcome.text.contains("Cancelled"),
        "{outcome:?}"
    );
    drop(dir);
}

/// Every Content mode chip: only Editing is filled in the editing colour.
#[test]
fn content_mode_chips_dark_light() {
    use fm_engine::content_mode::ContentMode;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            egui::Frame::new()
                .fill(tokens.panel)
                .inner_margin(8.0)
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        for mode in [
                            ContentMode::Editing,
                            ContentMode::ReadOnly,
                            ContentMode::Compare,
                            ContentMode::LiveLog,
                            ContentMode::Files(3),
                            ContentMode::Folder,
                            ContentMode::Preview,
                        ] {
                            fm_ui::content::mode_chip(ui, &tokens, mode);
                        }
                    });
                });
        });
        harness.set_size(egui::vec2(720.0, 48.0));
        harness.run();
        harness.snapshot(format!("content_mode_chips_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Terminal, Git and Trash headers name what the pane holds (`~`, the repository) or nothing,
/// never the pane's kind on the left.
#[test]
fn pane_header_titles_dark_light() {
    use fm_layout::PaneKind;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let tmp = tempfile::tempdir().expect("tmp");
    let repo = tmp.path().join("website");
    std::fs::create_dir(&repo).expect("dir");
    let ok = std::process::Command::new("git")
        .args(["init", "-q", "-b", "main"])
        .current_dir(&repo)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    assert!(ok, "git init");
    let repo_uri = VfsUri::parse(&repo.to_string_lossy()).expect("uri");
    let home = std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .and_then(|h| VfsUri::parse(&h.to_string_lossy()).ok());
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for kind in [PaneKind::Terminal, PaneKind::Git, PaneKind::Trash] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut session = test_session();
            session.trash.loaded = true;
            let pane = 1;
            let state = session.layout.state_mut(pane).expect("pane");
            state.kind = kind;
            state.term_dir = home.clone();
            state.git.pinned = Some(repo_uri.clone());
            if kind == PaneKind::Terminal {
                session.ensure_terminal(pane).expect("shell");
            }
            let want = match kind {
                PaneKind::Terminal => Some("~".to_string()),
                PaneKind::Git => Some("website".to_string()),
                _ => None,
            };
            let deadline = Instant::now() + Duration::from_secs(10);
            while session.pane_title(pane) != want {
                session.poll();
                assert!(Instant::now() < deadline, "{kind:?} title never arrived");
                std::thread::sleep(Duration::from_millis(10));
            }
            let mut harness = Harness::builder()
                .renderer(renderer)
                .with_accessibility_check(false)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    pane::show(ui, &mut session, pane, &tokens);
                });
            harness.set_size(egui::vec2(480.0, 44.0));
            harness.run();
            harness.snapshot(format!(
                "pane_header_{}_{theme}",
                kind.label().to_lowercase()
            ));
            results.extend_harness(&mut harness);
        }
    }
}

/// Every listing row carries its name for screen readers (and UI tests), in every mode.
#[test]
fn listing_rows_have_accessible_names() {
    for view in fm_layout::ListingView::ALL {
        let mut session = photo_dump_session();
        session.layout.state_mut(1).expect("pane").view = Some(view);
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(900.0, 400.0))
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                let _ = pane::show(ui, &mut session, 1, &tokens);
            });
        harness.run();
        harness.get_by_label("P1140301.JPG");
        harness.get_by_label("raw/");
    }
}

/// The Windows Attributes and Access sections, from fixed data so every platform renders
/// the same: a customized folder (read-only flag) the user fully controls, plus a deny rule.
#[test]
fn properties_access_sections_dark_light() {
    use fm_vfs::{AccessEntry, AccessInfo, WellKnown, YourAccess};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let mut info = AccessInfo {
        you: YourAccess {
            read: Some(true),
            change: Some(true),
            delete: Some(true),
            permissions: Some(true),
        },
        inherits: Some(true),
        ..AccessInfo::default()
    };
    for (who, known, allow, mask, flags) in [
        (
            "NT AUTHORITY\\SYSTEM",
            Some(WellKnown::System),
            true,
            0x001F_01FFu32,
            0x13u8,
        ),
        (
            "BUILTIN\\Administrators",
            Some(WellKnown::Administrators),
            true,
            0x001F_01FF,
            0x13,
        ),
        ("PC\\alice", None, true, 0x001F_01FF, 0x13),
        // Stored twice (the folder, then what is inside): shown as one line.
        (
            "BUILTIN\\Users",
            Some(WellKnown::Users),
            true,
            0x0012_00A9,
            0x10,
        ),
        (
            "BUILTIN\\Users",
            Some(WellKnown::Users),
            true,
            0x0012_00A9,
            0x1B,
        ),
        // This folder only.
        (
            "NT AUTHORITY\\Authenticated Users",
            Some(WellKnown::AuthenticatedUsers),
            true,
            0x0013_01BF,
            0x10,
        ),
        ("PC\\guest", None, false, 0x0001_0000, 0x01),
    ] {
        info.push_entry(AccessEntry {
            who: who.into(),
            well_known: known,
            allow,
            mask,
            flags,
        });
    }
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let info = info.clone();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(560.0, 700.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::properties_access::attributes(ui, &tokens, 0x1, true);
                fm_ui::properties_access::access(
                    ui,
                    &tokens,
                    &info,
                    "Screenshots",
                    true,
                    Some(0x1),
                );
                fm_ui::properties_access::who_has_access(ui, &tokens, &info, true);
            });
        harness.run();
        harness.snapshot(format!("properties_access_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Manual check, not a baseline: renders the real Properties window (dark and light) for
/// each path in `FM_SHOTS` (separated by `;`) into `FM_SHOTS_DIR` (default `target/shots`).
/// Run with `UPDATE_SNAPSHOTS=1 cargo test -p fm-ui --test snapshots properties_shots --
/// --ignored`, for example on Windows to see real attributes and access rules.
#[test]
#[ignore = "manual: needs FM_SHOTS"]
fn properties_shots() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let Ok(paths) = std::env::var("FM_SHOTS") else {
        return;
    };
    let mut results = SnapshotResults::new();
    let dir = std::env::var("FM_SHOTS_DIR").unwrap_or_else(|_| "target/shots".into());
    for (n, path) in paths
        .split(';')
        .filter(|p| !p.trim().is_empty())
        .enumerate()
    {
        let uri = VfsUri::parse(path.trim()).expect("path");
        for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
            let mut session = Session::new().expect("session");
            session
                .dispatch(
                    "file.properties",
                    &serde_json::json!({"sources": [uri.as_str()]}),
                )
                .expect("properties");
            let deadline = Instant::now() + Duration::from_secs(60);
            while !session.properties.as_ref().is_some_and(|p| p.info().done)
                && Instant::now() < deadline
            {
                session.poll();
                std::thread::sleep(Duration::from_millis(10));
            }
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let mut harness = Harness::builder()
                .with_size(egui::vec2(760.0, 760.0))
                .renderer(renderer)
                .build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::properties::show(ui.ctx(), &mut session, &tokens);
                });
            harness.run();
            harness.run_steps(3);
            // FM_SHOTS_TAB: the page to show ("Permissions").
            if let Ok(tab) = std::env::var("FM_SHOTS_TAB") {
                harness.get_by_label(&tab).click();
                harness.run_steps(4);
            }
            harness.snapshot_options(
                format!("properties_{}_{theme}", n + 1),
                &egui_kittest::SnapshotOptions::new().output_path(&dir),
            );
            results.extend_harness(&mut harness);
        }
    }
}

#[test]
fn properties_panel_owner_change_dark_light() {
    use fm_ui::properties_panel::{Current, Edit, Location};
    use fm_vfs::{Account, Principal, Principals};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut principals = Principals {
            me: Some(1000),
            me_name: Some("alice".into()),
            my_groups: vec![1000],
            ..Principals::default()
        };
        for (id, name) in [(0, "root"), (1000, "alice"), (1001, "bob")] {
            principals.push_user(id, name);
        }
        for (id, name) in [(0, "root"), (1000, "alice"), (27, "sudo")] {
            principals.push_group(id, name);
        }
        principals.finish();
        let owner = Account {
            name: Some("alice".into()),
            id: Some(1000),
            sid: None,
        };
        let mut edit = Edit {
            mode: Some(0o750),
            owner: Some(Principal::Id(0)),
            recursive: true,
            ..Edit::default()
        };
        let mut harness = Harness::builder()
            .with_size(egui::vec2(420.0, 470.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let now = Current {
                    mode: Some(0o755),
                    owner: Some(&owner),
                    group: Some(&owner),
                    folder: true,
                    location: Location::Unix,
                    access: None,
                    principals: Some(&principals),
                };
                fm_ui::properties_panel::show(ui, &tokens, &now, &mut edit, false);
            });
        harness.run();
        harness.snapshot(format!("properties_panel_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn properties_panel_windows_owner_dark_light() {
    use fm_ui::properties_panel::{Current, Edit, Location};
    use fm_vfs::{Account, Principals};
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let principals = Principals {
            me_name: Some("PC\\alice".into()),
            ..Principals::default()
        };
        let owner = Account {
            name: Some("PC\\alice".into()),
            id: None,
            sid: None,
        };
        let none = Account {
            name: Some("PC\\None".into()),
            id: None,
            sid: None,
        };
        // As on a drive's folder: each rule stored twice (the folder, then what is inside),
        // shown once; one rule for the folder only; a deny rule set on the item.
        let mut access = fm_vfs::AccessInfo {
            inherits: Some(true),
            ..fm_vfs::AccessInfo::default()
        };
        for (who, known, allow, mask, flags) in [
            ("PC\\guest", None, false, 0x0001_0000u32, 0x03u8),
            (
                "BUILTIN\\Administrators",
                Some(fm_vfs::WellKnown::Administrators),
                true,
                0x001F_01FF,
                0x10,
            ),
            (
                "BUILTIN\\Administrators",
                Some(fm_vfs::WellKnown::Administrators),
                true,
                0x1000_0000,
                0x1B,
            ),
            (
                "NT AUTHORITY\\SYSTEM",
                Some(fm_vfs::WellKnown::System),
                true,
                0x001F_01FF,
                0x10,
            ),
            (
                "NT AUTHORITY\\SYSTEM",
                Some(fm_vfs::WellKnown::System),
                true,
                0x1000_0000,
                0x1B,
            ),
            (
                "NT AUTHORITY\\Authenticated Users",
                Some(fm_vfs::WellKnown::AuthenticatedUsers),
                true,
                0x0013_01BF,
                0x10,
            ),
            (
                "BUILTIN\\Users",
                Some(fm_vfs::WellKnown::Users),
                true,
                0x0012_00A9,
                0x1B,
            ),
        ] {
            access.push_entry(fm_vfs::AccessEntry {
                who: who.into(),
                well_known: known,
                allow,
                mask,
                flags,
            });
        }
        let mut edit = Edit::default();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(520.0, 560.0))
            .renderer(renderer)
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                let now = Current {
                    mode: None,
                    owner: Some(&owner),
                    group: Some(&none),
                    folder: true,
                    location: Location::Windows,
                    access: Some(&access),
                    principals: Some(&principals),
                };
                fm_ui::properties_panel::show(ui, &tokens, &now, &mut edit, false);
            });
        harness.run();
        harness.snapshot(format!("properties_panel_windows_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Capability `file-op-commands`: with large text the dialog still fits its screen, on every
/// page, with Close in reach; so it does in a pane-sized app window.
#[test]
fn properties_fit_the_screen_with_large_text() {
    use egui_kittest::kittest::Queryable;
    for (factor, size) in [
        (1.0, (360.0, 420.0)),
        (1.8, (760.0, 700.0)),
        (1.8, (420.0, 700.0)),
    ] {
        let tokens = Tokens::light().scaled(factor);
        let mut session = commanded_fixture();
        session
            .dispatch(
                "file.properties",
                &serde_json::json!({"sources": ["/home/alice"]}),
            )
            .expect("properties");
        wait_until(&mut session, |s| {
            s.properties.as_ref().is_some_and(|p| p.info().done)
        });
        let mut h = Harness::builder()
            .with_size(egui::vec2(size.0, size.1))
            .build_ui(move |ui| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::properties::show(ui.ctx(), &mut session, &tokens);
            });
        h.run();
        let window = |h: &Harness<'_>| {
            egui::AreaState::load(&h.ctx, egui::Id::NULL.with("fm-properties"))
                .map(|s| s.rect())
                .expect("window")
        };
        let outer = window(&h);
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(size.0, size.1));
        for tab in ["General", "Storage", "Permissions"] {
            h.get_by_label(tab).click();
            h.run();
            h.run_steps(3);
            assert_eq!(window(&h), outer, "{tab} at {factor}");
            assert!(screen.contains_rect(outer), "{outer} in {screen}, {factor}");
            assert!(outer.contains_rect(h.get_by_label("Close").rect()));
            for node in h.get_all_by(|n| n.role() == egui::accesskit::Role::Label) {
                assert!(
                    node.rect().right() <= outer.right(),
                    "{node:?} sticks out of {tab} at {factor}"
                );
            }
        }
    }
}

/// Capability `file-op-commands`: what you may do with an item is on General without
/// scrolling, also when the lines above it do not all fit.
#[cfg(unix)]
#[test]
fn general_always_shows_access_without_scrolling() {
    use egui_kittest::kittest::Queryable;
    let tmp = tempfile::tempdir().expect("tmp");
    let folder = tmp.path().join("holiday");
    std::fs::create_dir(&folder).expect("folder");
    let file = folder.join("run.sh");
    std::fs::write(&file, b"x").expect("file");
    for (item, size, factor) in [
        (&file, egui::vec2(1200.0, 900.0), 1.0),
        (&folder, egui::vec2(1200.0, 900.0), 1.0),
        (&file, egui::vec2(900.0, 560.0), 1.0),
        (&file, egui::vec2(1200.0, 900.0), 1.4),
    ] {
        let mut session = Session::new().expect("session");
        let uri = VfsUri::parse(item.to_str().expect("utf8")).expect("uri");
        session
            .dispatch(
                "file.properties",
                &serde_json::json!({"sources": [uri.as_str()]}),
            )
            .expect("properties");
        wait_until(&mut session, |s| {
            s.properties
                .as_ref()
                .is_some_and(|p| p.info().done && p.info().access.is_some())
        });
        let tokens = Tokens::dark().scaled(factor);
        let mut h = Harness::builder().with_size(size).build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            fm_ui::properties::show(ui.ctx(), &mut session, &tokens);
        });
        h.run_steps(6);
        let close = h.get_by_label("Close").rect();
        let heading = h.get_by_label("Access").rect();
        assert!(heading.top() > 0.0, "{size} {factor}");
        let inside = if item.is_dir() {
            "See what"
        } else {
            "Open and"
        };
        for right in [inside, "Delete it", "Change its"] {
            let line = h
                .get_all_by_label_contains(right)
                .map(|n| n.rect())
                .find(|r| r.top() > heading.bottom())
                .unwrap_or_else(|| panic!("{right} is not under Access: {size} {factor}"));
            assert!(
                line.bottom() < close.top(),
                "{right}: {line}, {size} {factor}"
            );
        }
        if let (Ok(dir), Ok(image)) = (std::env::var("FM_LOOK"), h.render()) {
            let name = format!("access_{}_{}_{factor}.png", item.is_dir(), size.y);
            let _ = image.save(format!("{dir}/{name}"));
        }
    }
}

/// Capability `file-op-commands`: an edit under Permissions survives a look at other pages
/// without being applied, General keeps telling what holds now, Revert restores, and Apply
/// changes the file the dialog was opened on. On a temporary file of the test.
#[cfg(unix)]
#[test]
fn properties_keep_a_permission_draft_until_it_is_applied_or_reverted() {
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::os::unix::fs::PermissionsExt;
    let tmp = tempfile::tempdir().expect("tmp");
    let file = tmp.path().join("run.sh");
    let other = tmp.path().join("other.sh");
    for f in [&file, &other] {
        std::fs::write(f, b"x").expect("w");
        std::fs::set_permissions(f, std::fs::Permissions::from_mode(0o644)).expect("chmod");
    }
    let mode =
        |f: &std::path::Path| std::fs::metadata(f).expect("meta").permissions().mode() & 0o7777;
    let uri = VfsUri::parse(file.to_str().expect("utf8")).expect("uri");
    let session = std::rc::Rc::new(std::cell::RefCell::new(Session::new().expect("session")));
    session
        .borrow_mut()
        .dispatch(
            "file.properties",
            &serde_json::json!({"sources": [uri.as_str()]}),
        )
        .expect("properties");
    let tokens = Tokens::dark();
    let shared = session.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 900.0))
        .build_ui(move |ui| {
            shared.borrow_mut().poll();
            fm_ui::properties::show(ui.ctx(), &mut shared.borrow_mut(), &tokens);
        });
    let deadline = Instant::now() + Duration::from_secs(10);
    let wait = |h: &mut Harness<'_>, label: &str| {
        while h.query_by_label_contains(label).is_none() {
            assert!(Instant::now() < deadline, "{label} never shown");
            std::thread::sleep(Duration::from_millis(5));
            h.run_steps(2);
        }
        h.run_steps(2);
    };
    let tab = |h: &mut Harness<'_>, label: &str| {
        h.get_by_label(label).click();
        h.run_steps(3);
    };
    let enabled =
        |h: &Harness<'_>, label: &str| !h.get_by_label(label).accesskit_node().is_disabled();
    wait(&mut harness, "What you can do with file run.sh");
    assert!(
        harness.query_by_label("Storage").is_none(),
        "a file has none"
    );
    tab(&mut harness, "Permissions");
    wait(&mut harness, "rw-r--r--  0644");
    assert!(!enabled(&harness, "Apply") && !enabled(&harness, "Revert"));
    harness.get_by_label("Owner: execute").click();
    harness.run_steps(3);
    harness.get_by_label("rwxr--r--  0744");
    assert!(enabled(&harness, "Apply") && enabled(&harness, "Revert"));

    // Another selection in the Files pane and another page: the draft stays.
    tab(&mut harness, "General");
    {
        let mut s = session.borrow_mut();
        let pane = s.layout.focused();
        let folder = uri.parent().expect("folder");
        let state = s.layout.state_mut(pane).expect("pane");
        state.navigate(folder);
        state.listing.select_only(Some("other.sh"), 0);
    }
    harness.run_steps(3);
    assert_eq!(mode(&file), 0o644, "not applied by looking around");
    harness.get_by_label("What you can do with file run.sh");
    tab(&mut harness, "Permissions");
    harness.get_by_label("rwxr--r--  0744");
    harness.get_by_label("Revert").click();
    harness.run_steps(3);
    harness.get_by_label("rw-r--r--  0644");
    assert!(!enabled(&harness, "Apply"));

    harness.get_by_label("Owner: execute").click();
    harness.run_steps(3);
    harness.get_by_label("Apply").click();
    harness.run_steps(3);
    while mode(&file) != 0o744 {
        assert!(Instant::now() < deadline, "never applied");
        std::thread::sleep(Duration::from_millis(5));
        harness.run_steps(1);
    }
    assert_eq!(mode(&other), 0o644, "the selected file is not the target");
    wait(&mut harness, "rwxr--r--  0744");

    // Gone: nothing can be applied any more, and nothing else takes its place.
    std::fs::remove_file(&file).expect("remove");
    session
        .borrow_mut()
        .dispatch("file.properties.refresh", &serde_json::json!({}))
        .expect("refresh");
    wait(&mut harness, "does not exist here any more");
    assert!(harness.query_by_label("Apply").is_none());
    assert_eq!(
        session.borrow().properties.as_ref().expect("open").items,
        [uri]
    );
}

/// Capability `file-op-commands`: a share's owner and group are shown with the reason they
/// cannot be changed, and the option for everything inside is off until it is ticked.
#[test]
fn permissions_say_why_they_cannot_be_changed() {
    use egui_kittest::kittest::{NodeT, Queryable};
    use fm_ui::properties_panel::{Current, Edit, Location};
    let owner = fm_vfs::Account {
        name: Some("NAS\\alice".into()),
        id: None,
        sid: None,
    };
    let tokens = Tokens::dark();
    let show = |location, known: bool, gone| {
        let owner = owner.clone();
        let mut edit = Edit::default();
        let mut h = Harness::builder()
            .with_size(egui::vec2(500.0, 500.0))
            .build_ui(move |ui| {
                let now = Current {
                    mode: None,
                    owner: known.then_some(&owner),
                    group: known.then_some(&owner),
                    folder: true,
                    location,
                    access: None,
                    principals: None,
                };
                assert_eq!(
                    fm_ui::properties_panel::show(ui, &tokens, &now, &mut edit, gone),
                    None
                );
            });
        h.run();
        h
    };
    let h = show(Location::ReadOnly, true, false);
    assert_eq!(h.query_all_by_label("NAS\\alice").count(), 2);
    h.get_by_label_contains("managed by the server");
    assert!(h.query_by_label("Apply").is_none());
    let h = show(Location::ReadOnly, false, false);
    h.get_by_label_contains("does not report permissions");
    let h = show(Location::Sftp, true, true);
    h.get_by_label_contains("does not exist here any more");
    let h = show(Location::Sftp, true, false);
    let inside = h.get_by_label("Also apply to everything inside");
    assert_eq!(
        inside.accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::False)
    );
    assert!(h.get_by_label("Apply").accesskit_node().is_disabled());
}

/// Capability `content-pane`: Preview and Information of one file and of a selection.
#[test]
fn content_inspector_dark_light() {
    use egui_kittest::kittest::Queryable;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        for (names, what) in [
            (vec!["notes.txt"], "file"),
            (vec!["docs", "notes.txt", "todo.txt"], "selection"),
        ] {
            let Some(renderer) = renderer_or_skip() else {
                return;
            };
            let (mut session, pane) = content_fixture("notes.txt", b"example", false);
            let fs = MemFs::new();
            fs.mkdirs_str("/home/alice/docs/old").expect("dirs");
            for (path, size) in [
                ("notes.txt", 7),
                ("todo.txt", 700),
                ("docs/plan.pdf", 90_000),
                ("docs/old/plan.pdf", 9_000),
            ] {
                let uri = VfsUri::parse(&format!("/home/alice/{path}")).expect("uri");
                let at = std::time::UNIX_EPOCH + Duration::from_secs(1_750_000_000);
                fs.put_file_at(&uri, &vec![b'x'; size], at).expect("file");
            }
            let alice = VfsUri::parse("/home/alice").expect("uri");
            let entries = Vfs::read_dir(&fs, &alice).expect("entries");
            session.backends.register(Arc::new(fs));
            session.prefs.recursive_content = true;
            session.dirs.refresh(&alice, entries.into());
            session.invalidate_view(1);
            let listing = &mut session.layout.state_mut(1).expect("files").listing;
            listing.on_current = false;
            listing.select_only(names.first().copied(), 0);
            for (i, name) in names.iter().enumerate().skip(1) {
                listing.toggle(name, i);
            }
            wait_until(&mut session, |s| {
                s.content_slot(pane)
                    .is_some_and(|slot| slot.subjects().len() == names.len())
            });
            session
                .dispatch(
                    "content.view",
                    &serde_json::json!({"view": "information", "pane": pane}),
                )
                .expect("information");
            wait_until(&mut session, |s| {
                s.content_inspection(pane).is_some_and(|i| i.info().done)
            });
            let mut h = Harness::builder()
                .renderer(renderer)
                .with_size(egui::vec2(460.0, 760.0))
                .build_ui_state(
                    move |ui, session: &mut Session| {
                        theme::apply_to(ui.ctx(), &tokens);
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        fm_ui::content::show(ui, session, pane, &tokens);
                    },
                    session,
                );
            h.run();
            h.snapshot(format!("content_information_{what}_{theme}"));
            if what == "selection" {
                h.get_by_label("3 items selected");
                h.get_by_label_contains("Sort by selected folders");
            }
            h.get_by_label("Preview").click();
            h.run();
            assert!(h.state().content_inspection(pane).is_none());
            results.extend_harness(&mut h);
        }
    }
}

#[test]
fn properties_panel_sftp_picker_takes_a_typed_number() {
    use egui_kittest::kittest::Queryable;
    use fm_ui::properties_panel::{Current, Edit, Location};
    use fm_vfs::{Account, Principal, Principals};
    let mut principals = Principals {
        me: Some(1000),
        ..Principals::default()
    };
    principals.push_user(1000, "tester");
    principals.push_user(0, "root");
    principals.push_group(1000, "testers");
    principals.finish();
    let owner = Account {
        name: Some("tester".into()),
        id: Some(1000),
        sid: None,
    };
    let edit = std::rc::Rc::new(std::cell::RefCell::new(Edit {
        mode: Some(0o644),
        base_mode: Some(0o644),
        ..Edit::default()
    }));
    let shared = edit.clone();
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(500.0, 700.0))
        .build_ui(move |ui| {
            let now = Current {
                mode: Some(0o644),
                owner: Some(&owner),
                group: Some(&owner),
                folder: false,
                location: Location::Sftp,
                access: None,
                principals: Some(&principals),
            };
            fm_ui::properties_panel::show(ui, &tokens, &now, &mut shared.borrow_mut(), false);
        });
    harness.run();
    harness.get_by_label_contains("Owner: tester").click();
    harness.run_steps(3);
    harness.get_by_label("Filter").focus();
    harness.run();
    harness.get_by_label("Filter").type_text("4242");
    harness.run_steps(3);
    harness.get_by_label("Use number 4242").click();
    harness.run();
    assert_eq!(edit.borrow().owner, Some(Principal::Id(4242)));
    // Listed names are offered too.
    // The picker now shows the number; listed names are still offered.
    harness.run_steps(2);
    harness.get_by_label("Owner: 4242").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("root (0)").is_some());
}

/// Render a terminal pane showing `scene` (written by `cat` so the output is deterministic)
/// at the given line spacing, optionally with a selection from `select.0` to `select.1`
/// (screen cells), and snapshot it dark and light.
#[cfg(unix)]
fn terminal_scene(name: &str, spacing: f32, scene: &str, select: Option<((u16, u16), (u16, u16))>) {
    use fm_layout::PaneKind;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let tmp = tempfile::tempdir().expect("tmp");
    let file = tmp.path().join("scene.txt");
    // The final escape hides the cursor so the picture is stable.
    std::fs::write(&file, format!("{scene}\x1b[?25l")).expect("scene");
    let first = scene
        .chars()
        .next()
        .map(|c| c.to_string())
        .unwrap_or_default();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut tokens = tokens;
        tokens.term_line_spacing = spacing;
        let mut session = test_session();
        session.registry = Session::new().expect("session").registry;
        session.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
        session.ensure_terminal(1).expect("shell");
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(640.0, 340.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    fm_ui::terminal::show(ui, s, 1, &tokens, true);
                },
                session,
            );
        // Nothing is rendered until the scene is complete: the shell's own prompt may use
        // glyphs the test fonts lack. The scene lines are shorter than the pane is wide.
        let command = format!("clear; cat '{}'; exec sleep 1000\n", file.display());
        harness
            .state_mut()
            .dispatch_or_notice("term.input", &serde_json::json!({ "data": command }));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            harness.state_mut().poll();
            let snap = harness.state().terminal_snapshot(1).expect("terminal");
            let drawn = snap.cursor.is_none() && snap.cell(0, 0).is_some_and(|c| c.text == first);
            if drawn {
                break;
            }
            assert!(Instant::now() < deadline, "scene never appeared");
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Some((a, b)) = select {
            let snap = harness.state().terminal_snapshot(1).expect("terminal");
            let (anchor, head) = (snap.buffer_cell(a), snap.buffer_cell(b));
            harness
                .state_mut()
                .terminal_select(Some(fm_engine::term_cmds::TermSelection {
                    pane: 1,
                    anchor,
                    head,
                }));
        }
        harness.run();
        harness.snapshot(format!("{name}_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[cfg(unix)]
#[test]
fn terminal_prompt_and_output_at_default_spacing() {
    terminal_scene(
        "terminal_default_spacing",
        1.3,
        "$ ls -l\r\n\
         total 12\r\n\
         drwxr-xr-x 2 user user 4096 Dec 12 10:00 \x1b[1;34mdocs\x1b[0m\r\n\
         -rw-r--r-- 1 user user  812 Dec 12 10:01 README.md\r\n\
         -rwxr-xr-x 1 user user 2210 Dec 12 10:02 \x1b[1;32mbuild.sh\x1b[0m\r\n\
         \x1b[1;32muser@host\x1b[0m:\x1b[1;34m~/src\x1b[0m$ ",
        None,
    );
}

#[cfg(unix)]
#[test]
fn terminal_selection_across_rows_at_wide_spacing() {
    terminal_scene(
        "terminal_selection_wide_spacing",
        1.3,
        "first line of output\r\nsecond line of output\r\nthird line of output\r\nfourth line of output",
        Some(((0, 6), (2, 10))),
    );
}

/// At the tightest spacing letters overhang their row: coloured backgrounds and the
/// selection of the next row must not cut off descenders (g, j, p, q, y) of the row above.
#[cfg(unix)]
#[test]
fn terminal_tight_spacing_keeps_letters_whole() {
    terminal_scene(
        "terminal_tight_spacing",
        0.75,
        "gjpqy Agjpqy gjpqy\r\n\
         \x1b[42mÁÉ bright highlight\x1b[0m below gjpqy\r\n\
         \x1b[7mreverse video row\x1b[0m ┌──┐ ████\r\n\
         plain row with gjpqy └──┘ ▀▀▄▄\r\n\
         last selected line",
        Some(((3, 0), (4, 8))),
    );
}

#[cfg(unix)]
#[test]
fn terminal_box_and_block_characters_join_at_largest_spacing() {
    terminal_scene(
        "terminal_box_blocks_spacing",
        2.0,
        "┌─┬─┐ ╔═╦═╗ ┏━┳━┓ ╭──╮ ┌┄┬┄┐\r\n\
         │ │ │ ║ ║ ║ ┃ ┃ ┃ │  │ ╎ ╎ ╎\r\n\
         ├─┼─┤ ╠═╬═╣ ┣━╋━┫ ├──┤ └┄┴┄┘\r\n\
         │ │ │ ║ ║ ║ ┃ ┃ ┃ │  │\r\n\
         └─┴─┘ ╚═╩═╝ ┗━┻━┛ ╰──╯\r\n\
         ╟─╢ ╤═╧ ╒═╕ ╓─╖ ╳ ╱╲\r\n\
         ██████ ▀▀▄▄ ▌▐ ░▒▓█ ▖▗▘▙▚▛▜▝▞▟\r\n\
         ████▏▎▍▌▋▊▉█ ▁▂▃▄▅▆▇█",
        None,
    );
}

/// Find in a terminal: the bar, a wrapped current match, other matches and the strip.
#[cfg(unix)]
#[test]
fn terminal_find_bar_matches_and_strip() {
    use fm_layout::PaneKind;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let tmp = tempfile::tempdir().expect("tmp");
    let file = tmp.path().join("scene.txt");
    let mut scene: String = (1..=60)
        .map(|i| match i % 9 {
            0 => format!("\x1b[31mwarning\x1b[0m: unused variable in step {i}\r\n"),
            _ => format!("   Compiling step {i}\r\n"),
        })
        .collect();
    scene.push_str(&format!(
        "{} warning: a wrapped line\x1b[?25l",
        "-".repeat(66)
    ));
    std::fs::write(&file, scene).expect("scene");
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = test_session();
        session.registry = Session::new().expect("session").registry;
        session.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
        session.ensure_terminal(1).expect("shell");
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(640.0, 340.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    ui.ctx().set_theme(if tokens.dark {
                        egui::Theme::Dark
                    } else {
                        egui::Theme::Light
                    });
                    ui.visuals_mut().text_cursor.blink = false;
                    fm_ui::terminal::show(ui, s, 1, &tokens, true);
                },
                session,
            );
        let command = format!("clear; cat '{}'; exec sleep 1000\n", file.display());
        harness
            .state_mut()
            .dispatch_or_notice("term.input", &serde_json::json!({ "data": command }));
        let deadline = Instant::now() + Duration::from_secs(10);
        // Nothing is drawn before the scene is complete (see `terminal_scene`).
        loop {
            harness.state_mut().poll();
            let snap = harness.state().terminal_snapshot(1).expect("terminal");
            if snap.cursor.is_none() && snap.scrollback_len > 0 {
                break;
            }
            assert!(Instant::now() < deadline, "scene never appeared");
            std::thread::sleep(Duration::from_millis(20));
        }
        for (id, params) in [
            ("term.find.open", serde_json::Value::Null),
            ("term.find.set", serde_json::json!({"query": "warning"})),
        ] {
            harness.state_mut().dispatch(id, &params).expect("find");
        }
        loop {
            harness.step();
            let find = harness.state().terminal_find(1).expect("open").find();
            if !find.busy && find.total() == 7 {
                break;
            }
            assert!(Instant::now() < deadline, "found {}", find.total());
            std::thread::sleep(Duration::from_millis(10));
        }
        harness.run_steps(3);
        harness.snapshot(format!("terminal_find_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// A terminal pane with a hundred lines of history, scrolled to `position` lines from the
/// oldest row (fractions allowed), optionally with the pointer on the scroll bar, snapshot
/// dark and light.
#[cfg(unix)]
fn terminal_history_scene(name: &str, position: f64, hover_bar: bool, ppp: Option<f32>) {
    use egui::accesskit::{Action, ActionData, ActionRequest, TreeId};
    use fm_layout::PaneKind;
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    let pane: fm_layout::PaneId = 1;
    let bar = egui::Id::NULL
        .with(("fm-terminal", pane))
        .with("history-bar");
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut session = test_session();
        session.registry = Session::new().expect("session").registry;
        session.layout.state_mut(1).expect("pane").kind = PaneKind::Terminal;
        session.ensure_terminal(1).expect("shell");
        let mut builder = Harness::builder()
            .renderer(renderer)
            .with_accessibility_check(false)
            .with_size(egui::vec2(640.0, 340.0));
        if let Some(ppp) = ppp {
            builder = builder.with_pixels_per_point(ppp);
        }
        let mut harness = builder.build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                ui.ctx().set_theme(if tokens.dark {
                    egui::Theme::Dark
                } else {
                    egui::Theme::Light
                });
                fm_ui::terminal::show(ui, s, 1, &tokens, true);
            },
            session,
        );
        // Nothing is rendered until the output is complete (the shell's prompt may use glyphs
        // the test fonts lack).
        harness.state_mut().dispatch_or_notice(
            "term.input",
            &serde_json::json!({ "data": "clear; seq 1 100; printf 'DO%sE' N; exec sleep 1000\n" }),
        );
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            harness.state_mut().poll();
            let snap = harness.state().terminal_snapshot(1).expect("terminal");
            if snap.scrollback_len > 70
                && (0..snap.rows).any(|r| {
                    ["D", "O", "N", "E"]
                        .iter()
                        .enumerate()
                        .all(|(i, ch)| snap.cell(r, i as u16).is_some_and(|x| x.text == *ch))
                })
            {
                break;
            }
            assert!(Instant::now() < deadline, "output never appeared");
            std::thread::sleep(Duration::from_millis(20));
        }
        harness.run_steps(3);
        harness.event(egui::Event::AccessKitActionRequest(ActionRequest {
            action: Action::SetValue,
            target_tree: TreeId::ROOT,
            target_node: bar.accesskit_id(),
            data: Some(ActionData::NumericValue(position)),
        }));
        harness.run_steps(3);
        if hover_bar {
            let track = harness.get_by_label("Terminal history").rect();
            harness.hover_at(track.center());
            harness.run_steps(3);
        }
        harness.snapshot(format!("{name}_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[cfg(unix)]
#[test]
fn terminal_scroll_bar_at_rest_mid_history() {
    terminal_history_scene("terminal_scroll_bar_rest", 40.0, false, None);
}

#[cfg(unix)]
#[test]
fn terminal_scroll_bar_hovered() {
    terminal_history_scene("terminal_scroll_bar_hover", 40.0, true, None);
}

#[cfg(unix)]
#[test]
fn terminal_partly_scrolled_view_shows_the_row_above() {
    terminal_history_scene("terminal_scrolled_half_line", 40.5, false, None);
}

#[cfg(unix)]
#[test]
fn terminal_half_line_offset_is_seamless_at_125_percent_scaling() {
    terminal_history_scene("terminal_scrolled_half_line_125", 40.5, false, Some(1.25));
}

#[cfg(unix)]
#[test]
fn terminal_half_line_offset_is_seamless_at_150_percent_scaling() {
    terminal_history_scene("terminal_scrolled_half_line_150", 40.5, false, Some(1.5));
}

/// The lit Find button in a preview closes Find again, like Esc.
#[test]
fn content_find_button_opens_and_closes_find() {
    let (s, pane) = content_fixture("notes.txt", b"one\ntwo\n", false);
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(700.0, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, s, pane, &tokens);
            },
            s,
        );
    harness.run_steps(3);
    for open in [true, false] {
        harness
            .get_by_role_and_label(egui::accesskit::Role::Button, "Find")
            .click();
        harness.run_steps(3);
        let slot = harness.state().content_slot(pane).expect("slot");
        assert_eq!(slot.find().open, open);
    }
}

/// Text never runs under the floating vertical scroll bar: wrapped rows break before it, and
/// unwrapped, scrolled fully right, the longest line ends before it. With Find open the
/// overview strip sits right of the bar, so the text ends before the bar left of the strip.
#[test]
fn content_text_stays_clear_of_the_scroll_bar() {
    let line = "0123456789".repeat(30);
    let text: String = (0..200).map(|i| format!("{i:03} {line}END\n")).collect();
    for (wrap, find) in [(true, false), (false, false), (true, true), (false, true)] {
        let (mut s, pane) = content_fixture("long.txt", text.as_bytes(), false);
        if wrap {
            s.dispatch("content.toggle_wrap", &serde_json::json!({"pane": pane}))
                .expect("wrap");
        }
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 500.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::content::show(ui, s, pane, &tokens);
                },
                s,
            );
        harness.run_steps(3);
        // The right edge of what the text may use: the window's, or the strip's left.
        let mut edge = 700.0;
        if find {
            harness
                .state_mut()
                .dispatch("content.find.open", &serde_json::Value::Null)
                .expect("open");
            harness
                .state_mut()
                .dispatch("content.find.set", &serde_json::json!({"query": "END"}))
                .expect("query");
            let deadline = Instant::now() + Duration::from_secs(5);
            while harness.query_by_label_contains("Find overview").is_none() {
                assert!(Instant::now() < deadline, "no strip");
                fm_engine::content_find_cmds::prepare(harness.state_mut(), pane);
                harness.run_steps(2);
            }
            edge = harness.get_by_label_contains("Find overview").rect().left();
        }
        if !wrap {
            harness.hover_at(egui::pos2(300.0, 250.0));
            harness.event(egui::Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: egui::vec2(-100_000.0, 0.0),
                modifiers: egui::Modifiers::NONE,
                phase: egui::TouchPhase::Move,
                source: egui::MouseWheelSource::Wheel,
            });
            harness.run_steps(5);
        }
        // The bar plus a little air: text touching the bar reads as running under it.
        let limit = edge - theme::SCROLL_BAR_WIDE - 6.0;
        let rows: Vec<_> = harness.query_all_by_label_contains("END").collect();
        assert!(
            !rows.is_empty(),
            "wrap {wrap} find {find}: rows ending in sight"
        );
        for row in rows {
            let right = row.rect().right();
            assert!(
                right <= limit,
                "wrap {wrap} find {find}: text reaches {right}, too close to the bar ({limit} free)"
            );
        }
    }
}

/// A table's Source view is text: the Find button opens Find (not the row filter), and the
/// matches are found and marked on the overview strip.
#[test]
fn content_table_source_is_searchable() {
    let csv: String = std::iter::once("sku,name\n".to_string())
        .chain((0..50).map(|i| format!("{i},Zandslurf {i}\n")))
        .collect();
    let (mut s, pane) = content_fixture("items.csv", csv.as_bytes(), false);
    assert!(
        s.content_slot(pane).expect("slot").table().is_some(),
        "a table"
    );
    s.layout.focus_pane(pane).expect("focus preview");
    s.dispatch("content.toggle_source", &serde_json::json!({"pane": pane}))
        .expect("source");
    let tokens = Tokens::dark();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(700.0, 400.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::content::show(ui, s, pane, &tokens);
            },
            s,
        );
    harness.run_steps(3);
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Find")
        .click();
    harness.run_steps(3);
    assert!(
        harness
            .state()
            .content_slot(pane)
            .expect("slot")
            .find()
            .open
    );
    harness
        .state_mut()
        .dispatch(
            "content.find.set",
            &serde_json::json!({"query": "zandslurf"}),
        )
        .expect("query");
    let deadline = Instant::now() + Duration::from_secs(5);
    while harness.query_by_label_contains("Find overview").is_none() {
        assert!(Instant::now() < deadline, "no matches shown");
        harness.run_steps(2);
    }
    let slot = harness.state().content_slot(pane).expect("slot");
    assert_eq!(slot.find().total(), 50);
}

/// The Windows firewall suggestion in the Activity panel, through the real engine flow with
/// a fake Windows side.
mod firewall_notice {
    use super::*;
    use fm_discovery::{HostList, NetworkFs, Service};
    use fm_engine::firewall::{FirewallRunner, FirewallState, NetProfile, Outcome, Profile};
    use std::path::Path;
    use std::sync::Mutex;
    use std::sync::mpsc::{Receiver, Sender, channel};

    #[derive(Debug)]
    struct Fake {
        profile: Profile,
        /// While held, a change waits (the "Waiting for Windows" state).
        hold: Mutex<Option<Receiver<()>>>,
    }

    impl FirewallRunner for Fake {
        fn profiles(&self) -> Result<Vec<NetProfile>, String> {
            Ok(vec![NetProfile {
                if_index: 16,
                network: "Home Wi-Fi".into(),
                profile: self.profile,
            }])
        }
        fn make_private(&self, _: u32) -> Outcome {
            if let Some(rx) = self.hold.lock().expect("hold").take() {
                let _ = rx.recv();
            }
            Outcome::Cancelled
        }
        fn allow_private(&self, _: &Path) -> Outcome {
            Outcome::Cancelled
        }
    }

    enum Step {
        Blocked,
        Confirming,
        Changing,
        Failed,
    }

    fn session(profile: Profile, step: &Step) -> (Session, Sender<()>) {
        let (tx, rx) = channel();
        let fake = Arc::new(Fake {
            profile,
            hold: Mutex::new(Some(rx)),
        });
        let hosts = HostList::new();
        hosts.upsert(
            "media-pc._smb._tcp.local.",
            "media-pc",
            "192.168.1.31".parse().expect("ip"),
            Service::Smb,
            445,
        );
        hosts.upsert_queried(
            "nas._smb._tcp.local.",
            "nas",
            "192.168.1.20".parse().expect("ip"),
            Service::Smb,
            445,
        );
        hosts.query_round_done();
        hosts.query_round_done();
        let mut s = test_session();
        s.registry = Session::new().expect("session").registry;
        s.backends
            .register_network(Arc::new(NetworkFs::fixed(hosts)));
        s.firewall.use_runner(fake as Arc<dyn FirewallRunner>, true);
        let net = VfsUri::network();
        {
            let st = s.layout.state_mut(1).expect("pane");
            st.kind = fm_layout::PaneKind::Network;
            st.tree = fm_layout::TreeState::new(net.clone());
            st.navigate(net.clone());
        }
        s.submit_read(net.clone()).expect("submit");
        wait_ready(&mut s, &net);
        let until = |s: &mut Session, done: &dyn Fn(&FirewallState) -> bool| {
            let deadline = Instant::now() + Duration::from_secs(10);
            while !done(s.firewall.state()) {
                s.poll();
                assert!(Instant::now() < deadline, "stuck: {:?}", s.firewall.state());
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        until(&mut s, &|st| matches!(st, FirewallState::Blocked(_)));
        let id = match profile {
            Profile::Public => "network.firewall.make_private",
            _ => "network.firewall.allow_private",
        };
        let null = serde_json::Value::Null;
        match step {
            Step::Blocked => {}
            Step::Confirming => s.dispatch(id, &null).expect("confirm"),
            Step::Changing => {
                s.dispatch(id, &null).expect("confirm");
                s.dispatch(id, &null).expect("change");
            }
            Step::Failed => {
                drop(tx);
                let (tx2, _) = channel();
                s.dispatch(id, &null).expect("first");
                if matches!(profile, Profile::Public) {
                    s.dispatch(id, &null).expect("change");
                }
                until(&mut s, &|st| matches!(st, FirewallState::Failed(..)));
                return (s, tx2);
            }
        }
        (s, tx)
    }

    #[test]
    fn firewall_notice_dark_light() {
        let _gpu = lock_gpu();
        let mut results = SnapshotResults::new();
        for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
            for (name, profile, step) in [
                ("public", Profile::Public, Step::Blocked),
                ("private_failed", Profile::Private, Step::Failed),
                ("changing", Profile::Public, Step::Changing),
                ("confirm", Profile::Public, Step::Confirming),
            ] {
                let Some(renderer) = renderer_or_skip() else {
                    return;
                };
                let (mut session, hold) = session(profile, &step);
                let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
                    theme::apply_to(ui.ctx(), &tokens);
                    let _ = pane::show(ui, &mut session, 1, &tokens);
                    fm_ui::jobs::show(ui.ctx(), &mut session, &tokens);
                    fm_ui::firewall_card::confirm_dialog(ui.ctx(), &mut session, &tokens);
                });
                harness.set_size(egui::vec2(900.0, 520.0));
                harness.run_steps(4);
                harness.snapshot(format!("activity_firewall_{name}_{theme}"));
                results.extend_harness(&mut harness);
                drop(hold);
            }
        }
    }
}

/// With a tool dock open a Files pane can get very low: its status line stays inside it.
#[test]
fn a_low_files_pane_keeps_its_status_line() {
    use egui_kittest::kittest::Queryable;
    let tokens = Tokens::dark();
    for height in [200.0, 230.0, 260.0, 400.0] {
        let session = with_fixed_places(fixture_in(Session::new().expect("session")));
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, height))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    pane::show(ui, s, 1, &tokens);
                },
                session,
            );
        harness.run_steps(4);
        let button = harness.get_by_label("Sidebar").rect();
        assert!(button.bottom() <= height, "{button:?} in {height}");
        let header = harness.get_by_label("View mode: Regular").rect();
        assert!(header.bottom() <= button.top(), "{header:?} in {height}");
        let row = harness.get_by_label("docs/").rect();
        assert!(row.top() < button.top(), "{row:?} in {height}");
    }
}
