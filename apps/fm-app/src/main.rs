//! Application shell (the product name comes from `fm_brand::APP_NAME`): eframe
//! window, menus, shortcuts, pane tree, status bar.
//!
//! The shell owns a [`fm_engine::Session`] and routes every interaction through
//! `Session::dispatch` — it performs no filesystem work itself.

// Release builds on Windows use the GUI subsystem, so no console window opens.
#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

mod dragout;
mod media_controls;
mod menu;
mod pointer_hold;
mod renderer;
mod window;

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use eframe::egui;

use fm_engine::{Params, Session, ThemePreference};
use fm_layout::{Axis, PaneNode};
use fm_ui::theme;
use fm_vfs::VfsUri;

struct App {
    session: Session,
    config_dir: Option<PathBuf>,
    /// `(pref, dark)` currently applied to egui; re-applied when either changes.
    applied: (ThemePreference, bool),
    /// Tokens currently applied (accent, density and sizes included).
    look: theme::Tokens,
    /// Set once the native window title has been explicitly sent (see `ui`).
    title_sent: bool,
    was_focused: bool,
    /// Window focus last frame, for the editor's autosave when switching applications.
    window_focused: bool,
    /// Native fullscreen state last sent to the window (`window.fullscreen`).
    window_fullscreen_sent: bool,
    dialogs: fm_ui::dialogs::Dialogs,
    last_ws_tick: std::time::Instant,
    window: window::Tracker,
    out_drag: dragout::OutDrag,
    pointer_hold: pointer_hold::PointerHold,
    /// MPRIS / SMTC / Now Playing (`media-integration`).
    media_controls: media_controls::MediaControls,
    /// Why frames were drawn since the last diagnostic sample.
    diag_frames: DiagFrames,
    /// The operating system's fallback fonts, read off the UI thread at startup.
    system_fonts: Option<std::sync::mpsc::Receiver<Vec<fm_engine::system_fonts::FallbackFont>>>,
}

/// Per-second tally of why frames were drawn (diagnostic log only).
#[derive(Default)]
struct DiagFrames {
    causes: std::collections::HashMap<String, u32>,
    input: u32,
    other: u32,
    /// The window's position at the previous frame (to count frames drawn while it moves).
    position: Option<egui::Pos2>,
}

/// `crates/ui/src/media.rs` (or a registry path with `\`) → `media.rs`.
fn short_source(file: &str) -> &str {
    file.rsplit(['/', '\\']).next().unwrap_or(file)
}

impl App {
    /// Re-apply tokens whenever the resolved palette (preference × OS theme) changes.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let pref = self.session.prefs.theme;
        // Tell egui the preference, then read back the theme *egui* resolved
        // (`System` → OS theme, falling back to egui's `fallback_theme` when the
        // platform doesn't report one). Our tokens must track egui's own
        // resolution, or the panels (styled by egui visuals) and the pane bodies
        // (painted from tokens) drift apart.
        set_egui_theme_preference(ctx, pref);
        let zoom = self.session.prefs.zoom_factor();
        if (ctx.zoom_factor() - zoom).abs() > f32::EPSILON {
            ctx.set_zoom_factor(zoom);
        }
        let dark = ctx.theme() == egui::Theme::Dark;
        fm_ui::listing::set_display(
            self.session.prefs.size_units,
            self.session.prefs.date_format,
        );
        fm_ui::listing::set_time_zone(&self.session.file_time_zone);
        let look = theme::Tokens::resolve_with(&self.session.prefs, dark);
        if (pref, dark) == self.applied && look == self.look {
            return;
        }
        self.applied = (pref, dark);
        self.look = look;
        theme::apply_to(ctx, &look);
    }
}

fn set_egui_theme_preference(ctx: &egui::Context, pref: ThemePreference) {
    ctx.set_theme(match pref {
        ThemePreference::System => egui::ThemePreference::System,
        ThemePreference::Dark => egui::ThemePreference::Dark,
        ThemePreference::Light => egui::ThemePreference::Light,
    });
}

/// Activate `uri` (double click / Enter): folders navigate, documents open in the default
/// application, programs ask first. All through engine commands.
fn open_uri(session: &mut Session, dialogs: &mut fm_ui::dialogs::Dialogs, uri: &VfsUri) {
    use fm_engine::open_cmds::{OpenPlan, plan};
    match plan(session, uri) {
        OpenPlan::Navigate => {
            session.dispatch_or_notice("nav.open", &Params::String(uri.to_string()));
        }
        OpenPlan::Launch => {
            session.dispatch_or_notice("file.open", &serde_json::json!({ "uri": uri.to_string() }));
        }
        OpenPlan::PlayMedia => {
            session.dispatch_or_notice(
                "media.play",
                &serde_json::json!({ "uris": [uri.to_string()] }),
            );
        }
        OpenPlan::Edit => {
            session.dispatch_or_notice(
                "editor.open",
                &serde_json::json!({ "uri": uri.to_string(), "activate": true }),
            );
        }
        OpenPlan::Run => {
            session.dispatch_or_notice(
                "file.open",
                &serde_json::json!({ "uri": uri.to_string(), "mode": "run", "confirm": true }),
            );
        }
        OpenPlan::ConfirmRun { name, editable } => {
            dialogs.request(fm_ui::dialogs::Dialog::ConfirmRun {
                uri: uri.clone(),
                name,
                editable,
            })
        }
    }
}

/// A split handle: resize cursor, accent on hover/drag, double-click resets to the equal split.
#[allow(clippy::too_many_arguments)]
fn divider(
    ui: &mut egui::Ui,
    session: &mut Session,
    handle: Option<(fm_layout::PaneId, fm_layout::PaneId)>,
    axis: Axis,
    ratio: f32,
    size: egui::Vec2,
    total: f32,
    tokens: &theme::Tokens,
) {
    let (rect, resp) = ui.allocate_exact_size(size, egui::Sense::click_and_drag());
    let active = resp.hovered() || resp.dragged();
    if active {
        ui.ctx().set_cursor_icon(match axis {
            Axis::Horizontal => egui::CursorIcon::ResizeHorizontal,
            Axis::Vertical => egui::CursorIcon::ResizeVertical,
        });
    }
    ui.painter().rect_filled(
        rect,
        0.0,
        if active { tokens.accent } else { tokens.border },
    );
    let Some((first, second)) = handle else {
        return;
    };
    if resp.double_clicked() {
        if let Some(r) = session.layout.equal_ratio_at(first, second) {
            session.layout.set_ratio_at(first, second, r);
        }
    } else if resp.dragged() {
        let d = resp.drag_delta();
        let delta = match axis {
            Axis::Horizontal => d.x,
            Axis::Vertical => d.y,
        };
        session
            .layout
            .set_ratio_at(first, second, ratio + delta / total.max(1.0));
    }
}

/// Render the pane tree recursively. `Split` nodes lay out two children along
/// their axis with a drag handle that writes the ratio back into the layout.
/// A pane's slot is a fixed rectangle: content that wants more room is clipped, never allowed
/// to grow the split and push its neighbours under the status bar.
fn slot(ui: &mut egui::Ui, size: egui::Vec2, add: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    child.set_clip_rect(rect.intersect(ui.clip_rect()));
    child.set_min_size(rect.size());
    add(&mut child);
}

fn render_pane_node(
    ui: &mut egui::Ui,
    session: &mut Session,
    node: &PaneNode,
    tokens: &theme::Tokens,
) -> Option<VfsUri> {
    match node {
        PaneNode::Leaf(id) => fm_ui::pane::show(ui, session, *id, tokens),
        PaneNode::Split { .. } if session.layout.maximized.is_some() => {
            let maximized = session.layout.maximized?;
            fm_ui::pane::show(ui, session, maximized, tokens)
        }
        PaneNode::Split { axis, ratio, a, b } => {
            let handle = a.panes().first().copied().zip(b.panes().first().copied());
            let mut open = None;
            match axis {
                Axis::Horizontal => {
                    // `ui.horizontal` only starts one interact-size tall; the
                    // row must be told to take the full available height or
                    // both panes collapse to a strip.
                    ui.horizontal_top(|ui| {
                        let total = ui.available_width();
                        let handle_w = 6.0;
                        let a_w = ((total - handle_w) * ratio).clamp(80.0, total - handle_w - 80.0);
                        slot(ui, egui::vec2(a_w, ui.available_height()), |ui| {
                            if let Some(target) = render_pane_node(ui, session, a, tokens) {
                                open = Some(target);
                            }
                        });
                        divider(
                            ui,
                            session,
                            handle,
                            *axis,
                            *ratio,
                            egui::vec2(handle_w, ui.available_height()),
                            total,
                            tokens,
                        );
                        slot(
                            ui,
                            egui::vec2(ui.available_width(), ui.available_height()),
                            |ui| {
                                if let Some(target) = render_pane_node(ui, session, b, tokens) {
                                    open = Some(target);
                                }
                            },
                        );
                    });
                }
                Axis::Vertical => {
                    ui.vertical(|ui| {
                        let total = ui.available_height();
                        let handle_w = 6.0;
                        let a_h = ((total - handle_w) * ratio).clamp(60.0, total - handle_w - 60.0);
                        slot(ui, egui::vec2(ui.available_width(), a_h), |ui| {
                            if let Some(target) = render_pane_node(ui, session, a, tokens) {
                                open = Some(target);
                            }
                        });
                        divider(
                            ui,
                            session,
                            handle,
                            *axis,
                            *ratio,
                            egui::vec2(ui.available_width(), handle_w),
                            total,
                            tokens,
                        );
                        slot(
                            ui,
                            egui::vec2(ui.available_width(), ui.available_height()),
                            |ui| {
                                if let Some(target) = render_pane_node(ui, session, b, tokens) {
                                    open = Some(target);
                                }
                            },
                        );
                    });
                }
            }
            open
        }
    }
}

/// Files dropped from the OS onto the window are copied into the pane under the pointer
/// (the focused pane when the pointer position is unknown). Paths are untrusted: the engine
/// rejects bad ones individually and reports the count.
fn import_os_drops(ctx: &egui::Context, session: &mut Session) {
    let paths: Vec<String> = ctx.input(|i| {
        i.raw
            .dropped_files
            .iter()
            .map(|f| f.path())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    });
    if !paths.is_empty() {
        import_paths(ctx, session, paths, os_drop_pos(ctx));
    }
}

/// Where the pointer is while a drop from another application comes in, when egui cannot
/// know: on Windows such a drag moves no pointer in the window, and winit leaves out where
/// the drop was.
fn os_drop_pos(ctx: &egui::Context) -> Option<egui::Pos2> {
    #[cfg(windows)]
    let pointer = fm_winout::pointer_on_screen();
    #[cfg(not(windows))]
    let pointer = None;
    let (inner, scale) = ctx.input(|i| (i.viewport().inner_rect, i.pixels_per_point()));
    pos_in_window(pointer?, inner?, scale)
}

/// A screen position in physical pixels as a position in the window, whose content is at
/// `inner` on the screen (in points); `None` outside it.
fn pos_in_window(pointer: (i32, i32), inner: egui::Rect, scale: f32) -> Option<egui::Pos2> {
    let on_screen = egui::pos2(pointer.0 as f32, pointer.1 as f32) / scale;
    inner
        .contains(on_screen)
        .then(|| (on_screen - inner.min).to_pos2())
}

/// `at` overrides the pointer position (Wayland and Windows tell it with the drop).
fn import_paths(
    ctx: &egui::Context,
    session: &mut Session,
    paths: Vec<String>,
    at: Option<egui::Pos2>,
) {
    if paths.is_empty() {
        return;
    }
    let pos = at.or_else(|| ctx.input(|i| i.pointer.latest_pos()));
    let pane = pos
        .and_then(|pos| fm_ui::dnd::pane_at(ctx, pos))
        .unwrap_or_else(|| session.layout.focused());
    let _ = session.layout.focus_pane(pane);
    if session.pane_kind(pane) == Some(fm_layout::PaneKind::Terminal) {
        session.dispatch_or_notice(
            "term.drop_paths",
            &serde_json::json!({"paths": paths, "pane": pane}),
        );
        return;
    }
    if session.pane_kind(pane) == Some(fm_layout::PaneKind::Media) {
        // On the player the files play at once; on the playlist they join it where dropped.
        let mut params = at
            .or_else(|| ctx.input(|i| i.pointer.latest_pos()))
            .map_or_else(
                || serde_json::json!({}),
                |pos| fm_ui::media::external_drop_params(ctx, pos),
            );
        if let Some(map) = params.as_object_mut() {
            map.insert("uris".into(), serde_json::json!(paths));
        }
        session.dispatch_or_notice("media.drop", &params);
        return;
    }
    // A folder row (tree node, place) under the pointer takes the files, like an in-app drop;
    // anywhere else in a Files pane they go to the folder it shows.
    let Some(dest) = pos
        .and_then(|pos| fm_ui::dnd::os_drop_dest(ctx, pos))
        .or_else(|| session.layout.state(pane).map(|p| p.location.clone()))
        .map(|uri| uri.to_string())
    else {
        return;
    };
    session.dispatch_or_notice(
        "dnd.drop",
        &serde_json::json!({"sources": paths, "dest": dest, "origin": "external"}),
    );
}

/// Native Wayland is the default on a Wayland session: drag and drop with other apps runs
/// through `fm-wayland`. `FM_X11=1` forces XWayland (XDND) when an X display exists.
#[cfg(target_os = "linux")]
fn prefer_x11() -> Option<eframe::EventLoopBuilderHook> {
    use winit::platform::x11::EventLoopBuilderExtX11;
    let has_x = std::env::var_os("DISPLAY").is_some_and(|d| !d.is_empty());
    if !has_x || std::env::var_os("FM_X11").is_none() {
        return None;
    }
    Some(Box::new(|builder| {
        builder.with_x11();
    }))
}

#[cfg(not(target_os = "linux"))]
fn prefer_x11() -> Option<eframe::EventLoopBuilderHook> {
    None
}

impl App {
    /// Write `workspaces.json` when the saved set changed (checked about once a second).
    fn persist_workspaces(&mut self, ctx: &egui::Context, force: bool) {
        let due = force || self.last_ws_tick.elapsed() >= std::time::Duration::from_secs(1);
        if !due {
            return;
        }
        self.last_ws_tick = std::time::Instant::now();
        ctx.request_repaint_after(std::time::Duration::from_secs(1));
        self.persist_archive_refs();
        let Some(text) = self.session.workspace_tick() else {
            return;
        };
        let Some(dir) = &self.config_dir else {
            return;
        };
        if let Err(err) = fm_engine::workspace::save_file(dir, &text) {
            eprintln!("failed to save workspaces: {err}");
            self.session.workspace_retry();
        }
    }

    /// Write `archives.json` when archives were opened since the last save, so restored
    /// locations inside archives open again after a restart.
    fn persist_archive_refs(&self) {
        let Some(dir) = &self.config_dir else {
            return;
        };
        if let Some(text) = fm_engine::archive_cmds::refs_tick()
            && let Err(err) = fm_engine::archive_cmds::save_refs_file(dir, &text)
        {
            eprintln!("failed to save archive locations: {err}");
            fm_engine::archive_cmds::refs_retry();
        }
    }
}

impl eframe::App for App {
    // eframe's default is near-black, which shows as dark bars around panels in light mode.
    fn clear_color(&self, visuals: &egui::Visuals) -> [f32; 4] {
        visuals.panel_fill.to_normalized_gamma_f32()
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw_input: &mut egui::RawInput) {
        self.out_drag.raw_input(raw_input);
        self.pointer_hold.raw_input(raw_input);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        // The window's close button quits like File > Quit: running copies, syncs and
        // unsaved workspaces ask first. Once the session has stopped, the close we send
        // ourselves goes through.
        if self.session.running && ctx.input(|i| i.viewport().close_requested()) {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.session
                .dispatch_or_notice(menu::QUIT, &serde_json::Value::Null);
        }
        self.window.reposition(&ctx);
        window::capture(&ctx, &mut self.session.prefs);
        if self.window.save_due(&ctx, &self.session.prefs)
            && let Some(dir) = &self.config_dir
            && let Err(err) = fm_engine::prefs::save(dir, &self.session.prefs)
        {
            eprintln!("failed to save preferences: {err}");
        }
        // Shortcuts run before any widget renders: `Tab` drives egui's focus
        // traversal, which is committed at `begin_pass`; `consume_shortcuts`
        // cancels it before the menu/tree/listing can act on it.
        menu::consume_shortcuts(&ctx, &mut self.session, &mut self.dialogs);
        import_os_drops(&ctx, &mut self.session);
        for drop in self.out_drag.update(&ctx, &mut self.session) {
            let paths = drop
                .paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect();
            import_paths(&ctx, &mut self.session, paths, Some(drop.pos));
        }
        self.sync_theme(&ctx);
        self.take_system_fonts(&ctx);
        let _ = self.session.poll();
        let events_ctx = ctx.clone();
        self.media_controls.tick(&mut self.session, &mut |events| {
            media_controls::Souvlaki::connect(
                media_controls::window_handle(frame),
                events_ctx.clone(),
                events,
            )
        });
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        // Switching to another application autosaves edited files (capability `text-editor`).
        if self.window_focused && !focused {
            self.session
                .dispatch_or_notice(menu::EDITOR_BLUR, &serde_json::Value::Null);
        }
        self.window_focused = focused;
        self.session.devices_tick(focused);
        // A running scan wakes the UI when it is done (waker set in `App::new`); the second
        // keeps the slow-scan warning on time. Polling every 100 ms drew ~5 frames every
        // 2 s while idle, also while the window was being dragged.
        ctx.request_repaint_after(if self.session.volumes.scanning() {
            std::time::Duration::from_secs(1)
        } else {
            fm_engine::devices::SCAN_INTERVAL
        });
        // egui only repaints on input; keep frames flowing while jobs run.
        if self.session.is_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(33));
        }
        // Keep-in-sync folders poll their watchers from `poll()`, also with no window open.
        if let Some(wake) = self.session.sync.wake() {
            ctx.request_repaint_after(wake);
        }
        // Playback needs `poll()` a few times a second (next item, A-B loop, sleep fade), not
        // every frame; video frames wake the UI on their own while a player is on screen.
        if let Some(wake) = self.session.playback_wake() {
            ctx.request_repaint_after(wake);
        }
        // Discovery results, and whether a typed server answers, arrive without input.
        if self.session.shows_network() || self.session.reach.is_busy() {
            ctx.request_repaint_after(std::time::Duration::from_millis(250));
        }
        // Remote and phone panes refresh on a timer and when the window regains focus.
        if self.session.remote.has_ready() {
            ctx.request_repaint_after(self.session.prefs.remote_poll());
        }
        if let Some(wake) = self.session.phone_refresh_wake() {
            ctx.request_repaint_after(wake);
        }
        let focused = ctx.input(|i| i.viewport().focused).unwrap_or(true);
        if focused && !self.was_focused {
            self.session.refresh_remote_panes();
            self.session.refresh_phone_panes();
        }
        self.was_focused = focused;
        // Shell output arrives without any input event; poll terminals at ~60 Hz while any exist.
        if self.session.has_terminals() {
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
        if let Some(text) = self.session.clipboard_out.take() {
            ctx.copy_text(text);
        }
        if let Some(img) = self.session.clipboard_image.take() {
            ctx.copy_image(egui::ColorImage::from_rgba_unmultiplied(
                [img.width, img.height],
                &img.rgba,
            ));
        }

        // The title is set on the native window at creation, but some
        // compositors only show it after an explicit `set_title`. Send it once
        // after the first frame so the title bar is never empty.
        if !self.title_sent {
            self.title_sent = true;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(fm_brand::APP_NAME.to_string()));
        }

        if self.session.window_fullscreen != self.window_fullscreen_sent {
            self.window_fullscreen_sent = self.session.window_fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                self.window_fullscreen_sent,
            ));
        }
        // Media fullscreen shows only the Media pane; chrome and other panes keep their state.
        let media_fullscreen = self
            .session
            .media_fullscreen_active()
            .then(|| self.session.media_pane())
            .flatten();
        if media_fullscreen.is_none() {
            egui::Panel::top("menu_bar").show(ui, |ui| {
                menu::menu_bar(ui, &mut self.session, &mut self.dialogs);
            });
            let tab_tokens = self.look;
            egui::Panel::top("workspace_tabs").show(ui, |ui| {
                fm_ui::workspaces::tab_bar(ui, &mut self.session, &tab_tokens, &mut self.dialogs);
            });
        }
        self.persist_workspaces(&ctx, false);

        let tokens = self.look;
        let mut status_bar = media_fullscreen.is_none();
        egui::Panel::bottom("status_bar").show_collapsible(ui, &mut status_bar, |ui| {
            // While the dock has the keyboard, this is about the pane used before it.
            let focused = self.session.layout.tree_focused();
            let branch = self
                .session
                .layout
                .state(focused)
                .map(|p| p.location.clone())
                .and_then(|uri| fm_ui::git_marks::branch_label(&mut self.session, &uri));
            ui.horizontal(|ui| {
                fm_ui::dock::strip(ui, &mut self.session, &tokens);
                ui.separator();
                if let Some((msg, at)) = self.session.info.clone() {
                    const SHOWN: std::time::Duration = std::time::Duration::from_secs(3);
                    let left = SHOWN.saturating_sub(at.elapsed());
                    if !left.is_zero() {
                        ui.label(
                            egui::RichText::new(msg)
                                .color(tokens.success)
                                .font(tokens.font()),
                        );
                        ctx.request_repaint_after(left);
                    } else {
                        self.session.info = None;
                    }
                }
                // Counts and free space are below each Files pane.
                if let Some(branch) = branch {
                    ui.label(tokens.muted(branch));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    // Right to left: the console, the jobs' progress text, then media controls.
                    fm_ui::console::status_button(ui, &mut self.session, &tokens);
                    fm_ui::jobs::indicator(ui, &mut self.session, &tokens);
                    fm_ui::media::indicator(ui, &mut self.session, &tokens);
                    let label = if self.session.show_hidden {
                        "Hidden: shown (Ctrl+H)"
                    } else {
                        "Hidden: off (Ctrl+H)"
                    };
                    if ui
                        .add(egui::Button::new(tokens.muted(label)).frame(false))
                        .on_hover_text("Show or hide hidden files")
                        .clicked()
                    {
                        self.session
                            .dispatch_or_notice("view.hidden.toggle", &Params::Null);
                    }
                });
            });
        });

        let mut console_open = self.session.console.open && media_fullscreen.is_none();
        egui::Panel::bottom("console")
            .frame(egui::Frame::side_top_panel(ui.style()).fill(tokens.bg))
            .resizable(true)
            .default_size(fm_ui::console::DEFAULT_HEIGHT)
            .show_collapsible(ui, &mut console_open, |ui| {
                fm_ui::console::panel(ui, &mut self.session, &tokens);
            });
        if media_fullscreen.is_none() {
            fm_ui::dock::show(ui, &mut self.session, &tokens);
        }
        egui::CentralPanel::default()
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                if let Some(pane) = media_fullscreen {
                    fm_ui::media::show(ui, &mut self.session, pane, &tokens);
                } else {
                    let root = self.session.layout.root.clone();
                    if let Some(uri) = render_pane_node(ui, &mut self.session, &root, &tokens) {
                        open_uri(&mut self.session, &mut self.dialogs, &uri);
                    }
                }
                if let Some(id) = fm_ui::context_menu::take_command(ui.ctx()) {
                    menu::dispatch(&mut self.session, &mut self.dialogs, id);
                }
                if let Some(action) = fm_ui::context_menu::take_folder_action(ui.ctx()) {
                    menu::dispatch_folder(&mut self.session, &mut self.dialogs, action);
                }
                if let Some(text) = self.session.clipboard_outbox.take() {
                    ui.ctx().copy_text(text);
                }
            });

        self.dialogs.show(&ctx, &mut self.session, &tokens);
        fm_ui::jobs::show(&ctx, &mut self.session, &tokens);
        fm_ui::preferences::show(&ctx, &mut self.session, &tokens);
        fm_ui::properties::show(&ctx, &mut self.session, &tokens);
        fm_ui::search::show(&ctx, &mut self.session, &tokens);
        fm_ui::sync::show(&ctx, &mut self.session, &tokens);
        fm_ui::open_with::show(&ctx, &mut self.session, &tokens);
        fm_ui::ffmpeg_prompt::show(&ctx, &mut self.session, &tokens);
        fm_ui::compare_with::show(&ctx, &mut self.session, &tokens);
        fm_ui::remote::host_key_dialog(&ctx, &mut self.session, &tokens);
        fm_ui::remote::outdated_dialog(&ctx, &mut self.session, &tokens);
        fm_ui::remote::login_dialog(&ctx, &mut self.session, &tokens);
        fm_ui::firewall_card::confirm_dialog(&ctx, &mut self.session, &tokens);
        fm_ui::sftp_popup::sftp_prompt_dialog(&ctx, &mut self.session, &tokens);
        fm_ui::picker::show(&ctx, &mut self.session, &tokens);
        fm_ui::remote::host_key_alert(&ctx, &mut self.session, &tokens);
        // Last, so it sits above every pane and dialog.
        fm_ui::pane_switcher::show(&ctx, &mut self.session, &tokens);

        fm_ui::about::licenses_dialog(&ctx, &tokens, &mut self.session.licenses_open);
        fm_ui::about::dialog(
            &ctx,
            &tokens,
            &mut self.session.about_open,
            &mut self.session.licenses_open,
        );

        if !self.session.running {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else if self.session.unsaved_prompt.is_some() {
            ctx.request_repaint();
        }
        // Textures and pictures of panes that were not drawn this frame (closed workspaces
        // and panes, hidden tabs) are released.
        fm_ui::frame_cache::sweep(&ctx);
        diagnostics_frame(&ctx, &self.session, &mut self.diag_frames);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Err(err) = self.session.media_store_finish() {
            eprintln!("failed to save media queue: {err}");
        }
        if let Err(err) = fm_engine::video_cmds::shutdown_players() {
            eprintln!("failed to stop video playback: {err}");
        }
        fm_engine::open_cmds::sweep_open_temp(true);
        self.persist_workspaces(&egui::Context::default(), true);
        if let Some(dir) = &self.config_dir
            && let Err(err) = fm_engine::prefs::save(dir, &self.session.prefs)
        {
            eprintln!("failed to save preferences: {err}");
        }
        // Flushes and closes the diagnostic log (a no-op while it is off).
        fm_engine::diag::stop();
    }
}

/// Diagnostic log bookkeeping once per frame (capability `diagnostics`); an atomic load
/// while the log is off.
fn diagnostics_frame(ctx: &egui::Context, session: &Session, tally: &mut DiagFrames) {
    use fm_engine::diag;
    // The graphics stack reports its driver while the window opens; after that, debug
    // records are not needed unless the log is on.
    if ctx.cumulative_frame_nr() == 10 {
        diag::startup_done();
    }
    if !diag::enabled() {
        return;
    }
    diag::count(diag::Counter::Frames);
    // Causes of the repaint that produced this frame (egui keeps file:line of each request).
    let causes = ctx.repaint_causes();
    let input = ctx.input(|i| {
        !i.events.is_empty() || i.pointer.is_moving() || i.smooth_scroll_delta != egui::Vec2::ZERO
    });
    if input {
        tally.input += 1;
    }
    if causes.is_empty() && !input {
        tally.other += 1;
    }
    // Window events (from the vendored egui-winit) that asked for this frame, and frames in
    // which the window had moved: what draws while the window is dragged.
    for (kind, count) in egui_winit::take_repaint_events() {
        let key = format!("event:{kind}");
        if tally.causes.len() < 64 || tally.causes.contains_key(&key) {
            *tally.causes.entry(key).or_insert(0) += count;
        }
    }
    let position = ctx.input(|i| i.viewport().outer_rect).map(|r| r.min);
    if position.is_some() && position != tally.position {
        if tally.position.is_some() {
            *tally.causes.entry("moved".to_string()).or_insert(0) += 1;
        }
        tally.position = position;
    }
    for cause in causes.iter().take(16) {
        let mut key = format!("{}:{}", short_source(cause.file), cause.line);
        if !cause.reason.is_empty() {
            key.push(' ');
            key.extend(cause.reason.chars().take(40));
        }
        // Bounded: at most a few dozen distinct call sites exist.
        if tally.causes.len() < 64 || tally.causes.contains_key(&key) {
            *tally.causes.entry(key).or_insert(0) += 1;
        }
    }
    if diag::ui_sample_due() {
        let (textures, bytes) = {
            let manager = ctx.tex_manager();
            let manager = manager.read();
            let bytes: usize = manager.allocated().map(|(_, meta)| meta.bytes_used()).sum();
            (manager.num_allocated(), bytes as u64)
        };
        let mut repaint_causes: Vec<(String, u32)> = tally.causes.drain().collect();
        repaint_causes.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        repaint_causes.truncate(12);
        let frame = diag::FrameStats {
            textures,
            texture_bytes: bytes,
            pixels_per_point: ctx.pixels_per_point(),
            egui_entries: ctx.memory(|m| m.data.len()),
            input_frames: std::mem::take(&mut tally.input),
            other_frames: std::mem::take(&mut tally.other),
            repaint_causes,
        };
        diag::send_ui_sample(diag::session_sample(session, frame));
    }
}

fn main() -> eframe::Result {
    // Windows: folders made by earlier versions with the lowercase slug get the product name,
    // matching the installer's folder, before anything in them is read.
    fm_engine::prefs::fix_app_dir_case();
    // Before the window opens, so the renderer's driver lines can reach the diagnostic log.
    fm_engine::diag::install_log_sink();
    let config_dir = fm_engine::prefs::default_config_dir();
    let prefs = config_dir
        .as_ref()
        .map(|dir| fm_engine::prefs::load(&dir.join(fm_engine::prefs::PREFS_FILE)))
        .unwrap_or_default();

    let mut session = match Session::new() {
        Ok(session) => session,
        Err(err) => {
            eprintln!("failed to start engine: {err}");
            std::process::exit(1);
        }
    };
    session.prefs = prefs;
    if let Err(err) = fm_engine::diag::apply(session.prefs.diagnostics_log, || {
        fm_engine::diag::header(&session.prefs)
    }) {
        session.notice = Some(err.to_string());
    }
    session.show_hidden = session.prefs.show_hidden;
    fm_engine::display_prefs_cmds::apply_runtime(&session.prefs, &session);
    if session.prefs.check_updates
        && let Err(err) = session.updates.check(false)
    {
        session.notice = Some(err.to_string());
    }
    fm_engine::open_cmds::sweep_open_temp(false);
    if let Some(dir) = &config_dir {
        session.remote.set_config_dir(dir.clone());
        session.media_store_start(dir.clone());
        if let Some(problem) = session.sync.set_config_dir(dir.clone()) {
            session.notice = Some(problem);
        }
    }
    if !session
        .thumbs
        .set_cache_dir(session.prefs.thumb_cache_path())
    {
        session
            .thumbs
            .set_cache_dir(fm_engine::prefs::default_cache_dir().map(|d| d.join("thumbs")));
    }
    // Before workspaces: restored panes inside archives need the handle table.
    if let Some(dir) = &config_dir {
        fm_engine::archive_cmds::load_refs_file(dir);
    }
    session.dock_startup();
    if let Some(dir) = &config_dir
        && let Some(text) = fm_engine::workspace::load_file(dir)
        && let Some(notice) = session.workspace_startup(&text)
    {
        session.notice = Some(notice);
    }
    // Kick off the first pane's read so the UI starts in the loading state
    // and the first paint never blocks on I/O.
    // A restored SFTP pane has no connection yet: it falls back to the Servers folder.
    if let Some(state) = session
        .layout
        .state(session.layout.focused())
        .filter(|st| st.kind.is_files() && st.kind != fm_layout::PaneKind::Sftp)
    {
        let location = state.location.clone();
        if let Err(err) = session.ensure_read(location) {
            eprintln!("startup read failed: {err}");
        }
    }

    let prefs = session.prefs.clone();
    let attempts = renderer::attempts(&prefs);
    let first = attempts
        .first()
        .copied()
        .unwrap_or(renderer::Attempt::OpenGl);
    // The session moves into whichever attempt opens the window. A renderer that cannot
    // start fails before that, so the next one is tried with the same session.
    let pending: Pending = Rc::new(RefCell::new(Some((session, config_dir))));
    let mut failures: Vec<String> = Vec::new();
    let mut result = Ok(());
    for (i, &attempt) in attempts.iter().enumerate() {
        let start = Start {
            used: attempt,
            first,
            failures: failures.clone(),
        };
        result = run(native_options(&prefs, attempt), Rc::clone(&pending), start);
        match &result {
            Err(err) if pending.borrow().is_some() && i + 1 < attempts.len() => {
                eprintln!("{attempt:?} could not start ({err}); trying the next renderer");
                failures.push(err.to_string());
            }
            _ => break,
        }
    }
    result
}

/// Which renderer opened the window, and why the ones before it did not.
struct Start {
    used: renderer::Attempt,
    first: renderer::Attempt,
    failures: Vec<String>,
}

/// The session and config folder waiting for the window to be created.
type Pending = Rc<RefCell<Option<(Session, Option<PathBuf>)>>>;

fn native_options(
    prefs: &fm_engine::prefs::Prefs,
    attempt: renderer::Attempt,
) -> eframe::NativeOptions {
    let mut viewport = egui::ViewportBuilder::default();
    if let Ok(icon) = eframe::icon_data::from_png_bytes(fm_brand::ICON_PNG) {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions {
        viewport: viewport
            .with_title(fm_brand::APP_NAME)
            .with_app_id(fm_brand::WINDOW_CLASS)
            .with_inner_size(egui::vec2(1024.0, 700.0))
            .with_drag_and_drop(true)
            .with_min_inner_size(egui::vec2(640.0, 400.0)),
        event_loop_builder: prefer_x11(),
        ..Default::default()
    };
    window::restore(&mut options, prefs);
    renderer::configure(&mut options, attempt);
    options
}

fn run(options: eframe::NativeOptions, pending: Pending, start: Start) -> eframe::Result {
    eframe::run_native(
        fm_brand::APP_NAME,
        options,
        Box::new(move |cc| {
            let (mut session, config_dir) = pending
                .borrow_mut()
                .take()
                .ok_or("the window was already created")?;
            let before = session.prefs.windows_renderer_fallback;
            if let Some(notice) = renderer::note_fallback(
                &mut session.prefs,
                start.used,
                start.first,
                &start.failures,
            ) {
                session.notice = Some(notice);
            }
            // Remembered right away, so the notice is not repeated after a crash.
            if session.prefs.windows_renderer_fallback != before
                && let Some(dir) = &config_dir
                && let Err(err) = fm_engine::prefs::save(dir, &session.prefs)
            {
                eprintln!("failed to save preferences: {err}");
            }
            Ok(Box::new(App::new(cc, session, config_dir)))
        }),
    )
}

impl App {
    fn new(
        cc: &eframe::CreationContext<'_>,
        mut session: Session,
        config_dir: Option<PathBuf>,
    ) -> Self {
        fm_engine::diag::set_renderer(renderer::describe(cc));
        let position = cc
            .winit_window()
            .and_then(|window| window::restore_native(window, &session.prefs));
        let tracker = window::Tracker::new(position, &session.prefs);
        // Seed the theme before the first frame; `sync_theme` keeps it current.
        let theme_pref = session.prefs.theme;
        set_egui_theme_preference(&cc.egui_ctx, theme_pref);
        let wake_ctx = cc.egui_ctx.clone();
        session.watch.set_waker(move || wake_ctx.request_repaint());
        if let Some(mtp) = session.backends.mtp() {
            let phone_ctx = cc.egui_ctx.clone();
            mtp.set_waker(move || phone_ctx.request_repaint());
        }
        let scan_ctx = cc.egui_ctx.clone();
        session
            .volumes
            .set_waker(move || scan_ctx.request_repaint());
        // A finished Mermaid diagram replaces its placeholder on the next frame.
        let diagram_ctx = cc.egui_ctx.clone();
        session
            .md_diagrams
            .set_waker(move || diagram_ctx.request_repaint());
        // Rendered PDF pages, extracted text and signature checks show on the next frame.
        let pdf_ctx = cc.egui_ctx.clone();
        session.pdf.set_waker(move || pdf_ctx.request_repaint());
        // Table rows, indexing progress and filter/sort results show on the next frame.
        let table_ctx = cc.egui_ctx.clone();
        session
            .tables
            .set_waker(move || table_ctx.request_repaint());
        // Video is drawn when a frame is ready, not on a 16 ms timer, and only while a
        // player is on screen.
        let frame_ctx = cc.egui_ctx.clone();
        fm_engine::video_cmds::set_frame_waker(move || {
            if fm_ui::media::video_on_screen(&frame_ctx) {
                frame_ctx.request_repaint();
            }
        });
        // Zoom is a command (View menu, shortcuts) persisted in prefs; egui's own keys
        // would change it behind the preference's back.
        cc.egui_ctx.options_mut(|o| o.zoom_with_keyboard = false);
        cc.egui_ctx.set_zoom_factor(session.prefs.zoom_factor());
        let dark = cc.egui_ctx.theme() == egui::Theme::Dark;
        let look = theme::Tokens::resolve_with(&session.prefs, dark);
        theme::apply_to(&cc.egui_ctx, &look);
        App {
            session,
            config_dir,
            applied: (theme_pref, dark),
            look,
            title_sent: false,
            was_focused: true,
            window_focused: true,
            window_fullscreen_sent: false,
            dialogs: fm_ui::dialogs::Dialogs::default(),
            last_ws_tick: std::time::Instant::now(),
            window: tracker,
            out_drag: dragout::OutDrag::new(cc),
            pointer_hold: pointer_hold::PointerHold::default(),
            media_controls: media_controls::MediaControls::new(),
            diag_frames: DiagFrames::default(),
            system_fonts: Some(fm_engine::system_fonts::spawn_loader()),
        }
    }

    /// Hand the fallback fonts to egui once the loader thread has read them.
    fn take_system_fonts(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.system_fonts else {
            return;
        };
        match rx.try_recv() {
            Ok(fonts) => {
                fm_ui::markdown_fonts::set_system_fallbacks(ctx, fonts);
                self.system_fonts = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => self.system_fonts = None,
        }
    }
}

/// The brand logo as a texture, decoded once and kept in egui's memory.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repaint_sources_are_shortened_to_the_file_name() {
        assert_eq!(short_source("crates/ui/src/media.rs"), "media.rs");
        assert_eq!(
            short_source(r"C:\Users\runner\.cargo\registry\src\egui-0.37.0\src\context.rs"),
            "context.rs"
        );
        assert_eq!(short_source("main.rs"), "main.rs");
    }

    #[test]
    fn bin_name_matches_brand_executable() {
        let manifest = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/Cargo.toml"))
            .expect("read manifest");
        assert!(
            manifest.contains(&format!("name = \"{}\"", fm_brand::EXECUTABLE)),
            "Cargo.toml [[bin]] name must equal brand::EXECUTABLE"
        );
    }

    #[test]
    fn session_starts_with_persisted_theme() {
        let mut session = Session::new().expect("session");
        session.prefs.theme = ThemePreference::Dark;
        // The shell would persist on exit; simulate a save/load round trip.
        let dir = std::env::temp_dir().join(format!("fm-app-test-{}", std::process::id()));
        fm_engine::prefs::save(&dir, &session.prefs).expect("save");
        let loaded = fm_engine::prefs::load(&dir.join(fm_engine::prefs::PREFS_FILE));
        assert_eq!(loaded.theme, ThemePreference::Dark);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn quit_command_stops_the_app_flag() {
        let mut session = Session::new().expect("session");
        session.dispatch(menu::QUIT, &Params::Null).expect("quit");
        assert!(!session.running);
    }

    #[test]
    fn external_media_drops_enqueue_instead_of_copying_files() {
        let ctx = egui::Context::default();
        let mut session = Session::new().expect("session");
        session
            .layout
            .state_mut(session.layout.focused())
            .expect("pane")
            .kind = fm_layout::PaneKind::Media;
        import_paths(
            &ctx,
            &mut session,
            vec!["https://host/song.mp3".into()],
            None,
        );
        assert!(!session.command_enabled("media.drop"), "import submitted");
        assert!(session.fileops.jobs().is_empty(), "never submit a copy job");
    }

    /// Capability `drag-and-drop`, "External drops": Windows gives the pointer in physical
    /// screen pixels, also on a scaled screen and one left of or above the main one.
    #[test]
    fn a_screen_position_is_found_in_the_window() {
        let inner =
            |x: f32, y: f32| egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(900.0, 600.0));
        assert_eq!(
            pos_in_window((350, 250), inner(100.0, 50.0), 1.0),
            Some(egui::pos2(250.0, 200.0))
        );
        // 150 %: the window's content starts at pixel (150, 75).
        assert_eq!(
            pos_in_window((450, 375), inner(100.0, 50.0), 1.5),
            Some(egui::pos2(200.0, 200.0))
        );
        assert_eq!(
            pos_in_window((-1800, -100), inner(-1900.0, -200.0), 1.0),
            Some(egui::pos2(100.0, 100.0))
        );
        assert_eq!(pos_in_window((50, 50), inner(100.0, 50.0), 1.0), None);
        assert_eq!(pos_in_window((1, 1), inner(0.0, 0.0), 0.0), None);
    }

    /// A drop from another application finds the pane on screen, not one that was there before
    /// (another workspace, a closed pane): a terminal gets its paths.
    #[test]
    fn os_drops_reach_a_terminal_where_another_pane_used_to_be() {
        let tokens = theme::Tokens::resolve(ThemePreference::Dark, true);
        let ctx = egui::Context::default();
        let draw = |session: &mut Session| {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900.0, 600.0),
                )),
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ui, |ui| {
                        let root = session.layout.root.clone();
                        let _ = render_pane_node(ui, session, &root, &tokens);
                    });
            });
            output.textures_delta.clear();
        };
        let mut session = Session::new().expect("session");
        let files = session.layout.focused();
        draw(&mut session);
        draw(&mut session);
        // The terminal opens beside the Files pane, which is then closed.
        session
            .dispatch("pane.split.horizontal", &Params::Null)
            .expect("split");
        let terminal = session.layout.focused();
        assert_ne!(terminal, files);
        // Without a shell: the drop is told apart by what it answers.
        session.layout.state_mut(terminal).expect("pane").kind = fm_layout::PaneKind::Git;
        session
            .dispatch("pane.close", &serde_json::json!({ "pane": files }))
            .expect("close");
        draw(&mut session);
        draw(&mut session);
        let at = egui::pos2(200.0, 300.0);
        assert_eq!(fm_ui::dnd::pane_at(&ctx, at), Some(terminal));
        session.layout.state_mut(terminal).expect("pane").kind = fm_layout::PaneKind::Terminal;
        import_paths(&ctx, &mut session, vec!["/tmp/photo.jpg".into()], Some(at));
        assert!(session.fileops.jobs().is_empty(), "never a copy");
        assert!(session.notice.is_some(), "the terminal was asked");
    }

    /// Files dropped from another application onto a folder in a Files pane land in that
    /// folder, in every view mode; elsewhere in the pane they land in the shown folder.
    #[test]
    fn os_drops_on_a_folder_go_into_it_in_every_view() {
        for view in fm_layout::ListingView::ALL {
            let dir = tempfile::tempdir().expect("tmp");
            std::fs::create_dir(dir.path().join("sub")).expect("sub");
            std::fs::write(dir.path().join("a.txt"), b"a").expect("a");
            let outside = tempfile::tempdir().expect("tmp");
            let source = outside.path().join("photo.jpg");
            std::fs::write(&source, b"jpg").expect("source");

            let mut session = Session::new().expect("session");
            let folder = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
            let pane = session.layout.focused();
            {
                let st = session.layout.state_mut(pane).expect("pane");
                st.navigate(folder.clone());
                st.view = Some(view);
            }
            session.ensure_read(folder).expect("read");
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while !session.pane_view_ready(pane) {
                session.poll();
                assert!(std::time::Instant::now() < deadline, "listing");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            let tokens = theme::Tokens::resolve(ThemePreference::Dark, true);
            let ctx = egui::Context::default();
            for _ in 0..3 {
                let mut output = ctx.run_ui(
                    egui::RawInput {
                        screen_rect: Some(egui::Rect::from_min_size(
                            egui::Pos2::ZERO,
                            egui::vec2(900.0, 600.0),
                        )),
                        ..Default::default()
                    },
                    |ctx| {
                        egui::CentralPanel::default()
                            .frame(egui::Frame::NONE)
                            .show(ctx, |ui| {
                                let root = session.layout.root.clone();
                                let _ = render_pane_node(ui, &mut session, &root, &tokens);
                            });
                    },
                );
                output.textures_delta.clear();
            }
            let sub = dir.path().join("sub");
            let sub_uri = VfsUri::parse(&sub.to_string_lossy()).expect("uri");
            let mut at = None;
            'scan: for y in (0..600).step_by(4) {
                for x in (300..900).step_by(8) {
                    let pos = egui::pos2(x as f32, y as f32);
                    if fm_ui::dnd::os_drop_dest(&ctx, pos).as_ref() == Some(&sub_uri)
                        && fm_ui::dnd::pane_at(&ctx, pos) == Some(pane)
                    {
                        at = Some(pos);
                        break 'scan;
                    }
                }
            }
            let at = at.unwrap_or_else(|| panic!("{view:?}: no drop target for the folder row"));
            import_paths(
                &ctx,
                &mut session,
                vec![source.to_string_lossy().into_owned()],
                Some(at),
            );
            let landed = sub.join("photo.jpg");
            while !landed.exists() {
                session.poll();
                assert!(
                    std::time::Instant::now() < deadline,
                    "{view:?}: the file did not land in the folder"
                );
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            assert!(source.exists(), "a drop from outside copies");
            assert!(!dir.path().join("photo.jpg").exists());
        }
    }

    /// Render the pane tree headlessly and return the rects filled with the pane background
    /// (not the sidebar's or the headers' navigation grey).
    fn render_split_fills(cmd: &str) -> (egui::Rect, Vec<egui::Rect>) {
        let mut session = Session::new().expect("session");
        session.dispatch(cmd, &Params::Null).expect("split");
        let tokens = theme::Tokens::resolve(ThemePreference::Dark, true);
        let ctx = egui::Context::default();
        let mut central = egui::Rect::NOTHING;
        let mut fills = Vec::new();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        central = ui.max_rect();
                        let root = session.layout.root.clone();
                        let _ = render_pane_node(ui, &mut session, &root, &tokens);
                    });
            },
        );
        output.textures_delta.clear();
        for shape in &output.shapes {
            if let egui::epaint::Shape::Rect(r) = &shape.shape
                && r.fill == tokens.bg
            {
                fills.push(r.rect);
            }
        }
        (central, fills)
    }

    /// Each pane body must span (nearly) the full cross-axis of the central
    /// area — both for horizontal (left|right) and vertical (top/bottom)
    /// splits. Guards the `horizontal_top` fix: plain `ui.horizontal` gives
    /// the row only `interact_size.y` of height, leaving most of the window
    /// empty.
    #[test]
    fn split_panes_fill_the_central_area() {
        for cmd in ["pane.split.horizontal", "pane.split.vertical"] {
            let (central, fills) = render_split_fills(cmd);
            // Smaller fills of that colour are details inside a pane.
            let pane_bodies: Vec<egui::Rect> = fills
                .iter()
                .copied()
                .filter(|r| {
                    r.width() >= central.width() * 0.1 && r.height() >= central.height() * 0.1
                })
                .collect();
            assert!(
                pane_bodies.len() >= 2,
                "{cmd}: expected two pane bodies, got {}",
                pane_bodies.len()
            );
            for body in &pane_bodies {
                if cmd.ends_with("horizontal") {
                    assert!(
                        body.height() >= central.height() * 0.9,
                        "{cmd}: pane body {body:?} does not fill central height {}",
                        central.height()
                    );
                } else {
                    assert!(
                        body.width() >= central.width() * 0.9,
                        "{cmd}: pane body {body:?} does not fill central width {}",
                        central.width()
                    );
                }
            }
        }
    }

    /// Opens a real window; ignored in CI. Manual checklist lives in
    /// `docs/development.md`.
    #[test]
    #[ignore = "opens a real window — run manually per docs/development.md"]
    fn window_launches_and_closes() {
        struct QuitSoon {
            frames: u8,
        }
        impl eframe::App for QuitSoon {
            fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
                self.frames = self.frames.saturating_add(1);
                if self.frames > 5 {
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        let options = eframe::NativeOptions {
            viewport: egui::ViewportBuilder::default()
                .with_title("fm-scaffold-smoke")
                .with_inner_size(egui::vec2(400.0, 300.0)),
            ..Default::default()
        };
        let _ = eframe::run_native(
            "fm-scaffold-smoke",
            options,
            Box::new(|_| Ok(Box::new(QuitSoon { frames: 0 }))),
        );
    }
}
