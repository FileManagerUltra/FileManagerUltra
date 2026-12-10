//! File commands: copy, move, mkdir, trash, permanent delete, rename, undo.
//!
//! Every command validates its (untrusted) params synchronously and then enqueues a job
//! via [`Session::submit_op`]; no filesystem work happens on the calling thread.

use serde_json::Map;

use fm_ops::{ConflictPolicy, validate_name};
use fm_vfs::{FmError, VfsUri};

use crate::fileops::{MAX_SOURCES, OpRequest};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

pub(crate) type Obj = Map<String, Params>;

/// `null` and `{}` both mean "use the defaults"; anything else non-object is an error.
pub(crate) fn object(params: &Params) -> Result<Option<&Obj>, FmError> {
    match params {
        Params::Null => Ok(None),
        Params::Object(map) => Ok(Some(map)),
        _ => Err(FmError::InvalidParams(
            "expected an object of named parameters".to_string(),
        )),
    }
}

pub(crate) fn parse_uri(value: &Params) -> Result<VfsUri, FmError> {
    let raw = value
        .as_str()
        .ok_or_else(|| FmError::InvalidParams("expected a uri string".to_string()))?;
    VfsUri::parse(raw).map_err(|_| FmError::invalid_uri(raw.to_string()))
}

pub(crate) fn parse_sources(value: &Params) -> Result<Vec<VfsUri>, FmError> {
    let list = value
        .as_array()
        .ok_or_else(|| FmError::InvalidParams("sources must be an array of uris".to_string()))?;
    if list.len() > MAX_SOURCES {
        return Err(FmError::InvalidParams(format!(
            "too many sources (limit {MAX_SOURCES})"
        )));
    }
    list.iter().map(parse_uri).collect()
}

fn parse_policy(map: Option<&Obj>) -> Result<ConflictPolicy, FmError> {
    let Some(value) = map.and_then(|m| m.get("policy")) else {
        return Ok(ConflictPolicy::Ask);
    };
    match value.as_str() {
        Some("ask") => Ok(ConflictPolicy::Ask),
        Some("overwrite") => Ok(ConflictPolicy::Overwrite),
        Some("keep_both") => Ok(ConflictPolicy::KeepBoth),
        Some("skip") => Ok(ConflictPolicy::Skip),
        _ => Err(FmError::InvalidParams(
            "policy must be ask, overwrite, keep_both or skip".to_string(),
        )),
    }
}

fn required_name(map: Option<&Obj>) -> Result<String, FmError> {
    let name = map
        .and_then(|m| m.get("name"))
        .and_then(Params::as_str)
        .ok_or_else(|| FmError::InvalidParams("name: string is required".to_string()))?;
    validate_name(name)?;
    Ok(name.to_string())
}

/// Live validation for the mkdir/rename dialogs: a legal name that does not already exist
/// in `dir` (per the cached listing; `current` is the item being renamed). Pure — no I/O.
pub fn validate_new_name(
    s: &Session,
    dir: &VfsUri,
    name: &str,
    current: Option<&str>,
) -> Result<(), String> {
    validate_name(name).map_err(|_| "Not a valid name".to_string())?;
    if current == Some(name) {
        return Ok(());
    }
    let exists = s
        .dirs
        .entries(dir)
        .is_some_and(|entries| entries.iter().any(|e| e.name == name));
    if exists {
        return Err("Already exists".to_string());
    }
    Ok(())
}

/// What the thumbnail grid of a focused Content pane has selected, so the Files pane's
/// file commands work on it too.
#[derive(Debug, Clone)]
pub struct GridSelection {
    pub pane: fm_layout::PaneId,
    /// The folder the grid shows (where new items are created).
    pub dir: VfsUri,
    pub items: Vec<VfsUri>,
}

fn focused_grid(s: &Session) -> Option<&GridSelection> {
    s.grid_selection
        .as_ref()
        .filter(|g| g.pane == s.layout.focused())
}

/// The folder file commands act in: the focused Files pane's, or the focused grid's.
pub fn focused_dir(s: &Session) -> Option<VfsUri> {
    if let Some(g) = focused_grid(s) {
        return Some(g.dir.clone());
    }
    s.layout
        .state(s.layout.focused())
        .filter(|p| p.kind.is_files())
        .map(|p| p.location.clone())
}

fn can_create_here(s: &Session) -> bool {
    s.focused_remote_ready() && (s.focused_is_files() || focused_grid(s).is_some())
}

/// Uris of the focused pane's selected rows.
pub fn focused_selection(s: &Session) -> Vec<VfsUri> {
    if let Some(g) = focused_grid(s) {
        return g.items.clone();
    }
    let Some(pane) = s
        .layout
        .state(s.layout.focused())
        .filter(|p| p.kind.is_files())
    else {
        return Vec::new();
    };
    // A directory clicked in the tree is the target until the listing is used again.
    if pane.tree.active
        && let Some(dir) = pane.tree.focused.as_ref()
    {
        return if dir.parent().is_some() {
            vec![dir.clone()]
        } else {
            Vec::new()
        };
    }
    selection_uris(s, pane)
}

/// What Copy, Copy Path and Copy Name act on: the focused selection, or the row selected
/// in a focused Git pane. Commands that change files keep to [`focused_selection`].
pub fn focused_items(s: &Session) -> Vec<VfsUri> {
    let selection = focused_selection(s);
    if !selection.is_empty() {
        return selection;
    }
    s.git_focused_item().into_iter().collect()
}

/// Uris of `pane`'s selected rows, leaving out rows whose name cannot be used as a path
/// (they are listed, but nothing may act on them: see `EntryMeta::unusable`).
pub fn selection_uris(s: &Session, pane: &fm_layout::PaneState) -> Vec<VfsUri> {
    if pane.listing.selected_count() == 0 {
        return Vec::new();
    }
    let unusable: std::collections::HashSet<String> = s
        .dirs
        .entries(&pane.location)
        .map(|entries| {
            entries
                .iter()
                .filter(|e| e.meta.unusable.is_some())
                .map(|e| e.name.clone())
                .collect()
        })
        .unwrap_or_default();
    pane.listing
        .selection()
        .filter(|name| !unusable.contains(name.as_str()))
        .filter_map(|name| pane.location.join(name).ok())
        .collect()
}

fn is_files(s: &Session, pane: fm_layout::PaneId) -> bool {
    s.layout.state(pane).is_some_and(|p| p.kind.is_files())
}

/// Directory of the most-recently-focused other pane (the copy/move destination).
pub fn other_pane_dir(s: &Session) -> Option<VfsUri> {
    let focused = s.layout.focused();
    // A grid shows another pane's folder; copying into that same pane is not "the other pane".
    let shown = focused_grid(s).and_then(|_| s.layout.content_target(focused));
    let usable = |p: &fm_layout::PaneId| *p != focused && Some(*p) != shown && is_files(s, *p);
    let other = s
        .layout
        .focus
        .previous
        .filter(usable)
        .or_else(|| s.layout.panes().into_iter().find(usable))?;
    s.layout.state(other).map(|st| st.location.clone())
}

fn sources_or_selection(s: &Session, map: Option<&Obj>) -> Result<Vec<VfsUri>, FmError> {
    match map.and_then(|m| m.get("sources")) {
        Some(value) => parse_sources(value),
        None => Ok(focused_selection(s)),
    }
}

fn has_selection(s: &Session) -> bool {
    s.focused_remote_ready() && !focused_selection(s).is_empty()
}

fn transfer(s: &mut Session, params: &Params, is_move: bool) -> Result<(), FmError> {
    let map = object(params)?;
    let policy = parse_policy(map)?;
    let sources = sources_or_selection(s, map)?;
    if sources.is_empty() {
        return Ok(());
    }
    let dest = match map.and_then(|m| m.get("dest")) {
        Some(value) => parse_uri(value)?,
        None => other_pane_dir(s).ok_or_else(|| {
            FmError::InvalidParams("no destination: open a second pane or pass `dest`".to_string())
        })?,
    };
    let request = if is_move {
        OpRequest::Move {
            sources,
            dest,
            policy,
        }
    } else {
        OpRequest::Copy {
            sources,
            dest,
            policy,
        }
    };
    s.submit_op(request).map(|_| ())
}

/// `file.copy` — copy the selection into the other pane's directory.
pub fn copy() -> CommandSpec {
    CommandSpec {
        id: "file.copy",
        label: "Copy to Other Pane",
        menu: &["File", "Copy"],
        shortcut: Some("F5"),
        params: "sources?: [uri], dest?: uri, policy?: ask|overwrite|keep_both|skip",
        enabled: has_selection,
        run: |s, params| transfer(s, params, false),
    }
}

/// `file.move` — move the selection into the other pane's directory.
pub fn move_() -> CommandSpec {
    CommandSpec {
        id: "file.move",
        label: "Move to Other Pane",
        menu: &["File", "Move"],
        shortcut: Some("F6"),
        params: "sources?: [uri], dest?: uri, policy?: ask|overwrite|keep_both|skip",
        enabled: |s| {
            has_selection(s)
                && !focused_selection(s)
                    .iter()
                    .any(|u| s.archives.move_blocked(u).is_some())
        },
        run: |s, params| transfer(s, params, true),
    }
}

/// `file.mkdir` — create a folder in the focused pane (or `parent`).
pub fn mkdir() -> CommandSpec {
    CommandSpec {
        id: "file.mkdir",
        label: "New Folder",
        menu: &["File", "New Folder"],
        shortcut: Some("F7"),
        params: "name: string, parent?: uri",
        enabled: |s| can_create_here(s) && crate::archive_cmds::focused_read_only(s).is_none(),
        run: |s, params| {
            let map = object(params)?;
            let name = required_name(map)?;
            let parent = match map.and_then(|m| m.get("parent")) {
                Some(value) => parse_uri(value)?,
                None => {
                    focused_dir(s).ok_or_else(|| FmError::NotFound("focused pane".to_string()))?
                }
            };
            s.submit_op(OpRequest::Mkdir { parent, name }).map(|_| ())
        },
    }
}

/// `file.newfile` — create an empty file in the focused pane (or `parent`), like `touch`.
pub fn new_file() -> CommandSpec {
    CommandSpec {
        id: "file.newfile",
        label: "New File",
        menu: &["File", "New File"],
        shortcut: Some("Shift+F7"),
        params: "name: string, parent?: uri",
        enabled: |s| can_create_here(s) && crate::archive_cmds::focused_read_only(s).is_none(),
        run: |s, params| {
            let map = object(params)?;
            let name = required_name(map)?;
            let parent = match map.and_then(|m| m.get("parent")) {
                Some(value) => parse_uri(value)?,
                None => {
                    focused_dir(s).ok_or_else(|| FmError::NotFound("focused pane".to_string()))?
                }
            };
            s.submit_op(OpRequest::NewFile { parent, name }).map(|_| ())
        },
    }
}

/// `file.rename` — rename the single selected item (or `uri`).
pub fn rename() -> CommandSpec {
    CommandSpec {
        id: "file.rename",
        label: "Rename",
        menu: &["File", "Rename"],
        shortcut: Some("F2"),
        params: "name: string, uri?: uri",
        enabled: |s| {
            focused_selection(s).len() == 1 && crate::archive_cmds::focused_read_only(s).is_none()
        },
        run: |s, params| {
            let map = object(params)?;
            let name = required_name(map)?;
            let uri = match map.and_then(|m| m.get("uri")) {
                Some(value) => parse_uri(value)?,
                None => {
                    let mut selected = focused_selection(s);
                    match selected.len() {
                        0 => return Ok(()),
                        1 => selected.remove(0),
                        _ => {
                            return Err(FmError::InvalidParams(
                                "rename needs exactly one selected item".to_string(),
                            ));
                        }
                    }
                }
            };
            s.submit_op(OpRequest::Rename { uri, name }).map(|_| ())
        },
    }
}

/// `file.delete` — move the selection to the platform trash.
pub fn delete() -> CommandSpec {
    CommandSpec {
        id: "file.delete",
        label: "Move to Trash",
        menu: &["File", "Move to Trash"],
        shortcut: Some("F8"),
        params: "sources?: [uri]",
        enabled: |s| has_selection(s) && crate::archive_cmds::focused_read_only(s).is_none(),
        run: |s, params| {
            let map = object(params)?;
            let sources = sources_or_selection(s, map)?;
            if sources.is_empty() {
                return Ok(());
            }
            // Inside an archive a delete is staged until Save (Discard undoes it).
            if sources
                .iter()
                .all(|u| u.scheme() == fm_vfs::Scheme::Archive)
            {
                return s
                    .submit_op(OpRequest::DeletePermanent { sources })
                    .map(|_| ());
            }
            if sources.iter().any(|u| u.scheme() != fm_vfs::Scheme::File) {
                return Err(FmError::Unsupported(
                    "remote locations have no trash; use Delete Permanently",
                ));
            }
            s.submit_op(OpRequest::Trash { sources }).map(|_| ())
        },
    }
}

/// `file.delete_permanent` — irreversible delete; the caller must have confirmed.
pub fn delete_permanent() -> CommandSpec {
    CommandSpec {
        id: "file.delete_permanent",
        label: "Delete Permanently",
        menu: &["File", "Delete Permanently"],
        shortcut: Some("Shift+Delete"),
        params: "confirm: true, sources?: [uri]",
        enabled: |s| has_selection(s) && crate::archive_cmds::focused_read_only(s).is_none(),
        run: |s, params| {
            let map = object(params)?;
            let confirmed = map
                .and_then(|m| m.get("confirm"))
                .and_then(Params::as_bool)
                .unwrap_or(false);
            if !confirmed {
                return Err(FmError::InvalidParams(
                    "permanent delete requires confirm: true".to_string(),
                ));
            }
            let sources = sources_or_selection(s, map)?;
            if sources.is_empty() {
                return Ok(());
            }
            s.submit_op(OpRequest::DeletePermanent { sources })
                .map(|_| ())
        },
    }
}

/// `edit.undo` — replay the newest inverse record as a job.
pub fn undo() -> CommandSpec {
    CommandSpec {
        id: "edit.undo",
        label: "Undo",
        menu: &["Edit", "Undo"],
        shortcut: Some("Ctrl+Z"),
        params: "none",
        enabled: |s| !s.undo.is_empty(),
        run: |s, _p: &Params| {
            let Some(record) = s.undo.pop() else {
                return Ok(());
            };
            s.submit_op(OpRequest::Undo(record)).map(|_| ())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        copy(),
        move_(),
        mkdir(),
        new_file(),
        rename(),
        delete(),
        delete_permanent(),
        undo(),
    ]
}

#[cfg(all(test, unix))]
mod unusable_tests {
    use super::*;

    /// A row whose name no path can carry is listed but never becomes a command target
    /// (its uri does not name the file), and is never previewed.
    #[test]
    fn unusable_rows_are_left_out_of_the_selection() {
        let dir = std::env::temp_dir().join(format!("fm-unusable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("dir");
        std::fs::write(dir.join("a\nb"), b"x").expect("newline");
        std::fs::write(dir.join("ok.txt"), b"x").expect("ok");
        let mut s = Session::default();
        let uri = VfsUri::parse(dir.to_str().expect("utf8")).expect("uri");
        s.layout.state_mut(1).expect("pane").location = uri.clone();
        s.submit_read(uri.clone()).expect("read");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !s.dirs.state(&uri).is_ready() {
            assert!(std::time::Instant::now() < deadline, "read never settled");
            s.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let entries = s.dirs.entries(&uri).expect("entries");
        let bad = entries
            .iter()
            .find(|e| e.meta.unusable.is_some())
            .expect("listed")
            .name
            .clone();
        {
            let st = s.layout.state_mut(1).expect("pane");
            st.listing.select_only(Some(&bad), 0);
            st.listing.toggle("ok.txt", 1);
        }
        let picked = focused_selection(&s);
        assert_eq!(picked.len(), 1);
        assert_eq!(picked.first().and_then(|u| u.file_name()), Some("ok.txt"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
