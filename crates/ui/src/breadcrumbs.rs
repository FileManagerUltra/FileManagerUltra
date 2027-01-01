//! The path in a Files pane's header: every folder above the current one is a button that
//! goes there; a click on the current folder's name or beside the path edits the full path
//! (`nav.goto`, Ctrl+L); a drag selects the text. When the path does not fit, the folders
//! furthest up move into a menu before the current name is cut (capability `navigation`).

use egui::{Color32, Rect, Sense, Ui, pos2, vec2};
use fm_engine::Session;
use fm_engine::item_cmds::display_path;
use fm_layout::PaneId;
use fm_vfs::VfsUri;
use serde_json::{Value, json};

use crate::theme::{MIN_TARGET, Tokens};

/// Deepest path taken apart; further up is left to Up and the path editor.
const MAX_CRUMBS: usize = 512;
/// Free space on both sides of a name, part of its click target.
const PAD: f32 = 4.0;
/// With less room the path is only text: the menu would leave nothing for the name.
const MENU_ROOM: f32 = MIN_TARGET * 2.0;

/// One folder of the path: `start..end` is its name inside the whole path's text.
#[derive(Debug, PartialEq, Eq)]
struct Crumb {
    uri: VfsUri,
    start: usize,
    end: usize,
}

/// The folders of `path` (the display path of `location`) from the root down; the last one is
/// `location` itself. An archive is a folder with the archive file's name.
fn crumbs(location: &VfsUri, path: &str) -> Vec<Crumb> {
    let mut chain = vec![location.clone()];
    let mut above = fm_engine::archive_cmds::tree_parent(location);
    while let Some(uri) = above.take() {
        if chain.len() >= MAX_CRUMBS {
            above = Some(uri);
            break;
        }
        above = fm_engine::archive_cmds::tree_parent(&uri);
        chain.push(uri);
    }
    let mut out = Vec::with_capacity(chain.len());
    let mut done = above.map_or(0, |uri| display_path(&uri).len());
    for uri in chain.into_iter().rev() {
        let end = display_path(&uri).len();
        // A root with a name of its own (This PC) is not part of the text.
        let Some(part) = path.get(done..end).filter(|p| !p.is_empty()) else {
            continue;
        };
        if !path.starts_with(&display_path(&uri)) {
            continue;
        }
        let name = part.trim_start_matches(['/', '\\']);
        let name = if name.is_empty() { part } else { name };
        out.push(Crumb {
            uri,
            start: end - name.len(),
            end,
        });
        done = end;
    }
    out
}

/// Where the outermost archive file's name starts in `shown` (the display path of
/// `location`), when `location` is inside an archive.
fn archive_split(location: &VfsUri, shown: &str) -> Option<usize> {
    location.archive_handle()?;
    let outer = fm_engine::archive_cmds::outer_location(location);
    let name = outer.file_name()?;
    let archive_shown = display_path(&outer);
    shown
        .starts_with(&archive_shown)
        .then(|| archive_shown.len().saturating_sub(name.len()))
}

/// The first of the crumbs to show in `room`: all of them, or as many of the last ones as fit
/// beside the menu (`menu` wide); at least the current folder. `widths[i]` is crumb `i` with
/// the separator before it.
fn first_shown(widths: &[f32], menu: f32, room: f32) -> usize {
    if widths.iter().sum::<f32>() <= room {
        return 0;
    }
    let mut used = menu;
    let mut first = widths.len();
    for width in widths.iter().rev() {
        used += width;
        if used > room {
            break;
        }
        first -= 1;
    }
    let last = widths.len().saturating_sub(1);
    first.max(1).min(last)
}

/// The path in the header of `pane`. `spare` is the part of the room that other controls take
/// once the header wakes: how much of the path shows is decided without it, so that the names
/// stay where they are.
pub fn show(
    ui: &mut Ui,
    s: &mut Session,
    pane: PaneId,
    tokens: &Tokens,
    focused: bool,
    spare: f32,
) {
    let Some(location) = s.layout.state(pane).map(|p| p.location.clone()) else {
        return;
    };
    let path = display_path(&location);
    let crumbs = crumbs(&location, &path);
    let archive_from = archive_split(&location, &path).unwrap_or(usize::MAX);
    let last = crumbs.len().saturating_sub(1);
    let color = |ix: usize, start: usize| -> Color32 {
        if start >= archive_from {
            tokens.archive
        } else if ix < last {
            tokens.text_muted
        } else if focused {
            tokens.accent_text
        } else {
            tokens.text
        }
    };
    let text = |from: usize, to: usize| path.get(from..to).unwrap_or("");
    // Name width, free space beside it, and the separator before it with its width.
    let mut done = 0;
    let sizes: Vec<(f32, f32, &str, f32)> = {
        let measure = |t: &str| {
            ui.painter()
                .layout_no_wrap(t.to_owned(), tokens.font(), tokens.text)
                .size()
                .x
        };
        crumbs
            .iter()
            .map(|c| {
                let name = measure(text(c.start, c.end));
                let sep = text(done, c.start);
                done = c.end;
                let sep_width = if sep.is_empty() { 0.0 } else { measure(sep) };
                (name, PAD.max((MIN_TARGET - name) / 2.0), sep, sep_width)
            })
            .collect()
    };
    let widths: Vec<f32> = sizes
        .iter()
        .map(|(name, pad, _, sep)| name + pad * 2.0 + sep)
        .collect();

    // The whole room is one selectable text: a drag starting on the text or in the empty space
    // beside it selects (Ctrl+C copies it, see `locationbar::has_text_selection`), while a
    // plain click opens the editor. The folders' own click targets lie on top.
    let size = vec2(
        ui.available_width(),
        ui.spacing().interact_size.y.max(MIN_TARGET),
    );
    let sense = Sense::click_and_drag() - Sense::FOCUSABLE;
    let (rect, whole) = ui.allocate_exact_size(size, sense);
    whole.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &path));

    let first = first_shown(&widths, MIN_TARGET, rect.width() - spare);
    let menu = first > 0 && rect.width() >= MENU_ROOM;
    let left = rect.left() + if menu { MIN_TARGET } else { 0.0 };

    let mut job = egui::text::LayoutJob::default();
    let mut names: Vec<(usize, Rect)> = Vec::new();
    let mut x = left;
    let mut lead = 0.0;
    for (ix, (crumb, (name, pad, sep, sep_width))) in
        crumbs.iter().zip(&sizes).enumerate().skip(first)
    {
        let mut append = |t: &str, space: f32, color: Color32| {
            let format = egui::TextFormat {
                font_id: tokens.font(),
                color,
                ..Default::default()
            };
            job.append(t, space, format);
        };
        // The first separator belongs to the menu before it, which needs none.
        if ix > first && !sep.is_empty() {
            let color = if crumb.start > archive_from {
                tokens.archive
            } else {
                tokens.text_muted
            };
            append(sep, lead, color);
            x += sep_width;
            lead = 0.0;
        }
        append(
            text(crumb.start, crumb.end),
            lead + pad,
            color(ix, crumb.start),
        );
        let width = name + pad * 2.0;
        names.push((
            ix,
            Rect::from_x_y_ranges(x..=(x + width).min(rect.right()), rect.y_range()),
        ));
        x += width;
        lead = *pad;
    }
    job.wrap = egui::text::TextWrapping::truncate_at_width((rect.right() - left).max(0.0));
    let galley = ui.fonts_mut(|f| f.layout_job(job));

    let mut go: Option<VfsUri> = None;
    let mut over_name = false;
    for (ix, target) in names.iter().filter(|(ix, _)| *ix < last) {
        let Some(crumb) = crumbs.get(*ix) else {
            continue;
        };
        let response = ui.interact(*target, whole.id.with(("crumb", *ix)), Sense::click());
        crate::find_bar::note_button(ui, &response);
        let name = format!("Go to {}", display_path(&crumb.uri));
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
        if response.hovered() {
            over_name = true;
            ui.painter()
                .rect_filled(*target, tokens.corner_radius, tokens.hover_bg);
        }
        if response.has_focus() {
            ui.painter().rect_stroke(
                *target,
                tokens.corner_radius,
                egui::Stroke::new(2.0, tokens.accent_text),
                egui::StrokeKind::Inside,
            );
        }
        if response.clicked() {
            go = Some(crumb.uri.clone());
        }
        path_menu(&response, s, pane, &crumb.uri);
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(name);
    }
    if menu {
        let at = Rect::from_min_size(rect.min, vec2(MIN_TARGET, rect.height()));
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(at));
        let above = crumbs.get(..first).unwrap_or_default();
        if let Some(uri) = hidden_menu(&mut child, tokens, above, &path) {
            go = Some(uri);
        }
    }

    let whole = if over_name {
        whole
    } else {
        whole.on_hover_text(format!(
            "{path}\nClick or Ctrl+L to type a path; drag over it to select"
        ))
    };
    if whole.hovered() && !over_name {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
    }
    if ui.is_rect_visible(rect) {
        let at = pos2(left, rect.center().y - galley.size().y / 2.0);
        if crate::select_scope::selectable(ui) {
            egui::text_selection::LabelSelectionState::label_text_selection(
                ui,
                &whole,
                at,
                galley,
                tokens.text,
                egui::Stroke::NONE,
            );
        } else {
            ui.painter()
                .add(egui::epaint::TextShape::new(at, galley, tokens.text));
        }
        if over_name {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
    }
    path_menu(&whole, s, pane, &location);
    if let Some(uri) = go {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("nav.open", &Value::String(uri.to_string()));
    } else if whole.clicked() {
        let _ = s.layout.focus_pane(pane);
        s.dispatch_or_notice("nav.goto", &Value::Null);
    }
}

/// `…` before a path that does not fit: the folders left out, from the root down. Returns the
/// one picked.
fn hidden_menu(ui: &mut Ui, tokens: &Tokens, above: &[Crumb], path: &str) -> Option<VfsUri> {
    let noun = if above.len() == 1 {
        "folder"
    } else {
        "folders"
    };
    let name = format!("{} {noun} further up", above.len());
    let button = crate::pane::header_icon_with(ui, tokens, &name, false, |painter, at, color| {
        for dx in [-4.0, 0.0, 4.0] {
            painter.circle_filled(at + vec2(dx, 3.0), 1.2, color);
        }
    });
    button.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&button));
    ui.ctx()
        .accesskit_node_builder(button.id, |node| node.set_expanded(open));
    let mut picked = None;
    egui::Popup::menu(&button).show(|ui| {
        egui::ScrollArea::vertical().show(ui, |ui| {
            for crumb in above {
                let name = path.get(crumb.start..crumb.end).unwrap_or("");
                let item = ui.add(
                    egui::Button::new(name)
                        .min_size(vec2(0.0, MIN_TARGET))
                        .wrap_mode(egui::TextWrapMode::Truncate),
                );
                let full = display_path(&crumb.uri);
                item.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::Role::MenuItem, true, format!("Go to {full}"))
                });
                crate::find_bar::note_button(ui, &item);
                if item.on_hover_text(&full).clicked() {
                    picked = Some(crumb.uri.clone());
                    ui.close();
                }
            }
        });
    });
    picked
}

/// Right-click on a folder of the path, or on the path itself.
fn path_menu(response: &egui::Response, s: &mut Session, pane: PaneId, uri: &VfsUri) {
    response.context_menu(|ui| {
        if ui.button("Copy path").clicked() {
            s.dispatch_or_notice("file.copy_path", &json!({ "sources": [uri.to_string()] }));
            ui.close();
        }
        let edit = egui::Button::new("Edit path…").shortcut_text("Ctrl+L");
        if ui.add(edit).clicked() {
            let _ = s.layout.focus_pane(pane);
            s.dispatch_or_notice("nav.goto", &Value::Null);
            ui.close();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    fn uri(s: &str) -> VfsUri {
        VfsUri::parse(s).expect("uri")
    }

    #[cfg(not(windows))]
    fn names(location: &str) -> Vec<(String, String)> {
        let location = uri(location);
        let path = display_path(&location);
        crumbs(&location, &path)
            .into_iter()
            .map(|c| {
                let name = path.get(c.start..c.end).expect("range").to_string();
                (name, c.uri.to_string())
            })
            .collect()
    }

    #[cfg(not(windows))]
    #[test]
    fn local_and_remote_paths_split_into_their_folders() {
        let pair = |a: &str, b: &str| (a.to_string(), uri(b).to_string());
        assert_eq!(names("/"), [pair("/", "/")]);
        assert_eq!(
            names("/home/é b"),
            [
                pair("/", "/"),
                pair("home", "/home"),
                pair("é b", "/home/é b")
            ]
        );
        assert_eq!(
            names("sftp://me@nas:2222/srv/x"),
            [
                pair("sftp://me@nas:2222/", "sftp://me@nas:2222/"),
                pair("srv", "sftp://me@nas:2222/srv"),
                pair("x", "sftp://me@nas:2222/srv/x"),
            ]
        );
        assert_eq!(
            names("smb://nas/share").last(),
            Some(&pair("share", "smb://nas/share"))
        );
        for list in [VfsUri::network(), VfsUri::servers()] {
            assert_eq!(crumbs(&list, &display_path(&list)).len(), 1, "{list}");
        }
        let deep = format!("/{}", vec!["d"; 900].join("/"));
        assert_eq!(names(&deep).len(), MAX_CRUMBS);
        assert!(names(&deep).iter().all(|(name, _)| name == "d"));
    }

    #[test]
    fn folders_further_up_give_way_before_the_current_one() {
        let widths = [20.0, 50.0, 50.0, 40.0];
        assert_eq!(first_shown(&widths, 24.0, 160.0), 0);
        assert_eq!(first_shown(&widths, 24.0, 159.0), 2);
        assert_eq!(first_shown(&widths, 24.0, 114.0), 2);
        assert_eq!(first_shown(&widths, 24.0, 113.0), 3);
        assert_eq!(first_shown(&widths, 24.0, 5.0), 3, "never the current one");
        assert_eq!(first_shown(&[90.0], 24.0, 5.0), 0);
        assert_eq!(first_shown(&[], 24.0, 5.0), 0);
    }

    const DEEP: &str = "/work/projects/holiday/france";

    /// The first folders above [`DEEP`]. The root is no part of a path on Windows.
    const ABOVE: &[&str] = if cfg!(windows) {
        &["/work", "/work/projects"]
    } else {
        &["/", "/work", "/work/projects"]
    };

    /// The label of folder `path`, in the form this system shows paths in.
    fn go_to(path: &str) -> String {
        format!("Go to {}", display_path(&uri(path)))
    }

    /// A header of `width` at [`DEEP`], over an in-memory tree.
    fn harness(width: f32, tokens: Tokens) -> Harness<'static, Session> {
        let mut s = Session::default();
        s.registry =
            fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
        let mem = fm_testkit::MemFs::new();
        mem.mkdirs_str(DEEP).expect("mkdirs");
        s.backends.register(std::sync::Arc::new(mem));
        let first = s.layout.focused();
        *s.layout.state_mut(first).expect("pane") =
            fm_layout::PaneState::new_rooted(uri(DEEP), uri("/"));
        // A neighbour at the same place, with the focus.
        s.layout
            .split(first, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        let mut h = Harness::builder()
            .with_size(vec2(width, 300.0))
            .build_ui_state(
                move |ui, s: &mut Session| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    s.poll();
                    if !crate::locationbar::is_editing(s, first) {
                        ui.horizontal(|ui| show(ui, s, first, &tokens, true, 0.0));
                    }
                },
                s,
            );
        h.run_steps(3);
        h
    }

    fn at(h: &Harness<'_, Session>, pane: PaneId) -> VfsUri {
        h.state().layout.state(pane).expect("pane").location.clone()
    }

    #[test]
    fn a_folder_in_the_path_opens_in_that_pane_and_back_returns() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut h = harness(700.0, tokens);
            let other = h.state().layout.focused();
            assert!(h.query_by_label_contains("further up").is_none());
            for path in ABOVE {
                let rect = h.get_by_label(&go_to(path)).rect();
                assert!(rect.width() >= 24.0 && rect.height() >= 24.0, "{path}");
            }
            h.get_by_label(&go_to("/work")).click();
            h.run_steps(3);
            assert_eq!(at(&h, 1), uri("/work"));
            assert_eq!(at(&h, other), uri(DEEP), "the neighbour stays");
            assert_eq!(h.state().layout.focused(), 1);
            h.state_mut()
                .dispatch("nav.back", &json!({ "pane": 1 }))
                .expect("back");
            h.run_steps(3);
            assert_eq!(at(&h, 1), uri(DEEP));
            assert_eq!(at(&h, other), uri(DEEP));
            assert!(!crate::locationbar::is_editing(h.state(), 1));
        }
    }

    #[test]
    fn a_narrow_header_lists_the_folders_it_leaves_out() {
        let mut h = harness(170.0, Tokens::dark());
        let other = h.state().layout.focused();
        assert!(
            h.query_by_label(&go_to("/work")).is_none(),
            "not in the header"
        );
        let menu = h.get_by_label_contains("further up");
        assert!(menu.rect().width() >= 24.0);
        menu.click();
        h.run_steps(3);
        for path in ABOVE {
            h.get_by_label(&go_to(path));
        }
        h.get_by_label(&go_to("/work/projects")).click();
        h.run_steps(3);
        assert_eq!(at(&h, 1), uri("/work/projects"));
        h.state_mut()
            .dispatch("nav.back", &json!({ "pane": 1 }))
            .expect("back");
        assert_eq!(at(&h, 1), uri(DEEP));
        assert_eq!(at(&h, other), uri(DEEP));
    }

    #[test]
    fn the_keyboard_presses_a_folder_and_keeps_tab() {
        let mut h = harness(700.0, Tokens::dark());
        h.get_by_label(&go_to("/work/projects")).focus();
        h.run_steps(2);
        assert!(crate::find_bar::owns_keyboard(&h.ctx));
        h.key_press(egui::Key::Enter);
        h.run_steps(3);
        assert_eq!(at(&h, 1), uri("/work/projects"));
    }

    #[test]
    fn copy_path_takes_the_whole_path_of_a_folder() {
        let mut h = harness(700.0, Tokens::dark());
        h.get_by_label(&go_to("/work/projects")).click_secondary();
        h.run_steps(3);
        h.get_by_label("Copy path").click();
        h.run_steps(3);
        let said = h.state().info.as_ref().map(|(text, _)| text.clone());
        assert_eq!(
            said.as_deref(),
            Some(format!("Copied path: {}", display_path(&uri("/work/projects"))).as_str())
        );
    }

    /// The current folder's own name edits the path; a drag, also one that starts on a
    /// folder further up, selects text.
    #[test]
    fn the_current_name_edits_and_a_drag_over_folders_selects() {
        let mut h = harness(700.0, Tokens::dark());
        let from = h.get_by_label(&go_to("/work")).rect().center();
        let to = h.get_by_label(&go_to("/work/projects/holiday")).rect();
        h.hover_at(from);
        h.run_steps(1);
        h.drag_at(from);
        h.run_steps(1);
        for step in 1..=4 {
            h.hover_at(from + (to.center() - from) * (step as f32 / 4.0));
            h.run_steps(1);
        }
        h.drop_at(to.center());
        h.run_steps(2);
        assert!(crate::locationbar::has_text_selection(&h.ctx));
        assert_eq!(at(&h, 1), uri(DEEP), "a drag goes nowhere");
        let name = pos2(to.right() + 25.0, to.center().y);
        h.hover_at(name);
        h.run_steps(1);
        h.drag_at(name);
        h.run_steps(1);
        h.drop_at(name);
        h.run_steps(2);
        assert!(crate::locationbar::is_editing(h.state(), 1));
    }
}
