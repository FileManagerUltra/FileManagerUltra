//! Workspaces saved while the thumbnail grid still belonged to Content panes. A Content pane
//! that showed a folder as a grid opens as a Files pane in Thumbnails view, in the same
//! place. Where only the listing can tell whether the pane showed a folder or a file, it
//! waits for that listing; until then the old setting stays saved.

use std::collections::BTreeMap;

use fm_layout::{
    ContentSource, GallerySettings, Layout, ListingView, PaneId, PaneKind, PaneState, THUMB_SIZES,
};
use fm_vfs::{Scheme, VfsUri};

use crate::DirState;
use crate::session::Session;
use crate::workspace::{ContentSettings, home_location};

/// A Content pane whose old grid is not settled yet.
#[derive(Clone, Debug)]
pub(crate) struct Waiting {
    pub size: usize,
    recursive: bool,
    /// The Files pane it showed the selection of, and that pane's folder and selected name.
    source: PaneId,
    location: VfsUri,
    name: Option<String>,
}

/// Convert the grids among `contents` (settings by saved pane id) in a layout just read.
/// Returns the panes that have to wait, and whether a folder could not be found.
pub(crate) fn convert(
    layout: &mut Layout,
    contents: &BTreeMap<PaneId, ContentSettings>,
    recursive: bool,
) -> (BTreeMap<PaneId, Waiting>, bool) {
    let mut waiting = BTreeMap::new();
    let mut lost = false;
    let grids = contents.iter().filter(|(_, set)| {
        // Settings of a file are only saved while the pane shows that file.
        set.thumbs && set.file.is_none()
    });
    for (pane, set) in grids {
        let Some(state) = layout.state(*pane) else {
            continue;
        };
        let live = matches!(state.content_source, ContentSource::Editor(_));
        if state.kind != PaneKind::Content || state.edit.is_some() || live {
            continue;
        }
        let gallery = GallerySettings {
            size: set.thumb_size.min(THUMB_SIZES - 1),
            group: true,
            recursive,
        };
        let source = match state.content_source {
            ContentSource::Pane(id) if layout.state(id).is_some() => Some(id),
            _ => layout.latest_files_pane(),
        };
        let shown = source.and_then(|id| Some((id, layout.state(id)?)));
        match shown {
            // It showed a file of a repository.
            Some((_, from)) if !from.kind.is_files() => {}
            Some((id, from)) => {
                let listing = &from.listing;
                if listing.selected_count() > 1 {
                    // Several files in one preview.
                } else if listing.on_current && listing.selected_count() == 0 {
                    let (folder, kind) = (from.location.clone(), from.kind);
                    become_files(layout, *pane, folder, kind, gallery);
                } else {
                    waiting.insert(
                        *pane,
                        Waiting {
                            size: gallery.size,
                            recursive,
                            source: id,
                            location: from.location.clone(),
                            name: listing.selection().next().cloned(),
                        },
                    );
                }
            }
            None => {
                lost = true;
                become_files(layout, *pane, home_location(), PaneKind::Files, gallery);
            }
        }
    }
    (waiting, lost)
}

fn become_files(
    layout: &mut Layout,
    pane: PaneId,
    folder: VfsUri,
    kind: PaneKind,
    gallery: GallerySettings,
) {
    let Some(state) = layout.state_mut(pane) else {
        return;
    };
    let local = folder.scheme() == Scheme::File;
    let mut files = PaneState::new_rooted(folder.clone(), folder.root());
    files.kind = if local { PaneKind::Files } else { kind };
    files.view = Some(ListingView::Thumbnails);
    files.gallery = gallery;
    files.tree_width = state.tree_width;
    files.view_scale = state.view_scale;
    files.col_widths = state.col_widths;
    files.details = state.details.clone();
    files.details_name = state.details_name;
    files.places = state.places;
    *state = files;
}

impl Waiting {
    /// The waiting pane and its source got new ids.
    pub(crate) fn relabel(mut self, map: &BTreeMap<PaneId, PaneId>) -> Option<Self> {
        self.source = *map.get(&self.source)?;
        Some(self)
    }
}

/// Settle the waiting panes of the workspace on screen whose listing has arrived.
pub(super) fn resolve(s: &mut Session) -> bool {
    let panes: Vec<PaneId> = s
        .galleries
        .legacy
        .keys()
        .copied()
        .filter(|p| s.layout.state(*p).is_some())
        .collect();
    let mut changed = false;
    for pane in panes {
        let Some(w) = s.galleries.legacy.get(&pane).cloned() else {
            continue;
        };
        let same = |s: &Session| {
            s.pane_kind(pane) == Some(PaneKind::Content)
                && s.layout
                    .state(w.source)
                    .is_some_and(|st| st.kind.is_files() && st.location == w.location)
        };
        if !same(s) {
            // The user moved on before the listing came: what is shown now is a choice.
            settled(s, pane);
            continue;
        }
        let folder = match s.dirs.state(&w.location) {
            DirState::Ready { entries, .. } => match &w.name {
                Some(name) => match entries.iter().find(|e| e.name == *name) {
                    Some(e) => e.is_dir_like().then(|| e.uri.clone()),
                    None => Some(w.location.clone()),
                },
                None => s
                    .cursor_entry(w.source)
                    .filter(|e| e.is_dir_like())
                    .map(|e| e.uri),
            },
            _ => continue,
        };
        changed = true;
        let Some(folder) = folder else {
            settled(s, pane);
            continue;
        };
        let kind = s.pane_kind(w.source).unwrap_or_default();
        let gallery = GallerySettings {
            size: w.size,
            group: true,
            recursive: w.recursive,
        };
        s.without_unsaved_mark(|s| {
            s.galleries.legacy.remove(&pane);
            become_files(&mut s.layout, pane, folder.clone(), kind, gallery);
            s.contents.slots.remove(&pane);
        });
        let _ = s.ensure_read(folder);
    }
    changed
}

/// `pane` stays what it is. Its old setting is no longer saved, which is no edit.
fn settled(s: &mut Session, pane: PaneId) {
    s.without_unsaved_mark(|s| {
        s.galleries.legacy.remove(&pane);
    });
}
