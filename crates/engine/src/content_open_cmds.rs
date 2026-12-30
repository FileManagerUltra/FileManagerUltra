//! Open a pointed item in a Content pane without toggling an existing one closed.

use fm_layout::{Axis, ContentSource, PaneId, PaneKind};
use fm_vfs::FmError;

use crate::{CommandSpec, Params, Session};

fn source(s: &Session) -> Option<PaneId> {
    s.focused_is_files().then(|| s.layout.focused())
}

/// A Content pane that shows what is selected in the Files pane `origin`: one that is there,
/// or a new one beside it.
pub(crate) fn content_pane_for(s: &mut Session, origin: PaneId) -> Result<PaneId, FmError> {
    let existing = s
        .layout
        .panes()
        .into_iter()
        .filter(|id| s.pane_kind(*id) == Some(PaneKind::Content))
        .find(|id| s.layout.content_target(*id) == Some(origin))
        .or_else(|| {
            s.layout
                .panes()
                .into_iter()
                .find(|id| s.pane_kind(*id) == Some(PaneKind::Content))
        });
    let content = match existing {
        Some(id) => id,
        None => s.layout.split(origin, Axis::Horizontal, 0.55)?,
    };
    if let Some(state) = s.layout.state_mut(content) {
        state.kind = PaneKind::Content;
        // Pinning is the user's: a pinned pane is moved to `origin`, one that
        // follows focus keeps following, from `origin`.
        if matches!(state.content_source, ContentSource::Pane(_)) {
            state.content_source = ContentSource::Pane(origin);
        } else {
            state.content_source = ContentSource::Follow;
        }
    }
    Ok(content)
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "content.open",
        label: "Open in Content Pane",
        menu: &["File", "Open in Content Pane"],
        shortcut: None,
        params: "{uri: URI of an item in the focused listing or thumbnails}",
        enabled: |s| source(s).is_some(),
        run: |s, params: &Params| {
            let uri = crate::file_cmds::object(params)?
                .and_then(|m| m.get("uri"))
                .ok_or_else(|| FmError::InvalidParams("uri: required".into()))
                .and_then(crate::file_cmds::parse_uri)?;
            let origin = source(s).ok_or(FmError::Unsupported("no source Files pane"))?;
            let deep = s
                .layout
                .state(origin)
                .is_some_and(crate::gallery::includes_subfolders);
            let visible = if deep {
                s.gallery_view(origin)
                    .is_some_and(|view| view.position(&uri).is_some())
            } else {
                s.pane_view(origin).is_some_and(|(entries, ix)| {
                    ix.order
                        .iter()
                        .filter_map(|i| entries.get(*i as usize))
                        .any(|entry| entry.uri == uri)
                })
            };
            if !visible {
                return Err(FmError::NotFound(
                    "the item is no longer in this view; refresh and try again".into(),
                ));
            }
            let parent = uri
                .parent()
                .ok_or(FmError::Unsupported("cannot preview this location"))?;
            let name = uri
                .file_name()
                .ok_or(FmError::Unsupported("cannot preview this location"))?;
            s.backends.require(&uri)?;
            content_pane_for(s, origin)?;
            s.layout.note_files_focus(origin);
            if deep {
                // The gallery stays where it is: the file is one of its tiles.
                s.gallery_select_uri(origin, &uri);
                s.layout.focus_pane(origin)?;
                s.layout.maximized = None;
                s.layout.touch_files_focus();
                return Ok(());
            }
            if let Some(state) = s.layout.state_mut(origin) {
                if state.location != parent {
                    state.navigate(parent.clone());
                    state.listing.filter = None;
                }
                state.tree.active = false;
                state.listing.select_only(Some(name), 0);
            }
            s.invalidate_view(origin);
            if let Some((entries, ix)) = s.pane_view(origin)
                && let Some(row) = ix
                    .order
                    .iter()
                    .position(|i| entries.get(*i as usize).is_some_and(|e| e.uri == uri))
                && let Some(state) = s.layout.state_mut(origin)
            {
                state.listing.select_only(Some(name), row);
            }
            s.layout.focus_pane(origin)?;
            s.layout.maximized = None;
            s.layout.touch_files_focus();
            s.ensure_read(parent)?;
            Ok(())
        },
    }]
}
