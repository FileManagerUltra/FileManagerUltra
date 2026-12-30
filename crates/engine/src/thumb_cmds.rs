//! `content.thumbs.*`: Thumbnails view of Files panes (capability `content-thumbnails`). The
//! ids are older than the view: they come from the grid Content panes used to have.
//!
//! The grid itself is drawn by `fm-ui`; it tells the engine which window of tiles is on
//! screen (`content.thumbs.visible`) and the engine queues just those (plus a screenful on
//! each side) on the thumbnail workers.

use std::sync::Arc;

use fm_content::thumbs::EDGES;
use fm_layout::{ColumnId, ListingView, PaneId, SortDir, SortKey};
use fm_vfs::{Entry, FmError, VfsUri};

use crate::file_cmds::object;
use crate::gallery::{Tile, can_include_subfolders, shows_pictures};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;
use crate::view_mode_cmds::{files_pane, toggle_thumbnails, view_of};

const MAX_WINDOW: u64 = 20_000;
pub const SIZE_NAMES: [&str; 3] = ["small", "medium", "large"];

/// Names of the sorts the gallery offers.
const SORTS: [(&str, SortKey); 5] = [
    ("name", SortKey::Name),
    ("size", SortKey::Size),
    ("modified", SortKey::Mtime),
    ("date_taken", SortKey::Column(ColumnId::DateTaken)),
    ("type", SortKey::Type),
];

/// An optional true/false parameter.
fn flag(p: &Params, key: &str) -> Result<Option<bool>, FmError> {
    object(p)?
        .and_then(|m| m.get(key))
        .map(|v| {
            v.as_bool()
                .ok_or_else(|| FmError::InvalidParams(format!("{key} must be true or false")))
        })
        .transpose()
}

fn in_thumbnails(s: &Session) -> bool {
    s.focused_is_files() && view_of(s, s.layout.focused()) == ListingView::Thumbnails
}

/// The pane a command acts on, which must be in Thumbnails view.
fn gallery_pane(s: &Session, p: &Params) -> Result<PaneId, FmError> {
    let pane = files_pane(s, p)?;
    if view_of(s, pane) != ListingView::Thumbnails {
        return Err(FmError::Unsupported("switch the pane to Thumbnails first"));
    }
    Ok(pane)
}

/// Queue pictures for the tiles around `window` (visible ones first, then a screenful after
/// and before). Of files on a phone only its own small previews are read, on a server nothing.
pub(crate) fn request(
    s: &mut Session,
    pane: PaneId,
    window: (usize, usize),
) -> Result<(), FmError> {
    if view_of(s, pane) != ListingView::Thumbnails {
        return Ok(());
    }
    s.galleries.set_window(pane, Some(window));
    let Some(state) = s.layout.state(pane) else {
        return Ok(());
    };
    if !shows_pictures(&state.location) {
        return Ok(());
    }
    let edge = EDGES.get(state.gallery.size).copied().unwrap_or(EDGES[0]);
    let location: VfsUri = state.location.clone();
    let Some(view) = s.gallery_view(pane) else {
        return Ok(());
    };
    s.galleries.note_asked(pane, view.revision);
    let (first, count) = window;
    let len = view.tiles.len();
    let (vis_end, ahead_end) = (
        first.saturating_add(count).min(len),
        first.saturating_add(count.saturating_mul(2)).min(len),
    );
    let first = first.min(len);
    let behind = first.saturating_sub(count);
    let part = |range: std::ops::Range<usize>| -> &[Arc<Tile>] {
        view.tiles.get(range).unwrap_or_default()
    };
    let order: Vec<Entry> = part(first..vis_end)
        .iter()
        .chain(part(vis_end..ahead_end))
        .chain(part(behind..first).iter().rev())
        .filter(|t| t.usable())
        .map(|t| t.entry.clone())
        .collect();
    let vfs = s.backends.require(&location)?;
    let rules = s.prefs.content_filters.compile()?;
    s.thumbs.want_configured(pane, &vfs, &order, edge, &rules);
    Ok(())
}

/// The tiles moved: their pictures are asked for again.
fn rearranged(s: &mut Session, pane: PaneId) -> Result<(), FmError> {
    s.thumbs.cancel(pane);
    match s.galleries.window(pane) {
        Some(w) => request(s, pane, w),
        None => Ok(()),
    }
}

/// `content.thumbs.toggle {on?, pane?}`: Thumbnails, and back to the view before it.
pub fn toggle() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.toggle",
        label: "Toggle Thumbnails",
        menu: &["View", "Toggle Thumbnails"],
        shortcut: None,
        params: "{on?: bool, pane?: number} (a Files pane)",
        enabled: |s| s.focused_is_files(),
        run: |s, p: &Params| {
            let on = flag(p, "on")?;
            toggle_thumbnails(s, p, on)
        },
    }
}

/// `content.thumbs.size {size?, pane?}`; no size goes to the next one.
pub fn size() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.size",
        label: "Thumbnail Size",
        menu: &["View", "Thumbnail Size"],
        shortcut: None,
        params: "{size?: \"small\"|\"medium\"|\"large\", pane?: number} (a Files pane; without \
                 size the next one)",
        enabled: in_thumbnails,
        run: |s, p: &Params| {
            let pane = files_pane(s, p)?;
            let named = match object(p)?.and_then(|m| m.get("size")) {
                None => None,
                Some(v) => {
                    let name = v.as_str().unwrap_or_default();
                    let ix = SIZE_NAMES.iter().position(|n| *n == name).ok_or_else(|| {
                        FmError::InvalidParams("size must be small, medium or large".into())
                    })?;
                    Some(ix)
                }
            };
            if let Some(state) = s.layout.state_mut(pane) {
                state.gallery.size = named.unwrap_or((state.gallery.size + 1) % EDGES.len());
            }
            match s.galleries.window(pane) {
                Some(w) => request(s, pane, w),
                None => Ok(()),
            }
        },
    }
}

/// `content.thumbs.sort {by, dir?, pane?}`. The order is the pane's own, shared with its
/// other views. Dates start with the newest.
pub fn sort() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.sort",
        label: "Thumbnail Sort",
        menu: &["View", "Thumbnail Sort"],
        shortcut: None,
        params: "{by: \"name\"|\"size\"|\"modified\"|\"date_taken\"|\"type\", \
                 dir?: \"asc\"|\"desc\" (default: as it is, or newest first for a date picked \
                 anew), pane?: number}",
        enabled: in_thumbnails,
        run: |s, p: &Params| {
            let pane = files_pane(s, p)?;
            let map = object(p)?;
            let by = map
                .and_then(|m| m.get("by"))
                .and_then(Params::as_str)
                .and_then(|by| SORTS.iter().find(|(name, _)| *name == by))
                .map(|(_, key)| *key)
                .ok_or_else(|| {
                    FmError::InvalidParams(
                        "by must be name, size, modified, date_taken or type".into(),
                    )
                })?;
            let dir = match map.and_then(|m| m.get("dir")) {
                None => None,
                Some(v) => match v.as_str() {
                    Some("asc") => Some(SortDir::Asc),
                    Some("desc") => Some(SortDir::Desc),
                    _ => return Err(FmError::InvalidParams("dir must be asc or desc".into())),
                },
            };
            if let Some(state) = s.layout.state_mut(pane) {
                let sort = &mut state.listing.sort;
                let dated = matches!(by, SortKey::Mtime | SortKey::Column(ColumnId::DateTaken));
                sort.dir = match dir {
                    Some(dir) => dir,
                    None if sort.key == by => sort.dir,
                    None if dated => SortDir::Desc,
                    None => SortDir::Asc,
                };
                sort.key = by;
                state.listing.reveal_cursor = true;
            }
            s.invalidate_view(pane);
            rearranged(s, pane)
        },
    }
}

/// `content.thumbs.group {on?, pane?}`: headings per folder, or one run of tiles.
pub fn group() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.group",
        label: "Group Thumbnails by Folder",
        menu: &["View", "Group Thumbnails by Folder"],
        shortcut: None,
        params: "{on?: bool, pane?: number} (a Files pane)",
        enabled: in_thumbnails,
        run: |s, p: &Params| {
            let pane = files_pane(s, p)?;
            let on = flag(p, "on")?;
            let before = s.layout.state(pane).is_some_and(|st| st.gallery.group);
            let on = on.unwrap_or(!before);
            if on && !before {
                s.gallery_open_selected_groups(pane);
            }
            if let Some(state) = s.layout.state_mut(pane) {
                state.gallery.group = on;
                state.listing.reveal_cursor = true;
            }
            rearranged(s, pane)
        },
    }
}

/// `content.thumbs.recursive {on?, pane?}`: the files of every folder below, too.
pub fn recursive() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.recursive",
        label: "Include Subfolders",
        menu: &["View", "Include Subfolders"],
        shortcut: None,
        params: "{on?: bool, pane?: number} (a Files pane in Thumbnails view, on this computer)",
        enabled: |s| {
            in_thumbnails(s)
                && s.layout
                    .state(s.layout.focused())
                    .is_some_and(|st| can_include_subfolders(&st.location))
        },
        run: |s, p: &Params| {
            let pane = gallery_pane(s, p)?;
            let on = flag(p, "on")?;
            let state = s
                .layout
                .state_mut(pane)
                .ok_or_else(|| FmError::NotFound(format!("pane {pane}")))?;
            let on = on.unwrap_or(!state.gallery.recursive);
            if on && !can_include_subfolders(&state.location) {
                return Err(FmError::Unsupported(
                    "subfolders can be included only for folders on this computer",
                ));
            }
            state.gallery.recursive = on;
            state.listing.reveal_cursor = true;
            crate::gallery::settle(s);
            rearranged(s, pane)
        },
    }
}

/// `content.thumbs.collapse {folder?, on?, pane?}`: fold a folder's tiles away.
pub fn collapse() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.collapse",
        label: "Fold Thumbnail Group",
        menu: &["View", "Fold Thumbnail Group"],
        shortcut: None,
        params: "{folder?: string (path below the pane's folder, \"\" for its own files; \
                 default the group of the current file), on?: bool, pane?: number}",
        enabled: |s| {
            in_thumbnails(s)
                && s.layout
                    .state(s.layout.focused())
                    .is_some_and(|st| crate::gallery::includes_subfolders(st) && st.gallery.group)
        },
        run: |s, p: &Params| {
            let pane = gallery_pane(s, p)?;
            let on = flag(p, "on")?;
            let folder = object(p)?
                .and_then(|m| m.get("folder"))
                .map(|v| {
                    v.as_str().map(str::to_string).ok_or_else(|| {
                        FmError::InvalidParams("folder must be a relative path".into())
                    })
                })
                .transpose()?;
            s.gallery_collapse(pane, folder.as_deref(), on)?;
            rearranged(s, pane)
        },
    }
}

/// `content.thumbs.stop {pane?}`: end the search of subfolders, keep what it found.
pub fn stop() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.stop",
        label: "Stop Searching Subfolders",
        menu: &["View", "Stop Searching Subfolders"],
        shortcut: None,
        params: "{pane?: number} (a Files pane in Thumbnails view)",
        enabled: |s| s.gallery_scanning(s.layout.focused()),
        run: |s, p: &Params| {
            let pane = gallery_pane(s, p)?;
            s.gallery_stop(pane)
        },
    }
}

/// `content.thumbs.visible {first, count, pane?}`: sent by the grid when its window changes.
pub fn visible() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.visible",
        label: "Thumbnail Window",
        menu: &["View", "Thumbnail Window"],
        shortcut: None,
        params: "{first: number, count: number (<= 20000), pane?: number}",
        enabled: in_thumbnails,
        run: |s, p: &Params| {
            let pane = files_pane(s, p)?;
            let num = |key: &str, max: u64| {
                object(p)?
                    .and_then(|m| m.get(key))
                    .and_then(Params::as_u64)
                    .filter(|n| *n <= max)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| FmError::InvalidParams(format!("{key}: number <= {max}")))
            };
            let window = (
                num("first", u64::from(u32::MAX))?,
                num("count", MAX_WINDOW)?,
            );
            request(s, pane, window)
        },
    }
}

/// `content.thumbs.clear_cache`: forget every thumbnail, in memory and on disk.
pub fn clear_cache() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.clear_cache",
        label: "Clear Thumbnail Cache",
        menu: &["View", "Clear Thumbnail Cache"],
        shortcut: None,
        params: "none",
        enabled: |_s| true,
        run: |s, _p: &Params| {
            s.thumbs.clear_memory();
            s.thumbs.clear_disk();
            for pane in s.galleries.window_panes() {
                if let Some(w) = s.galleries.window(pane) {
                    request(s, pane, w)?;
                }
            }
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        toggle(),
        size(),
        sort(),
        group(),
        recursive(),
        collapse(),
        stop(),
        visible(),
        clear_cache(),
    ]
}
