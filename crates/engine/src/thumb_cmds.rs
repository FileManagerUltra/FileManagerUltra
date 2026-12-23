//! `content.thumbs.*`: thumbnail mode for directories shown in a Content pane.
//!
//! The grid itself is drawn by `fm-ui`; it tells the engine which window of entries is on
//! screen (`content.thumbs.visible`) and the engine queues just those (plus a screenful on
//! each side) on the thumbnail workers.

use std::sync::Arc;

use fm_content::Content;
use fm_content::arrange::ThumbSort;
use fm_content::thumbs::EDGES;
use fm_layout::PaneId;
use fm_vfs::{Entry, FmError};

use crate::content_cmds::{Body, ContentSlot, has_content};
use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

const MAX_WINDOW: u64 = 10_000;
const SIZE_NAMES: [&str; 3] = ["small", "medium", "large"];

/// The preview's directory items, if the pane currently shows a folder.
fn dir_items(slot: &ContentSlot) -> Option<(Arc<Content>, Entry)> {
    let Body::Static(p) = slot.body() else {
        return None;
    };
    let subject = slot.subject().cloned()?;
    matches!(&**p, Content::Dir(_)).then(|| (p.clone(), subject))
}

fn slot_mut(s: &mut Session, pane: PaneId) -> &mut ContentSlot {
    s.contents
        .slots
        .entry(pane)
        .or_insert_with(ContentSlot::new)
}

/// Queue the entries around `window` (visible ones first, then a screenful after and before).
pub(crate) fn request(
    s: &mut Session,
    pane: PaneId,
    window: (usize, usize),
) -> Result<(), FmError> {
    let Some(slot) = s.contents.slots.get_mut(&pane) else {
        return Ok(());
    };
    if !slot.pane().thumbs {
        return Ok(());
    }
    slot.set_thumb_window(Some(window));
    let edge = EDGES
        .get(slot.pane().thumb_size)
        .copied()
        .unwrap_or(EDGES[0]);
    let Some((content, subject)) = dir_items(slot) else {
        return Ok(());
    };
    let Content::Dir(doc) = &*content else {
        return Ok(());
    };
    let (first, count) = window;
    let items =
        fm_content::arrange::arrange(doc, slot.pane().thumb_sort, slot.pane().thumb_group).items;
    let len = items.len();
    let (vis_end, ahead_end) = (
        first.saturating_add(count).min(len),
        first.saturating_add(count.saturating_mul(2)).min(len),
    );
    let first = first.min(len);
    let behind = first.saturating_sub(count);
    let part = |range: std::ops::Range<usize>| items.get(range).unwrap_or_default();
    let order: Vec<Entry> = part(first..vis_end)
        .iter()
        .chain(part(vis_end..ahead_end))
        .chain(part(behind..first).iter().rev())
        .cloned()
        .collect();
    let vfs = s.backends.require(&subject.uri)?;
    let rules = s.prefs.content_filters.compile()?;
    s.thumbs.want_configured(pane, &vfs, &order, edge, &rules);
    Ok(())
}

/// `content.thumbs.toggle {on?: bool, pane?: number}` — thumbnail grid for folders.
pub fn toggle() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.toggle",
        label: "Content Thumbnails",
        menu: &["View", "Content Thumbnails"],
        shortcut: None,
        params: "{on?: bool, pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let on = object(p)?
                .and_then(|m| m.get("on"))
                .map(|v| {
                    v.as_bool()
                        .ok_or_else(|| FmError::InvalidParams("on: bool".into()))
                })
                .transpose()?;
            let slot = slot_mut(s, pane);
            slot.pane_mut().thumbs = on.unwrap_or(!slot.pane().thumbs);
            slot.set_thumb_window(None);
            if !slot.pane().thumbs {
                s.thumbs.cancel(pane);
            }
            s.fill_thumbnail_grid(pane);
            Ok(())
        },
    }
}

/// `content.thumbs.size {size?: "small"|"medium"|"large", pane?: number}`; no size cycles.
pub fn size() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.size",
        label: "Thumbnail Size",
        menu: &["View", "Thumbnail Size"],
        shortcut: None,
        params: "{size?: \"small\"|\"medium\"|\"large\", pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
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
            let slot = slot_mut(s, pane);
            slot.pane_mut().thumb_size =
                named.unwrap_or((slot.pane().thumb_size + 1) % EDGES.len());
            let window = slot.thumb_window();
            if let Some(w) = window {
                request(s, pane, w)?;
            }
            Ok(())
        },
    }
}

/// `content.thumbs.sort {by: "name"|"modified"|"type", pane?: number}`.
pub fn sort() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.sort",
        label: "Thumbnail Sort",
        menu: &["View", "Thumbnail Sort"],
        shortcut: None,
        params: "{by: \"name\"|\"modified\"|\"type\", pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let by = object(p)?
                .and_then(|m| m.get("by"))
                .and_then(Params::as_str)
                .and_then(ThumbSort::parse)
                .ok_or_else(|| {
                    FmError::InvalidParams("by must be name, modified or type".into())
                })?;
            let slot = slot_mut(s, pane);
            slot.pane_mut().thumb_sort = by;
            rearranged(s, pane)
        },
    }
}

/// `content.thumbs.group {on?: bool, pane?: number}` — subfolder headings in recursive grids.
pub fn group() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.group",
        label: "Group Thumbnails by Folder",
        menu: &["View", "Group Thumbnails by Folder"],
        shortcut: None,
        params: "{on?: bool, pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let on = object(p)?
                .and_then(|m| m.get("on"))
                .map(|v| {
                    v.as_bool()
                        .ok_or_else(|| FmError::InvalidParams("on: bool".into()))
                })
                .transpose()?;
            let slot = slot_mut(s, pane);
            slot.pane_mut().thumb_group = on.unwrap_or(!slot.pane().thumb_group);
            rearranged(s, pane)
        },
    }
}

/// The tile order changed: the grid reports its window again from the top.
fn rearranged(s: &mut Session, pane: PaneId) -> Result<(), FmError> {
    let slot = slot_mut(s, pane);
    let window = slot.set_thumb_window(None);
    s.thumbs.cancel(pane);
    if let Some(w) = window {
        request(s, pane, w)?;
    }
    Ok(())
}

/// `content.thumbs.visible {first, count, pane?}` — sent by the grid when its window changes.
pub fn visible() -> CommandSpec {
    CommandSpec {
        id: "content.thumbs.visible",
        label: "Thumbnail Window",
        menu: &["View", "Thumbnail Window"],
        shortcut: None,
        params: "{first: number, count: number (<= 10000), pane?: number}",
        enabled: has_content,
        run: |s, p: &Params| {
            let pane = s.content_pane(p)?;
            let num = |key: &str| {
                object(p)?
                    .and_then(|m| m.get(key))
                    .and_then(Params::as_u64)
                    .filter(|n| *n <= MAX_WINDOW)
                    .and_then(|n| usize::try_from(n).ok())
                    .ok_or_else(|| FmError::InvalidParams(format!("{key}: number <= 10000")))
            };
            let (first, count) = (num("first")?, num("count")?);
            request(s, pane, (first, count))
        },
    }
}

/// `content.thumbs.clear_cache` — forget every thumbnail, in memory and on disk.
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
            let panes: Vec<(PaneId, Option<(usize, usize)>)> = s
                .contents
                .slots
                .iter()
                .map(|(id, sl)| (*id, sl.thumb_window()))
                .collect();
            for (pane, window) in panes {
                if let Some(w) = window {
                    request(s, pane, w)?;
                }
            }
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![toggle(), size(), sort(), group(), visible(), clear_cache()]
}
