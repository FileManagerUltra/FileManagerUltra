//! Modal dialogs of the file operations: conflict resolution, permanent-delete confirmation,
//! new-folder / rename name entry and the copy/move destination prompt. Dialogs only
//! collect input; everything is dispatched as commands (`job.resolve_conflict`,
//! `file.mkdir`, ...). Colours come from tokens.

use egui::{Context, Id, Key, RichText};
use fm_engine::{Session, file_cmds};
use fm_vfs::{Scheme, VfsUri};
use serde_json::json;

use crate::theme::Tokens;

#[derive(Clone, Debug, PartialEq)]
pub enum Dialog {
    /// Drop the staged changes of the archive at `root` (asked from its file's context
    /// menu; inside the archive the unsaved bar asks instead).
    ConfirmArchiveDiscard {
        root: VfsUri,
        name: String,
    },
    /// Close Archive on an archive with staged changes: save them, discard them, or keep
    /// the archive open.
    ConfirmArchiveClose {
        root: VfsUri,
        name: String,
        count: usize,
    },
    /// Path of a subtitle file to show with the current Media video.
    Subtitle {
        path: String,
    },
    Mkdir {
        dir: VfsUri,
        name: String,
    },
    NewFile {
        dir: VfsUri,
        name: String,
    },
    Rename {
        dir: VfsUri,
        current: String,
        name: String,
    },
    ConfirmDelete {
        sources: Vec<VfsUri>,
    },
    /// Rename a workspace tab (0-based position).
    RenameWorkspace {
        tab: usize,
        name: String,
    },
    /// Double-clicked program: run it, open it with its default application, edit it in
    /// the built-in editor (`editable`: a script, not a binary), or do nothing.
    ConfirmRun {
        uri: VfsUri,
        name: String,
        editable: bool,
    },
    /// Rename a bookmark in Places.
    RenameBookmark {
        uri: String,
        name: String,
    },
    /// Select (or deselect) the names matching a wildcard pattern.
    SelectPattern {
        pattern: String,
        mode: &'static str,
    },
    /// Copy/move with no other pane to take as destination.
    Destination {
        command: &'static str,
        sources: Vec<VfsUri>,
        dest: String,
    },
    Playlist {
        save: bool,
        path: String,
    },
    /// Compress the selection into a new archive.
    Compress(Box<crate::compress_dialog::CompressForm>),
}

/// Open-dialog state held by the app.
#[derive(Default)]
pub struct Dialogs {
    pub open: Option<Dialog>,
    focus_next: bool,
}

fn queue_id() -> Id {
    Id::NULL.with("fm-dialog-queue")
}

/// Ask for `dialog` from a widget that has no access to [`Dialogs`]; it opens on the next
/// [`Dialogs::show`].
pub fn queue(ctx: &Context, dialog: Dialog) {
    ctx.data_mut(|d| d.insert_temp(queue_id(), Some(dialog)));
}

/// Session-owned windows take keyboard input before the pane underneath them.
fn modal_id() -> Id {
    Id::NULL.with("fm-dialog-modal-open")
}

/// A dialog of [`Dialogs`] was open at the end of the last frame: it owns the keyboard.
pub fn dialog_owns_keyboard(ctx: &Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(modal_id()))
        .unwrap_or(false)
}

/// Something on top of the panes has the keyboard: a dialog or a session window.
pub fn keyboard_taken(ctx: &Context, s: &Session) -> bool {
    window_owns_keyboard(s) || dialog_owns_keyboard(ctx)
}

pub fn window_owns_keyboard(s: &Session) -> bool {
    s.preferences_open
        || s.about_open
        || s.licenses_open
        || s.open_with.is_some()
        || s.compare.is_some()
        || s.picker.is_some()
        || s.search.is_some()
        || s.properties.is_some()
        || s.unsaved_prompt.is_some()
        || s.remote.sftp_prompt.is_some()
        || s.remote.login_prompt.is_some()
        || matches!(
            s.firewall.state(),
            fm_engine::firewall::FirewallState::Confirming(_)
        )
}

/// Ask for a subtitle file, starting in the current video's folder.
pub fn subtitle_dialog(s: &Session) -> Dialog {
    let path = s
        .media
        .queue
        .current()
        .and_then(VfsUri::parent)
        .filter(|dir| dir.local_path().is_some())
        .map(|dir| {
            let mut text = fm_engine::item_cmds::display_path(&dir);
            if !text.ends_with(['/', '\\']) {
                text.push(std::path::MAIN_SEPARATOR);
            }
            text
        })
        .unwrap_or_default();
    Dialog::Subtitle { path }
}

/// The dialog a command needs before it can run, if any. The app calls this for shortcuts and
/// menu items; `None` means dispatch the command directly.
pub fn dialog_for(id: &str, s: &Session) -> Option<Dialog> {
    if id == "archive.unmount" {
        return close_archive_dialog(s, &s.layout.state(s.layout.focused())?.location);
    }
    if id == "media.subtitle.load" {
        return Some(subtitle_dialog(s));
    }
    if matches!(id, "media.playlist.load" | "media.playlist.save") {
        let save = id == "media.playlist.save";
        let dir = file_cmds::focused_dir(s)
            .filter(|dir| dir.local_path().is_some())
            .or_else(|| {
                s.layout
                    .panes()
                    .into_iter()
                    .filter_map(|pane| s.layout.state(pane))
                    .find(|state| state.kind.is_files() && state.location.local_path().is_some())
                    .map(|state| state.location.clone())
            })
            .unwrap_or_else(fm_engine::workspace::home_location);
        let path = if save {
            fm_engine::item_cmds::display_path(&dir.join("queue.m3u8").ok()?)
        } else {
            file_cmds::focused_selection(s)
                .first()
                .filter(|uri| {
                    fm_engine::media_playlist_cmds::validate_path(&uri.to_string(), false).is_ok()
                })
                .map(fm_engine::item_cmds::display_path)
                .unwrap_or_default()
        };
        return Some(Dialog::Playlist { save, path });
    }
    if id == "workspace.rename" {
        let tab = s.workspaces.active;
        return Some(Dialog::RenameWorkspace {
            tab,
            name: s.workspaces.tabs.get(tab)?.name.clone(),
        });
    }
    let dir = file_cmds::focused_dir(s)?;
    let selection = file_cmds::focused_selection(s);
    match id {
        "edit.select_pattern" => Some(Dialog::SelectPattern {
            pattern: "*".to_string(),
            mode: "replace",
        }),
        "archive.compress" if !selection.is_empty() => {
            crate::compress_dialog::CompressForm::new(selection)
                .map(|form| Dialog::Compress(Box::new(form)))
        }
        "file.mkdir" => Some(Dialog::Mkdir {
            dir,
            name: String::new(),
        }),
        "file.newfile" => Some(Dialog::NewFile {
            dir,
            name: String::new(),
        }),
        "file.rename" if selection.len() == 1 => {
            let item = selection.first()?;
            let current = item.file_name()?.to_string();
            // The item's own folder: a folder selected in the tree is also the pane's folder.
            Some(Dialog::Rename {
                dir: item.parent().unwrap_or(dir),
                name: current.clone(),
                current,
            })
        }
        "file.delete_permanent" if !selection.is_empty() => {
            Some(Dialog::ConfirmDelete { sources: selection })
        }
        // Remote locations have no trash: Delete asks for a permanent delete instead.
        "file.delete" if selection.iter().any(|u| u.scheme() != Scheme::File) => {
            Some(Dialog::ConfirmDelete { sources: selection })
        }
        "file.copy" | "file.move" if !selection.is_empty() => {
            if file_cmds::other_pane_dir(s).is_some() {
                return None;
            }
            Some(Dialog::Destination {
                command: if id == "file.copy" {
                    "file.copy"
                } else {
                    "file.move"
                },
                sources: selection,
                dest: fm_engine::item_cmds::display_path(&dir),
            })
        }
        _ => None,
    }
}

impl Dialogs {
    pub fn is_open(&self) -> bool {
        self.open.is_some()
    }

    pub fn request(&mut self, dialog: Dialog) {
        self.open = Some(dialog);
        self.focus_next = true;
    }

    /// Render the open dialog and the conflict prompt. Call once per frame.
    pub fn show(&mut self, ctx: &Context, s: &mut Session, tokens: &Tokens) {
        self.show_dialogs(ctx, s, tokens);
        // Panes draw before the dialogs: tell them for the next frame that a dialog has
        // the keyboard, so Enter confirms it instead of opening the selected file.
        let open = self.open.is_some();
        ctx.data_mut(|d| d.insert_temp(modal_id(), open));
    }

    fn show_dialogs(&mut self, ctx: &Context, s: &mut Session, tokens: &Tokens) {
        crate::archive_bar::changes_window(ctx, s, tokens);
        conflict_dialog(ctx, s, tokens);
        question_dialog(ctx, s, tokens);
        archive_password_dialog(ctx, s, tokens);
        crate::archive_lock::show(ctx, s, tokens);
        kind_switch_dialog(ctx, s, tokens);
        unsaved_dialog(ctx, s, tokens);
        if let Some(Some(dialog)) = ctx.data_mut(|d| d.remove_temp::<Option<Dialog>>(queue_id())) {
            self.request(dialog);
        }
        let Some(mut dialog) = self.open.take() else {
            return;
        };
        // The picker on top owns Esc and Enter.
        let esc = ctx.input(|i| i.key_pressed(Key::Escape)) && s.picker.is_none();
        let enter = ctx.input(|i| i.key_pressed(Key::Enter)) && s.picker.is_none();
        let focus = std::mem::take(&mut self.focus_next);
        let keep = match &mut dialog {
            Dialog::Subtitle { path } => {
                take_picked(s, "dialog.subtitle", path);
                let verdict = fm_engine::media_subtitle_cmds::validate_path(path)
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                let (go, cancel, browse) = name_dialog_browse(
                    ctx,
                    tokens,
                    "Load subtitles (SRT, WebVTT, ASS or SSA)",
                    path,
                    &verdict,
                    focus,
                    false,
                    true,
                );
                if browse {
                    open_picker(s, "dialog.subtitle", "file", "Choose a subtitle file", path);
                }
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice("media.subtitle.load", &json!({"uri": path.as_str()}));
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::Playlist { save, path } => {
                take_picked(s, "dialog.playlist", path);
                let verdict = fm_engine::media_playlist_cmds::validate_path(path, *save)
                    .map(|_| ())
                    .map_err(|error| error.to_string());
                let title = if *save {
                    "Save playlist as new M3U8 file"
                } else {
                    "Load playlist (M3U, M3U8 or PLS)"
                };
                let (go, cancel, browse) =
                    name_dialog_browse(ctx, tokens, title, path, &verdict, focus, false, !*save);
                if browse {
                    open_picker(s, "dialog.playlist", "file", "Choose a playlist", path);
                }
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice(
                        if *save {
                            "media.playlist.save"
                        } else {
                            "media.playlist.load"
                        },
                        &json!({"uri": path.as_str()}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::Compress(form) => {
                crate::compress_dialog::show(ctx, s, tokens, form, focus, esc, enter)
            }
            Dialog::Mkdir { dir, name } => {
                let verdict = file_cmds::validate_new_name(s, dir, name, None);
                let (go, cancel) =
                    name_dialog(ctx, tokens, "New folder", name, &verdict, focus, false);
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice(
                        "file.mkdir",
                        &json!({"name": name.as_str(), "parent": dir.to_string()}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::NewFile { dir, name } => {
                let verdict = file_cmds::validate_new_name(s, dir, name, None);
                let (go, cancel) =
                    name_dialog(ctx, tokens, "New file", name, &verdict, focus, false);
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice(
                        "file.newfile",
                        &json!({"name": name.as_str(), "parent": dir.to_string()}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::Rename { dir, current, name } => {
                let verdict = file_cmds::validate_new_name(s, dir, name, Some(current));
                let (go, cancel) = name_dialog(ctx, tokens, "Rename", name, &verdict, focus, false);
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    if name != current
                        && let Ok(uri) = dir.join(current)
                    {
                        s.dispatch_or_notice(
                            "file.rename",
                            &json!({"name": name.as_str(), "uri": uri.to_string()}),
                        );
                    }
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::RenameWorkspace { tab, name } => {
                let verdict = fm_engine::workspace::clean_name(name)
                    .map(|_| ())
                    .map_err(|_| "1-40 characters, no control characters".to_string());
                let (go, cancel) =
                    name_dialog(ctx, tokens, "Rename workspace", name, &verdict, focus, true);
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice(
                        "workspace.rename",
                        &json!({"tab": *tab, "name": name.as_str()}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::RenameBookmark { uri, name } => {
                let verdict = if name.trim().is_empty()
                    || name.chars().count() > fm_engine::prefs::MAX_BOOKMARK_NAME
                {
                    Err("1-100 characters".to_string())
                } else {
                    Ok(())
                };
                let (go, cancel) =
                    name_dialog(ctx, tokens, "Rename bookmark", name, &verdict, focus, true);
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice(
                        "bookmark.rename",
                        &json!({"uri": uri.as_str(), "name": name.trim()}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::SelectPattern { pattern, mode } => {
                let verdict = fm_engine::glob::Glob::parse(pattern)
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                let (go, cancel) = pattern_dialog(ctx, tokens, pattern, mode, &verdict, focus);
                if !cancel && !esc && (go || enter) && verdict.is_ok() {
                    s.dispatch_or_notice(
                        "edit.select_pattern",
                        &json!({"pattern": pattern.as_str(), "mode": *mode}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::ConfirmArchiveClose { root, name, count } => {
                let choice = confirm_archive_close(ctx, tokens, name, *count);
                // Enter keeps the work: Save and Close.
                let choice = match choice {
                    None if enter && !esc => Some("save"),
                    other => other,
                };
                match choice {
                    Some("cancel") => false,
                    Some(unsaved) => {
                        s.dispatch_or_notice(
                            "archive.unmount",
                            &json!({ "uri": root.to_string(), "unsaved": unsaved }),
                        );
                        false
                    }
                    None => !esc,
                }
            }
            Dialog::ConfirmArchiveDiscard { root, name } => {
                let (go, cancel) = confirm_archive_discard(ctx, tokens, name);
                if !cancel && !esc && (go || enter) {
                    s.dispatch_or_notice(
                        "archive.discard",
                        &json!({"uri": root.to_string(), "confirm": true}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::ConfirmDelete { sources } => {
                // Inside an archive nothing is gone until Save, and Discard brings it back.
                let archive = sources
                    .first()
                    .filter(|_| sources.iter().all(|u| u.scheme() == Scheme::Archive))
                    .and_then(fm_engine::archive_cmds::container_of)
                    .and_then(|r| r.container.file_name().map(str::to_string));
                let (go, cancel) = if s.prefs.confirm_delete {
                    confirm_delete(ctx, tokens, sources.len(), archive.as_deref())
                } else {
                    (true, false)
                };
                // Enter confirms, as in the other dialogs (the Delete key opened it).
                if !cancel && !esc && (go || enter) {
                    let list: Vec<String> = sources.iter().map(|u| u.to_string()).collect();
                    s.dispatch_or_notice(
                        "file.delete_permanent",
                        &json!({"confirm": true, "sources": list}),
                    );
                    false
                } else {
                    !(cancel || esc)
                }
            }
            Dialog::ConfirmRun {
                uri,
                name,
                editable,
            } => {
                let (choice, cancel) = if s.prefs.confirm_run {
                    confirm_run(ctx, tokens, name, *editable)
                } else {
                    (Some(RunChoice::Run), false)
                };
                let uri_s = uri.to_string();
                match choice {
                    Some(RunChoice::Edit) => {
                        s.dispatch_or_notice("editor.open", &json!({ "uri": uri_s }));
                        false
                    }
                    Some(choice) => {
                        let mode = if choice == RunChoice::Run {
                            "run"
                        } else {
                            "default"
                        };
                        s.dispatch_or_notice(
                            "file.open",
                            &json!({ "uri": uri_s, "mode": mode, "confirm": true }),
                        );
                        false
                    }
                    None => !(cancel || esc),
                }
            }
            Dialog::Destination {
                command,
                sources,
                dest,
            } => {
                take_picked(s, "dialog.destination", dest);
                // Typed like the location bar: `\\nas\share` on Windows means the app's
                // connection when there is one, `This PC`/`D:`/`~` work.
                let resolved = s.resolve_absolute(dest);
                let valid = resolved.is_ok();
                let verdict = if valid {
                    Ok(())
                } else {
                    Err("Not a valid location".to_string())
                };
                let title = if *command == "file.copy" {
                    "Copy to"
                } else {
                    "Move to"
                };
                let (go, cancel, browse) =
                    name_dialog_browse(ctx, tokens, title, dest, &verdict, focus, false, true);
                if browse {
                    open_picker(
                        s,
                        "dialog.destination",
                        "folder",
                        "Choose the destination folder",
                        dest,
                    );
                }
                if !cancel
                    && !esc
                    && (go || enter)
                    && let Ok(to) = resolved
                {
                    let list: Vec<String> = sources.iter().map(|u| u.to_string()).collect();
                    s.dispatch_or_notice(command, &json!({"sources": list, "dest": to.as_str()}));
                    false
                } else {
                    !(cancel || esc)
                }
            }
        };
        if keep {
            self.open = Some(dialog);
        }
    }
}

pub(crate) fn frame(tokens: &Tokens) -> egui::Frame {
    egui::Frame::window(&egui::Style::default())
        .fill(tokens.panel)
        .stroke(egui::Stroke::new(tokens.border_width, tokens.border))
        .corner_radius(tokens.corner_radius)
        .inner_margin(egui::Margin::same(tokens.padding as i8 * 2))
}

/// A text-entry dialog; returns `(confirmed, cancelled)`.
/// A path the picker returned for this dialog replaces the text.
fn take_picked(s: &mut Session, purpose: &str, text: &mut String) {
    if s.picked.as_ref().is_some_and(|(p, _)| p == purpose)
        && let Some((_, path)) = s.picked.take()
    {
        *text = path;
    }
}

fn open_picker(s: &mut Session, purpose: &str, kind: &str, title: &str, start: &str) {
    s.dispatch_or_notice(
        "picker.open",
        &json!({"purpose": purpose, "kind": kind, "title": title, "start": start.trim()}),
    );
}

fn name_dialog(
    ctx: &Context,
    tokens: &Tokens,
    title: &str,
    text: &mut String,
    verdict: &Result<(), String>,
    focus: bool,
    select_all: bool,
) -> (bool, bool) {
    let (go, cancel, _) =
        name_dialog_browse(ctx, tokens, title, text, verdict, focus, select_all, false);
    (go, cancel)
}

/// `name_dialog` with an optional Browse… button; returns `(ok, cancel, browse)`.
#[allow(clippy::too_many_arguments)]
fn name_dialog_browse(
    ctx: &Context,
    tokens: &Tokens,
    title: &str,
    text: &mut String,
    verdict: &Result<(), String>,
    focus: bool,
    select_all: bool,
    can_browse: bool,
) -> (bool, bool, bool) {
    let (mut go, mut cancel, mut browse) = (false, false, false);
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, title, &mut open)
        .id(Id::NULL.with("fm-name-dialog"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            let caption = ui.label(RichText::new(title).color(tokens.text));
            let edit = ui
                .horizontal(|ui| {
                    let edit = ui.add(egui::TextEdit::singleline(text).desired_width(280.0));
                    if can_browse
                        && crate::kit::button(
                            ui,
                            crate::kit::Glyph::Folder,
                            "Browse…",
                            "Choose it from a list instead of typing it",
                        )
                        .clicked()
                    {
                        browse = true;
                    }
                    edit
                })
                .inner;
            let edit = edit.labelled_by(caption.id);
            if focus {
                edit.request_focus();
                if select_all {
                    // Typing replaces the old name; arrow keys still keep it.
                    let mut state =
                        egui::text_edit::TextEditState::load(ui.ctx(), edit.id).unwrap_or_default();
                    state
                        .cursor
                        .set_char_range(Some(egui::text::CCursorRange::select_all_str(text)));
                    state.store(ui.ctx(), edit.id);
                }
            }
            match verdict {
                Ok(()) => {
                    ui.label(" ");
                }
                Err(msg) => {
                    ui.label(RichText::new(msg).color(tokens.error));
                }
            }
            ui.horizontal(|ui| {
                if crate::kit::primary(
                    ui,
                    verdict.is_ok(),
                    crate::kit::Glyph::Check,
                    "OK",
                    "Confirm the name and continue (Enter)",
                )
                .clicked()
                {
                    go = true;
                }
                if crate::kit::cancel(ui, "Cancel", "Close without making any change (Esc)")
                    .clicked()
                {
                    cancel = true;
                }
            });
        });
    (go && open, cancel || !open, browse)
}

/// Select by pattern: the pattern plus whether it replaces, extends or trims the selection.
fn pattern_dialog(
    ctx: &Context,
    tokens: &Tokens,
    pattern: &mut String,
    mode: &mut &'static str,
    verdict: &Result<(), String>,
    focus: bool,
) -> (bool, bool) {
    let (mut go, mut cancel) = (false, false);
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "Select by pattern", &mut open)
        .id(Id::NULL.with("fm-pattern-dialog"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            let caption = ui.label(
                RichText::new("Names matching (* ? [a-z], alternatives split by ;)")
                    .color(tokens.text),
            );
            let edit = ui.add(egui::TextEdit::singleline(pattern).desired_width(280.0));
            let edit = edit.labelled_by(caption.id);
            if focus {
                edit.request_focus();
            }
            ui.horizontal(|ui| {
                for (value, label, tip) in [
                    ("replace", "Select", "Select only the matching items"),
                    ("add", "Add", "Add the matching items to the selection"),
                    (
                        "remove",
                        "Deselect",
                        "Remove the matching items from the selection",
                    ),
                ] {
                    ui.radio_value(mode, value, label).on_hover_text(tip);
                }
            });
            match verdict {
                Ok(()) => {
                    ui.label(" ");
                }
                Err(msg) => {
                    ui.label(RichText::new(msg).color(tokens.error));
                }
            }
            ui.horizontal(|ui| {
                if crate::kit::primary(
                    ui,
                    verdict.is_ok(),
                    crate::kit::Glyph::Check,
                    "OK",
                    "Apply the pattern to the selection (Enter)",
                )
                .clicked()
                {
                    go = true;
                }
                if crate::kit::cancel(ui, "Cancel", "Close without changing the selection (Esc)")
                    .clicked()
                {
                    cancel = true;
                }
            });
        });
    (go && open, cancel || !open)
}

/// Quitting while copies or syncs are still running in the background.
/// The one prompt before quitting or closing loses anything: unsaved workspaces, PDFs and
/// archives, programs running in closing terminals and (on quit) other work still running,
/// listed together.
fn unsaved_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    use fm_engine::workspace::AfterPrompt;
    let Some(prompt) = s.unsaved_prompt.clone() else {
        return;
    };
    let quitting = prompt.after == AfterPrompt::Quit;
    let unsaved = !(prompt.names.is_empty()
        && prompt.pdfs.is_empty()
        && prompt.archives.is_empty()
        && prompt.editors.is_empty());
    let mut choice: Option<&str> = None;
    let mut open = true;
    let remember_id = Id::NULL.with("fm-unsaved-remember");
    let mut remember = ctx.data(|d| d.get_temp::<bool>(remember_id).unwrap_or(false));
    let title = match (unsaved, quitting) {
        (false, true) => "Quit while work is running?",
        (false, false) => "Close while a program is running?",
        (true, true) => "Quit with unsaved changes?",
        (true, false) => "Close with unsaved changes?",
    };
    let list = |ui: &mut egui::Ui, heading: &str, items: &[String], note: Option<&str>| {
        if items.is_empty() {
            return;
        }
        ui.add_space(4.0);
        ui.label(RichText::new(heading).color(tokens.text));
        for item in items.iter().take(8) {
            ui.label(RichText::new(format!("  {item}")).color(tokens.warning));
        }
        if items.len() > 8 {
            ui.label(
                RichText::new(format!("  and {} more", items.len() - 8)).color(tokens.text_muted),
            );
        }
        if let Some(note) = note {
            crate::dialog_style::hint(ui, tokens, note);
        }
    };
    crate::dialog_style::window(ctx, tokens, title, &mut open)
        .id(Id::NULL.with("fm-unsaved-workspaces"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.set_max_width(480.0);
            list(ui, "Workspaces with unsaved changes:", &prompt.names, None);
            let pdfs: Vec<String> = prompt.pdfs.iter().map(|(_, n)| n.clone()).collect();
            list(
                ui,
                "PDFs with filled-in fields or signatures not saved:",
                &pdfs,
                Some("Save writes a copy next to each original; the originals are not changed."),
            );
            let archives: Vec<String> = prompt.archives.iter().map(|(_, n)| n.clone()).collect();
            list(ui, "Archives with unsaved changes:", &archives, None);
            let edited: Vec<String> = prompt.editors.iter().map(|(_, n)| n.clone()).collect();
            list(
                ui,
                "Files with unsaved edits:",
                &edited,
                Some("Autosave on focus loss is off; turn it on in Preferences › Editor."),
            );
            list(
                ui,
                "Still running:",
                &prompt.busy,
                Some(if quitting {
                    "Quitting stops it: a copy keeps the files finished so far, keeping \
                     folders in sync stops until you start it again, and programs running \
                     in terminals are ended."
                } else {
                    "Closing ends the programs running in these terminals."
                }),
            );
            if !prompt.names.is_empty() {
                ui.add_space(4.0);
                ui.checkbox(&mut remember, "Don't ask again for workspaces")
                    .on_hover_text("Remember Save or Don't save for later quits and closed tabs");
                if remember {
                    crate::dialog_style::hint(
                        ui,
                        tokens,
                        "Your answer is used from now on. Change it in Preferences › Workspaces.",
                    );
                }
            }
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                if unsaved {
                    let save = if quitting {
                        "Save and quit"
                    } else {
                        "Save and close"
                    };
                    if crate::kit::primary(
                        ui,
                        true,
                        crate::kit::Glyph::Save,
                        save,
                        "Save the unsaved workspaces first, then continue",
                    )
                    .clicked()
                    {
                        choice = Some("save");
                    }
                    let skip = if quitting {
                        "Quit without saving"
                    } else {
                        "Close without saving"
                    };
                    if crate::kit::danger(
                        ui,
                        true,
                        crate::kit::Glyph::Trash,
                        skip,
                        "Continue and lose the unsaved workspace changes",
                    )
                    .clicked()
                    {
                        choice = Some("discard");
                    }
                    if crate::kit::cancel(ui, "Cancel", "Stay here and keep everything open (Esc)")
                        .clicked()
                    {
                        choice = Some("cancel");
                    }
                } else {
                    let (keep_tip, go, go_tip) = if quitting {
                        (
                            "Do not quit; let the running jobs finish (Esc)",
                            "Quit anyway",
                            "Quit now and stop the running jobs",
                        )
                    } else {
                        (
                            "Do not close; let the programs keep running (Esc)",
                            "Close anyway",
                            "Close now and end the programs running in these terminals",
                        )
                    };
                    if crate::kit::button(ui, crate::kit::Glyph::Back, "Keep running", keep_tip)
                        .clicked()
                    {
                        choice = Some("cancel");
                    }
                    if crate::kit::danger(ui, true, crate::kit::Glyph::Cross, go, go_tip).clicked()
                    {
                        choice = Some("discard");
                    }
                }
            });
        });
    if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
        choice = Some("cancel");
    }
    ctx.data_mut(|d| d.insert_temp(remember_id, remember));
    if let Some(choice) = choice {
        // The next question starts unticked again.
        ctx.data_mut(|d| d.remove_temp::<bool>(remember_id));
        s.dispatch_or_notice(
            "workspace.prompt",
            &json!({ "choice": choice, "remember": remember }),
        );
        if s.unsaved_prompt.is_some() && choice == "save" {
            // Saving failed (the notice says why); do not leave the dialog stuck open.
            s.unsaved_prompt = None;
        }
    }
}

/// The Close Archive question for an archive with staged changes at `uri` (an archive
/// location or archive file), or `None` when closing loses nothing.
pub fn close_archive_dialog(s: &Session, uri: &VfsUri) -> Option<Dialog> {
    let (root, name, count) = fm_engine::archive_cmds::unsaved_for_close(s, uri)?;
    Some(Dialog::ConfirmArchiveClose { root, name, count })
}

/// `Some("save" | "discard" | "cancel")` once the user chose.
fn confirm_archive_close(
    ctx: &Context,
    tokens: &Tokens,
    name: &str,
    count: usize,
) -> Option<&'static str> {
    let mut choice = None;
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "Close archive", &mut open)
        .id(Id::NULL.with("fm-confirm-archive-close"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            let noun = if count == 1 { "change" } else { "changes" };
            ui.label(
                RichText::new(format!("{name} has {count} unsaved {noun}.")).color(tokens.text),
            );
            ui.label(
                RichText::new("Save them into the archive before closing it, or discard them.")
                    .color(tokens.text_muted),
            );
            ui.horizontal(|ui| {
                if crate::kit::primary(
                    ui,
                    true,
                    crate::kit::Glyph::Save,
                    "Save and Close",
                    "Write the changes into the archive, then close it",
                )
                .clicked()
                {
                    choice = Some("save");
                }
                if crate::kit::danger(
                    ui,
                    true,
                    crate::kit::Glyph::Trash,
                    "Discard and Close",
                    "Throw away the unsaved archive changes and close it",
                )
                .clicked()
                {
                    choice = Some("discard");
                }
                if crate::kit::cancel(ui, "Cancel", "Keep the archive open (Esc)").clicked() {
                    choice = Some("cancel");
                }
            });
        });
    if !open {
        return Some("cancel");
    }
    choice
}

fn confirm_archive_discard(ctx: &Context, tokens: &Tokens, name: &str) -> (bool, bool) {
    let (mut go, mut cancel) = (false, false);
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "Discard archive changes", &mut open)
        .id(Id::NULL.with("fm-confirm-archive-discard"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.label(
                RichText::new(format!("Discard the unsaved changes to {name}?")).color(tokens.text),
            );
            ui.label(
                RichText::new("The archive goes back to how it is on disk.")
                    .color(tokens.text_muted),
            );
            ui.horizontal(|ui| {
                if crate::kit::danger(
                    ui,
                    true,
                    crate::kit::Glyph::Restore,
                    "Discard",
                    "Throw away the unsaved changes and reload the archive from disk",
                )
                .clicked()
                {
                    go = true;
                }
                if crate::kit::button(
                    ui,
                    crate::kit::Glyph::Check,
                    "Keep",
                    "Keep the unsaved changes",
                )
                .clicked()
                {
                    cancel = true;
                }
            });
        });
    (go && open, cancel || !open)
}

fn confirm_delete(
    ctx: &Context,
    tokens: &Tokens,
    count: usize,
    archive: Option<&str>,
) -> (bool, bool) {
    let (mut go, mut cancel) = (false, false);
    let mut open = true;
    let title = if archive.is_some() {
        "Remove from archive"
    } else {
        "Delete permanently"
    };
    crate::dialog_style::window(ctx, tokens, title, &mut open)
        .id(Id::NULL.with("fm-confirm-delete"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            let noun = if count == 1 { "item" } else { "items" };
            match archive {
                Some(name) => {
                    ui.label(
                        RichText::new(format!("Remove {count} {noun} from {name}?"))
                            .color(tokens.text),
                    );
                    ui.label(
                        RichText::new(
                            "They are removed from the archive when you save it; until then \
                             Discard brings them back. Nothing goes to the trash.",
                        )
                        .color(tokens.text_muted),
                    );
                }
                None => {
                    ui.label(
                        RichText::new(format!("Permanently delete {count} {noun}?"))
                            .color(tokens.text),
                    );
                    ui.label(
                        RichText::new("This cannot be undone and bypasses the trash.")
                            .color(tokens.error),
                    );
                }
            }
            ui.horizontal(|ui| {
                let label = if archive.is_some() {
                    "Remove"
                } else {
                    "Delete"
                };
                let tip = if archive.is_some() {
                    "Remove the items from the archive when it is saved"
                } else {
                    "Delete the items for good, without using the trash"
                };
                if crate::kit::danger(ui, true, crate::kit::Glyph::Trash, label, tip).clicked() {
                    go = true;
                }
                if crate::kit::cancel(ui, "Cancel", "Keep the items and close (Esc)").clicked() {
                    cancel = true;
                }
            });
        });
    (go && open, cancel || !open)
}

/// What the user chose in the Run program? dialog.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RunChoice {
    Run,
    /// Open with the default application.
    Open,
    /// Open in the built-in editor.
    Edit,
}

fn confirm_run(
    ctx: &Context,
    tokens: &Tokens,
    name: &str,
    editable: bool,
) -> (Option<RunChoice>, bool) {
    let (mut choice, mut cancel) = (None, false);
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "Run program?", &mut open)
        .id(Id::NULL.with("fm-confirm-run"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.label(RichText::new(format!("\"{name}\" is a program.")).color(tokens.text));
            ui.label(RichText::new("Only run programs you trust.").color(tokens.warning));
            ui.horizontal(|ui| {
                if crate::kit::danger(
                    ui,
                    true,
                    crate::kit::Glyph::Play,
                    "Run",
                    "Start the program",
                )
                .clicked()
                {
                    choice = Some(RunChoice::Run);
                }
                if crate::kit::button(
                    ui,
                    crate::kit::Glyph::External,
                    "Open",
                    "Open it with its default application",
                )
                .clicked()
                {
                    choice = Some(RunChoice::Open);
                }
                if editable
                    && crate::kit::button(
                        ui,
                        crate::kit::Glyph::Pencil,
                        "Edit",
                        "Edit it in the built-in editor",
                    )
                    .clicked()
                {
                    choice = Some(RunChoice::Edit);
                }
                if crate::kit::cancel(ui, "Cancel", "Do not run anything (Esc)").clicked() {
                    cancel = true;
                }
            });
        });
    (if open { choice } else { None }, cancel || !open)
}

/// Asks before a pane type switch ends a terminal that is running a command.
fn kind_switch_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some((pane, kind)) = s.pending_kind else {
        return;
    };
    let esc = ctx.input(|i| i.key_pressed(Key::Escape));
    let (mut go, mut cancel) = (false, esc);
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "End running process?", &mut open)
        .id(Id::NULL.with("fm-confirm-kind-switch"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.label(RichText::new("This terminal is running a command.").color(tokens.text));
            ui.label(
                RichText::new(format!(
                    "Switching to {} ends the terminal and everything running in it.",
                    kind.label()
                ))
                .color(tokens.error),
            );
            ui.horizontal(|ui| {
                if crate::kit::danger(
                    ui,
                    true,
                    crate::kit::Glyph::Check,
                    "End and switch",
                    "End the running command and switch the pane type",
                )
                .clicked()
                {
                    go = true;
                }
                if crate::kit::cancel(ui, "Cancel", "Keep the command running (Esc)").clicked() {
                    cancel = true;
                }
            });
        });
    if !open || cancel {
        s.pending_kind = None;
    } else if go {
        s.dispatch_or_notice(
            "pane.kind.set",
            &json!({"kind": kind.as_str(), "pane": pane, "confirm": true}),
        );
        s.pending_kind = None;
    }
}

/// An Extract or Open job stopped because its archive needs a password: ask for it here;
/// the job runs again once one is given. Cancel, Escape or closing drops the retry.
fn archive_password_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(ask) = s.archives.password_ask.clone() else {
        return;
    };
    let name = fm_engine::archive_cmds::container_of(&ask.uri)
        .and_then(|r| r.container.file_name().map(str::to_string))
        .unwrap_or_else(|| "archive".to_string());
    let message = if ask.wrong {
        format!("wrong password for {name}")
    } else {
        format!("{name} needs a password")
    };
    let mut open = true;
    let mut cancel = false;
    crate::dialog_style::window(ctx, tokens, "Password needed", &mut open)
        .id(Id::NULL.with("fm-archive-password-dialog"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            crate::archive_password::prompt(ui, s, &ask.uri, &message, tokens);
            if crate::kit::cancel(ui, "Cancel", "Stop trying to open the archive (Esc)").clicked() {
                cancel = true;
            }
        });
    if !open || cancel || ctx.input(|i| i.key_pressed(Key::Escape)) {
        s.dispatch_or_notice("archive.password.cancel", &json!(null));
    }
}

/// A yes/no question a running job is parked on (e.g. an archive with a bomb-like
/// ratio). Escape or closing the window answers no, which cancels the job.
fn question_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    if s.fileops.pending_conflict().is_some() {
        return;
    }
    let Some(job) = s.fileops.pending_question() else {
        return;
    };
    let Some(question) = job.question.clone() else {
        return;
    };
    let id = job.id;
    let mut answer: Option<bool> = None;
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "Continue?", &mut open)
        .id(Id::NULL.with("fm-job-question"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            ui.label(RichText::new(&job.label).color(tokens.text).strong());
            ui.label(RichText::new(question).color(tokens.text));
            ui.horizontal(|ui| {
                if crate::kit::primary(
                    ui,
                    true,
                    crate::kit::Glyph::Check,
                    "Continue",
                    "Answer yes and let the job continue",
                )
                .clicked()
                {
                    answer = Some(true);
                }
                if crate::kit::cancel(ui, "Cancel", "Answer no and stop the job (Esc)").clicked() {
                    answer = Some(false);
                }
            });
        });
    if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
        answer = Some(false);
    }
    if let Some(go) = answer {
        s.dispatch_or_notice("job.answer", &json!({"job": id, "go": go}));
    }
}

fn conflict_dialog(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    let Some(job) = s.fileops.pending_conflict() else {
        return;
    };
    let Some(conflict) = job.conflict.clone() else {
        return;
    };
    let id = job.id;
    let mut choice: Option<&'static str> = None;
    let mut all = ctx.data_mut(|d| {
        d.get_temp::<bool>(Id::NULL.with("fm-conflict-all"))
            .unwrap_or(false)
    });
    let mut open = true;
    crate::dialog_style::window(ctx, tokens, "File exists", &mut open)
        .id(Id::NULL.with("fm-conflict-dialog"))
        .show(ctx, |ui| {
            crate::dialog_style::apply(ui, tokens);
            let name = conflict.existing.uri.file_name().unwrap_or("item");
            ui.label(
                RichText::new(format!("\"{name}\" already exists in the destination."))
                    .color(tokens.text),
            );
            for (label, side) in [
                ("Existing", &conflict.existing),
                ("Incoming", &conflict.incoming),
            ] {
                let size = side
                    .size
                    .map(crate::listing::human_size)
                    .unwrap_or_else(|| "unknown size".to_string());
                let when = side
                    .modified
                    .map(crate::listing::format_mtime)
                    .unwrap_or_default();
                crate::dialog_style::hint(ui, tokens, format!("{label}: {size}  {when}"));
            }
            ui.checkbox(&mut all, "Apply to all");
            ui.horizontal(|ui| {
                use crate::kit::Glyph;
                for (text, value, glyph, tip) in [
                    (
                        "Overwrite",
                        "overwrite",
                        Glyph::Restore,
                        "Replace the existing file with the incoming one",
                    ),
                    (
                        "Keep both",
                        "keep_both",
                        Glyph::Copy,
                        "Keep both files; the incoming one gets a new name",
                    ),
                    (
                        "Skip",
                        "skip",
                        Glyph::Forward,
                        "Leave the existing file and skip the incoming one",
                    ),
                    (
                        "Cancel",
                        "cancel",
                        Glyph::Cross,
                        "Stop the whole operation (Esc)",
                    ),
                ] {
                    if crate::kit::button(ui, glyph, text, tip).clicked() {
                        choice = Some(value);
                    }
                }
            });
        });
    if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
        choice = Some("cancel");
    }
    ctx.data_mut(|d| d.insert_temp(Id::NULL.with("fm-conflict-all"), all));
    if let Some(choice) = choice {
        s.dispatch_or_notice(
            "job.resolve_conflict",
            &json!({"job": id, "choice": choice, "apply_to_all": all}),
        );
    }
}
