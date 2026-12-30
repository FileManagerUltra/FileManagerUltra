//! The tool dock (capability `workspaces`): the Git, Terminal and Jobs buttons at the left of
//! the status bar, and the panel they open below the panes. Every action is a `dock.*` command.

use egui::{Pos2, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use fm_engine::Session;
use fm_layout::{DockTool, MAX_DOCK_HEIGHT, MIN_DOCK_HEIGHT, PaneId, PaneKind};
use serde_json::{Value, json};

use crate::jobs::Mark;
use crate::theme::{MIN_TARGET, Tokens};

/// Room the panes above always keep.
const PANES_ROOM: f32 = 140.0;
/// The gap between the panes and the dock.
const GAP: f32 = 2.0;
/// Height of the bar that resizes the dock: the gap and the empty top of the dock's header.
const HANDLE: f32 = 7.0;
/// Room the Git panel needs for its buttons, a row or two and the commit message, at zoom 1.
/// In a lower dock it scrolls.
const GIT_ROOM: f32 = 200.0;
/// One press of Up or Down on that bar.
const STEP: f32 = 24.0;
/// Below this width the strip shows its icons only.
const LABELS_FROM: f32 = 760.0;

fn command(tool: DockTool) -> &'static str {
    match tool {
        DockTool::Git => "dock.git",
        DockTool::Terminal => "dock.terminal",
        DockTool::Jobs => "dock.jobs",
    }
}

/// The three buttons, for the left of the status bar.
pub fn strip(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    let labels = ui.available_width() >= LABELS_FROM;
    let mut chosen = None;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for tool in DockTool::ALL {
            if button(ui, s, tokens, tool, labels) {
                chosen = Some(tool);
            }
        }
    });
    if let Some(tool) = chosen {
        s.dispatch_or_notice(command(tool), &Value::Null);
    }
}

fn button(ui: &mut Ui, s: &Session, tokens: &Tokens, tool: DockTool, label: bool) -> bool {
    let open = s.layout.dock.showing() == Some(tool);
    let mark = (tool == DockTool::Jobs)
        .then(|| crate::jobs::mark(s))
        .flatten();
    let icon = tokens.font_size + 3.0;
    let pad = 6.0;
    let galley = label.then(|| {
        ui.painter()
            .layout_no_wrap(tool.label().to_string(), tokens.font(), tokens.text)
    });
    let text_w = galley.as_ref().map_or(0.0, |g| g.size().x + 6.0);
    let size = vec2(
        (icon + text_w + pad * 2.0).max(MIN_TARGET),
        ui.spacing().interact_size.y.max(MIN_TARGET),
    );
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    crate::find_bar::note_button(ui, &response);
    let name = match mark {
        None => tool.label().to_string(),
        Some(Mark::Attention) => format!("{}, needs attention", tool.label()),
        Some(Mark::Busy) => format!("{}, running", tool.label()),
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_expanded(open));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let lit = open || response.hovered() || response.has_focus();
        if response.hovered() {
            painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
        } else if open {
            painter.rect_filled(rect, tokens.corner_radius, tokens.selection_bg);
        }
        if open {
            // Not by its colour alone: the open tool is underlined, like the active tab.
            let line = rect.with_min_y(rect.bottom() - tokens.border_width.max(2.0));
            painter.rect_filled(line, 0.0, tokens.accent);
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect,
                tokens.corner_radius,
                Stroke::new(2.0, tokens.accent_text),
                StrokeKind::Inside,
            );
        }
        let color = if lit { tokens.text } else { tokens.text_muted };
        let at = pos2(rect.left() + pad + icon / 2.0, rect.center().y);
        paint(painter, tool, at, icon, color);
        if let Some(galley) = galley {
            let at = pos2(at.x + icon / 2.0 + 6.0, at.y - galley.size().y / 2.0);
            painter.galley_with_override_text_color(at, galley, color);
        }
        if let Some(mark) = mark {
            let dot = match mark {
                Mark::Attention => tokens.error,
                Mark::Busy => tokens.accent,
            };
            painter.circle_filled(at + vec2(icon / 2.0, -icon / 2.0 + 1.0), 3.0, dot);
        }
    }
    let hint = match tool {
        DockTool::Git => "Git: changes, commit and push",
        DockTool::Terminal => "Terminal",
        DockTool::Jobs => "Jobs: running work and recent messages",
    };
    response.on_hover_text(hint).clicked()
}

fn paint(p: &egui::Painter, tool: DockTool, c: Pos2, size: f32, color: egui::Color32) {
    let stroke = Stroke::new((size * 0.09).max(1.2), color);
    let at = |x: f32, y: f32| c + vec2(x, y) * size;
    match tool {
        DockTool::Git => {
            // A branch leaving the main line.
            let r = size * 0.11;
            for dot in [at(-0.22, -0.32), at(-0.22, 0.32), at(0.26, -0.18)] {
                p.circle_stroke(dot, r, stroke);
            }
            p.line_segment([at(-0.22, -0.21), at(-0.22, 0.21)], stroke);
            p.line(
                vec![
                    at(0.26, -0.07),
                    at(0.2, 0.06),
                    at(0.0, 0.1),
                    at(-0.22, 0.12),
                ],
                stroke,
            );
        }
        DockTool::Terminal => {
            let frame = Rect::from_center_size(c, vec2(0.92, 0.74) * size);
            p.rect_stroke(frame, 2.0, stroke, StrokeKind::Inside);
            p.line(
                vec![at(-0.27, -0.14), at(-0.1, 0.0), at(-0.27, 0.14)],
                stroke,
            );
            p.line_segment([at(0.02, 0.15), at(0.26, 0.15)], stroke);
        }
        DockTool::Jobs => {
            for y in [-0.26, 0.0, 0.26] {
                p.line_segment([at(-0.36, y), at(0.36, y)], stroke);
            }
        }
    }
}

/// The open dock as a panel at the bottom; nothing while collapsed. Call before the panes.
pub fn show(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    let Some(tool) = s.layout.dock.showing() else {
        return;
    };
    // A small window shows less of it; the height kept is the one that was set.
    let most = (ui.available_height() - PANES_ROOM).clamp(MIN_DOCK_HEIGHT, MAX_DOCK_HEIGHT);
    let height = s.layout.dock.height().min(most);
    egui::Panel::bottom("tool_dock")
        .frame(egui::Frame::NONE.fill(tokens.bg))
        .resizable(false)
        .show_separator_line(false)
        .exact_size(height)
        .show(ui, |ui| {
            // Contents that need more room than there is are cut off: they never move the
            // panes above, whatever the tool.
            let area = ui.max_rect();
            let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(area));
            inner.set_clip_rect(area.intersect(ui.clip_rect()));
            contents(&mut inner, s, tokens, tool, height, most);
            ui.allocate_rect(area, Sense::hover());
        });
}

fn contents(ui: &mut Ui, s: &mut Session, tokens: &Tokens, tool: DockTool, height: f32, most: f32) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let bar = handle(ui, s, tokens, height, most);
    match s.layout.dock.open_pane() {
        Some(pane) => {
            ui.push_id(("pane", pane), |ui| tool_pane(ui, s, tokens, tool, pane));
        }
        None => {
            framed(ui, tokens, |ui| {
                header(ui, s, tokens, tool, None);
                if tool == DockTool::Jobs {
                    crate::jobs::docked(ui, s, tokens);
                }
            });
        }
    }
    if let Some(bar) = bar {
        ui.painter().rect_filled(bar, 0.0, tokens.accent);
    }
}

/// The bar between the panes and the dock: drag it, or Up and Down while it has the keyboard.
/// Returns where to mark it, over the contents, while it is in use.
fn handle(ui: &mut Ui, s: &mut Session, tokens: &Tokens, height: f32, most: f32) -> Option<Rect> {
    let id = egui::Id::NULL.with("fm-dock-handle");
    let lock = crate::focus_nav::Lock {
        arrows: true,
        ..Default::default()
    };
    let key = crate::focus_nav::keys(ui, id, lock).arrow;
    let (_, rect) = ui.allocate_space(vec2(ui.available_width(), GAP));
    let bar = rect.with_max_y(rect.top() + HANDLE);
    let response = ui.interact(bar, id, Sense::click_and_drag());
    crate::find_bar::note_button(ui, &response);
    ui.ctx().accesskit_node_builder(id, |node| {
        node.set_role(egui::Role::Splitter);
        node.set_label("Tool dock height");
        node.set_numeric_value(f64::from(height));
        node.set_min_numeric_value(f64::from(MIN_DOCK_HEIGHT));
        node.set_max_numeric_value(f64::from(most));
    });
    let active = response.hovered() || response.dragged() || response.has_focus();
    if active {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }
    let line = rect.with_min_y(rect.bottom() - tokens.border_width.clamp(1.0, GAP));
    ui.painter().rect_filled(line, 0.0, tokens.border);
    let mark = active.then_some(bar);
    let wanted = if response.dragged() {
        height - response.drag_delta().y
    } else {
        match key {
            Some(egui::Key::ArrowUp) => height + STEP,
            Some(egui::Key::ArrowDown) => height - STEP,
            Some(egui::Key::Home) => MIN_DOCK_HEIGHT,
            Some(egui::Key::End) => most,
            _ => return mark,
        }
    }
    .clamp(MIN_DOCK_HEIGHT, most);
    if (wanted - height).abs() > f32::EPSILON {
        s.dispatch_or_notice("dock.resize", &json!({ "height": wanted }));
    }
    mark
}

fn framed(ui: &mut Ui, tokens: &Tokens, add: impl FnOnce(&mut Ui)) -> Rect {
    egui::Frame::NONE
        .fill(tokens.bg)
        .inner_margin(egui::Margin::same(tokens.padding as i8))
        .show(ui, |ui| {
            ui.set_min_size(ui.available_size());
            ui.spacing_mut().item_spacing.y = tokens.padding;
            add(ui);
        })
        .response
        .rect
}

/// The tool's name and what it shows, with its buttons at the right.
fn header(ui: &mut Ui, s: &mut Session, tokens: &Tokens, tool: DockTool, pane: Option<PaneId>) {
    use crate::tool_icons::{Icon, button};
    let title = pane.and_then(|pane| s.pane_title(pane));
    let focused = pane == Some(s.layout.focused());
    let mut run = None;
    let row = vec2(
        ui.available_width(),
        crate::tool_icons::BUTTON.y * tokens.zoom,
    );
    ui.allocate_ui_with_layout(
        row,
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            let hide = format!("Hide {}", tool.label());
            let r = button(ui, tokens, Icon::Down, &hide, true, None);
            crate::find_bar::note_button(ui, &r);
            if r.clicked() {
                run = Some(("dock.collapse", Value::Null));
            }
            // No pin: in Content and Git that means "stay on this file or repository".
            let everywhere = s.layout.dock.pinned();
            let tip = if everywhere {
                "Open in all workspaces. Click to keep it in this one only"
            } else {
                "Keep open in all workspaces"
            };
            let r = crate::tool_icons::tool_button(
                ui,
                tokens,
                Icon::AllWorkspaces,
                "Keep open in all workspaces",
                tip,
                true,
                Some(everywhere),
            );
            crate::find_bar::note_button(ui, &r);
            if r.clicked() {
                run = Some(("dock.pin", json!({ "on": !everywhere })));
            }
            if let Some(pane) = pane.filter(|_| tool == DockTool::Terminal) {
                let r = button(ui, tokens, Icon::Close, "End this terminal", true, None);
                crate::find_bar::note_button(ui, &r);
                if r.clicked() {
                    run = Some(("pane.close", json!({ "pane": pane })));
                }
            }
            ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                let color = if focused {
                    tokens.accent_text
                } else {
                    tokens.text
                };
                ui.label(egui::RichText::new(tool.label()).strong().color(color));
                if let Some(title) = title {
                    ui.add(egui::Label::new(tokens.muted(title)).truncate());
                }
            });
        },
    );
    if let Some((id, params)) = run {
        s.dispatch_or_notice(id, &params);
    }
}

fn tool_pane(ui: &mut Ui, s: &mut Session, tokens: &Tokens, tool: DockTool, pane: PaneId) {
    let area = ui.available_rect_before_wrap();
    let focused = s.layout.focused() == pane;
    // Taking the bar to resize the dock does not choose it.
    let body = area.with_min_y(area.top() + HANDLE - GAP);
    let pressed = ui.input(|i| {
        i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| body.contains(p))
    }) && ui
        .input(|i| i.pointer.interact_pos())
        .and_then(|p| ui.ctx().layer_id_at(p))
        .is_none_or(|layer| layer == ui.layer_id());
    crate::pane::wheel_zoom(ui, s, pane, area);
    crate::dnd::note_pane(ui.ctx(), pane, area);
    let rect = framed(ui, tokens, |ui| {
        header(ui, s, tokens, tool, Some(pane));
        crate::select_scope::limit(ui, ui.available_rect_before_wrap());
        match s.pane_kind(pane) {
            Some(PaneKind::Terminal) => crate::terminal::show(ui, s, pane, tokens, focused),
            Some(PaneKind::Git) => {
                let scale = s.layout.state(pane).map_or(1.0, |st| st.view_scale());
                let scaled = tokens.scaled(scale);
                if scale != 1.0 {
                    crate::theme::scale_style(ui.style_mut(), scale);
                }
                let room = GIT_ROOM * scaled.font_size / Tokens::dark().font_size;
                if ui.available_height() >= room {
                    crate::git_panel::show(ui, s, pane, &scaled);
                } else {
                    egui::ScrollArea::vertical()
                        .id_salt("low-git")
                        .auto_shrink([false, false])
                        .min_scrolled_height(0.0)
                        .show(ui, |ui| {
                            let size = vec2(ui.available_width(), room);
                            ui.allocate_ui(size, |ui| {
                                ui.set_min_size(size);
                                crate::git_panel::show(ui, s, pane, &scaled);
                            });
                        });
                }
            }
            // Closed by its own button just now.
            _ => {}
        }
    });
    crate::pane::paint_focus(ui, tokens, rect, focused);
    if pressed && s.layout.dock.open_pane() == Some(pane) {
        let _ = s.layout.focus_pane(pane);
    }
    if tool == DockTool::Terminal {
        crate::dnd::finish_terminal(ui.ctx(), s, pane, area, tokens);
    }
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    fn app(s: Session, width: f32) -> Harness<'static, Session> {
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(vec2(width, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    egui::Panel::bottom("status_bar").show(ui, |ui| {
                        ui.horizontal(|ui| strip(ui, s, &tokens));
                    });
                    show(ui, s, &tokens);
                    crate::jobs::show(ui.ctx(), s, &tokens);
                    egui::CentralPanel::default().show(ui, |ui| {
                        ui.label("Panes");
                    });
                },
                s,
            );
        h.run_steps(3);
        h
    }

    #[test]
    fn the_strip_opens_switches_and_collapses() {
        let mut h = app(Session::new().expect("session"), 1000.0);
        let git = h.get_by_label("Git");
        assert_eq!(git.accesskit_node().data().is_expanded(), Some(false));
        assert!(git.rect().height() >= MIN_TARGET && git.rect().width() >= MIN_TARGET);
        git.click();
        h.run_steps(3);
        assert_eq!(h.state().layout.dock.showing(), Some(DockTool::Git));
        h.get_by_label("Hide Git");
        h.get_by_label("Jobs").click();
        h.run_steps(3);
        assert_eq!(h.state().layout.dock.showing(), Some(DockTool::Jobs));
        h.get_by_label("No jobs or messages");
        h.get_by_label("Hide Jobs").click();
        h.run_steps(3);
        assert!(!h.state().layout.dock.open);
        assert!(h.query_by_label("Hide Jobs").is_none());
    }

    #[test]
    fn the_dock_can_stay_open_in_another_workspace() {
        let mut s = Session::new().expect("session");
        s.dispatch("dock.jobs", &Value::Null).expect("open");
        let mut h = app(s, 1000.0);
        let button = h.get_by_label("Keep open in all workspaces");
        assert!(button.rect().width() >= MIN_TARGET && button.rect().height() >= MIN_TARGET);
        button.click();
        h.run_steps(3);
        assert!(h.state().layout.dock.pinned());
        h.state_mut()
            .dispatch("workspace.new", &Value::Null)
            .expect("new");
        h.run_steps(3);
        h.get_by_label("Hide Jobs");
        h.get_by_label("Keep open in all workspaces").click();
        h.run_steps(3);
        assert!(!h.state().layout.dock.pinned() && h.state().layout.dock.open);
    }

    /// Capability `workspaces`: choosing another tool moves nothing above the dock, also when a
    /// repository fills the Git panel.
    #[test]
    fn every_tool_takes_the_same_room() {
        use std::sync::{Arc, Mutex};
        let mut s = Session::new().expect("session");
        let here = concat!(env!("CARGO_MANIFEST_DIR"), "/../..");
        let here = std::fs::canonicalize(here).expect("folder");
        let uri = fm_vfs::VfsUri::parse(&here.to_string_lossy()).expect("uri");
        let files = s.layout.focused();
        s.layout.state_mut(files).expect("pane").navigate(uri);
        let tokens = Tokens::dark();
        let panes = Arc::new(Mutex::new(Rect::NOTHING));
        let seen = panes.clone();
        let mut h = Harness::builder()
            .with_size(vec2(1000.0, 700.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    show(ui, s, &tokens);
                    egui::CentralPanel::default()
                        .frame(egui::Frame::NONE)
                        .show(ui, |ui| *seen.lock().expect("lock") = ui.max_rect());
                },
                s,
            );
        for height in [120.0, 260.0, 333.3] {
            let mut first = None;
            for tool in [DockTool::Git, DockTool::Terminal, DockTool::Jobs] {
                let s = h.state_mut();
                s.dispatch(command(tool), &Value::Null).expect("open");
                s.layout.dock.set_height(height);
                h.run_steps(2);
                let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
                while tool == DockTool::Git && h.query_by_label("Refresh the changes").is_none() {
                    assert!(std::time::Instant::now() < deadline, "no repository shown");
                    std::thread::sleep(std::time::Duration::from_millis(10));
                    h.run_steps(1);
                }
                h.run_steps(2);
                let above = panes.lock().expect("lock").bottom();
                let bar = h.get_by_label("Tool dock height").rect().top();
                let hide = h.get_by_label(&format!("Hide {}", tool.label())).rect();
                assert_eq!(above, bar, "{tool:?}: nothing overlaps");
                if tool == DockTool::Git {
                    let commit = h.get_by_label("Commit").rect();
                    // The panel ends 8 points above the window here, its padding above that.
                    let end = 692.0 - tokens.padding + 0.5;
                    if let (Ok(dir), Ok(image)) = (std::env::var("FM_LOOK"), h.render()) {
                        let _ = image.save(format!("{dir}/dockgit{height}.png"));
                    }
                    let toolbar = h.get_by_label("Refresh the changes").rect();
                    let amend = h.get_by_label("Amend last commit").rect();
                    assert!(
                        toolbar.bottom() < amend.top(),
                        "{height}: one over the other"
                    );
                    // The lowest dock scrolls to it.
                    let low = height < 200.0;
                    assert!(low || commit.bottom() <= end, "cut off: {commit:?}");
                }
                assert_eq!(*first.get_or_insert((bar, hide)), (bar, hide), "{tool:?}");
            }
        }
    }

    #[test]
    fn a_narrow_strip_keeps_its_names_for_screen_readers() {
        let h = app(Session::new().expect("session"), 400.0);
        for tool in DockTool::ALL {
            let rect = h.get_by_label(tool.label()).rect();
            assert!(rect.width() < 40.0 && rect.width() >= MIN_TARGET);
        }
    }

    #[test]
    fn a_collapsed_dock_still_says_that_something_failed() {
        let mut h = app(Session::new().expect("session"), 1000.0);
        h.state_mut().notice = Some("Cannot open it".into());
        h.run_steps(3);
        h.get_by_label("Jobs, needs attention").click();
        h.run_steps(3);
        h.get_by_label_contains("Cannot open it");
        assert!(h.query_by_label("Close window").is_none(), "no window too");
        h.get_by_label("Jobs, needs attention").click();
        h.run_steps(3);
        assert!(!h.state().layout.dock.open);
        assert!(h.query_by_label_contains("Cannot open it").is_none());
        h.get_by_label("Jobs, needs attention");
    }

    #[test]
    fn the_height_follows_the_mouse_and_the_keyboard() {
        let mut s = Session::new().expect("session");
        s.dispatch("dock.jobs", &Value::Null).expect("open");
        let mut h = app(s, 1000.0);
        let height = |h: &Harness<'_, Session>| h.state().layout.dock.height();
        let before = height(&h);
        let bar = h.get_by_label("Tool dock height");
        assert_eq!(bar.accesskit_node().role(), egui::accesskit::Role::Splitter);
        let at = bar.rect().center();
        h.drag_at(at);
        h.run_steps(2);
        h.hover_at(at - vec2(0.0, 60.0));
        h.run_steps(2);
        h.drop_at(at - vec2(0.0, 60.0));
        h.run_steps(2);
        assert!((height(&h) - before - 60.0).abs() < 8.0, "{}", height(&h));
        let dragged = height(&h);
        h.get_by_label("Tool dock height").focus();
        h.run_steps(2);
        assert!(crate::find_bar::owns_keyboard(&h.ctx));
        h.key_press(egui::Key::ArrowDown);
        h.run_steps(2);
        assert_eq!(height(&h), dragged - STEP);
        h.key_press(egui::Key::End);
        h.run_steps(2);
        // The panes keep their room.
        assert!(h.get_by_label("Tool dock height").rect().top() >= PANES_ROOM - 1.0);
    }
}
