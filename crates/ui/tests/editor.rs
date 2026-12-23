//! Edit mode of the Content pane (capability `text-editor`): snapshots in dark and light
//! (coloured code, find bar, unsaved-changes warning) and a scroll soak over a large
//! buffer. Snapshots skip when no GPU adapter is available.
//!
//! Update with `UPDATE_SNAPSHOTS=1 cargo test -p fm-ui --test editor`.
//!
//! Pixel-snapshot tests end in `_dark_light` or `_snapshot`: the Windows workflow runs them
//! only in its informational snapshot step (baselines are rendered on Linux).
#![allow(clippy::expect_used)]

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui_kittest::{Harness, SnapshotResults, kittest::Queryable, wgpu::WgpuTestRenderer};
use fm_engine::Session;
use fm_engine::editor_doc::Phase;
use fm_layout::PaneId;
use fm_testkit::MemFs;
use fm_ui::theme::{self, Tokens};
use fm_vfs::VfsUri;
use serde_json::json;

static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

const RUST: &str = r#"// Rainbow of tokens.
use std::collections::HashMap;

/// Counts words.
pub fn count(text: &str) -> HashMap<&str, usize> {
    let mut out = HashMap::new();
    for word in text.split_whitespace() {
        *out.entry(word).or_insert(0) += 1;
    }
    out
}

fn main() {
    let n = 42;
    println!("{n} {:?}", count("a b a"));
}
"#;

fn renderer_or_skip() -> Option<WgpuTestRenderer> {
    match std::panic::catch_unwind(WgpuTestRenderer::new) {
        Ok(renderer) => Some(renderer),
        Err(_) => {
            eprintln!("skipping snapshot: no wgpu adapter available");
            None
        }
    }
}

/// A session editing `name` with `text`, loaded (and parsed, for code).
fn editing(name: &str, text: &str) -> (Session, PaneId) {
    let mem = MemFs::new();
    let uri = VfsUri::parse(&format!("/w/{name}")).expect("uri");
    mem.put_file_at(&uri, text.as_bytes(), SystemTime::UNIX_EPOCH)
        .expect("put");
    let mut s = Session::new().expect("session");
    s.backends.register(Arc::new(mem));
    s.dispatch("editor.open", &json!({ "uri": uri.to_string() }))
        .expect("open");
    let pane = s.layout.focused();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.poll();
        let ready = s.editor(pane).is_some_and(|d| {
            d.phase == Phase::Ready
                && d.syntax
                    .as_ref()
                    .is_none_or(|syn| syn.is_current(&d.buffer))
        });
        if ready {
            break;
        }
        assert!(Instant::now() < deadline, "editor never loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
    (s, pane)
}

fn snapshot(
    name: &str,
    mut s: Session,
    pane: PaneId,
    tokens: Tokens,
    results: &mut SnapshotResults,
) {
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    // Sized from the first frame: dialogs keep the position they open at.
    let mut harness = Harness::builder()
        .renderer(renderer)
        .with_size(egui::vec2(640.0, 420.0))
        .build_ui(move |ui| {
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            theme::apply_to(ui.ctx(), &tokens);
            fm_ui::editor::show(ui, &mut s, pane, &tokens);
        });
    harness.run();
    harness.snapshot(name);
    results.extend_harness(&mut harness);
}

#[test]
fn coloured_code_dark_light() {
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let (mut s, pane) = editing("main.rs", RUST);
        s.dispatch("editor.goto_line", &json!({"line": 6, "column": 12}))
            .expect("caret");
        snapshot(
            &format!("editor_code_{theme}"),
            s,
            pane,
            tokens,
            &mut results,
        );
    }
}

#[test]
fn find_bar_and_selection_dark_light() {
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let (mut s, pane) = editing("main.rs", RUST);
        s.dispatch(
            "editor.find",
            &json!({"query": "count", "replace": true, "replacement": "tally"}),
        )
        .expect("find");
        s.dispatch("editor.find_next", &json!(null)).expect("next");
        snapshot(
            &format!("editor_find_{theme}"),
            s,
            pane,
            tokens,
            &mut results,
        );
    }
}

#[test]
fn unsaved_warning_names_the_autosave_preference_dark_light() {
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let (mut s, pane) = editing("notes.txt", "Shopping\n- milk\n- bread\n");
        s.prefs.editor.autosave = false;
        s.dispatch("editor.input", &json!({"op": "insert", "text": "Weekend "}))
            .expect("type");
        s.dispatch("editor.toggle", &json!(null)).expect("leave");
        assert!(s.editor(pane).expect("doc").leave_prompt);
        snapshot(
            &format!("editor_unsaved_{theme}"),
            s,
            pane,
            tokens,
            &mut results,
        );
    }
}

/// The editor lays out only what is visible: scrolling a 400 000-line buffer from top
/// to bottom, frame by frame, stays fast and never needs the whole text laid out.
#[test]
fn scrolling_a_large_buffer_stays_fast() {
    let line = "the quick brown fox jumps over the lazy dog 0123456789 abcdefghij\n";
    let text = line.repeat(400_000);
    let (s, pane) = editing("big.txt", &text);
    let tokens = Tokens::dark();
    let session = std::rc::Rc::new(std::cell::RefCell::new(s));
    let shared = session.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(800.0, 600.0))
        .build_ui(move |ui| {
            fm_ui::editor::show(ui, &mut shared.borrow_mut(), pane, &tokens);
        });
    harness.run_steps(2);
    let started = Instant::now();
    for step in 0..40u64 {
        let line = step * 10_000;
        session
            .borrow_mut()
            .dispatch("editor.goto_line", &json!({ "line": line + 1 }))
            .expect("goto");
        harness.run_steps(1);
    }
    let per_frame = started.elapsed() / 40;
    let s = session.borrow();
    let doc = s.editor(pane).expect("doc");
    assert!(doc.scroll_line > 300_000, "view followed the caret");
    assert!(
        per_frame < Duration::from_millis(500),
        "a frame took {per_frame:?}; the view must not scale with the file"
    );
}

#[test]
fn folded_code_and_rainbow_brackets_dark_light() {
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let (mut s, pane) = editing("main.rs", RUST);
        s.dispatch("editor.fold", &json!({"line": 5}))
            .expect("fold count()");
        assert!(
            !s.editor(pane).expect("doc").folds.is_empty(),
            "the function folded"
        );
        s.dispatch("editor.goto_line", &json!({"line": 15, "column": 14}))
            .expect("caret in nested brackets");
        snapshot(
            &format!("editor_folded_{theme}"),
            s,
            pane,
            tokens,
            &mut results,
        );
    }
}

#[test]
fn live_preview_split_dark_light() {
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    for (tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
        let (mut s, editor) = editing("notes.md", "# Notes\n\nSaved text.\n");
        s.dispatch("editor.open_live_preview", &json!(null))
            .expect("live preview");
        s.dispatch("editor.input", &json!({"op": "move", "to": "doc_end"}))
            .expect("end");
        s.dispatch(
            "editor.input",
            &json!({"op": "insert", "text": "- an unsaved bullet\n"}),
        )
        .expect("type");
        let follower = s
            .layout
            .panes()
            .into_iter()
            .find(|p| *p != editor && s.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
            .expect("follower");
        let deadline = Instant::now() + Duration::from_secs(10);
        while !s.contents.slot(follower).is_some_and(|slot| {
            matches!(slot.body(), fm_engine::content_cmds::Body::Static(p) if format!("{p:?}").contains("unsaved bullet"))
        }) {
            assert!(Instant::now() < deadline, "live preview never rendered");
            s.poll();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            s.editor(editor).expect("doc").dirty(),
            "typing alone saves nothing"
        );
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let mut harness = Harness::builder().renderer(renderer).build_ui(move |ui| {
            ui.ctx().set_theme(if tokens.dark {
                egui::Theme::Dark
            } else {
                egui::Theme::Light
            });
            theme::apply_to(ui.ctx(), &tokens);
            ui.columns(2, |cols| {
                if let [left, right] = cols {
                    fm_ui::editor::show(left, &mut s, editor, &tokens);
                    fm_ui::content::show(right, &mut s, follower, &tokens);
                }
            });
        });
        harness.set_size(egui::vec2(900.0, 360.0));
        harness.run();
        harness.snapshot(format!("editor_live_preview_{theme}"));
        results.extend_harness(&mut harness);
    }
}

#[test]
fn colour_schemes_dark_light() {
    use fm_engine::editor_prefs::EditorScheme;
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    for scheme in [EditorScheme::Warm, EditorScheme::HighContrast] {
        for (mut tokens, theme) in [(Tokens::dark(), "dark"), (Tokens::light(), "light")] {
            tokens.code = theme::CodePalette::of(scheme, tokens.dark);
            if scheme == EditorScheme::HighContrast {
                tokens.rainbow = theme::CodePalette::contrast_rainbow(tokens.dark);
            }
            let (mut s, pane) = editing("main.rs", RUST);
            s.prefs.editor.scheme = scheme;
            s.dispatch("editor.goto_line", &json!({"line": 6, "column": 12}))
                .expect("caret");
            snapshot(
                &format!("editor_scheme_{}_{theme}", scheme.id()),
                s,
                pane,
                tokens,
                &mut results,
            );
        }
    }
}

/// Preferences › Editor › Opening files: one segmented choice per kind of file.
#[test]
fn preferences_choose_the_editor_per_kind() {
    use fm_engine::editor_prefs::{EditorKind, EditorTarget};
    let mut s = Session::new().expect("session");
    s.preferences_open = true;
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(1100.0, 1400.0))
        .build_ui_state(
            move |ui, s| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::preferences::show(ui.ctx(), s, &tokens);
            },
            s,
        );
    h.run();
    h.get_by_label("Editor").click();
    h.run();
    h.get_by_label("Logs: External editor").scroll_to_me();
    h.run();
    h.get_by_label("Logs: External editor").click();
    h.run();
    let open = &h.state().prefs.editor.open;
    assert_eq!(open.get(EditorKind::Log), EditorTarget::External);
    assert_eq!(
        open.get(EditorKind::Code),
        EditorTarget::Internal,
        "only that kind"
    );
}

/// The pane's zoom scales the editor's text (not its toolbar), like the rendered preview.
#[test]
fn pane_zoom_scales_the_text_snapshot() {
    let _gpu = GPU.lock().unwrap_or_else(|p| p.into_inner());
    let mut results = SnapshotResults::new();
    let (mut s, pane) = editing("main.rs", RUST);
    for _ in 0..2 {
        s.dispatch("content.scale.in", &json!({ "pane": pane }))
            .expect("zoom in");
    }
    let scale = s.content_slot(pane).map_or(1.0, |slot| slot.pane().scale);
    assert!(scale > 1.2, "zoomed to {scale}");
    snapshot("editor_zoomed_dark", s, pane, Tokens::dark(), &mut results);
}

/// "Save changes?": the title-bar × and Escape cancel (the edits stay), Don't save drops
/// them, and the hint opens Preferences on the Editor page.
#[test]
fn save_prompt_closes_as_cancel_and_links_to_preferences() {
    for how in ["title bar", "escape", "hint", "discard"] {
        let (mut s, pane) = editing("notes.txt", "Shopping\n");
        s.prefs.editor.autosave = false;
        s.dispatch("editor.input", &json!({"op": "insert", "text": "Weekend "}))
            .expect("type");
        s.dispatch("editor.toggle", &json!(null)).expect("leave");
        assert!(s.editor(pane).expect("doc").leave_prompt);
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(egui::vec2(800.0, 500.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::editor::show(ui, s, pane, &tokens);
                },
                s,
            );
        h.run();
        match how {
            "title bar" => h.get_by_label("Close window").click(),
            "escape" => h.key_press(egui::Key::Escape),
            "hint" => h.get_by_label("Turn it on in Preferences").click(),
            _ => h.get_by_label("Don't save").click(),
        }
        h.run();
        let s = h.state();
        let doc = s.editor(pane);
        if how == "discard" {
            assert!(doc.is_none_or(|d| !d.dirty()), "edits dropped");
        } else {
            let doc = doc.expect("still editing");
            assert!(!doc.leave_prompt, "{how}: prompt closed");
            assert!(doc.dirty(), "{how}: edits kept");
        }
        assert_eq!(s.preferences_open, how == "hint", "{how}");
    }
}

/// As in the Preview: a triple-click selects the line (without its line ending) and does not
/// scroll sideways; a drag that follows extends by whole lines.
#[test]
fn triple_click_selects_the_line_and_a_drag_extends_by_lines() {
    let text: String = (0..60)
        .map(|n| format!("line {n} {}\n", "long ".repeat(n % 7 * 30)))
        .collect();
    let (s, pane) = editing("lines.txt", &text);
    let tokens = Tokens::dark();
    let session = std::rc::Rc::new(std::cell::RefCell::new(s));
    let shared = session.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 420.0))
        .build_ui(move |ui| {
            fm_ui::editor::show(ui, &mut shared.borrow_mut(), pane, &tokens);
        });
    // Test frames are far apart in time: allow for that as a quick succession of clicks.
    harness
        .ctx
        .options_mut(|o| o.input_options.max_double_click_delay = 10.0);
    harness.run_steps(2);
    let at = egui::pos2(120.0, 200.0);
    let button = |pressed: bool| egui::Event::PointerButton {
        pos: at,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    harness.hover_at(at);
    harness.step();
    for _ in 0..3 {
        harness.event(button(true));
        harness.event(button(false));
        harness.step();
    }
    harness.run_steps(2);
    let line_of = |s: &Session| {
        let doc = s.editor(pane).expect("doc");
        let (a, b) = doc.selection();
        let pos = doc.buffer.char_to_pos(a).expect("pos");
        let start = doc.buffer.line_start(pos.line).expect("start");
        let len = doc.buffer.line_len(pos.line).expect("len");
        (pos.line, a == start, b - a, len, doc.scroll_line)
    };
    let (line, at_start, selected, len, _) = line_of(&session.borrow());
    assert!(
        at_start && selected == len && len > 0,
        "line {line}: {selected} of {len}"
    );
    // Click twice and press a third time, then drag down: whole lines, from the clicked one.
    for _ in 0..2 {
        harness.event(button(true));
        harness.event(button(false));
        harness.step();
    }
    harness.event(button(true));
    harness.step();
    for y in [210.0, 240.0, 260.0] {
        harness.event(egui::Event::PointerMoved(egui::pos2(60.0, y)));
        harness.step();
    }
    let s = session.borrow();
    let doc = s.editor(pane).expect("doc");
    let (a, b) = doc.selection();
    let end = doc.buffer.char_to_pos(b).expect("pos");
    assert_eq!(doc.buffer.char_to_pos(a).expect("pos").line, line);
    assert!(end.line > line, "the drag reached a later line");
    assert_eq!(Some(end.col), doc.buffer.line_len(end.line), "to its end");
}

/// A file that is one 13 MB line, wrapped: the wheel scrolls through it, a frame stays
/// cheap (only the rows in sight are laid out), and the caret at the end brings the end
/// into view.
#[test]
fn a_wrapped_single_line_file_scrolls_through_its_line() {
    let mut text = "{\"sku\": \"1358633\", \"name\": \"Gallagher S200\"}, ".repeat(260_000);
    text.push_str("THE-END");
    let len = text.chars().count();
    let (mut s, pane) = editing("put.json", &text);
    if !s.editor(pane).expect("doc").wrap {
        s.dispatch("editor.toggle_wrap", &json!({ "pane": pane }))
            .expect("wrap");
    }
    let tokens = Tokens::dark();
    let session = std::rc::Rc::new(std::cell::RefCell::new(s));
    let shared = session.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(700.0, 420.0))
        .build_ui(move |ui| {
            fm_ui::editor::show(ui, &mut shared.borrow_mut(), pane, &tokens);
        });
    harness.run_steps(2);
    // The text drawn: the piece of the line laid out this frame.
    let drawn = |h: &Harness<'_>| -> String {
        h.output()
            .shapes
            .iter()
            .filter_map(|c| match &c.shape {
                egui::Shape::Text(t) if t.galley.job.text.len() > 200 => {
                    Some(t.galley.job.text.clone())
                }
                _ => None,
            })
            .next()
            .unwrap_or_default()
    };
    let first = drawn(&harness);
    assert!(
        first.starts_with("{\"sku\""),
        "the top of the line: {}",
        first.chars().take(40).collect::<String>()
    );
    let started = Instant::now();
    for _ in 0..10 {
        harness.hover_at(egui::pos2(300.0, 200.0));
        harness.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -3_000.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        harness.run_steps(1);
    }
    let per_frame = started.elapsed() / 10;
    assert!(
        per_frame < Duration::from_millis(500),
        "a frame took {per_frame:?}"
    );
    let scrolled = drawn(&harness);
    assert!(
        !scrolled.is_empty() && scrolled != first,
        "the wheel moved through the line"
    );
    assert!(first.len() < 100_000, "only the rows in sight are laid out");
    {
        let mut s = session.borrow_mut();
        let doc = s.editor_mut(pane).expect("doc");
        doc.caret = len;
        doc.anchor = len;
        doc.reveal = true;
    }
    harness.run_steps(3);
    assert!(
        drawn(&harness).ends_with("THE-END"),
        "the end of the line is in view"
    );
}

#[test]
fn toggling_wrap_keeps_the_middle_line_in_view() {
    let text: String = (0..300)
        .map(|n| format!("line {n} {}\n", "word ".repeat(40)))
        .collect();
    let (s, pane) = editing("wide.txt", &text);
    let tokens = Tokens::dark();
    let session = std::rc::Rc::new(std::cell::RefCell::new(s));
    let shared = session.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 420.0))
        .build_ui(move |ui| {
            fm_ui::editor::show(ui, &mut shared.borrow_mut(), pane, &tokens);
        });
    harness.run_steps(2);
    session
        .borrow_mut()
        .editor_mut(pane)
        .expect("doc")
        .scroll_line = 150;
    harness.run_steps(2);
    let toggle = |harness: &mut Harness<'_>| {
        session
            .borrow_mut()
            .dispatch("editor.toggle_wrap", &json!({ "pane": pane }))
            .expect("toggle");
        harness.run_steps(2);
        session.borrow().editor(pane).expect("doc").scroll_line
    };
    // Wrapped, each line takes several rows: the top moves down towards the middle line,
    // which was about 12 lines below the old top.
    let wrapped = toggle(&mut harness);
    assert!((155..=168).contains(&wrapped), "wrapped top {wrapped}");
    // And back: the old view again, give or take a line.
    let unwrapped = toggle(&mut harness);
    assert!(
        (148..=152).contains(&unwrapped),
        "unwrapped top {unwrapped}"
    );
}

/// Capability `text-editor`: scroll the preview of an HTML page half way down, switch to
/// Edit mode as the pen button does, and the editor keeps that place on screen.
#[test]
fn edit_mode_opens_where_the_preview_was_scrolled() {
    let html: String = (1..=160)
        .map(|n| format!("<p>Paragraph {n} of the page</p>\n"))
        .collect();
    // As in the app: the Files pane's cursor is on the page, the Content pane previews it.
    let dir = tempfile::tempdir().expect("tmp");
    std::fs::write(dir.path().join("page.html"), &html).expect("write");
    let mut s = Session::new().expect("session");
    let folder = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
    let files = s.layout.focused();
    s.layout
        .state_mut(files)
        .expect("pane")
        .navigate(folder.clone());
    s.ensure_read(folder).expect("read");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !s.pane_view_ready(files) {
        s.poll();
        assert!(Instant::now() < deadline, "listing never loaded");
        std::thread::sleep(Duration::from_millis(5));
    }
    let row = {
        let (entries, ix) = s.pane_view(files).expect("view");
        ix.order
            .iter()
            .position(|i| {
                entries
                    .get(*i as usize)
                    .is_some_and(|e| e.name == "page.html")
            })
            .expect("row")
    };
    {
        let st = s.layout.state_mut(files).expect("pane");
        st.listing.on_current = false;
        st.listing.on_parent = false;
        st.listing.focused_row = row;
    }
    s.dispatch("view.content.toggle", &json!({}))
        .expect("Content pane");
    let pane = s
        .layout
        .panes()
        .into_iter()
        .find(|p| s.pane_kind(*p) == Some(fm_layout::PaneKind::Content))
        .expect("Content pane");
    while !matches!(
        s.content_slot(pane).map(|slot| slot.body()),
        Some(fm_engine::content_cmds::Body::Static(c)) if matches!(&**c, fm_content::Content::Text(_))
    ) {
        s.poll();
        assert!(Instant::now() < deadline, "preview never showed the page");
        std::thread::sleep(Duration::from_millis(5));
    }
    let tokens = Tokens::dark();
    let session = std::rc::Rc::new(std::cell::RefCell::new(s));
    let shared = session.clone();
    let mut h = Harness::builder()
        .with_size(egui::vec2(700.0, 500.0))
        .build_ui(move |ui| {
            let mut s = shared.borrow_mut();
            s.poll();
            let _ = fm_ui::content::show(ui, &mut s, pane, &tokens);
        });
    h.run_steps(3);
    h.hover_at(egui::pos2(350.0, 250.0));
    for _ in 0..12 {
        h.event(egui::Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: egui::vec2(0.0, -200.0),
            modifiers: egui::Modifiers::NONE,
            phase: egui::TouchPhase::Move,
            source: egui::MouseWheelSource::Wheel,
        });
        h.run_steps(2);
    }
    h.run_steps(30);
    let top = match session
        .borrow()
        .content_slot(pane)
        .and_then(|slot| slot.view_top().cloned())
    {
        Some((_, fm_engine::content_cmds::PreviewTop::Line(line))) => line,
        other => panic!("preview recorded no top line: {other:?}"),
    };
    assert!(top > 20, "the preview did not scroll: top {top}");
    session
        .borrow_mut()
        .dispatch("editor.toggle", &json!({ "pane": pane }))
        .expect("to editor");
    let deadline = Instant::now() + Duration::from_secs(20);
    while !session
        .borrow()
        .editor(pane)
        .is_some_and(|d| d.phase == Phase::Ready)
    {
        h.run_steps(1);
        assert!(Instant::now() < deadline, "editor never loaded");
    }
    h.run_steps(5);
    let shown = session.borrow().editor(pane).expect("editor").scroll_line;
    assert!(
        shown.abs_diff(top) <= 1,
        "editor shows line {shown}, the preview showed {top}"
    );

    // And back: the preview comes back at the editor's line.
    session
        .borrow_mut()
        .dispatch("editor.toggle", &json!({ "pane": pane }))
        .expect("to preview");
    let deadline = Instant::now() + Duration::from_secs(20);
    while session.borrow().editor(pane).is_some() {
        h.run_steps(1);
        assert!(Instant::now() < deadline, "editor never closed");
    }
    h.run_steps(10);
    let back = session
        .borrow()
        .content_slot(pane)
        .and_then(|slot| slot.view_top().cloned());
    assert!(
        matches!(back, Some((_, fm_engine::content_cmds::PreviewTop::Line(l))) if l.abs_diff(shown) <= 1),
        "preview came back at {back:?}, the editor showed {shown}"
    );
}

/// Capability `text-editor`: while Find has matches an overview strip beside the text shows
/// a tick per match; ticks follow edits, and a click scrolls there without moving the caret.
#[test]
fn find_matches_show_on_an_overview_strip() {
    let text: String = (0..300)
        .map(|n| {
            if [40, 120, 260].contains(&n) {
                format!("NEEDLE {n}\n")
            } else {
                format!("line {n}\n")
            }
        })
        .collect();
    let (mut s, pane) = editing("long.txt", &text);
    let tokens = Tokens::dark();
    let ticks = |h: &Harness<'_>, strip: egui::Rect| -> Vec<f32> {
        h.output()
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
            .collect()
    };
    s.dispatch("editor.find", &json!({"query": "NEEDLE"}))
        .expect("find");
    let deadline = Instant::now() + Duration::from_secs(10);
    while s.editor(pane).expect("doc").find.matches.len() != 3 {
        assert!(Instant::now() < deadline, "matches never counted");
        s.poll();
        std::thread::sleep(Duration::from_millis(5));
    }
    let session = std::rc::Rc::new(std::cell::RefCell::new(s));
    let shared = session.clone();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(640.0, 420.0))
        .build_ui(move |ui| {
            theme::apply_to(ui.ctx(), &tokens);
            fm_ui::editor::show(ui, &mut shared.borrow_mut(), pane, &tokens);
        });
    harness.run_steps(2);
    let strip = harness
        .get_by_label_contains("Find overview: 3 matches")
        .rect();
    let at = ticks(&harness, strip);
    assert_eq!(at.len(), 3, "{at:?}");
    for (y, line) in at.iter().zip([40.0, 120.0, 260.0]) {
        assert!((y - line / 301.0).abs() < 0.03, "line {line} at {y}");
    }
    // A click near the bottom looks there; the caret stays on line 0.
    let caret = session.borrow().editor(pane).expect("doc").caret;
    let bottom = egui::pos2(strip.center().x, strip.bottom() - 2.0);
    harness.drag_at(bottom);
    harness.run();
    harness.drop_at(bottom);
    harness.run_steps(3);
    let top = session.borrow().editor(pane).expect("doc").scroll_line;
    assert!(top > 200, "scrolled to the end: {top}");
    assert_eq!(session.borrow().editor(pane).expect("doc").caret, caret);
    // Fifty lines typed at the top push every tick down.
    for _ in 0..50 {
        session
            .borrow_mut()
            .dispatch("editor.input", &json!({"op": "newline", "pane": pane}))
            .expect("newline");
    }
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        session.borrow_mut().poll();
        harness.run_steps(2);
        let moved = harness
            .query_by_label_contains("Find overview: 3 matches")
            .map(|n| ticks(&harness, n.rect()))
            .is_some_and(|t| t.first().is_some_and(|y| (y - 90.0 / 351.0).abs() < 0.03));
        if moved {
            break;
        }
        assert!(Instant::now() < deadline, "ticks never followed the edit");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Closed, the strip goes.
    session
        .borrow_mut()
        .dispatch("editor.find_close", &json!({"pane": pane}))
        .expect("close");
    harness.run_steps(2);
    assert!(harness.query_by_label_contains("Find overview").is_none());
}

/// A 20 MB paste reaches the buffer whole, one long line or many.
#[test]
fn a_twenty_megabyte_paste_arrives_whole() {
    let items: Vec<String> = (0..400_000)
        .map(|i| format!("{{\"id\":{i},\"name\":\"item {i}\",\"tags\":[\"a\",\"b\"]}}"))
        .collect();
    for text in [
        format!("[{}]", items.join(",")),
        format!("[\n{}\n]\n", items.join(",\n")),
    ] {
        let (s, pane) = editing("big.json", "");
        let tokens = Tokens::dark();
        let session = std::rc::Rc::new(std::cell::RefCell::new(s));
        let shared = session.clone();
        let mut harness = Harness::builder()
            .with_size(egui::vec2(800.0, 600.0))
            .build_ui(move |ui| {
                fm_ui::editor::show(ui, &mut shared.borrow_mut(), pane, &tokens);
            });
        harness.run_steps(2);
        harness.event(egui::Event::Paste(text.clone()));
        harness.run_steps(3);
        let s = session.borrow();
        let doc = s.editor(pane).expect("doc");
        assert_eq!(doc.buffer.len_bytes(), text.len());
        assert!(s.notice.is_none(), "{:?}", s.notice);
    }
}

/// The lit Find button closes the find bar again.
#[test]
fn the_find_button_opens_and_closes_find() {
    let (s, pane) = editing("notes.txt", "Shopping\n");
    let tokens = Tokens::dark();
    let mut h = Harness::builder()
        .with_size(egui::vec2(800.0, 500.0))
        .build_ui_state(
            move |ui, s: &mut Session| {
                theme::apply_to(ui.ctx(), &tokens);
                fm_ui::editor::show(ui, s, pane, &tokens);
            },
            s,
        );
    h.run();
    for open in [true, false] {
        h.get_by_role_and_label(egui::accesskit::Role::Button, "Find")
            .click();
        h.run();
        let doc = h.state().editor(pane).expect("doc");
        assert_eq!(doc.find.open, open);
    }
}
