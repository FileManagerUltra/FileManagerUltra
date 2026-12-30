//! Menu catalogue and keyboard shortcuts.
//!
//! Every id referenced here MUST exist in the engine registry — asserted by the tests
//! in this crate and by `cargo xtask brand-check`. The UI never calls operations
//! directly: it only dispatches command ids.

use eframe::egui;

use fm_engine::{Params, Session, ThemePreference};
use fm_layout::PaneKind;
use fm_ui::dialogs::{Dialogs, dialog_for};

pub const PREFERENCES: &str = "app.preferences";
pub const QUIT: &str = "app.quit";
pub const ABOUT: &str = "app.about";
pub const LICENSES: &str = "app.licenses";
pub const CHECK_UPDATES: &str = "app.updates.check";
pub const DIAGNOSTICS_FOLDER: &str = "app.diagnostics.folder";
pub const THEME_DARK: &str = "view.theme.dark";
pub const THEME_LIGHT: &str = "view.theme.light";
pub const THEME_SYSTEM: &str = "view.theme.system";
pub const THEME_TOGGLE: &str = "view.theme.toggle";
pub const WINDOW_FULLSCREEN: &str = "window.fullscreen";
pub const GIT_PANEL: &str = "git.panel.show";
pub const GIT_BRANCHES: &str = "git.branches";
pub const CONSOLE_TOGGLE: &str = "console.toggle";
pub const CONSOLE_CLEAR: &str = "console.clear";
pub const CONSOLE_COPY: &str = "console.copy";
pub const NETWORK_PROBE: &str = "network.probe";
pub const PANE_SPLIT_H: &str = "pane.split.horizontal";
pub const PANE_SWITCHER: &str = "pane.switcher";
pub const PANE_OPEN: &str = "pane.open";
pub const PANE_SPLIT_V: &str = "pane.split.vertical";
pub const PANE_CLOSE: &str = "pane.close";
pub const PANE_SWAP: &str = "pane.swap";
pub const PANE_EQUALIZE: &str = "pane.equalize";
pub const PANE_MAXIMIZE: &str = "pane.maximize";
pub const ZOOM_IN: &str = "view.zoom.in";
pub const ZOOM_OUT: &str = "view.zoom.out";
pub const ZOOM_RESET: &str = "view.zoom.reset";
pub const PANE_ROTATE: &str = "pane.rotate";
pub const PANE_RESIZE_LEFT: &str = "pane.resize.left";
pub const PANE_RESIZE_RIGHT: &str = "pane.resize.right";
pub const PANE_RESIZE_UP: &str = "pane.resize.up";
pub const PANE_RESIZE_DOWN: &str = "pane.resize.down";
pub const TERM_FIND: &str = "term.find.open";
pub const TERM_COPY: &str = "term.copy";
pub const TERM_PASTE: &str = "term.paste";
pub const TERM_CD_HERE: &str = "term.cd_here";
pub const TERM_CLEAR: &str = "term.clear_scrollback";
pub const VIEW_CONTENT: &str = "view.content.toggle";
pub const CONTENT_PRETTY: &str = "content.toggle_pretty";
pub const CONTENT_SOURCE: &str = "content.toggle_source";
pub const CONTENT_WRAP: &str = "content.toggle_wrap";
pub const CONTENT_SELECT_ALL: &str = "content.text.select_all";
pub const CONTENT_COPY_TEXT: &str = "content.text.copy";
pub const CONTENT_FIND: &str = "content.find.open";
pub const EDITOR_TOGGLE: &str = "editor.toggle";
pub const EDITOR_SAVE: &str = "editor.save";
pub const EDITOR_GOTO: &str = "editor.goto_prompt";
pub const EDITOR_FIND: &str = "editor.find";
pub const EDITOR_EXTERNAL: &str = "editor.open_external";
pub const EDITOR_BLUR: &str = "editor.window_blur";
pub const CONTENT_SCALE_IN: &str = "content.scale.in";
pub const CONTENT_SCALE_OUT: &str = "content.scale.out";
pub const CONTENT_SCALE_RESET: &str = "content.scale.reset";
pub const PDF_FIRST: &str = "content.pdf.first";
pub const PDF_PREV: &str = "content.pdf.prev";
pub const PDF_NEXT: &str = "content.pdf.next";
pub const PDF_LAST: &str = "content.pdf.last";
pub const PDF_FIT: &str = "content.pdf.fit";
pub const PDF_COLORS: &str = "content.pdf.colors";
pub const PDF_OUTLINE: &str = "content.pdf.outline.toggle";
pub const PDF_SIGNATURES: &str = "content.pdf.signatures.toggle";
pub const PDF_FILL: &str = "pdf.form.edit";
pub const PDF_SAVE: &str = "pdf.save";
pub const PDF_DISCARD: &str = "pdf.discard";
pub const DIFF_NEXT: &str = "content.diff.next";
pub const DIFF_PREV: &str = "content.diff.prev";
pub const LOG_FOLLOW: &str = "content.log.follow";
pub const LOG_COLUMNS: &str = "content.log.columns";
pub const LOG_MARK: &str = "content.log.mark";
pub const THUMBS_TOGGLE: &str = "content.thumbs.toggle";
pub const THUMBS_SIZE: &str = "content.thumbs.size";
pub const THUMBS_RECURSIVE: &str = "content.thumbs.recursive";
pub const THUMBS_GROUP: &str = "content.thumbs.group";
pub const THUMBS_CLEAR: &str = "content.thumbs.clear_cache";
pub const DIAGRAMS_CLEAR: &str = "content.md_diagrams.clear_cache";
pub const VIDEO_PLAY: &str = "content.video.play";
pub const VIDEO_MUTE: &str = "content.video.mute";
pub const AUDIO_PLAY: &str = "content.audio.play";
pub const AUDIO_MUTE: &str = "content.audio.mute";
pub const LOG_EARLIER: &str = "content.log.earlier";
pub const TERM_RESTART: &str = "term.restart";
pub const PANE_FOCUS_NEXT: &str = "pane.focus.next";
pub const NAV_UP: &str = "nav.up";
pub const NAV_BACK: &str = "nav.back";
pub const NAV_FORWARD: &str = "nav.forward";
pub const NAV_REFRESH: &str = "nav.refresh";
pub const PANE_REVEAL: &str = "pane.reveal";
pub const NAV_GOTO: &str = "nav.goto";
pub const SORT_NAME: &str = "view.sort.name";
pub const SORT_SIZE: &str = "view.sort.size";
pub const SORT_MTIME: &str = "view.sort.mtime";
pub const SORT_TYPE: &str = "view.sort.type";
pub const VIEW_HIDDEN: &str = "view.hidden.toggle";
pub const VIEW_LINKS: &str = "view.links.toggle";
pub const SORT_DIRS_FIRST: &str = "view.sort.dirs_first";
pub const VIEW_MODE_LIST: &str = "view.mode.list";
pub const VIEW_MODE_REGULAR: &str = "view.mode.regular";
pub const VIEW_MODE_DETAILS: &str = "view.mode.details";
pub const VIEW_MODE_THUMBNAILS: &str = "view.mode.thumbnails";
pub const VIEW_MODE_CYCLE: &str = "view.mode.cycle";
pub const PANE_SIDEBAR: &str = "pane.sidebar";
pub const VIEW_COLUMNS_CHOOSE: &str = "view.details.choose";
pub const FILE_COPY: &str = "file.copy";
pub const FILE_MOVE: &str = "file.move";
pub const FILE_MKDIR: &str = "file.mkdir";
pub const FILE_NEWFILE: &str = "file.newfile";
pub const FILE_RENAME: &str = "file.rename";
pub const REMOTE_CONNECT: &str = "remote.connect.dialog";
pub const NETWORK_CONNECT: &str = "network.connect.dialog";
pub const NETWORK_OPEN: &str = "network.open";
pub const REMOTE_RECONNECT: &str = "remote.reconnect";
pub const REMOTE_DISCONNECT: &str = "remote.disconnect";
pub const FILE_DELETE: &str = "file.delete";
pub const FILE_DELETE_PERMANENT: &str = "file.delete_permanent";
pub const TRASH_OPEN: &str = "trash.open";
pub const ARCHIVE_DISCARD: &str = "archive.discard";
pub const ARCHIVE_PASSWORD_SET: &str = "archive.password.set";
pub const EDIT_UNDO: &str = "edit.undo";
pub const FILE_CLIP_COPY: &str = "file.clip_copy";
pub const FILE_CLIP_CUT: &str = "file.clip_cut";
pub const FILE_CLIP_PASTE: &str = "file.clip_paste";
pub const WS_NEW: &str = "workspace.new";
pub const WS_CLOSE: &str = "workspace.close";
pub const WS_REOPEN: &str = "workspace.reopen";
pub const WS_SAVE: &str = "workspace.save";
pub const WS_RENAME: &str = "workspace.rename";
pub const WS_DUPLICATE: &str = "workspace.duplicate";
pub const WS_PIN: &str = "workspace.pin";
pub const WS_CLOSE_OTHERS: &str = "workspace.close_others";
pub const DOCK_GIT: &str = "dock.git";
pub const DOCK_TERMINAL: &str = "dock.terminal";
pub const DOCK_JOBS: &str = "dock.jobs";
pub const DOCK_COLLAPSE: &str = "dock.collapse";
pub const DOCK_PIN: &str = "dock.pin";
pub const SELECT_ALL: &str = "edit.select_all";
pub const SELECT_NONE: &str = "edit.select_none";
pub const SELECT_INVERT: &str = "edit.invert_selection";
pub const SELECT_PATTERN: &str = "edit.select_pattern";
pub const VIEW_FILTER: &str = "view.filter";
pub const VIEW_FILTER_CLEAR: &str = "view.filter.clear";
pub const COPY_PATH: &str = "file.copy_path";
pub const IMAGE_COPY: &str = "image.copy";
pub const COPY_NAME: &str = "file.copy_name";
pub const FILE_DUPLICATE: &str = "file.duplicate";
pub const OPEN_WITH: &str = "file.open_with.dialog";
pub const COMPARE_WITH: &str = "file.compare_with";
pub const PROPERTIES: &str = "file.properties";
pub const FIND_FILES: &str = "search.open";
pub const FIND_EVERYWHERE: &str = "search.open_everywhere";
pub const SYNC_OPEN: &str = "sync.open";
pub const BOOKMARK_ADD: &str = "bookmark.add";

/// Every command id referenced by the menus or the shortcut table.
/// Used by the tests; brand-check separately scans command literals in this file.
#[cfg(test)]
pub fn all_ids() -> &'static [&'static str] {
    &[
        EDITOR_TOGGLE,
        EDITOR_SAVE,
        EDITOR_GOTO,
        EDITOR_FIND,
        EDITOR_EXTERNAL,
        EDITOR_BLUR,
        QUIT,
        ABOUT,
        LICENSES,
        CHECK_UPDATES,
        DIAGNOSTICS_FOLDER,
        PREFERENCES,
        THEME_DARK,
        THEME_LIGHT,
        THEME_SYSTEM,
        THEME_TOGGLE,
        WINDOW_FULLSCREEN,
        GIT_PANEL,
        GIT_BRANCHES,
        CONSOLE_TOGGLE,
        CONSOLE_CLEAR,
        CONSOLE_COPY,
        NETWORK_PROBE,
        PANE_SPLIT_H,
        PANE_SPLIT_V,
        PANE_CLOSE,
        PANE_SWAP,
        PANE_EQUALIZE,
        PANE_MAXIMIZE,
        ZOOM_IN,
        ZOOM_OUT,
        ZOOM_RESET,
        PANE_ROTATE,
        PANE_RESIZE_LEFT,
        PANE_RESIZE_RIGHT,
        PANE_RESIZE_UP,
        PANE_RESIZE_DOWN,
        PANE_FOCUS_NEXT,
        TERM_COPY,
        TERM_PASTE,
        TERM_CD_HERE,
        TERM_CLEAR,
        TERM_RESTART,
        VIEW_CONTENT,
        CONTENT_PRETTY,
        CONTENT_SOURCE,
        CONTENT_WRAP,
        CONTENT_SELECT_ALL,
        CONTENT_COPY_TEXT,
        CONTENT_SCALE_IN,
        CONTENT_SCALE_OUT,
        CONTENT_SCALE_RESET,
        PDF_FIRST,
        PDF_PREV,
        PDF_NEXT,
        PDF_LAST,
        PDF_FIT,
        PDF_COLORS,
        PDF_OUTLINE,
        PDF_SIGNATURES,
        PDF_FILL,
        PDF_SAVE,
        PDF_DISCARD,
        LOG_FOLLOW,
        LOG_COLUMNS,
        LOG_MARK,
        LOG_EARLIER,
        THUMBS_TOGGLE,
        THUMBS_SIZE,
        THUMBS_RECURSIVE,
        THUMBS_GROUP,
        THUMBS_CLEAR,
        DIAGRAMS_CLEAR,
        VIDEO_PLAY,
        VIDEO_MUTE,
        AUDIO_PLAY,
        AUDIO_MUTE,
        "media.play",
        "media.enqueue",
        "media.play_next",
        "media.play_folder",
        "media.toggle",
        "media.stop",
        "media.next",
        "media.prev",
        "media.step",
        "media.speed",
        "media.eq",
        "media.loop",
        "media.sleep",
        "media.fullscreen",
        "media.mute",
        "media.shuffle",
        "media.clear",
        "media.playlist.load",
        "media.playlist.save",
        NAV_UP,
        NAV_BACK,
        NAV_FORWARD,
        NAV_REFRESH,
        PANE_REVEAL,
        NAV_GOTO,
        SORT_NAME,
        SORT_SIZE,
        SORT_MTIME,
        SORT_TYPE,
        SORT_DIRS_FIRST,
        VIEW_HIDDEN,
        VIEW_LINKS,
        PANE_SIDEBAR,
        FILE_COPY,
        FILE_MOVE,
        FILE_MKDIR,
        FILE_NEWFILE,
        FILE_RENAME,
        REMOTE_CONNECT,
        NETWORK_CONNECT,
        NETWORK_OPEN,
        REMOTE_RECONNECT,
        REMOTE_DISCONNECT,
        FILE_DELETE,
        FILE_DELETE_PERMANENT,
        TRASH_OPEN,
        EDIT_UNDO,
        FILE_CLIP_COPY,
        FILE_CLIP_CUT,
        FILE_CLIP_PASTE,
        WS_NEW,
        WS_CLOSE,
        WS_REOPEN,
        WS_SAVE,
        WS_RENAME,
        WS_DUPLICATE,
        WS_PIN,
        WS_CLOSE_OTHERS,
        DOCK_GIT,
        DOCK_TERMINAL,
        DOCK_JOBS,
        DOCK_COLLAPSE,
        DOCK_PIN,
        SELECT_ALL,
        SELECT_NONE,
        SELECT_INVERT,
        SELECT_PATTERN,
        VIEW_FILTER,
        VIEW_FILTER_CLEAR,
        COPY_PATH,
        COPY_NAME,
        IMAGE_COPY,
        FILE_DUPLICATE,
        OPEN_WITH,
        COMPARE_WITH,
        PROPERTIES,
        FIND_FILES,
        FIND_EVERYWHERE,
        SYNC_OPEN,
        BOOKMARK_ADD,
    ]
}

/// Keyboard shortcuts, id → egui binding. Display strings live on the CommandSpecs
/// (`"Ctrl+Q"`, `"Alt+Left"`…); the test in this module checks they agree.
pub fn shortcuts() -> Vec<(&'static str, egui::KeyboardShortcut)> {
    use egui::{Key, Modifiers};
    vec![
        (
            EDITOR_TOGGLE,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F4),
        ),
        (
            EDITOR_SAVE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::S),
        ),
        (
            EDITOR_GOTO,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::G),
        ),
        (
            PREFERENCES,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Comma),
        ),
        (
            WS_NEW,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::T),
        ),
        (
            WS_CLOSE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::W),
        ),
        (
            WS_REOPEN,
            egui::KeyboardShortcut::new(Modifiers::COMMAND.plus(Modifiers::ALT), Key::W),
        ),
        (
            QUIT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Q),
        ),
        (
            THEME_TOGGLE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::T),
        ),
        (
            WINDOW_FULLSCREEN,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F11),
        ),
        (
            VIEW_MODE_LIST,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::F1),
        ),
        (
            VIEW_MODE_REGULAR,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::F2),
        ),
        (
            VIEW_MODE_DETAILS,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::F3),
        ),
        (
            PANE_SWAP,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::Tab),
        ),
        (
            PANE_EQUALIZE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::B),
        ),
        (
            VIEW_CONTENT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::P),
        ),
        (
            FIND_EVERYWHERE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::F),
        ),
        (
            LOG_MARK,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::M),
        ),
        (
            PANE_MAXIMIZE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::X),
        ),
        (
            PANE_CLOSE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::W),
        ),
        (
            ZOOM_IN,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Plus),
        ),
        (
            ZOOM_IN,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Equals),
        ),
        (
            ZOOM_OUT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Minus),
        ),
        (
            ZOOM_RESET,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Num0),
        ),
        (
            PANE_ROTATE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::R),
        ),
        (
            PANE_RESIZE_LEFT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::ArrowLeft),
        ),
        (
            PANE_RESIZE_RIGHT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::ArrowRight),
        ),
        (
            PANE_RESIZE_UP,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::ArrowUp),
        ),
        (
            PANE_RESIZE_DOWN,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::ArrowDown),
        ),
        (
            PANE_SPLIT_H,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::E),
        ),
        (
            PANE_SPLIT_V,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::O),
        ),
        (
            TERM_COPY,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::C),
        ),
        (
            TERM_PASTE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::V),
        ),
        (
            NAV_UP,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::Backspace),
        ),
        (
            NAV_BACK,
            egui::KeyboardShortcut::new(Modifiers::ALT, Key::ArrowLeft),
        ),
        (
            NAV_FORWARD,
            egui::KeyboardShortcut::new(Modifiers::ALT, Key::ArrowRight),
        ),
        (
            PANE_SIDEBAR,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F9),
        ),
        (
            PANE_REVEAL,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::L),
        ),
        (
            NAV_REFRESH,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::R),
        ),
        (
            NAV_GOTO,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::L),
        ),
        (
            GIT_PANEL,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::G),
        ),
        (
            CONSOLE_TOGGLE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::J),
        ),
        (
            VIEW_HIDDEN,
            // Cmd+H hides the application on macOS; Finder's chord is Cmd+Shift+.
            if cfg!(target_os = "macos") {
                egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::Period)
            } else {
                egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::H)
            },
        ),
        // macOS keyboards have no Delete key: Cmd+Backspace is the trash chord.
        (
            FILE_DELETE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Backspace),
        ),
        (
            FILE_COPY,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F5),
        ),
        (
            FILE_MOVE,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F6),
        ),
        (
            FILE_MKDIR,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F7),
        ),
        (
            FILE_NEWFILE,
            egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::F7),
        ),
        (
            FILE_RENAME,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F2),
        ),
        (
            FILE_DELETE,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::F8),
        ),
        (
            FILE_DELETE,
            egui::KeyboardShortcut::new(Modifiers::NONE, Key::Delete),
        ),
        (
            FILE_DELETE_PERMANENT,
            egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::Delete),
        ),
        (
            EDIT_UNDO,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Z),
        ),
        // Ctrl+A stays with the listing (and text fields), which select all themselves.
        (
            SELECT_NONE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::A),
        ),
        (
            SELECT_INVERT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::I),
        ),
        (
            SELECT_PATTERN,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S),
        ),
        (
            BOOKMARK_ADD,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::D),
        ),
        (
            FILE_DUPLICATE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::D),
        ),
        (
            PROPERTIES,
            egui::KeyboardShortcut::new(Modifiers::ALT, Key::Enter),
        ),
        (
            FIND_FILES,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::F),
        ),
        // Real windows deliver these as clipboard events instead; see `clipboard_event_ids`.
        (
            FILE_CLIP_COPY,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::C),
        ),
        (
            FILE_CLIP_CUT,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::X),
        ),
        (
            FILE_CLIP_PASTE,
            egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::V),
        ),
    ]
}

/// Ctrl/Cmd + a digit key, by the key rather than the character it types: Shift+1 types `!`,
/// which egui reports as its own key, so Ctrl+Shift+1 did not match Ctrl+1 while Ctrl+Shift+2
/// (no egui key for `@`) did; layouts that need Shift for digits (AZERTY) work the same way.
/// Ctrl+Shift+0 is left alone: it is Zoom Reset. Returns (0-based tab, digit key) per press.
fn take_digit_chords(ctx: &egui::Context) -> Vec<(usize, egui::Key)> {
    use egui::Key::*;
    const DIGITS: [egui::Key; 10] = [Num1, Num2, Num3, Num4, Num5, Num6, Num7, Num8, Num9, Num0];
    ctx.input_mut(|input| {
        let mut found = Vec::new();
        input.events.retain(|event| {
            let egui::Event::Key {
                key,
                physical_key,
                pressed: true,
                modifiers,
                ..
            } = event
            else {
                return true;
            };
            let digit = physical_key.unwrap_or(*key);
            let Some(ix) = DIGITS.iter().position(|d| *d == digit) else {
                return true;
            };
            if !modifiers.command || modifiers.alt || (modifiers.shift && digit == Num0) {
                return true;
            }
            found.push((ix, digit));
            false
        });
        found
    })
}

/// Ctrl/Cmd+C, X and V reach egui as clipboard events, never as key presses. Take them out of
/// the frame's input and map them to the file-clipboard commands (paste carries the OS text).
/// With `text_selected`, Copy and Cut stay for egui to copy the selected text.
fn clipboard_events(
    ctx: &egui::Context,
    text_selected: bool,
    files: bool,
) -> Vec<(&'static str, Option<String>)> {
    ctx.input_mut(|input| {
        let mut found = Vec::new();
        input.events.retain(|event| match event {
            egui::Event::Copy | egui::Event::Cut if text_selected => true,
            egui::Event::Copy => {
                found.push((FILE_CLIP_COPY, None));
                false
            }
            _ if !files => true,
            egui::Event::Cut => {
                found.push((FILE_CLIP_CUT, None));
                false
            }
            egui::Event::Paste(text) => {
                found.push((FILE_CLIP_PASTE, Some(text.clone())));
                false
            }
            _ => true,
        });
        found
    })
}

/// Run a command; ids that need input first open their dialog instead. A failure becomes the
/// visible notice and never crashes the frame.
pub(crate) fn dispatch(session: &mut Session, dialogs: &mut Dialogs, id: &str) {
    if let Some(dialog) = dialog_for(id, session) {
        dialogs.request(dialog);
        return;
    }
    if let Err(err) = session.dispatch(id, &Params::Null) {
        session.notice = Some(err.to_string());
    }
}

pub(crate) fn dispatch_folder(
    session: &mut Session,
    dialogs: &mut Dialogs,
    action: fm_ui::context_menu::FolderAction,
) {
    use fm_ui::dialogs::Dialog;
    let folder = action.folder;
    let dialog = match action.id {
        // Closing an archive with staged changes asks what to do with them first.
        "archive.unmount" => fm_ui::dialogs::close_archive_dialog(session, &folder),
        FILE_MKDIR => Some(Dialog::Mkdir {
            dir: folder.clone(),
            name: String::new(),
        }),
        FILE_NEWFILE => Some(Dialog::NewFile {
            dir: folder.clone(),
            name: String::new(),
        }),
        _ => None,
    };
    if let Some(dialog) = dialog {
        dialogs.request(dialog);
        return;
    }
    let folder = folder.to_string();
    let params = match action.id {
        "file.clip_paste" => serde_json::json!({ "dest": folder }),
        "nav.refresh"
        | "bookmark.add"
        | "file.reveal"
        | "content.open"
        | "image.copy"
        | "media.play_folder"
        | "archive.enter"
        | "archive.open_app"
        | "archive.extract"
        | "archive.extract_to"
        | "archive.join"
        | "archive.unmount"
        | "archive.save"
        | "archive.save_as"
        | "archive.changes"
        | "archive.backup.restore"
        | "archive.backup.discard"
        | "archive.password.remove"
        | "archive.password.forget" => {
            serde_json::json!({ "uri": folder })
        }
        _ => serde_json::json!({ "sources": [folder] }),
    };
    if let Err(err) = session.dispatch(action.id, &params) {
        session.notice = Some(err.to_string());
    }
}

/// Switch / open-saved / delete-saved submenus; the lists are data, so they are not constants.
/// Panes ▸ New Pane ▸ <kind>: `pane.open` beside the focused pane.
fn new_pane_menu(ui: &mut egui::Ui, session: &mut Session) {
    let mut run: Option<PaneKind> = None;
    submenu(
        ui,
        "New Pane",
        "Open a new pane of a chosen type beside the focused pane",
        |ui| {
            for kind in PaneKind::ALL {
                if ui
                    .button(kind.label())
                    .on_hover_text(format!("Open a new {} pane", kind.label()))
                    .clicked()
                {
                    run = Some(kind);
                    ui.close();
                }
            }
        },
    );
    if let Some(kind) = run {
        session.dispatch_or_notice(PANE_OPEN, &serde_json::json!({ "kind": kind.as_str() }));
    }
}

fn workspace_lists(ui: &mut egui::Ui, session: &mut Session) {
    let mut run: Option<(&'static str, serde_json::Value)> = None;
    let tabs: Vec<String> = session
        .workspaces
        .tabs
        .iter()
        .map(|t| t.name.clone())
        .collect();
    let saved: Vec<String> = session
        .workspaces
        .saved
        .iter()
        .map(|w| w.name.clone())
        .collect();
    ui.separator();
    ui.add_enabled_ui(tabs.len() > 1, |ui| {
        submenu(
            ui,
            "Switch to",
            "Switch to another open workspace tab",
            |ui| {
                for (ix, name) in tabs.iter().enumerate() {
                    let active = ix == session.workspaces.active;
                    if ui
                        .selectable_label(active, name)
                        .on_hover_text(format!("Switch to the workspace \"{name}\""))
                        .clicked()
                    {
                        run = Some(("workspace.switch", serde_json::json!({ "n": ix + 1 })));
                        ui.close();
                    }
                }
            },
        );
    });
    ui.add_enabled_ui(!saved.is_empty(), |ui| {
        submenu(
            ui,
            "Open saved",
            "Open a saved workspace in a new tab",
            |ui| {
                for name in &saved {
                    if ui
                        .button(name)
                        .on_hover_text(format!("Open the saved workspace \"{name}\""))
                        .clicked()
                    {
                        run = Some(("workspace.open", serde_json::json!({ "name": name })));
                        ui.close();
                    }
                }
            },
        );
        submenu(ui, "Delete saved", "Delete a saved workspace", |ui| {
            for name in &saved {
                if ui
                    .button(name)
                    .on_hover_text(format!("Delete the saved workspace \"{name}\""))
                    .clicked()
                {
                    run = Some(("workspace.delete", serde_json::json!({ "name": name })));
                    ui.close();
                }
            }
        });
    });
    if let Some((id, params)) = run {
        session.dispatch_or_notice(id, &params);
    }
}

/// A menu button with a tooltip; the tooltip also shows while the entry is disabled.
fn submenu(ui: &mut egui::Ui, title: &str, tip: &str, add: impl FnOnce(&mut egui::Ui)) {
    ui.menu_button(title, add)
        .response
        .on_hover_text(tip)
        .on_disabled_hover_text(tip);
}

fn item(ui: &mut egui::Ui, session: &mut Session, dialogs: &mut Dialogs, id: &str) {
    let Some(spec) = session.registry.get(id) else {
        return;
    };
    let mut label = spec.label.to_string();
    // Remote locations have no trash: the same command deletes permanently there.
    let scheme = session
        .layout
        .state(session.layout.focused())
        .map(|p| p.location.scheme());
    if id == FILE_DELETE {
        match scheme {
            // Inside an archive a delete is staged until the archive is saved.
            Some(fm_vfs::Scheme::Archive) => label = "Remove from Archive".to_string(),
            Some(sch) if sch != fm_vfs::Scheme::File => {
                label = "Delete Permanently".to_string();
            }
            _ => {}
        }
    }
    if id == ARCHIVE_PASSWORD_SET
        && session
            .layout
            .state(session.layout.focused())
            .and_then(|p| session.archives.opened_fs(&p.location))
            .is_some_and(|fs| {
                let info = fs.info();
                info.encrypted || info.names_encrypted
            })
    {
        label = "Change Password…".to_string();
    }
    let enabled = (spec.enabled)(session);
    let mut button = egui::Button::new(label);
    if let Some(shortcut) = spec.shortcut {
        // Right-aligned, weak-styled after the label (egui menu convention).
        button = button.shortcut_text(shortcut);
    }
    let tip = match spec.shortcut {
        Some(shortcut) => format!("{} ({shortcut})", spec.label.trim_end_matches('…')),
        None => spec.label.trim_end_matches('…').to_string(),
    };
    let mut resp = ui
        .add_enabled(enabled, button)
        .on_hover_text(&tip)
        .on_disabled_hover_text(&tip);
    if !enabled && let Some(why) = fm_ui::context_menu::read_only_hint(session, id) {
        resp = resp.on_disabled_hover_text(why);
    }
    if resp.clicked() {
        if id == TERM_PASTE {
            fm_ui::terminal::request_paste(ui.ctx());
        } else if id == ARCHIVE_PASSWORD_SET {
            // The new password is typed twice in a dialog.
            fm_ui::archive_lock::ask(ui.ctx(), session);
        } else if id == ARCHIVE_DISCARD {
            // The unsaved bar asks first.
            fm_ui::archive_bar::ask_discard(ui.ctx(), session.layout.focused());
        } else {
            dispatch(session, dialogs, id);
        }
        ui.close();
    }
}

/// A menu entry rendered as a checkbox; clicking dispatches the toggle command.
fn check_item(ui: &mut egui::Ui, session: &mut Session, dialogs: &mut Dialogs, id: &str, on: bool) {
    let Some(spec) = session.registry.get(id) else {
        return;
    };
    let label = spec.label.to_string();
    let shortcut = spec.shortcut;
    let mut checked = on;
    let mut text = egui::RichText::new(label);
    if let Some(sc) = shortcut {
        text = egui::RichText::new(format!("{}    {sc}", text.text()));
    }
    let tip = spec.label;
    if ui
        .checkbox(&mut checked, text)
        .on_hover_text(match shortcut {
            Some(sc) => format!("Toggle: {tip} ({sc})"),
            None => format!("Toggle: {tip}"),
        })
        .clicked()
    {
        dispatch(session, dialogs, id);
        ui.close();
    }
}

fn theme_radio(
    ui: &mut egui::Ui,
    session: &mut Session,
    dialogs: &mut Dialogs,
    id: &str,
    expected: ThemePreference,
) {
    let selected = session.prefs.theme == expected;
    let label = match expected {
        ThemePreference::System => "System",
        ThemePreference::Dark => "Dark",
        ThemePreference::Light => "Light",
    };
    if ui
        .selectable_label(selected, label)
        .on_hover_text(format!("Use the {} theme", label.to_lowercase()))
        .clicked()
    {
        dispatch(session, dialogs, id);
    }
}

/// View → View mode: List, Regular, Details and Thumbnails as a radio group for the focused Files pane,
/// then Next view mode. Disabled when the focused pane is not a Files pane.
fn view_mode_menu(ui: &mut egui::Ui, session: &mut Session, dialogs: &mut Dialogs) {
    let files = session.focused_is_files();
    let current = fm_engine::view_mode_cmds::view_of(session, session.layout.focused());
    ui.add_enabled_ui(files, |ui| {
        submenu(
            ui,
            "View mode",
            "Lay out the focused Files pane as a list of names, regular rows, detailed columns or pictures",
            |ui| {
                for (id, view) in [
                    (VIEW_MODE_LIST, fm_layout::ListingView::List),
                    (VIEW_MODE_REGULAR, fm_layout::ListingView::Regular),
                    (VIEW_MODE_DETAILS, fm_layout::ListingView::Details),
                    (VIEW_MODE_THUMBNAILS, fm_layout::ListingView::Thumbnails),
                ] {
                    let shortcut = session.registry.get(id).and_then(|spec| spec.shortcut);
                    let mut button = egui::Button::selectable(current == view, view.label());
                    if let Some(sc) = shortcut {
                        button = button.shortcut_text(sc);
                    }
                    if ui
                        .add(button)
                        .on_hover_text(format!("Show the focused pane as {}", view.label()))
                        .clicked()
                    {
                        dispatch(session, dialogs, id);
                        ui.close();
                    }
                }
                ui.separator();
                item(ui, session, dialogs, VIEW_MODE_CYCLE);
                item(ui, session, dialogs, VIEW_COLUMNS_CHOOSE);
                ui.separator();
                item(ui, session, dialogs, THUMBS_TOGGLE);
                item(ui, session, dialogs, THUMBS_SIZE);
                item(ui, session, dialogs, THUMBS_RECURSIVE);
                item(ui, session, dialogs, THUMBS_GROUP);
            },
        );
        submenu(
            ui,
            "Density",
            "Row height of the focused Files pane",
            |ui| {
                let pane = session.layout.focused();
                fm_ui::row_density::menu(ui, session, pane);
            },
        );
    });
}

/// Go → Places: the standard folders and bookmarks, opened in the focused pane.
fn places_menu(ui: &mut egui::Ui, session: &mut Session) {
    let places = session.places();
    submenu(
        ui,
        "Places",
        "Open a standard folder or bookmark in the focused pane",
        |ui| {
            let mut bookmarks = false;
            for place in places {
                if place.bookmark && !bookmarks {
                    bookmarks = true;
                    ui.separator();
                }
                if ui
                    .button(&place.name)
                    .on_hover_text(fm_engine::item_cmds::display_path(&place.uri))
                    .clicked()
                {
                    session.dispatch_or_notice(
                        "place.open",
                        &serde_json::json!({ "uri": place.uri.to_string() }),
                    );
                    ui.close();
                }
            }
        },
    );
}

fn devices_menu(ui: &mut egui::Ui, session: &mut Session) {
    let devices = session.volumes.entries().to_vec();
    if devices.is_empty() {
        return;
    }
    submenu(
        ui,
        "Devices",
        "Browse or safely remove drives and mounted volumes",
        |ui| {
            for device in &devices {
                let name = fm_engine::devices::display_label(&device.name);
                submenu(ui, &name, "Open or safely remove this volume", |ui| {
                    ui.label(fm_engine::devices::display_label(
                        &fm_engine::item_cmds::display_path(&device.mount),
                    ));
                    if ui
                        .button("Open")
                        .on_hover_text("Browse this volume in the focused pane")
                        .clicked()
                    {
                        session.dispatch_or_notice(
                            "nav.open",
                            &serde_json::json!({"uri": device.mount.to_string()}),
                        );
                        ui.close();
                    }
                    if fm_ui::places::device_removal(ui, session, device) {
                        ui.close();
                    }
                    if fm_ui::places::phone_fast_path(ui, session, device) {
                        ui.close();
                    }
                });
            }
            ui.separator();
            if ui
                .add_enabled(
                    !session.volumes.scanning() && !session.volumes.removing(),
                    egui::Button::new("Refresh Devices"),
                )
                .on_hover_text("Scan again for drives and mounted volumes")
                .on_disabled_hover_text("Wait for the current scan or removal to finish")
                .clicked()
            {
                session.dispatch_or_notice("devices.refresh", &serde_json::Value::Null);
                ui.close();
            }
        },
    );
}

/// The top menu bar (File / Panes / View / Help).
pub fn menu_bar(ui: &mut egui::Ui, session: &mut Session, dialogs: &mut Dialogs) {
    egui::menu::MenuBar::new().ui(ui, |ui| {
        submenu(
            ui,
            "File",
            "Copy, move, rename, delete, connect and other file actions",
            |ui| {
                item(ui, session, dialogs, FILE_COPY);
                item(ui, session, dialogs, FILE_MOVE);
                item(ui, session, dialogs, FILE_MKDIR);
                item(ui, session, dialogs, FILE_NEWFILE);
                item(ui, session, dialogs, FILE_RENAME);
                item(ui, session, dialogs, FILE_DUPLICATE);
                ui.separator();
                item(ui, session, dialogs, EDITOR_TOGGLE);
                item(ui, session, dialogs, EDITOR_SAVE);
                item(ui, session, dialogs, EDITOR_EXTERNAL);
                item(ui, session, dialogs, OPEN_WITH);
                item(ui, session, dialogs, COMPARE_WITH);
                item(ui, session, dialogs, PROPERTIES);
                item(ui, session, dialogs, FIND_FILES);
                item(ui, session, dialogs, FIND_EVERYWHERE);
                item(ui, session, dialogs, SYNC_OPEN);
                // The same list as the archive file's context menu (archive_edit_cmds::FLYOUT).
                submenu(ui, "Archive", "Edit and protect the opened archive", |ui| {
                    for entry in fm_engine::archive_edit_cmds::FLYOUT {
                        match entry {
                            Some(id) => item(ui, session, dialogs, id),
                            None => {
                                ui.separator();
                            }
                        }
                    }
                });
                ui.separator();
                item(ui, session, dialogs, REMOTE_CONNECT);
                item(ui, session, dialogs, NETWORK_CONNECT);
                item(ui, session, dialogs, NETWORK_OPEN);
                item(ui, session, dialogs, REMOTE_RECONNECT);
                item(ui, session, dialogs, REMOTE_DISCONNECT);
                ui.separator();
                item(ui, session, dialogs, FILE_DELETE);
                item(ui, session, dialogs, FILE_DELETE_PERMANENT);
                item(ui, session, dialogs, TRASH_OPEN);
                ui.separator();
                item(ui, session, dialogs, PREFERENCES);
                ui.separator();
                item(ui, session, dialogs, QUIT);
            },
        );
        submenu(
            ui,
            "Edit",
            "Undo, clipboard, copy path and selection",
            |ui| {
                item(ui, session, dialogs, EDIT_UNDO);
                ui.separator();
                item(ui, session, dialogs, FILE_CLIP_CUT);
                item(ui, session, dialogs, FILE_CLIP_COPY);
                item(ui, session, dialogs, FILE_CLIP_PASTE);
                ui.separator();
                item(ui, session, dialogs, COPY_PATH);
                item(ui, session, dialogs, COPY_NAME);
                item(ui, session, dialogs, IMAGE_COPY);
                ui.separator();
                item(ui, session, dialogs, SELECT_ALL);
                item(ui, session, dialogs, SELECT_NONE);
                item(ui, session, dialogs, SELECT_INVERT);
                item(ui, session, dialogs, SELECT_PATTERN);
            },
        );
        submenu(
            ui,
            "Go",
            "Navigate: go to a path, back, forward, places and devices",
            |ui| {
                item(ui, session, dialogs, NAV_GOTO);
                ui.separator();
                item(ui, session, dialogs, NAV_UP);
                item(ui, session, dialogs, NAV_BACK);
                item(ui, session, dialogs, NAV_FORWARD);
                item(ui, session, dialogs, NAV_REFRESH);
                item(ui, session, dialogs, PANE_REVEAL);
                ui.separator();
                item(ui, session, dialogs, BOOKMARK_ADD);
                places_menu(ui, session);
                devices_menu(ui, session);
            },
        );
        submenu(
            ui,
            "Workspace",
            "Manage workspace tabs and saved workspaces",
            |ui| {
                item(ui, session, dialogs, WS_NEW);
                item(ui, session, dialogs, WS_RENAME);
                item(ui, session, dialogs, WS_DUPLICATE);
                item(ui, session, dialogs, WS_PIN);
                item(ui, session, dialogs, WS_SAVE);
                item(ui, session, dialogs, WS_CLOSE);
                item(ui, session, dialogs, WS_CLOSE_OTHERS);
                item(ui, session, dialogs, WS_REOPEN);
                workspace_lists(ui, session);
            },
        );
        submenu(
            ui,
            "Panes",
            "Split, swap, resize, zoom and close panes",
            |ui| {
                item(ui, session, dialogs, PANE_SPLIT_H);
                item(ui, session, dialogs, PANE_SPLIT_V);
                new_pane_menu(ui, session);
                item(ui, session, dialogs, PANE_SWITCHER);
                ui.separator();
                item(ui, session, dialogs, PANE_SWAP);
                item(ui, session, dialogs, PANE_FOCUS_NEXT);
                ui.separator();
                item(ui, session, dialogs, PANE_MAXIMIZE);
                item(ui, session, dialogs, PANE_EQUALIZE);
                item(ui, session, dialogs, PANE_ROTATE);
                submenu(ui, "Resize", "Move the focused pane's edges", |ui| {
                    item(ui, session, dialogs, PANE_RESIZE_LEFT);
                    item(ui, session, dialogs, PANE_RESIZE_RIGHT);
                    item(ui, session, dialogs, PANE_RESIZE_UP);
                    item(ui, session, dialogs, PANE_RESIZE_DOWN);
                });
                ui.separator();
                item(ui, session, dialogs, PANE_CLOSE);
            },
        );
        submenu(
            ui,
            "Terminal",
            "Copy, paste and control the embedded terminal",
            |ui| {
                item(ui, session, dialogs, TERM_COPY);
                item(ui, session, dialogs, TERM_PASTE);
                ui.separator();
                item(ui, session, dialogs, TERM_FIND);
                ui.separator();
                item(ui, session, dialogs, TERM_CD_HERE);
                item(ui, session, dialogs, TERM_CLEAR);
                item(ui, session, dialogs, TERM_RESTART);
            },
        );
        submenu(
            ui,
            "View",
            "Hidden files, filter, zoom, content, theme and sorting",
            |ui| {
                // Unlike Ctrl+H and the status bar (this session only), the menu item also saves
                // the choice as the startup default.
                let mut shown = session.show_hidden;
                if ui
                    .checkbox(&mut shown, "Show Hidden Files (remember)")
                    .on_hover_text("Ctrl+H toggles for this session only")
                    .clicked()
                {
                    session.dispatch_or_notice(
                        "prefs.set",
                        &serde_json::json!({"key": "show_hidden", "value": shown}),
                    );
                    ui.close();
                }
                check_item(ui, session, dialogs, VIEW_LINKS, session.show_link_targets);
                let sidebar = session
                    .layout
                    .state(session.layout.focused())
                    .is_some_and(|p| p.kind.is_files() && !p.sidebar_hidden);
                check_item(ui, session, dialogs, PANE_SIDEBAR, sidebar);
                ui.separator();
                item(ui, session, dialogs, VIEW_FILTER);
                item(ui, session, dialogs, VIEW_FILTER_CLEAR);
                ui.separator();
                item(ui, session, dialogs, ZOOM_IN);
                item(ui, session, dialogs, ZOOM_OUT);
                item(ui, session, dialogs, ZOOM_RESET);
                ui.separator();
                item(ui, session, dialogs, VIEW_CONTENT);
                submenu(ui, "Diff", "Compare files and Git changes", |ui| {
                    for id in [
                        "content.diff.toggle",
                        DIFF_NEXT,
                        DIFF_PREV,
                        "content.diff.mode",
                        "content.diff.image",
                        "content.diff.source",
                        "content.diff.eol",
                        "content.diff.reload",
                    ] {
                        item(ui, session, dialogs, id);
                    }
                    item(ui, session, dialogs, "git.refresh");
                });
                submenu(
                    ui,
                    "Content Controls",
                    "Controls for the Content pane",
                    |ui| {
                        item(ui, session, dialogs, CONTENT_SELECT_ALL);
                        item(ui, session, dialogs, CONTENT_COPY_TEXT);
                        item(ui, session, dialogs, CONTENT_SCALE_IN);
                        item(ui, session, dialogs, CONTENT_SCALE_OUT);
                        item(ui, session, dialogs, CONTENT_SCALE_RESET);
                        item(ui, session, dialogs, CONTENT_PRETTY);
                        item(ui, session, dialogs, CONTENT_SOURCE);
                        item(ui, session, dialogs, CONTENT_WRAP);
                        item(ui, session, dialogs, CONTENT_FIND);
                        submenu(
                            ui,
                            "PDF",
                            "Page navigation, forms and signatures of a PDF",
                            |ui| {
                                for id in [
                                    PDF_FIRST,
                                    PDF_PREV,
                                    PDF_NEXT,
                                    PDF_LAST,
                                    PDF_FIT,
                                    PDF_COLORS,
                                    PDF_OUTLINE,
                                    PDF_SIGNATURES,
                                ] {
                                    item(ui, session, dialogs, id);
                                }
                                ui.separator();
                                item(ui, session, dialogs, PDF_FILL);
                                item(ui, session, dialogs, PDF_SAVE);
                                item(ui, session, dialogs, PDF_DISCARD);
                            },
                        );
                        ui.separator();
                        item(ui, session, dialogs, THUMBS_CLEAR);
                        item(ui, session, dialogs, DIAGRAMS_CLEAR);
                        item(ui, session, dialogs, VIDEO_PLAY);
                        item(ui, session, dialogs, VIDEO_MUTE);
                        item(ui, session, dialogs, AUDIO_PLAY);
                        item(ui, session, dialogs, AUDIO_MUTE);
                        ui.separator();
                        item(ui, session, dialogs, LOG_FOLLOW);
                        item(ui, session, dialogs, LOG_COLUMNS);
                        item(ui, session, dialogs, LOG_MARK);
                        item(ui, session, dialogs, LOG_EARLIER);
                    },
                );
                ui.separator();
                submenu(ui, "Theme", "Choose the light or dark colour theme", |ui| {
                    theme_radio(ui, session, dialogs, THEME_SYSTEM, ThemePreference::System);
                    theme_radio(ui, session, dialogs, THEME_DARK, ThemePreference::Dark);
                    theme_radio(ui, session, dialogs, THEME_LIGHT, ThemePreference::Light);
                    ui.separator();
                    item(ui, session, dialogs, THEME_TOGGLE);
                });
                view_mode_menu(ui, session, dialogs);
                submenu(
                    ui,
                    "Sort",
                    "Choose how the focused pane orders its items",
                    |ui| {
                        item(ui, session, dialogs, SORT_NAME);
                        item(ui, session, dialogs, SORT_SIZE);
                        item(ui, session, dialogs, SORT_MTIME);
                        item(ui, session, dialogs, SORT_TYPE);
                        ui.separator();
                        item(ui, session, dialogs, SORT_DIRS_FIRST);
                    },
                );
                ui.separator();
                item(ui, session, dialogs, GIT_PANEL);
                item(ui, session, dialogs, GIT_BRANCHES);
                item(ui, session, dialogs, CONSOLE_TOGGLE);
                submenu(
                    ui,
                    "Tool Dock",
                    "Git, Terminal and Jobs below the panes",
                    |ui| {
                        for id in [DOCK_GIT, DOCK_TERMINAL, DOCK_JOBS, DOCK_COLLAPSE, DOCK_PIN] {
                            item(ui, session, dialogs, id);
                        }
                    },
                );
                item(ui, session, dialogs, CONSOLE_COPY);
                item(ui, session, dialogs, CONSOLE_CLEAR);
                item(ui, session, dialogs, NETWORK_PROBE);
                ui.separator();
                item(ui, session, dialogs, WINDOW_FULLSCREEN);
            },
        );
        submenu(
            ui,
            "Help",
            "Updates, diagnostics, licences and About",
            |ui| {
                item(ui, session, dialogs, CHECK_UPDATES);
                item(ui, session, dialogs, DIAGNOSTICS_FOLDER);
                item(ui, session, dialogs, LICENSES);
                item(ui, session, dialogs, ABOUT);
            },
        );
    });
}

fn modifier_count(m: &egui::Modifiers) -> u8 {
    u8::from(m.alt) + u8::from(m.shift) + u8::from(m.command) + u8::from(m.ctrl)
}

/// Apply keyboard shortcuts; returns the ids that fired.
///
/// Call this at the top of the frame, before any widget renders: `Tab` is also
fn terminal_shortcut(shortcut: &egui::KeyboardShortcut) -> bool {
    let m = shortcut.modifiers;
    m.mac_cmd || (m.shift && m.command)
}

/// egui's focus-traversal key, and its `focus_direction` is committed at
/// `begin_pass`. Consuming the shortcut here (and cancelling the direction for
/// `pane.swap`) keeps `Tab` swapping panes instead of tabbing through widgets.
pub fn consume_shortcuts(
    ctx: &egui::Context,
    session: &mut Session,
    dialogs: &mut Dialogs,
) -> Vec<&'static str> {
    let chords = if fm_engine::diag::enabled() {
        logged_chords(ctx)
    } else {
        Vec::new()
    };
    let fired = consume_shortcuts_inner(ctx, session, dialogs);
    for chord in chords {
        fm_engine::diag::event("key", || {
            let ran = if fired.is_empty() {
                "unmatched".to_string()
            } else {
                fired.join(", ")
            };
            format!("{chord} -> {ran}")
        });
    }
    fired
}

/// This frame's Ctrl/Cmd chords for the diagnostic log (capability `diagnostics`), e.g.
/// `Ctrl+Shift+X (physical X)`. Never typed text: no plain or Shift-only keys, no Ctrl+Alt
/// (AltGr types characters on Windows), no Alt-only (Option types characters on macOS), and
/// nothing while a text field has focus.
fn logged_chords(ctx: &egui::Context) -> Vec<String> {
    if ctx.text_edit_focused() {
        return Vec::new();
    }
    let mac = cfg!(target_os = "macos");
    ctx.input(|i| {
        i.events
            .iter()
            .filter_map(|event| match event {
                egui::Event::Key {
                    key,
                    physical_key,
                    pressed: true,
                    modifiers,
                    ..
                } if (modifiers.command || modifiers.ctrl) && !modifiers.alt => {
                    let mut text = egui::KeyboardShortcut::new(*modifiers, *key)
                        .format(&egui::ModifierNames::NAMES, mac);
                    if let Some(physical) = physical_key.filter(|p| p != key) {
                        text.push_str(&format!(" (physical {})", physical.name()));
                    }
                    Some(text)
                }
                _ => None,
            })
            .take(8)
            .collect()
    })
}

fn consume_shortcuts_inner(
    ctx: &egui::Context,
    session: &mut Session,
    dialogs: &mut Dialogs,
) -> Vec<&'static str> {
    let mut fired = Vec::new();
    // The Pane Switcher owns every key while it is open.
    if fm_ui::pane_switcher::handle_keys(ctx, session) {
        return fired;
    }
    // File and bare-key shortcuts (Backspace, Tab) must not fire while a dialog or text field
    // has the keyboard.
    let in_dialog = fm_ui::dialog_style::dialog_open(ctx);
    // A focused editor types like a text field: bare keys (Backspace, Delete, Tab, F-keys)
    // and Ctrl+Z/C/V/A belong to it.
    let editor_keys =
        fm_ui::editor::owns_keyboard(ctx) && session.editor(session.layout.focused()).is_some();
    let typing =
        in_dialog || ctx.text_edit_focused() || editor_keys || fm_ui::find_bar::owns_keyboard(ctx);
    // Most modifiers first, so Cmd+Backspace wins over plain Backspace.
    let mut table = shortcuts();
    table.sort_by_key(|(_, sc)| std::cmp::Reverse(modifier_count(&sc.modifiers)));
    // A focused terminal owns the keyboard: Ctrl+<key>, Backspace, Tab, F-keys and friends
    // belong to the shell. Only Cmd/Ctrl+Shift chords (and macOS Cmd) stay app shortcuts, and
    // Ctrl+F, which finds in what has the focus everywhere.
    let terminal = !typing && session.focused_kind() == Some(PaneKind::Terminal);
    let files_focused = session.focused_kind().is_none_or(|k| k.is_files());
    // A Git pane copies its selected row (Ctrl+C); it has nothing to cut or paste into.
    let git_focused = session.focused_kind() == Some(PaneKind::Git);
    fired.extend(workspace_tab_keys(ctx, session, typing));
    for (id, shortcut) in table {
        if terminal && id != FIND_FILES && !terminal_shortcut(&shortcut) {
            continue;
        }
        // Clipboard shortcuts arrive as `Event::Copy` / `Event::Paste`; the terminal widget
        // needs those events (and their text/modifiers) to distinguish copy from shell input.
        if terminal && (id == TERM_COPY || id == TERM_PASTE) {
            continue;
        }
        if typing && (id.starts_with("term.") || id.starts_with("pane.resize.")) {
            continue;
        }
        if !files_focused && id.starts_with("file.clip_") && !(git_focused && id == FILE_CLIP_COPY)
        {
            continue;
        }
        if id == FIND_FILES
            && in_dialog
            && matches!(
                session.focused_kind(),
                Some(PaneKind::Content | PaneKind::Terminal)
            )
        {
            continue;
        }
        if typing
            && (id.starts_with("file.")
                || id.starts_with("edit.")
                || id == PROPERTIES
                || shortcut.modifiers.is_none())
        {
            continue;
        }
        // Editor chords (Ctrl+S, Ctrl+G) do nothing without an editor: leave them to others.
        if id.starts_with("editor.") && id != EDITOR_TOGGLE && !session.command_enabled(id) {
            continue;
        }
        let consumed = ctx.input_mut(|input| input.consume_shortcut(&shortcut));
        if consumed {
            // In a Content pane Ctrl+F searches the document, not the folder (the editor's
            // own find in Edit mode).
            let id = if id == FIND_FILES
                && session.focused_kind() == Some(PaneKind::Content)
                && !in_dialog
            {
                if session.editor(session.layout.focused()).is_some() {
                    EDITOR_FIND
                } else {
                    CONTENT_FIND
                }
            } else {
                id
            };
            let terminal_pane = session.focused_kind() == Some(PaneKind::Terminal);
            let id = if id == FIND_FILES && terminal_pane {
                TERM_FIND
            } else {
                id
            };
            // The interface zoom chords (Ctrl+Shift+= / - / 0) zoom the whole app in every
            // pane; a pane's own zoom is its header's zoom button.
            let id = if !typing && session.focused_kind() == Some(PaneKind::Content) {
                match id {
                    // A diff borrows the F7 pair for change navigation (as in IDE diff viewers).
                    FILE_MKDIR if session.command_enabled(DIFF_NEXT) => DIFF_NEXT,
                    FILE_NEWFILE if session.command_enabled(DIFF_PREV) => DIFF_PREV,
                    _ => id,
                }
            } else {
                id
            };
            if id == FILE_DELETE && !typing && session.focused_kind() == Some(PaneKind::Media) {
                // The playlist owns the selection; it removes the selected rows next frame.
                ctx.data_mut(|d| d.insert_temp(fm_ui::media::delete_request_id(), true));
                fired.push(id);
                continue;
            }
            dispatch(session, dialogs, id);
            fired.push(id);
            if id == PANE_SWAP {
                // Cancel the focus move egui already staged for this `Tab`.
                ctx.memory_mut(|mem| mem.move_focus(egui::FocusDirection::None));
            }
        }
    }
    // Content, trash and other non-file panes leave Ctrl+C to egui so selected text is copied.
    // In a Files pane, selected text (the path bar) keeps Ctrl+C and Ctrl+X; Ctrl+V still
    // pastes files. A Git pane takes only Copy.
    if !terminal && !typing && (files_focused || git_focused) {
        let text_selected = fm_ui::locationbar::has_text_selection(ctx);
        for (id, os_text) in clipboard_events(ctx, text_selected, files_focused) {
            match os_text {
                Some(text) => {
                    session.dispatch_or_notice(id, &serde_json::json!({ "os_text": text }))
                }
                None => session.dispatch_or_notice(id, &serde_json::Value::Null),
            };
            fired.push(id);
        }
    }
    if !terminal {
        for id in fm_ui::media_keys::handle(ctx, session, typing) {
            fired.push(id);
        }
    }
    if !terminal && !typing {
        for (ix, key) in take_digit_chords(ctx) {
            if key == egui::Key::Num0 && session.focused_kind() == Some(PaneKind::Content) {
                dispatch(session, dialogs, CONTENT_SCALE_RESET);
                fired.push(CONTENT_SCALE_RESET);
            } else {
                session.dispatch_or_notice("workspace.switch", &serde_json::json!({ "n": ix + 1 }));
                fired.push("workspace.switch");
            }
        }
    }
    fired
}

/// Ctrl+Tab switches workspace tabs everywhere, a focused terminal included (Ctrl, not Cmd,
/// on macOS too, as in browsers); Ctrl+Shift+Tab opens the Pane Switcher, or steps back
/// inside a held Ctrl+Tab walk. Dialogs and text fields keep both (Preferences switches
/// topics with them). A recent-order walk stays open while Ctrl is held and ends when it is
/// released or the window loses focus.
fn workspace_tab_keys(
    ctx: &egui::Context,
    session: &mut Session,
    typing: bool,
) -> Vec<&'static str> {
    let mut fired = Vec::new();
    if session.workspaces.walking() {
        let (ctrl, focused) =
            ctx.input(|i| (i.modifiers.ctrl, i.viewport().focused.unwrap_or(true)));
        if !ctrl || !focused {
            session.dispatch_or_notice("workspace.walk_end", &serde_json::Value::Null);
            fired.push("workspace.walk_end");
        }
    }
    if typing {
        return fired;
    }
    // Shift first: the plain Ctrl pattern also matches Ctrl+Shift.
    let back = ctx.input_mut(|i| {
        i.count_and_consume_key(
            egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
            egui::Key::Tab,
        )
    });
    for _ in 0..back {
        if session.workspaces.walking() {
            session.dispatch_or_notice("workspace.prev", &serde_json::json!({ "hold": true }));
            fired.push("workspace.prev");
        } else if session.pane_switcher.is_none() {
            session.dispatch_or_notice(PANE_SWITCHER, &serde_json::Value::Null);
            fired.push(PANE_SWITCHER);
        }
    }
    let next = ctx.input_mut(|i| i.count_and_consume_key(egui::Modifiers::CTRL, egui::Key::Tab));
    for _ in 0..next {
        session.dispatch_or_notice("workspace.next", &serde_json::json!({ "hold": true }));
    }
    fired.extend(std::iter::repeat_n("workspace.next", next));
    fired
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_context_action_dispatches_the_uri_and_does_not_open_a_dialog() {
        use std::sync::Arc;
        let mut s = Session::new().expect("session");
        let mem = fm_testkit::MemFs::new();
        mem.put_str("/d/test.txt", b"content").expect("file");
        let file = fm_vfs::VfsUri::parse("/d/test.txt").expect("uri");
        let dir = file.parent().expect("parent");
        s.backends.register(Arc::new(mem));
        s.layout.state_mut(1).expect("pane").location = dir.clone();
        s.submit_read(dir).expect("read");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !s.pane_view_ready(1) {
            s.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let mut dialogs = Dialogs::default();
        dispatch_folder(
            &mut s,
            &mut dialogs,
            fm_ui::context_menu::FolderAction {
                id: "content.open",
                folder: file,
            },
        );
        assert!(dialogs.open.is_none());
        assert!(s.notice.is_none(), "{:?}", s.notice);
        assert_eq!(s.layout.panes().len(), 2);
    }

    /// The View menu once held a "Content" item (open/close the pane) right above a
    /// "Content ▸" submenu. No submenu may share its title with another submenu or with
    /// the toggle's label.
    #[test]
    fn submenu_titles_never_repeat_an_item_label() {
        let src = include_str!("./menu.rs");
        let titles: Vec<&str> = src
            .split("submenu(")
            .skip(1)
            .filter_map(|rest| rest.trim_start().strip_prefix("ui,"))
            .filter_map(|rest| rest.trim_start().strip_prefix('"'))
            .filter_map(|rest| rest.split_once('"').map(|(title, _)| title))
            .collect();
        assert!(titles.contains(&"Content Controls"), "{titles:?}");
        let s = Session::new().expect("session");
        let toggle = s.registry.get(VIEW_CONTENT).expect("toggle").label;
        for (i, t) in titles.iter().enumerate() {
            assert_ne!(*t, toggle, "submenu named like the {VIEW_CONTENT} item");
            assert!(
                !titles.iter().skip(i + 1).any(|u| u == t),
                "two submenus: {t}"
            );
        }
    }

    #[test]
    fn folder_context_commands_keep_the_explicit_folder_target() {
        use fm_ui::{context_menu::FolderAction, dialogs::Dialog};
        let mut s = Session::new().expect("session");
        let folder = fm_vfs::VfsUri::parse("/clicked/subfolder").expect("uri");
        let mut dialogs = Dialogs::default();
        dispatch_folder(
            &mut s,
            &mut dialogs,
            FolderAction {
                id: FILE_MKDIR,
                folder: folder.clone(),
            },
        );
        assert_eq!(
            dialogs.open,
            Some(Dialog::Mkdir {
                dir: folder.clone(),
                name: String::new()
            })
        );
        dispatch_folder(
            &mut s,
            &mut dialogs,
            FolderAction {
                id: FILE_NEWFILE,
                folder: folder.clone(),
            },
        );
        assert_eq!(
            dialogs.open,
            Some(Dialog::NewFile {
                dir: folder.clone(),
                name: String::new()
            })
        );
        dispatch_folder(
            &mut s,
            &mut dialogs,
            FolderAction {
                id: "file.copy_path",
                folder: folder.clone(),
            },
        );
        assert_eq!(
            s.clipboard_out.as_deref(),
            Some(fm_engine::item_cmds::display_path(&folder).as_str())
        );
        dispatch_folder(
            &mut s,
            &mut dialogs,
            FolderAction {
                id: "file.copy_name",
                folder,
            },
        );
        assert_eq!(s.clipboard_out.as_deref(), Some("subfolder"));
    }

    #[test]
    fn media_folder_context_dispatch_preserves_the_explicit_target() {
        let mut s = Session::new().expect("session");
        let fs = fm_testkit::MemFs::new();
        fs.mkdirs_str("/clicked/folder").expect("folder");
        s.backends.register(std::sync::Arc::new(fs));
        dispatch_folder(
            &mut s,
            &mut Dialogs::default(),
            fm_ui::context_menu::FolderAction {
                id: "media.play_folder",
                folder: fm_vfs::VfsUri::parse("/clicked/folder").expect("uri"),
            },
        );
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while !s.command_enabled("media.drop") {
            s.poll();
            assert!(std::time::Instant::now() < deadline);
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(s.messages.recent().any(|message| {
            message
                .text
                .contains("No supported local media files in folder")
        }));
        assert!(s.media.queue.items().is_empty());
    }

    #[test]
    fn clipboard_events_become_file_clipboard_commands() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            events: vec![
                egui::Event::Copy,
                egui::Event::Cut,
                egui::Event::Paste("/a".into()),
            ],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx();
            let found = clipboard_events(ctx, false, true);
            assert_eq!(
                found,
                vec![
                    (FILE_CLIP_COPY, None),
                    (FILE_CLIP_CUT, None),
                    (FILE_CLIP_PASTE, Some("/a".to_string())),
                ]
            );
            assert!(
                clipboard_events(ctx, false, true).is_empty(),
                "events are taken once"
            );
        });
        out.textures_delta.clear();
    }

    #[test]
    fn selected_text_keeps_copy_and_cut_but_paste_still_pastes_files() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            events: vec![
                egui::Event::Copy,
                egui::Event::Cut,
                egui::Event::Paste("/a".into()),
            ],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx();
            let found = clipboard_events(ctx, true, true);
            assert_eq!(found, vec![(FILE_CLIP_PASTE, Some("/a".to_string()))]);
            let left = ctx.input(|i| i.events.clone());
            assert_eq!(
                left,
                vec![egui::Event::Copy, egui::Event::Cut],
                "left for egui"
            );
        });
        out.textures_delta.clear();
    }

    #[test]
    fn a_git_pane_takes_only_copy() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            events: vec![
                egui::Event::Copy,
                egui::Event::Cut,
                egui::Event::Paste("/a".into()),
            ],
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw, |ui| {
            let ctx = ui.ctx();
            assert_eq!(
                clipboard_events(ctx, false, false),
                vec![(FILE_CLIP_COPY, None)]
            );
            assert_eq!(ctx.input(|i| i.events.len()), 2, "cut and paste stay");
        });
        out.textures_delta.clear();
    }

    #[test]
    fn every_menu_and_shortcut_id_is_registered() {
        let session = Session::new().expect("session");
        for id in all_ids() {
            assert!(session.registry.contains(id), "dead menu id: {id}");
        }
        for (id, _) in shortcuts() {
            assert!(session.registry.contains(id), "dead shortcut id: {id}");
        }
    }

    #[test]
    fn shortcut_display_strings_agree_with_the_registry() {
        let session = Session::new().expect("session");
        for (id, shortcut) in shortcuts() {
            let spec = session.registry.get(id).expect("registered");
            let display = spec.shortcut.unwrap_or("(none)");
            let expected = format_shortcut(&shortcut);
            let is_alias = (id == FILE_DELETE
                && (expected == "Delete" || expected == "Ctrl+Backspace"))
                || (id == ZOOM_IN && expected == "Ctrl+Shift+=");
            assert!(
                is_alias || display == expected,
                "shortcut display mismatch for {id}"
            );
        }
    }

    /// Formatter for the bindings we use.
    fn format_shortcut(shortcut: &egui::KeyboardShortcut) -> String {
        let mut parts = Vec::new();
        if shortcut.modifiers.command {
            parts.push("Ctrl");
        }
        if shortcut.modifiers.shift {
            parts.push("Shift");
        }
        if shortcut.modifiers.alt {
            parts.push("Alt");
        }
        if shortcut.modifiers.mac_cmd {
            parts.push("Cmd");
        }
        parts.push(key_name(shortcut.logical_key));
        parts.join("+")
    }

    fn key_name(key: egui::Key) -> &'static str {
        use egui::Key;
        match key {
            Key::Q => "Q",
            Key::C => "C",
            Key::V => "V",
            Key::Comma => ",",
            Key::T => "T",
            Key::H => "H",
            Key::R => "R",
            Key::L => "L",
            Key::Z => "Z",
            Key::F1 => "F1",
            Key::F2 => "F2",
            Key::F3 => "F3",
            Key::F4 => "F4",
            Key::G => "G",
            Key::F11 => "F11",
            Key::F9 => "F9",
            Key::F5 => "F5",
            Key::F6 => "F6",
            Key::F7 => "F7",
            Key::F8 => "F8",
            Key::Delete => "Delete",
            Key::Period => ".",
            Key::Tab => "Tab",
            Key::Backspace => "Backspace",
            Key::ArrowLeft => "Left",
            Key::ArrowRight => "Right",
            Key::ArrowUp => "Up",
            Key::ArrowDown => "Down",
            Key::E => "E",
            Key::J => "J",
            Key::B => "B",
            Key::P => "P",
            Key::F => "F",
            Key::M => "M",
            Key::O => "O",
            Key::X => "X",
            Key::W => "W",
            Key::Plus => "+",
            Key::Equals => "=",
            Key::Minus => "-",
            Key::Num0 => "0",
            Key::A => "A",
            Key::I => "I",
            Key::S => "S",
            Key::D => "D",
            Key::Enter => "Enter",
            _ => "?",
        }
    }

    fn press(ctx: &egui::Context, session: &mut Session, dialogs: &mut Dialogs, key: egui::Key) {
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut out = ctx.run_ui(input, |ui| {
            consume_shortcuts(ui.ctx(), session, dialogs);
        });
        out.textures_delta.clear();
    }

    /// One frame with a dialog on screen: shortcuts ask about the frame before theirs.
    fn draw_dialog(ctx: &egui::Context) {
        let mut out = ctx.run_ui(Default::default(), |ui| {
            fm_ui::dialog_style::register(ui.ctx(), egui::Id::NULL.with("a dialog"));
        });
        out.textures_delta.clear();
    }

    /// A job's question is a dialog too: Delete must not reach the selection behind it.
    #[test]
    fn delete_and_other_file_keys_do_nothing_while_a_dialog_is_open() {
        use egui::{Key, Modifiers};
        let ctx = egui::Context::default();
        let mut s = Session::new().expect("session");
        let keys = [
            (Key::Delete, Modifiers::NONE),
            (Key::Delete, Modifiers::SHIFT),
            (Key::F2, Modifiers::NONE),
            (Key::Backspace, Modifiers::NONE),
            (Key::Tab, Modifiers::NONE),
        ];
        let mut works = 0;
        for (key, modifiers) in keys {
            draw_dialog(&ctx);
            let fired = chord(&ctx, &mut s, key, modifiers);
            assert!(fired.is_empty(), "{key:?} fired {fired:?}");
            // The frame above drew no dialog, so now the same key works.
            works += chord(&ctx, &mut s, key, modifiers).len();
        }
        assert!(works >= 2, "the keys do something without a dialog");
    }

    fn chord(
        ctx: &egui::Context,
        session: &mut Session,
        key: egui::Key,
        modifiers: egui::Modifiers,
    ) -> Vec<&'static str> {
        typed_chord(ctx, session, key, key, modifiers)
    }

    /// A chord whose key types something else than the key's own name (Shift+1 = `!`).
    fn typed_chord(
        ctx: &egui::Context,
        session: &mut Session,
        key: egui::Key,
        physical: egui::Key,
        modifiers: egui::Modifiers,
    ) -> Vec<&'static str> {
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key,
            physical_key: Some(physical),
            pressed: true,
            repeat: false,
            modifiers,
        });
        let mut fired = Vec::new();
        let mut dialogs = Dialogs::default();
        let mut out = ctx.run_ui(input, |ui| {
            fired = consume_shortcuts(ui.ctx(), session, &mut dialogs);
        });
        out.textures_delta.clear();
        fired
    }

    #[test]
    fn content_find_chord_is_routed_away_from_files_even_while_typing() {
        let mut s = Session::new().expect("session");
        s.dispatch("view.content.toggle", &serde_json::Value::Null)
            .expect("content");
        let pane = s
            .layout
            .panes()
            .into_iter()
            .find(|p| s.pane_kind(*p) == Some(PaneKind::Content))
            .expect("Content pane");
        s.layout.focus_pane(pane).expect("focus");
        let ctx = egui::Context::default();
        // Loading/empty previews reject find gracefully, but must never trigger the Files filter.
        assert_eq!(
            chord(&ctx, &mut s, egui::Key::F, egui::Modifiers::COMMAND),
            [CONTENT_FIND]
        );
        let mut value = String::new();
        let mut output = ctx.run_ui(Default::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut value))
                .request_focus();
        });
        output.textures_delta.clear();
        assert_eq!(
            chord(&ctx, &mut s, egui::Key::F, egui::Modifiers::COMMAND),
            [CONTENT_FIND]
        );
        assert!(s.layout.state(1).expect("files").listing.filter.is_none());
        draw_dialog(&ctx);
        assert!(chord(&ctx, &mut s, egui::Key::F, egui::Modifiers::COMMAND).is_empty());
        s.layout.focus_pane(1).expect("focus files");
        assert_eq!(
            chord(&ctx, &mut s, egui::Key::F, egui::Modifiers::COMMAND),
            [FIND_FILES]
        );
        assert_eq!(
            chord(
                &ctx,
                &mut s,
                egui::Key::F,
                egui::Modifiers::COMMAND | egui::Modifiers::SHIFT
            ),
            [FIND_EVERYWHERE]
        );
    }

    #[test]
    fn ctrl_f_finds_in_a_focused_terminal() {
        use egui::{Key, Modifiers};
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Terminal;
        s.ensure_terminal(pane).expect("shell");
        let ctx = egui::Context::default();
        let ctrl = Modifiers::COMMAND;
        assert_eq!(chord(&ctx, &mut s, Key::F, ctrl), [TERM_FIND]);
        assert!(s.terminal_find(pane).is_some());
        // The other control keys still belong to the shell.
        assert!(chord(&ctx, &mut s, Key::R, ctrl).is_empty());
        assert_eq!(
            chord(&ctx, &mut s, Key::F, ctrl | Modifiers::SHIFT),
            [FIND_EVERYWHERE]
        );
        draw_dialog(&ctx);
        assert!(chord(&ctx, &mut s, Key::F, ctrl).is_empty());
    }

    /// Ctrl+Shift+= / - / 0 are the interface zoom in every pane (shortcuts are predictable).
    #[test]
    fn interface_zoom_chords_zoom_the_app_in_every_pane() {
        use egui::{Key, Modifiers};
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        for kind in [PaneKind::Files, PaneKind::Content, PaneKind::Terminal] {
            let mut s = Session::new().expect("session");
            let pane = s.layout.focused();
            s.layout.state_mut(pane).expect("pane").kind = kind;
            let start = s.prefs.zoom;
            let ctx = egui::Context::default();
            assert_eq!(
                chord(&ctx, &mut s, Key::Equals, ctrl_shift),
                [ZOOM_IN],
                "{kind:?}"
            );
            assert!(s.prefs.zoom > start, "{kind:?}: the app zooms in");
            assert_eq!(
                chord(&ctx, &mut s, Key::Plus, ctrl_shift),
                [ZOOM_IN],
                "{kind:?}"
            );
            assert_eq!(
                chord(&ctx, &mut s, Key::Minus, ctrl_shift),
                [ZOOM_OUT],
                "{kind:?}"
            );
            assert_eq!(
                chord(&ctx, &mut s, Key::Num0, ctrl_shift),
                [ZOOM_RESET],
                "{kind:?}"
            );
            let state = s.layout.state(pane).expect("pane");
            assert_eq!(state.term_scale(), 1.0, "{kind:?}: terminal zoom untouched");
            if kind == PaneKind::Content {
                // No slot means the Content pane was never zoomed (100%).
                let scale = s.content_slot(pane).map_or(1.0, |p| p.pane().scale);
                assert_eq!(scale, 1.0, "the Content pane's own zoom is untouched");
            }
        }
    }

    #[test]
    fn ctrl_shift_digits_switch_tabs_by_the_key_not_the_character() {
        use egui::{Key, Modifiers};
        let mut s = Session::new().expect("session");
        for _ in 1..4 {
            s.dispatch("workspace.new", &Params::Null).expect("new tab");
        }
        let ctx = egui::Context::default();
        let ctrl_shift = Modifiers::COMMAND | Modifiers::SHIFT;
        // Shift+1 types `!`: egui reports Key::Exclamationmark, physical Num1.
        assert_eq!(
            typed_chord(&ctx, &mut s, Key::Exclamationmark, Key::Num1, ctrl_shift),
            ["workspace.switch"]
        );
        assert_eq!(s.workspaces.active, 0);
        assert_eq!(
            typed_chord(&ctx, &mut s, Key::Num3, Key::Num3, ctrl_shift),
            ["workspace.switch"]
        );
        assert_eq!(s.workspaces.active, 2);
        // AZERTY: the 2 key types `é` without Shift; egui has no key for it.
        assert_eq!(
            typed_chord(&ctx, &mut s, Key::Num2, Key::Num2, Modifiers::COMMAND),
            ["workspace.switch"]
        );
        assert_eq!(s.workspaces.active, 1);
        assert!(
            chord(&ctx, &mut s, Key::Num1, Modifiers::ALT | Modifiers::COMMAND).is_empty(),
            "Alt (AltGr) chords are not tab shortcuts"
        );
        assert_eq!(s.workspaces.active, 1);
        assert_eq!(
            chord(&ctx, &mut s, Key::Num0, ctrl_shift),
            [ZOOM_RESET],
            "Ctrl+Shift+0 stays Zoom Reset"
        );
        assert_eq!(s.workspaces.active, 1);
    }

    #[test]
    fn ctrl_zero_resets_content_instead_of_switching_to_workspace_ten() {
        let mut s = Session::new().expect("session");
        for _ in 1..10 {
            s.dispatch("workspace.new", &Params::Null).expect("new tab");
        }
        s.dispatch("workspace.switch", &serde_json::json!({"n": 1}))
            .expect("first tab");
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Content;
        s.dispatch(CONTENT_SCALE_IN, &Params::Null).expect("zoom");
        let global = s.prefs.zoom;
        let ctx = egui::Context::default();
        assert_eq!(
            chord(&ctx, &mut s, egui::Key::Num0, egui::Modifiers::COMMAND),
            [CONTENT_SCALE_RESET]
        );
        assert_eq!(s.workspaces.active, 0);
        assert_eq!(s.content_slot(pane).expect("content").pane().scale, 1.0);
        assert_eq!(s.prefs.zoom, global);
        assert!(s.notice.is_none());
        assert_eq!(
            chord(&ctx, &mut s, egui::Key::Num2, egui::Modifiers::COMMAND),
            ["workspace.switch"]
        );
        assert_eq!(
            s.workspaces.active, 1,
            "other digits still switch from the Content pane"
        );
        s.dispatch("workspace.switch", &serde_json::json!({"n": 1}))
            .expect("return to first tab");
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Files;
        assert_eq!(
            chord(&ctx, &mut s, egui::Key::Num0, egui::Modifiers::COMMAND),
            ["workspace.switch"]
        );
        assert_eq!(s.workspaces.active, 9);
    }

    #[test]
    fn ctrl_zero_stays_with_content_text_fields_dialogs_and_terminal_input() {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Content;
        s.dispatch(CONTENT_SCALE_IN, &Params::Null).expect("zoom");
        let scale = s.content_slot(pane).expect("content").pane().scale;
        let ctx = egui::Context::default();
        draw_dialog(&ctx);
        assert!(chord(&ctx, &mut s, egui::Key::Num0, egui::Modifiers::COMMAND).is_empty());
        let mut value = String::new();
        let mut out = ctx.run_ui(Default::default(), |ui| {
            ui.add(egui::TextEdit::singleline(&mut value))
                .request_focus();
        });
        out.textures_delta.clear();
        assert!(chord(&ctx, &mut s, egui::Key::Num0, egui::Modifiers::COMMAND).is_empty());
        assert_eq!(s.content_slot(pane).expect("content").pane().scale, scale);
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Terminal;
        let ctx = egui::Context::default();
        assert!(chord(&ctx, &mut s, egui::Key::Num0, egui::Modifiers::COMMAND).is_empty());
        assert_eq!(s.workspaces.active, 0);
    }

    #[test]
    fn preferences_over_a_terminal_leave_clipboard_events_for_the_form() {
        let mut session = Session::new().expect("session");
        let pane = session.layout.focused();
        session.layout.state_mut(pane).expect("pane").kind = PaneKind::Terminal;
        let ctx = egui::Context::default();
        draw_dialog(&ctx);
        let mut dialogs = Dialogs::default();
        let events = vec![
            egui::Event::Copy,
            egui::Event::Cut,
            egui::Event::Paste("#68b7dc".into()),
        ];
        let mut out = ctx.run_ui(
            egui::RawInput {
                events: events.clone(),
                ..Default::default()
            },
            |ui| {
                assert!(consume_shortcuts(ui.ctx(), &mut session, &mut dialogs).is_empty());
                assert_eq!(ui.input(|i| i.events.clone()), events);
            },
        );
        out.textures_delta.clear();
        assert!(session.notice.is_none());
    }

    #[test]
    fn a_focused_terminal_keeps_plain_and_ctrl_keys_for_the_shell() {
        use egui::{Key, Modifiers};
        let mut session = Session::new().expect("session");
        let pane = session.layout.focused();
        session.layout.state_mut(pane).expect("pane").kind = PaneKind::Terminal;
        let ctx = egui::Context::default();
        let ctrl = Modifiers {
            ctrl: true,
            command: true,
            ..Modifiers::NONE
        };
        let ctrl_shift = Modifiers {
            shift: true,
            ..ctrl
        };
        for (key, m) in [
            (Key::Backspace, Modifiers::NONE),
            (Key::Tab, Modifiers::NONE),
            (Key::F5, Modifiers::NONE),
            (Key::L, ctrl),
            (Key::C, ctrl),
            (Key::D, ctrl),
            (Key::R, ctrl),
        ] {
            assert!(
                chord(&ctx, &mut session, key, m).is_empty(),
                "{key:?} {m:?}"
            );
        }
        let copy = chord(&ctx, &mut session, Key::C, ctrl_shift);
        assert!(copy.is_empty());
        let paste = chord(&ctx, &mut session, Key::V, ctrl_shift);
        assert!(paste.is_empty());
        // Ctrl+Tab switches workspaces from a terminal too; Ctrl+Shift+Tab opens the Pane
        // Switcher there, and neither swaps panes.
        let next = chord(&ctx, &mut session, Key::Tab, ctrl);
        assert_eq!(next, vec!["workspace.next"]);
        let switcher = chord(&ctx, &mut session, Key::Tab, ctrl_shift);
        assert_eq!(switcher, vec![PANE_SWITCHER]);
        assert!(session.pane_switcher.is_some());
    }

    /// Tab from an option of a Find bar goes to the next one; it used to swap panes there.
    #[cfg(unix)]
    #[test]
    fn a_button_of_a_find_bar_keeps_tab() {
        use egui::{Key, Modifiers};
        let mut session = Session::new().expect("session");
        let files = session.layout.focused();
        let pane = session
            .layout
            .split(files, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        session.layout.state_mut(pane).expect("pane").kind = PaneKind::Terminal;
        session.ensure_terminal(pane).expect("shell");
        session.layout.focus_pane(pane).expect("focus");
        session
            .dispatch("term.find.open", &serde_json::Value::Null)
            .expect("open");
        session.layout.focus_pane(files).expect("focus");
        let ctx = egui::Context::default();
        let tokens = fm_ui::Tokens::dark();
        let tab = |session: &mut Session| {
            let mut fired = Vec::new();
            let mut dialogs = Dialogs::default();
            let mut input = egui::RawInput::default();
            input.events.push(egui::Event::Key {
                key: Key::Tab,
                physical_key: Some(Key::Tab),
                pressed: true,
                repeat: false,
                modifiers: Modifiers::NONE,
            });
            for input in [egui::RawInput::default(), input] {
                let mut out = ctx.run_ui(input, |ui| {
                    fired.extend(consume_shortcuts(ui.ctx(), session, &mut dialogs));
                    fm_ui::theme::apply_to(ui.ctx(), &tokens);
                    fm_ui::terminal::show(ui, session, pane, &tokens, false);
                });
                out.textures_delta.clear();
            }
            (fired, ctx.memory(|m| m.focused()))
        };
        let mut seen = Vec::new();
        for _ in 0..3 {
            let (fired, focused) = tab(&mut session);
            assert!(fired.is_empty(), "{fired:?}");
            assert!(!seen.contains(&focused), "moved on");
            seen.push(focused);
        }
        assert!(seen.iter().all(Option::is_some));
        ctx.memory_mut(|m| m.stop_text_input());
        assert_eq!(tab(&mut session).0, vec![PANE_SWAP]);
    }

    /// One frame with Ctrl held (or not) and optional Tab presses.
    fn ctrl_frame(
        ctx: &egui::Context,
        session: &mut Session,
        ctrl_held: bool,
        tabs: &[bool],
    ) -> Vec<&'static str> {
        let held = if ctrl_held {
            egui::Modifiers::CTRL | egui::Modifiers::COMMAND
        } else {
            egui::Modifiers::NONE
        };
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::ModifiersChanged(held));
        for shift in tabs {
            input.events.push(egui::Event::Key {
                key: egui::Key::Tab,
                physical_key: Some(egui::Key::Tab),
                pressed: true,
                repeat: false,
                modifiers: if *shift {
                    held | egui::Modifiers::SHIFT
                } else {
                    held
                },
            });
        }
        let mut fired = Vec::new();
        let mut dialogs = Dialogs::default();
        let mut out = ctx.run_ui(input, |ui| {
            fired = consume_shortcuts(ui.ctx(), session, &mut dialogs);
        });
        out.textures_delta.clear();
        fired
    }

    #[test]
    fn ctrl_tab_walks_while_ctrl_is_held_and_commits_on_release() {
        let mut s = Session::new().expect("session");
        for _ in 1..4 {
            s.dispatch("workspace.new", &Params::Null).expect("new tab");
        }
        // Used 2, 4, 1 (1-based); tab 1 active.
        for n in [2, 4, 1] {
            s.dispatch("workspace.switch", &serde_json::json!({ "n": n }))
                .expect("switch");
        }
        let ctx = egui::Context::default();
        assert_eq!(ctrl_frame(&ctx, &mut s, true, &[false]), ["workspace.next"]);
        assert_eq!(s.workspaces.active, 3);
        assert!(ctrl_frame(&ctx, &mut s, true, &[]).is_empty(), "still held");
        assert!(s.workspaces.walking());
        ctrl_frame(&ctx, &mut s, true, &[false, false, true]);
        assert_eq!(s.workspaces.active, 1, "two on, one back");
        assert_eq!(
            ctrl_frame(&ctx, &mut s, false, &[]),
            ["workspace.walk_end"],
            "releasing Ctrl commits"
        );
        assert!(!s.workspaces.walking());
        ctrl_frame(&ctx, &mut s, true, &[false]);
        assert_eq!(s.workspaces.active, 0, "back to where the walk started");
        ctrl_frame(&ctx, &mut s, false, &[]);
    }

    #[test]
    fn ctrl_shift_tab_opens_the_switcher_outside_a_walk_and_steps_back_inside_one() {
        let mut s = Session::new().expect("session");
        s.dispatch("workspace.new", &Params::Null).expect("new tab");
        s.dispatch("workspace.new", &Params::Null).expect("new tab");
        let ctx = egui::Context::default();
        // No walk: the switcher opens and the workspace stays.
        let active = s.workspaces.active;
        assert_eq!(ctrl_frame(&ctx, &mut s, true, &[true]), [PANE_SWITCHER]);
        assert!(s.pane_switcher.is_some());
        assert_eq!(s.workspaces.active, active);
        // While it is open it owns the keys: a letter opens a new pane of that kind.
        let mut input = egui::RawInput::default();
        input.events.push(egui::Event::Key {
            key: egui::Key::B,
            physical_key: Some(egui::Key::B),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        });
        let mut dialogs = Dialogs::default();
        let mut out = ctx.run_ui(input, |ui| {
            assert!(consume_shortcuts(ui.ctx(), &mut s, &mut dialogs).is_empty());
        });
        out.textures_delta.clear();
        assert!(s.pane_switcher.is_none());
        assert_eq!(s.focused_kind(), Some(PaneKind::Trash));
        ctrl_frame(&ctx, &mut s, false, &[]);
        // Inside a held Ctrl+Tab walk, Shift+Tab steps back instead.
        ctrl_frame(&ctx, &mut s, true, &[false]);
        assert!(s.workspaces.walking());
        assert_eq!(ctrl_frame(&ctx, &mut s, true, &[true]), ["workspace.prev"]);
        assert!(s.pane_switcher.is_none());
        ctrl_frame(&ctx, &mut s, false, &[]);
    }

    #[test]
    fn the_diagnostic_log_names_shortcut_chords_but_never_typed_text() {
        use egui::{Key, Modifiers};
        let key = |key: Key, physical: Key, modifiers: Modifiers| egui::Event::Key {
            key,
            physical_key: Some(physical),
            pressed: true,
            repeat: false,
            modifiers,
        };
        let ctrl = Modifiers::CTRL | Modifiers::COMMAND;
        let input = egui::RawInput {
            events: vec![
                key(Key::X, Key::X, ctrl | Modifiers::SHIFT),
                key(Key::Exclamationmark, Key::Num1, ctrl | Modifiers::SHIFT),
                // Typing: plain, Shift, AltGr (Ctrl+Alt) and Option/Alt characters.
                key(Key::A, Key::A, Modifiers::NONE),
                key(Key::A, Key::A, Modifiers::SHIFT),
                key(Key::Q, Key::Q, ctrl | Modifiers::ALT),
                key(Key::E, Key::E, Modifiers::ALT),
                egui::Event::Text("secret".into()),
            ],
            ..Default::default()
        };
        let ctx = egui::Context::default();
        let mut logged = Vec::new();
        let mut out = ctx.run_ui(input, |ui| logged = logged_chords(ui.ctx()));
        out.textures_delta.clear();
        assert_eq!(logged.len(), 2, "{logged:?}");
        assert!(
            logged[0].contains("Shift") && logged[0].ends_with('X'),
            "{logged:?}"
        );
        assert!(logged[1].contains("(physical 1)"), "{logged:?}");
        assert!(logged.iter().all(|l| !l.contains("secret")));
    }

    #[test]
    fn dialogs_and_text_fields_keep_ctrl_tab() {
        let mut s = Session::new().expect("session");
        s.dispatch("workspace.new", &Params::Null).expect("new tab");
        let ctx = egui::Context::default();
        draw_dialog(&ctx);
        assert!(ctrl_frame(&ctx, &mut s, true, &[false]).is_empty());
        assert_eq!(s.workspaces.active, 1);
    }

    #[test]
    fn arrangement_chords_work_with_a_terminal_focused() {
        use egui::{Key, Modifiers};
        let ctx = egui::Context::default();
        let mut session = Session::new().expect("session");
        session
            .dispatch("pane.split.horizontal", &serde_json::Value::Null)
            .expect("split");
        session
            .dispatch("pane.kind.set", &serde_json::json!({"kind": "terminal"}))
            .expect("kind");
        let cs = Modifiers::COMMAND | Modifiers::SHIFT;
        for (key, id) in [
            (Key::B, PANE_EQUALIZE),
            (Key::E, PANE_SPLIT_H),
            (Key::O, PANE_SPLIT_V),
            (Key::X, PANE_MAXIMIZE),
            (Key::R, PANE_ROTATE),
            (Key::ArrowLeft, PANE_RESIZE_LEFT),
            (Key::ArrowDown, PANE_RESIZE_DOWN),
        ] {
            assert_eq!(chord(&ctx, &mut session, key, cs), vec![id], "{id}");
        }
        // Last: it closes the focused pane, not the workspace tab (Ctrl+W).
        let panes = session.layout.panes().len();
        assert_eq!(chord(&ctx, &mut session, Key::W, cs), vec![PANE_CLOSE]);
        assert_eq!(session.layout.panes().len(), panes - 1);
        assert_eq!(session.workspaces.tabs.len(), 1);
    }

    #[test]
    fn files_panes_keep_their_shortcuts() {
        use egui::{Key, Modifiers};
        let mut session = Session::new().expect("session");
        let ctx = egui::Context::default();
        assert_eq!(
            chord(&ctx, &mut session, Key::Backspace, Modifiers::NONE),
            vec![NAV_UP]
        );
    }

    #[test]
    fn f7_opens_dialog_with_a_directory_selected() {
        let mem = fm_testkit::MemFs::new();
        mem.mkdirs_str("/h/docs").expect("mkdirs");
        let mut session = Session::default();
        session.backends.register(std::sync::Arc::new(mem));
        let uri = fm_vfs::VfsUri::parse("/h").expect("uri");
        session.layout.state_mut(1).expect("pane").location = uri;
        session
            .layout
            .state_mut(1)
            .expect("pane")
            .listing
            .select_only(Some("docs"), 0);
        let ctx = egui::Context::default();
        let mut dialogs = Dialogs::default();
        press(&ctx, &mut session, &mut dialogs, egui::Key::F7);
        assert!(dialogs.is_open());
    }

    #[test]
    fn dispatching_shortcut_targets_changes_theme() {
        let mut session = Session::new().expect("session");
        session.dispatch(THEME_DARK, &Params::Null).expect("dark");
        assert_eq!(session.prefs.theme, ThemePreference::Dark);
        dispatch(&mut session, &mut Dialogs::default(), THEME_TOGGLE);
        assert_eq!(session.prefs.theme, ThemePreference::Light);
        dispatch(&mut session, &mut Dialogs::default(), ABOUT);
        assert!(session.about_open);
        dispatch(&mut session, &mut Dialogs::default(), QUIT);
        assert!(!session.running);
    }

    #[test]
    fn pane_commands_dispatch_through_the_session() {
        let mut session = Session::new().expect("session");
        dispatch(&mut session, &mut Dialogs::default(), PANE_SPLIT_H);
        assert_eq!(session.layout.panes().len(), 2);
        dispatch(&mut session, &mut Dialogs::default(), PANE_FOCUS_NEXT);
        dispatch(&mut session, &mut Dialogs::default(), PANE_SWAP);
        dispatch(&mut session, &mut Dialogs::default(), PANE_CLOSE);
        assert_eq!(session.layout.panes().len(), 1);
    }

    fn collect_shapes(shapes: &[egui::epaint::ClippedShape], out: &mut Vec<String>) {
        fn walk(shapes: &[egui::Shape], out: &mut Vec<String>) {
            for shape in shapes {
                match shape {
                    egui::Shape::Text(t) => out.push(t.galley.text().to_string()),
                    egui::Shape::Vec(inner) => walk(inner, out),
                    _ => {}
                }
            }
        }
        for clipped in shapes {
            walk(std::slice::from_ref(&clipped.shape), out);
        }
    }

    /// A command with a keyboard binding paints that binding after its label
    /// in the menu row (`Button::shortcut_text` in `item`).
    #[test]
    fn menu_items_show_their_shortcut_after_the_label() {
        let mut session = Session::new().expect("session");
        let ctx = egui::Context::default();
        for (id, _) in shortcuts() {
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
                            egui::Frame::NONE.show(ui, |ui| {
                                item(ui, &mut session, &mut Dialogs::default(), id);
                            });
                        });
                },
            );
            output.textures_delta.clear();
            let mut texts = Vec::new();
            collect_shapes(&output.shapes, &mut texts);
            let painted = texts.join(" ");
            let spec = session.registry.get(id).expect("registered");
            let label = spec.label;
            let shortcut = spec
                .shortcut
                .unwrap_or_else(|| panic!("{id}: binding without a display string"));
            let label_at = painted
                .find(label)
                .unwrap_or_else(|| panic!("{id}: label {label:?} not painted: {painted:?}"));
            let shortcut_at = painted
                .find(shortcut)
                .unwrap_or_else(|| panic!("{id}: shortcut {shortcut:?} not painted: {painted:?}"));
            assert!(
                shortcut_at >= label_at + label.len(),
                "{id}: shortcut {shortcut:?} must be painted after {label:?} \
                 (painted: {painted:?})"
            );
        }
    }
}
