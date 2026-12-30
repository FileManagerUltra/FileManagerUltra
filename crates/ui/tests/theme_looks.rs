//! Whole-workspace looks (capability `theming`): dual Files, every illustrated accent and
//! enlarged text as pictures, and a six-pane workspace checked for selection and focus.
//! Pictures skip without a GPU adapter. `FM_LOOKS=<dir>` also writes the six-pane pictures,
//! which hold a real shell and repository and so are never compared.
#![allow(clippy::expect_used)]

use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use egui::{Rect, Ui, pos2, vec2};
use egui_kittest::kittest::Queryable;
use egui_kittest::{Harness, SnapshotResults, wgpu::WgpuTestRenderer};
use fm_engine::{Prefs, Session, ThemePreference};
use fm_testkit::MemFs;
use fm_ui::theme::{self, Tokens};
use fm_ui::{dialogs::Dialogs, pane, workspaces};
use fm_vfs::VfsUri;
use serde_json::json;

static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn lock_gpu() -> std::sync::MutexGuard<'static, ()> {
    GPU.lock().unwrap_or_else(|p| p.into_inner())
}

fn renderer_or_skip() -> Option<WgpuTestRenderer> {
    let renderer = std::panic::catch_unwind(WgpuTestRenderer::new).ok();
    if renderer.is_none() {
        eprintln!("skipping: no wgpu adapter available");
    }
    renderer
}

fn wait_until(s: &mut Session, what: &str, done: impl Fn(&mut Session) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        s.poll();
        if done(s) {
            return;
        }
        assert!(Instant::now() < deadline, "{what} never settled");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn prefs(dark: bool, accent: Option<&str>) -> Prefs {
    Prefs {
        theme: if dark {
            ThemePreference::Dark
        } else {
            ThemePreference::Light
        },
        accent: accent.map(str::to_string),
        ..Default::default()
    }
}

fn apply(ui: &Ui, tokens: &Tokens) {
    theme::apply_to(ui.ctx(), tokens);
    ui.ctx().set_theme(if tokens.dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    });
}

fn uri(path: &str) -> VfsUri {
    VfsUri::parse(path).expect("uri")
}

fn places(mut s: Session) -> Session {
    use fm_engine::places_cmds::{Place, PlaceKind, StandardPlaces};
    s.standard_places = StandardPlaces(vec![Place {
        name: "Home".into(),
        uri: uri("/home/alice"),
        bookmark: false,
        kind: PlaceKind::Home,
    }]);
    s
}

/// One Files pane on a folder of every common kind of file, `Edit.php` selected.
fn files_session() -> Session {
    let mem = MemFs::new();
    for dir in ["docs", "pics", "src"] {
        mem.mkdirs_str(&format!("/home/alice/{dir}"))
            .expect("mkdirs");
    }
    for (name, size) in [
        ("Edit.php", 642),
        ("Index.php", 3175),
        ("View.php", 910),
        ("backup.zip", 48_111),
        ("beach 2026-12-04.jpg", 1_111_111),
        ("clip.mp4", 888_888),
        ("notes.txt", 14),
        ("song.flac", 100_000),
        ("table.csv", 7),
    ] {
        mem.put_file_at(
            &uri(&format!("/home/alice/{name}")),
            &vec![0u8; size],
            SystemTime::UNIX_EPOCH,
        )
        .expect("put");
    }
    let mut s = places(Session::new().expect("session"));
    s.backends.register(Arc::new(mem));
    let home = uri("/home/alice");
    s.layout.state_mut(1).expect("pane").location = home.clone();
    s.submit_read(home.clone()).expect("submit");
    wait_until(&mut s, "folder", |s| s.dirs.state(&home).is_ready());
    select(&mut s, 1, "Edit.php");
    s
}

fn select(s: &mut Session, pane: u64, name: &str) {
    let row = s
        .pane_view(pane)
        .and_then(|(entries, ix)| {
            ix.order
                .iter()
                .position(|i| entries.get(*i as usize).is_some_and(|e| e.name == name))
        })
        .expect("row");
    let state = s.layout.state_mut(pane).expect("pane");
    state.listing.select_only(Some(name), row);
}

fn cell(ui: &mut Ui, rect: Rect, add: impl FnOnce(&mut Ui)) {
    ui.scope_builder(egui::UiBuilder::new().max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        add(ui);
    });
}

/// Two Files panes below the workspace tabs, one in Details view; the left one is active.
fn dual_files() -> Session {
    let mut s = files_session();
    for name in ["AI workspace", "SFTP Space"] {
        s.dispatch("workspace.new", &json!({ "name": name }))
            .expect("new");
    }
    s.dispatch("workspace.switch", &json!({ "n": 1 }))
        .expect("switch");
    s.layout
        .split(1, fm_layout::Axis::Horizontal, 0.5)
        .expect("split");
    s.layout.state_mut(1).expect("pane").view = Some(fm_layout::ListingView::Details);
    select(&mut s, 2, "notes.txt");
    s.layout.focus_pane(1).expect("focus");
    s
}

fn show_dual(ui: &mut Ui, s: &mut Session, tokens: &Tokens, dialogs: &mut Dialogs) {
    let area = ui.max_rect();
    ui.painter().rect_filled(area, 0.0, tokens.panel);
    let bar = 40.0 * (tokens.font_size / 14.0).max(1.0);
    cell(ui, area.with_max_y(area.top() + bar), |ui| {
        workspaces::tab_bar(ui, s, tokens, dialogs);
    });
    let body = area.with_min_y(area.top() + bar);
    let mid = body.center().x;
    for (id, rect) in [
        (1, body.with_max_x(mid - 3.0)),
        (2, body.with_min_x(mid + 3.0)),
    ] {
        cell(ui, rect, |ui| {
            let _ = pane::show(ui, s, id, tokens);
        });
    }
}

fn dual_picture(name: &str, size: egui::Vec2, tokens: Tokens, results: &mut SnapshotResults) {
    let Some(renderer) = renderer_or_skip() else {
        return;
    };
    let mut session = dual_files();
    let mut dialogs = Dialogs::default();
    let mut h = Harness::builder()
        .renderer(renderer)
        .with_size(size)
        .build_ui(move |ui| {
            apply(ui, &tokens);
            show_dual(ui, &mut session, &tokens, &mut dialogs);
        });
    h.run_steps(4);
    h.snapshot(name);
    results.extend_harness(&mut h);
}

#[test]
fn dual_files_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let tokens = Tokens::resolve_with(&prefs(dark, None), dark);
        let name = format!("theme_dual_files_{theme}");
        dual_picture(&name, vec2(1300.0, 520.0), tokens, &mut results);
    }
}

/// The six accents of the design mockups and a near-white one, each on a Files pane with a
/// selection, a ticked box, a link and a focused-looking button.
#[test]
fn accents_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        // One session: a pane's widget ids follow from its number.
        let mut session = files_session();
        let cells: Vec<Tokens> = [
            "#5cb2ff", "#2dd4bf", "#a78bfa", "#f0913a", "#fb7185", "#e3b65a", "#fafafa",
        ]
        .into_iter()
        .map(|accent| Tokens::resolve_with(&prefs(dark, Some(accent)), dark))
        .collect();
        for _ in 1..cells.len() {
            let id = session
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            select(&mut session, id, "Edit.php");
        }
        let ids = session.layout.panes();
        let (w, h) = (640.0, 500.0);
        let mut harness = Harness::builder()
            .renderer(renderer)
            .with_size(vec2(w * 2.0, h * 4.0))
            .with_accessibility_check(false)
            .build_ui(move |ui| {
                for (i, (tokens, id)) in cells.iter().zip(&ids).enumerate() {
                    apply(ui, tokens);
                    let at = pos2((i % 2) as f32 * w, (i / 2) as f32 * h);
                    let rect = Rect::from_min_size(at, vec2(w, h)).shrink(4.0);
                    cell(ui, rect, |ui| {
                        ui.push_id(i, |ui| {
                            ui.style_mut().visuals = theme::visuals(tokens);
                            ui.painter().rect_filled(rect, 0.0, tokens.panel);
                            ui.horizontal(|ui| {
                                let (mut on, mut off) = (true, false);
                                ui.checkbox(&mut on, "On");
                                ui.checkbox(&mut off, "Off");
                                let _ = ui.radio(true, "Chosen");
                                let _ = ui.link("Link");
                                let _ = ui.button("Button");
                                ui.colored_label(tokens.error, "Error");
                                ui.colored_label(tokens.editing, "Editing");
                            });
                            let _ = pane::show(ui, &mut session, *id, tokens);
                        });
                    });
                }
            });
        harness.run_steps(4);
        harness.snapshot(format!("theme_accents_{theme}"));
        results.extend_harness(&mut harness);
    }
}

/// Text at 20 points, wide line spacing and the high-contrast code scheme.
#[test]
fn enlarged_text_dark_light() {
    let _gpu = lock_gpu();
    let mut results = SnapshotResults::new();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let mut p = prefs(dark, None);
        p.font_size = 20.0;
        p.line_spacing_pct = 160;
        p.editor.scheme = fm_engine::editor_prefs::EditorScheme::HighContrast;
        let tokens = Tokens::resolve_with(&p, dark);
        let name = format!("theme_enlarged_text_{theme}");
        dual_picture(&name, vec2(1300.0, 620.0), tokens, &mut results);
    }
}

/// Files, Content, Git, two terminals and Media, with something selected in Files, Git and
/// Media.
struct SixPanes {
    session: Session,
    files: u64,
    git: u64,
    media: u64,
    panes: Vec<(u64, Rect)>,
    _repo: tempfile::TempDir,
}

const SIX: egui::Vec2 = vec2(1700.0, 760.0);

fn six_panes() -> SixPanes {
    let tmp = tempfile::tempdir().expect("tmp");
    let root = tmp.path().join("project");
    std::fs::create_dir_all(root.join("src/ui")).expect("dirs");
    let write = |name: &str, text: &str| std::fs::write(root.join(name), text).expect("write");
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
    git(&["init", "-q", "-b", "main"]);
    write("README.md", "# Project\n\nSome *text*.\n");
    write("src/main.rs", "fn main() {}\n");
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "init"]);
    write("src/main.rs", "fn main() { run(); }\n");
    write("src/ui/panel.rs", "// new\n");
    write("notes.txt", "todo\n");
    git(&["add", "src/main.rs"]);

    let mut s = places(Session::new().expect("session"));
    let files = s.layout.focused();
    let here = uri(&root.to_string_lossy());
    s.layout
        .state_mut(files)
        .expect("pane")
        .navigate(here.clone());
    s.submit_read(here.clone()).expect("read");
    wait_until(&mut s, "folder", |s| s.dirs.state(&here).is_ready());
    select(&mut s, files, "README.md");
    s.dispatch("git.panel.show", &json!(null)).expect("git");
    let git_pane = s.layout.focused();
    wait_until(&mut s, "repository", |s| {
        matches!(s.git_panel_target(git_pane), fm_engine::git_panel::Target::Repo(r)
            if s.git_panel_status(&r).is_some_and(|st| st.changes.len() >= 3))
    });
    let repo = match s.git_panel_target(git_pane) {
        fm_engine::git_panel::Target::Repo(repo) => Some(repo),
        _ => None,
    }
    .expect("repository");
    s.dispatch(
        "git.select",
        &json!({"repo": repo.to_string_lossy(), "group": "staged", "path": "src/main.rs"}),
    )
    .expect("select");
    let _ = s.layout.focus_pane(files);
    s.dispatch("view.content.toggle", &json!({}))
        .expect("content");
    let content = *s
        .layout
        .panes()
        .iter()
        .find(|p| {
            s.layout
                .state(**p)
                .is_some_and(|st| st.kind == fm_layout::PaneKind::Content)
        })
        .expect("content pane");
    s.dispatch(
        "media.enqueue",
        &json!({"uris": ["/music/First.mp3", "/music/Second.flac", "/music/Third.ogg"]}),
    )
    .expect("enqueue");
    let media = s.media_pane().expect("media");
    let mut terminals = Vec::new();
    for _ in 0..2 {
        let id = s
            .layout
            .split(files, fm_layout::Axis::Vertical, 0.5)
            .expect("split");
        s.layout.state_mut(id).expect("pane").kind = fm_layout::PaneKind::Terminal;
        s.ensure_terminal(id).expect("shell");
        terminals.push(id);
    }
    let at = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let mut panes = vec![
        (files, at(4.0, 4.0, 560.0, 756.0)),
        (content, at(564.0, 4.0, 930.0, 330.0)),
        (git_pane, at(564.0, 334.0, 930.0, 756.0)),
        (media, at(1304.0, 4.0, 1696.0, 756.0)),
    ];
    for (id, y) in terminals.into_iter().zip([4.0, 382.0]) {
        panes.push((id, at(934.0, y, 1300.0, y + 374.0)));
    }
    let _ = s.layout.focus_pane(files);
    SixPanes {
        session: s,
        files,
        git: git_pane,
        media,
        panes,
        _repo: tmp,
    }
}

/// Moving the focus from Files to Git moves the header stripe and nothing else: the
/// selections in Files, Git and Media all stay visible (capability `theming`).
#[test]
fn six_panes_keep_their_selections_and_only_the_active_one_has_the_stripe() {
    let _gpu = lock_gpu();
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        let Some(renderer) = renderer_or_skip() else {
            return;
        };
        let SixPanes {
            session,
            files,
            git,
            media,
            panes,
            _repo,
        } = six_panes();
        let tokens = Tokens::resolve_with(&prefs(dark, None), dark);
        let drawn = panes.clone();
        let mut h = Harness::builder()
            .renderer(renderer)
            .with_size(SIX)
            .with_accessibility_check(false)
            .build_ui_state(
                move |ui, s: &mut Session| {
                    apply(ui, &tokens);
                    ui.painter().rect_filled(ui.max_rect(), 0.0, tokens.panel);
                    for (id, rect) in &drawn {
                        cell(ui, *rect, |ui| {
                            let _ = pane::show(ui, s, *id, &tokens);
                        });
                    }
                },
                session,
            );
        h.run_steps(8);
        // Pick a track, then hand the focus to the pane under test.
        h.get_all_by_label_contains("Second")
            .next()
            .expect("track")
            .click();
        h.run_steps(4);
        for focus in [files, git] {
            h.state_mut().layout.focus_pane(focus).expect("focus");
            h.hover_at(pos2(1100.0, 200.0));
            h.run_steps(6);
            let picture = h.render().expect("render");
            if let Ok(dir) = std::env::var("FM_LOOKS") {
                let who = if focus == files { "files" } else { "git" };
                let file = Path::new(&dir).join(format!("six_{who}_{theme}.png"));
                picture.save(file).expect("save");
            }
            let count = |rect: Rect, color: egui::Color32| {
                let [r, g, b, _] = color.to_array();
                let (x0, x1) = (rect.left() as u32, rect.right() as u32);
                let (y0, y1) = (rect.top() as u32, rect.bottom() as u32);
                (y0..y1)
                    .flat_map(|y| (x0..x1).map(move |x| (x, y)))
                    .filter(|(x, y)| {
                        let p = picture.get_pixel(*x, *y).0;
                        p[0] == r && p[1] == g && p[2] == b
                    })
                    .count()
            };
            for (id, rect) in &panes {
                let top = rect.with_max_y(rect.top() + 3.0);
                let striped = count(top, tokens.accent) as f32 > top.width() * 2.0;
                assert_eq!(striped, *id == focus, "{theme}: stripe of pane {id}");
                if [files, git, media].contains(id) {
                    let filled = count(*rect, tokens.selection_bg);
                    assert!(filled > 1000, "{theme}: selection of pane {id}: {filled}");
                }
            }
        }
    }
}
