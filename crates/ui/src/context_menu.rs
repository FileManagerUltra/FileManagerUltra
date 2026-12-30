//! The right-click menu shared by the Files listing and the thumbnail grid.
//!
//! Entries come from the command registry (label, shortcut, `enabled`), so the menu never
//! duplicates command labels. A chosen command is queued on the egui context and the app
//! dispatches it (dialogs included) after the frame.

use egui::{Context, Id, Response, Ui};
use fm_engine::Session;
use fm_layout::PaneId;
use fm_vfs::VfsUri;

const FOLDER_ENTRIES: &[Option<&str>] = &[
    Some("media.play_folder"),
    None,
    Some("file.mkdir"),
    Some("file.newfile"),
    None,
    Some("file.clip_paste"),
    None,
    Some("nav.refresh"),
    Some("file.copy_path"),
    Some("file.copy_name"),
    None,
    Some("bookmark.add"),
    Some("file.properties"),
];

/// Command ids in menu order; `None` is a separator.
const ENTRIES: &[Option<&str>] = &[
    Some("file.open_with.dialog"),
    Some("file.compare_with"),
    None,
    Some("file.clip_cut"),
    Some("file.clip_copy"),
    Some("file.clip_paste"),
    None,
    Some("file.copy"),
    Some("file.move"),
    Some("file.rename"),
    Some("file.duplicate"),
    None,
    Some("file.copy_path"),
    Some("file.copy_name"),
    None,
    Some("file.mkdir"),
    Some("file.newfile"),
    None,
    Some("file.delete"),
    Some("file.delete_permanent"),
    None,
    Some("bookmark.add"),
    Some("file.properties"),
];

fn queue_id() -> Id {
    Id::NULL.with("context-menu-command")
}

/// Attach the item menu to `response` (the row or thumbnail of `uri`). The caller selects the
/// item on right-click first, so the commands act on what the user pointed at. "Open" is
/// reported through `open`, like a double click.
pub fn attach(response: &Response, s: &Session, uri: &VfsUri, open: &mut Option<VfsUri>) {
    response.context_menu(|ui| {
        if ui
            .button("Open")
            .on_hover_text("Open this item (folders open in the pane)")
            .clicked()
        {
            *open = Some(uri.clone());
            ui.close();
        }
        if let Some(spec) = s.registry.get("content.open")
            && ui
                .add_enabled((spec.enabled)(s), egui::Button::new(spec.label))
                .on_hover_text(spec_tip(spec))
                .clicked()
        {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    Id::NULL.with("folder-context-command"),
                    Some(FolderAction {
                        id: spec.id,
                        folder: uri.clone(),
                    }),
                )
            });
            ui.close();
        }
        // A gallery with subfolders: go to the folder this file is in.
        let deeper = s.layout.state(s.layout.focused()).is_some_and(|st| {
            fm_engine::gallery::includes_subfolders(st)
                && uri.parent().is_some_and(|folder| folder != st.location)
        });
        if deeper
            && let Some(spec) = s.registry.get("file.reveal")
            && ui
                .button(spec.label)
                .on_hover_text("Open the folder of this file here and select the file")
                .clicked()
        {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    Id::NULL.with("folder-context-command"),
                    Some(FolderAction {
                        id: spec.id,
                        folder: uri.clone(),
                    }),
                )
            });
            ui.close();
        }
        if uri.file_name().is_some_and(|n| {
            fm_content::thumbs::classify(n) == fm_content::thumbs::ThumbKind::Image
        }) {
            copy_image_item(ui, uri);
        }
        if s.command_enabled("media.enqueue") {
            ui.separator();
            for id in ["media.play", "media.play_next", "media.enqueue"] {
                command_item(ui, s, id);
            }
        }
        let parent = uri.parent();
        let is_folder = parent
            .as_ref()
            .and_then(|parent| s.dirs.entries(parent))
            .is_some_and(|entries| {
                entries
                    .iter()
                    .any(|entry| entry.uri == *uri && entry.is_dir())
            });
        if let Some(folder) = if is_folder { Some(uri.clone()) } else { parent }
            && folder.local_path().is_some()
            && let Some(spec) = s.registry.get("media.play_folder")
            && ui
                .add_enabled((spec.enabled)(s), egui::Button::new(spec.label))
                .on_hover_text(spec_tip(spec))
                .clicked()
        {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    Id::NULL.with("folder-context-command"),
                    Some(FolderAction {
                        id: spec.id,
                        folder,
                    }),
                )
            });
            ui.close();
        }
        archive_menu(ui, s, uri);
        for entry in ENTRIES {
            match entry {
                None => {
                    ui.separator();
                }
                Some(id) => command_item(ui, s, id),
            }
        }
    });
}

/// The "Archive" submenu of an item's context menu. An archive file gets its own actions
/// (browse, extract, join, open with its application) and the File › Archive commands
/// for its opened archive; anything outside an archive can be added to one.
fn archive_menu(ui: &mut Ui, s: &Session, uri: &VfsUri) {
    let is_archive = uri
        .file_name()
        .is_some_and(fm_engine::archive_cmds::is_archive_name);
    let outside = uri.archive_handle().is_none();
    if !is_archive && !outside {
        return;
    }
    ui.separator();
    ui.menu_button("Archive", |ui| {
        if is_archive {
            archive_file_items(ui, uri);
            ui.separator();
            flyout_items(ui, s, uri);
        }
        if outside {
            if is_archive {
                ui.separator();
            }
            compress_items(ui, s);
        }
    });
}

/// Browse Inside, Extract Here, Extract To…, Join Parts and Open with Default App.
fn archive_file_items(ui: &mut Ui, uri: &VfsUri) {
    let joinable = uri.archive_handle().is_none()
        && uri
            .file_name()
            .is_some_and(fm_engine::archive_job_cmds::is_joinable_part);
    for (id, label) in [
        ("archive.enter", "Browse Inside"),
        ("archive.extract", "Extract Here"),
        ("archive.extract_to", "Extract To…"),
        ("archive.join", "Join Parts"),
        ("archive.open_app", "Open with Default App"),
    ] {
        if id == "archive.join" && !joinable {
            continue;
        }
        if ui
            .button(label)
            .on_hover_text(match id {
                "archive.enter" => "Open the archive and browse its contents",
                "archive.extract" => "Extract everything next to the archive",
                "archive.extract_to" => "Choose where to extract the archive",
                "archive.join" => "Join the split parts back into one file",
                _ => "Open the archive with the system's default application",
            })
            .clicked()
        {
            ui.ctx().data_mut(|d| {
                d.insert_temp(
                    Id::NULL.with("folder-context-command"),
                    Some(FolderAction {
                        id,
                        folder: uri.clone(),
                    }),
                );
            });
            ui.close();
        }
    }
}

/// Add to x.zip / x.7z, Add to Archive… and Compress To… for the selection (the
/// right-clicked item is selected first).
fn compress_items(ui: &mut Ui, s: &Session) {
    let selection = fm_engine::file_cmds::focused_selection(s);
    let stem = match selection.as_slice() {
        [one] => one.file_name().map(fm_engine::archive_ops::extract_name),
        _ => fm_engine::archive_job_cmds::quick_target(&selection, "")
            .and_then(|t| t.file_name().map(str::to_string)),
    };
    if let Some(stem) = stem {
        for (id, suffix) in [("archive.add_zip", ".zip"), ("archive.add_7z", ".7z")] {
            if s.command_enabled(id)
                && ui
                    .button(format!("Add to {stem}{suffix}"))
                    .on_hover_text("Compress the selection into this new archive")
                    .clicked()
            {
                ui.ctx()
                    .data_mut(|d| d.insert_temp::<&'static str>(queue_id(), id));
                ui.close();
            }
        }
    }
    command_item(ui, s, "archive.add_to");
    command_item(ui, s, "archive.compress");
}

/// The File › Archive commands for the archive file `file`, acting on its opened archive
/// (one browsed this session, for example with unsaved changes after going back up).
/// Without one they are disabled and say why.
fn flyout_items(ui: &mut Ui, s: &Session, file: &VfsUri) {
    use fm_engine::archive_edit_cmds::{FLYOUT, enabled_on};
    let mount = s.archives.of_file(file).cloned();
    for entry in FLYOUT {
        let Some(id) = *entry else {
            ui.separator();
            continue;
        };
        let Some(spec) = s.registry.get(id) else {
            continue;
        };
        let encrypted = mount
            .as_ref()
            .is_some_and(|m| enabled_on("archive.password.remove", m));
        let label = if id == "archive.password.set" && encrypted {
            "Change Password…"
        } else {
            spec.label
        };
        let enabled = mount.as_ref().is_some_and(|m| enabled_on(id, m));
        let mut resp = ui
            .add_enabled(enabled, egui::Button::new(label))
            .on_hover_text(spec_tip(spec));
        if mount.is_none() {
            resp = resp.on_disabled_hover_text(
                "Browse inside the archive first: these act on an opened archive",
            );
        }
        if resp.clicked()
            && let Some(m) = &mount
        {
            let root = m.root().clone();
            match id {
                "archive.password.set" => crate::archive_lock::ask_for(ui.ctx(), m),
                "archive.discard" => crate::dialogs::queue(
                    ui.ctx(),
                    crate::dialogs::Dialog::ConfirmArchiveDiscard {
                        root,
                        name: m
                            .container()
                            .file_name()
                            .unwrap_or("the archive")
                            .to_string(),
                    },
                ),
                _ => ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        Id::NULL.with("folder-context-command"),
                        Some(FolderAction { id, folder: root }),
                    );
                }),
            }
            ui.close();
        }
    }
}

/// "Copy Image" for an image file: the original pixels go to the system clipboard. The
/// request carries the uri, so it works from any view (listing, thumbnail, single preview).
pub fn copy_image_item(ui: &mut Ui, uri: &VfsUri) {
    if ui
        .button("Copy Image")
        .on_hover_text("Copy the image's pixels to the clipboard")
        .clicked()
    {
        ui.ctx().data_mut(|d| {
            d.insert_temp(
                Id::NULL.with("folder-context-command"),
                Some(FolderAction {
                    id: "image.copy",
                    folder: uri.clone(),
                }),
            )
        });
        ui.close();
    }
}

/// A context command retains its explicit URI target until dispatch, including for dialogs.
#[derive(Clone)]
pub struct FolderAction {
    pub id: &'static str,
    pub folder: VfsUri,
}

pub fn take_folder_action(ctx: &Context) -> Option<FolderAction> {
    ctx.data_mut(|d| {
        d.remove_temp::<Option<FolderAction>>(Id::NULL.with("folder-context-command"))
            .flatten()
    })
}

/// Blank listing space uses the current folder; tree rows supply their own folder.
pub fn attach_folder(response: &Response, s: &mut Session, pane: PaneId, folder: Option<&VfsUri>) {
    if response.secondary_clicked() {
        if folder.is_some() {
            response.request_focus();
        } else {
            response.ctx.memory_mut(|m| {
                if let Some(id) = m.focused() {
                    m.surrender_focus(id);
                }
            });
        }
        if let Err(err) = s.layout.focus_pane(pane) {
            s.notice = Some(err.to_string());
            return;
        }
        if let Some(state) = s.layout.state_mut(pane) {
            if let Some(folder) = folder {
                state.tree.active = true;
                state.tree.focused = Some(folder.clone());
            } else {
                state.tree.active = false;
            }
        }
        if folder.is_none() {
            // Also lets go of what a gallery with subfolders has selected.
            s.gallery_clear(pane);
        }
    }
    let Some(folder) = folder
        .cloned()
        .or_else(|| s.layout.state(pane).map(|p| p.location.clone()))
    else {
        return;
    };
    response.context_menu(|ui| {
        // An archive's own tree row: take it out of the tree (and free its memory).
        if folder.archive_handle().is_some() && folder.path_str() == "/" {
            if ui
                .button("Close Archive")
                .on_hover_text("Close this archive and free its memory")
                .clicked()
            {
                ui.ctx().data_mut(|d| {
                    d.insert_temp(
                        Id::NULL.with("folder-context-command"),
                        Some(FolderAction {
                            id: "archive.unmount",
                            folder: folder.clone(),
                        }),
                    )
                });
                ui.close();
            }
            ui.separator();
        }
        for entry in FOLDER_ENTRIES {
            match entry {
                Some(id) => {
                    let Some(spec) = s.registry.get(id) else {
                        continue;
                    };
                    let mut button = egui::Button::new(spec.label);
                    if let Some(shortcut) = spec.shortcut {
                        button = button.shortcut_text(shortcut);
                    }
                    let virtual_folder = folder.is_drive_list()
                        || matches!(
                            folder.scheme(),
                            fm_vfs::Scheme::Network | fm_vfs::Scheme::Servers
                        );
                    let enabled = (spec.enabled)(s)
                        && (*id != "media.play_folder" || folder.local_path().is_some())
                        && !(virtual_folder
                            && matches!(*id, "file.mkdir" | "file.newfile" | "file.clip_paste"));
                    let mut resp = ui
                        .add_enabled(enabled, button)
                        .on_hover_text(spec_tip(spec));
                    if !enabled && let Some(why) = read_only_hint(s, id) {
                        resp = resp.on_disabled_hover_text(why);
                    }
                    if resp.clicked() {
                        ui.ctx().data_mut(|d| {
                            d.insert_temp(
                                Id::NULL.with("folder-context-command"),
                                Some(FolderAction {
                                    id: spec.id,
                                    folder: folder.clone(),
                                }),
                            )
                        });
                        ui.close();
                    }
                }
                None => {
                    ui.separator();
                }
            }
        }
    });
}

/// The menu of a saved-server row (Servers folder): connect, edit, delete. These act on
/// the profile called `name`, so they dispatch straight away with that parameter. A server
/// found on the network has no profile: it only offers Connect.
pub fn attach_server(
    response: &Response,
    s: &mut Session,
    name: &str,
    uri: &VfsUri,
    open: &mut Option<VfsUri>,
) {
    let found = s.found_server(uri);
    response.context_menu(|ui| {
        let tip = if found {
            "Open this server in the pane (it asks for your user name and password)"
        } else {
            "Open this saved server in the pane"
        };
        if ui.button("Connect").on_hover_text(tip).clicked() {
            *open = Some(uri.clone());
            ui.close();
        }
        if found {
            return;
        }
        if ui
            .button("Edit…")
            .on_hover_text("Change this saved server's settings")
            .clicked()
        {
            s.dispatch_or_notice("servers.edit", &serde_json::json!({"name": name}));
            ui.close();
        }
        if ui
            .button("Delete")
            .on_hover_text("Delete this saved server profile")
            .clicked()
        {
            s.dispatch_or_notice("remote.profile.delete", &serde_json::json!({"name": name}));
            ui.close();
        }
    });
}

fn spec_tip(spec: &fm_engine::CommandSpec) -> String {
    match spec.shortcut {
        Some(shortcut) => format!("{} ({shortcut})", spec.label.trim_end_matches('…')),
        None => spec.label.trim_end_matches('…').to_string(),
    }
}

fn command_item(ui: &mut Ui, s: &Session, id: &str) {
    let Some(spec) = s.registry.get(id) else {
        return;
    };
    let mut button = egui::Button::new(spec.label);
    if let Some(shortcut) = spec.shortcut {
        button = button.shortcut_text(shortcut);
    }
    let enabled = (spec.enabled)(s);
    let mut resp = ui
        .add_enabled(enabled, button)
        .on_hover_text(spec_tip(spec));
    if !enabled && let Some(why) = read_only_hint(s, id) {
        resp = resp.on_disabled_hover_text(why);
    }
    if resp.clicked() {
        ui.ctx()
            .data_mut(|d| d.insert_temp::<&'static str>(queue_id(), spec.id));
        ui.close();
    }
}

/// The tooltip of a write command disabled because the focused pane is inside a
/// read-only archive ("ISO images are read-only").
pub fn read_only_hint(s: &Session, id: &str) -> Option<String> {
    if !fm_engine::archive_cmds::WRITE_COMMANDS.contains(&id) {
        return None;
    }
    let why = fm_engine::archive_cmds::focused_read_only(s)?;
    let mut chars = why.chars();
    let first = chars.next()?;
    Some(first.to_uppercase().chain(chars).collect())
}

/// The command chosen in a context menu this frame, if any.
pub fn take_command(ctx: &Context) -> Option<&'static str> {
    ctx.data_mut(|d| d.remove_temp::<&'static str>(queue_id()))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use egui_kittest::{Harness, kittest::Queryable};
    use fm_testkit::MemFs;
    use std::{
        sync::Arc,
        time::{Duration, Instant},
    };

    fn folder_session(empty: bool) -> Session {
        let mut s = Session::new().expect("session");
        let mem = MemFs::new();
        mem.mkdirs_str("/d").expect("folder");
        if !empty {
            mem.mkdirs_str("/d/sub").expect("child folder");
            mem.put_str("/d/file.txt", b"test").expect("file");
        }
        s.backends.register(Arc::new(mem));
        let uri = VfsUri::parse("/d").expect("uri");
        let state = s.layout.state_mut(1).expect("pane");
        state.location = uri.clone();
        state.tree = fm_layout::TreeState::new(uri.clone());
        state.listing.select_only(Some("file.txt"), 0);
        s.ensure_read(uri.clone()).expect("read");
        let deadline = Instant::now() + Duration::from_secs(5);
        while !s.dirs.state(&uri).is_ready() {
            assert!(Instant::now() < deadline);
            s.poll();
            std::thread::sleep(Duration::from_millis(2));
        }
        s
    }

    fn secondary_click(harness: &mut Harness<(Session, Option<FolderAction>)>, pos: egui::Pos2) {
        for pressed in [true, false] {
            harness.input_mut().events.extend([
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Secondary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            harness.step();
        }
        harness.run();
    }

    #[test]
    fn listing_background_menu_clears_selection_and_targets_its_own_pane() {
        for tokens in [crate::theme::Tokens::dark(), crate::theme::Tokens::light()] {
            for (empty, filtered) in [(true, false), (false, false), (false, true)] {
                let mut s = folder_session(empty);
                if filtered {
                    s.layout.state_mut(1).expect("pane").listing.filter = Some("no matches".into());
                    s.invalidate_view(1);
                }
                let other = s
                    .layout
                    .split(1, fm_layout::Axis::Horizontal, 0.5)
                    .expect("split");
                s.layout.focus_pane(other).expect("focus other");
                let mut harness = Harness::builder()
                    .with_size(egui::vec2(700.0, 500.0))
                    .build_ui_state(
                        move |ui, (s, action)| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            crate::listing::show(ui, s, 1, &tokens, s.layout.focused() == 1);
                            if let Some(chosen) = take_folder_action(ui.ctx()) {
                                *action = Some(chosen);
                            }
                        },
                        (s, None),
                    );
                secondary_click(&mut harness, egui::pos2(300.0, 350.0));
                assert_eq!(harness.state().0.layout.focused(), 1);
                let pane = harness.state().0.layout.state(1).expect("pane");
                assert!(pane.listing.selection().next().is_none());
                assert!(pane.listing.on_current);
                assert!(!pane.tree.active);
                assert!(
                    harness.query_by_label("Open").is_none(),
                    "must not show the item menu"
                );
                harness.get_by_label("New Folder F7").click();
                harness.run();
                let action = harness.state().1.as_ref().expect("queued command");
                assert_eq!(action.id, "file.mkdir");
                assert_eq!(action.folder, VfsUri::parse("/d").expect("uri"));
            }
        }
    }

    #[test]
    fn tree_menu_targets_clicked_folder_without_navigating() {
        for tokens in [crate::theme::Tokens::dark(), crate::theme::Tokens::light()] {
            let mut s = folder_session(false);
            let other = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.focus_pane(other).expect("focus other");
            let mut harness = Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build_ui_state(
                    move |ui, (s, action)| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        assert!(crate::tree::show(ui, s, 1, &tokens).is_none());
                        if let Some(chosen) = take_folder_action(ui.ctx()) {
                            *action = Some(chosen);
                        }
                    },
                    (s, None),
                );
            harness.run();
            let pos = harness.get_by_label("   sub").rect().center();
            secondary_click(&mut harness, pos);
            assert_eq!(harness.state().0.layout.focused(), 1);
            let pane = harness.state().0.layout.state(1).expect("pane");
            assert!(
                pane.tree.active,
                "position={pos:?}, focused={:?}",
                pane.tree.focused
            );
            assert_eq!(
                pane.tree.focused,
                Some(VfsUri::parse("/d/sub").expect("uri"))
            );
            assert_eq!(pane.location, VfsUri::parse("/d").expect("uri"));
            assert!(
                !pane
                    .tree
                    .is_expanded(&VfsUri::parse("/d/sub").expect("uri"))
            );
            harness.get_by_label("New File Shift+F7").click();
            harness.run();
            let action = harness.state().1.as_ref().expect("queued command");
            assert_eq!(action.id, "file.newfile");
            assert_eq!(action.folder, VfsUri::parse("/d/sub").expect("uri"));
        }
    }

    #[test]
    fn listing_rows_keep_the_item_menu_instead_of_the_background_menu() {
        let tokens = crate::theme::Tokens::dark();
        let s = folder_session(false);
        let mut harness = Harness::builder()
            .with_size(egui::vec2(700.0, 500.0))
            .build_ui_state(
                move |ui, (s, _action)| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    crate::listing::show(ui, s, 1, &tokens, true);
                },
                (s, None),
            );
        harness.run();
        let pos = harness.get_by_label("Current folder").rect().center()
            + egui::vec2(
                0.0,
                2.0 * (tokens.row_height
                    + harness
                        .ctx
                        .style_of(egui::Theme::Dark)
                        .spacing
                        .item_spacing
                        .y),
            );
        secondary_click(&mut harness, pos);
        assert!(harness.query_by_label("Open").is_some());
        assert!(
            harness
                .state()
                .0
                .layout
                .state(1)
                .expect("pane")
                .listing
                .is_selected("sub")
        );
    }

    #[test]
    fn file_context_content_action_targets_the_right_clicked_file_in_an_unfocused_pane() {
        for tokens in [crate::theme::Tokens::dark(), crate::theme::Tokens::light()] {
            let mut s = folder_session(false);
            let other = s
                .layout
                .split(1, fm_layout::Axis::Horizontal, 0.5)
                .expect("split");
            s.layout.focus_pane(other).expect("focus");
            let mut harness = Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build_ui_state(
                    move |ui, (s, action)| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        crate::listing::show(ui, s, 1, &tokens, s.layout.focused() == 1);
                        if let Some(chosen) = take_folder_action(ui.ctx()) {
                            *action = Some(chosen);
                        }
                    },
                    (s, None),
                );
            harness.run();
            let pos = harness.get_by_label("Current folder").rect().center()
                + egui::vec2(
                    0.0,
                    3.0 * (tokens.row_height
                        + harness
                            .ctx
                            .style_of(egui::Theme::Dark)
                            .spacing
                            .item_spacing
                            .y),
                );
            secondary_click(&mut harness, pos);
            assert_eq!(harness.state().0.layout.focused(), 1);
            harness.get_by_label("Open in Content Pane").click();
            harness.run();
            let action = harness.state().1.as_ref().expect("preview action");
            assert_eq!(action.id, "content.open");
            assert_eq!(action.folder, VfsUri::parse("/d/file.txt").expect("uri"));
            let params = serde_json::json!({"uri": action.folder.to_string()});
            harness
                .state_mut()
                .0
                .dispatch("content.open", &params)
                .expect("open preview");
            assert_eq!(harness.state().0.layout.panes().len(), 3);
            harness
                .state_mut()
                .0
                .dispatch("content.open", &params)
                .expect("reuse preview");
            assert_eq!(harness.state().0.layout.panes().len(), 3);
        }
    }

    #[test]
    fn media_context_menu_queues_each_distinct_media_action() {
        for (file, label, command) in [
            ("song.mp3", "Play in Media", "media.play"),
            ("song.mp3", "Play Next", "media.play_next"),
            ("song.mp3", "Add to Queue", "media.enqueue"),
            ("movie.mkv", "Play in Media", "media.play"),
            ("movie.mkv", "Play Next", "media.play_next"),
            ("movie.mkv", "Add to Queue", "media.enqueue"),
        ] {
            let mut s = folder_session(false);
            s.layout
                .state_mut(1)
                .expect("pane")
                .listing
                .select_only(Some(file), 0);
            let uri = VfsUri::parse(&format!("/d/{file}")).expect("uri");
            let mut harness = Harness::builder()
                .with_size(egui::vec2(700.0, 500.0))
                .build_ui_state(
                    move |ui, (s, action)| {
                        let response = ui.button("Audio file");
                        attach(&response, s, &uri, &mut None);
                        if let Some(command) = take_command(ui.ctx()) {
                            *action = Some(command);
                        }
                    },
                    (s, None::<&'static str>),
                );
            harness.run();
            let pos = harness.get_by_label("Audio file").rect().center();
            for pressed in [true, false] {
                harness.input_mut().events.extend([
                    egui::Event::PointerMoved(pos),
                    egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Secondary,
                        pressed,
                        modifiers: egui::Modifiers::NONE,
                    },
                ]);
                harness.step();
            }
            harness.run();
            harness.get_by_label(label).click();
            harness.run();
            assert_eq!(harness.state().1, Some(command));
        }
    }

    #[test]
    fn every_entry_is_a_registered_command() {
        let s = Session::new().expect("session");
        for id in ENTRIES.iter().chain(FOLDER_ENTRIES).flatten() {
            assert!(s.registry.contains(id), "dead context-menu id: {id}");
        }
        assert!(s.registry.contains("content.open"));
    }

    #[test]
    fn a_chosen_command_is_taken_exactly_once() {
        let ctx = Context::default();
        ctx.data_mut(|d| d.insert_temp::<&'static str>(queue_id(), "file.copy"));
        assert_eq!(take_command(&ctx), Some("file.copy"));
        assert_eq!(take_command(&ctx), None);
        ctx.data_mut(|d| {
            d.insert_temp(
                Id::NULL.with("folder-context-command"),
                Some(FolderAction {
                    id: "file.mkdir",
                    folder: VfsUri::parse("/d").expect("uri"),
                }),
            )
        });
        assert_eq!(take_folder_action(&ctx).expect("action").id, "file.mkdir");
        assert!(take_folder_action(&ctx).is_none());
    }
}
