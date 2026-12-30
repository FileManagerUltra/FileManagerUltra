//! `pane.open` (a new pane of a given kind) and `pane.switcher` (the Ctrl+Shift+Tab popup)
//! — capability `pane-switcher`, `pane-types`.

use fm_layout::{Axis, PaneKind, PaneState};
use fm_vfs::{FmError, Scheme, VfsUri};

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Which column of the Pane Switcher has the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SwitcherColumn {
    /// Pane kinds (`PaneKind::ALL` order).
    Kinds,
    /// Open workspaces in tab order, then the "New Workspace" row.
    Workspaces,
}

/// The Pane Switcher while it is open (view state; the UI moves the selection).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PaneSwitcher {
    pub column: SwitcherColumn,
    pub row: usize,
}

fn parse_open(params: &Params) -> Result<(PaneKind, Axis), FmError> {
    let map = object(params)?
        .ok_or_else(|| FmError::InvalidParams("kind: string required".to_string()))?;
    let kind = map
        .get("kind")
        .and_then(Params::as_str)
        .and_then(PaneKind::parse)
        .ok_or_else(|| {
            FmError::InvalidParams(
                "kind must be files, terminal, content, sftp, network, trash, media or git"
                    .to_string(),
            )
        })?;
    let axis = match map.get("axis") {
        None | Some(Params::Null) => Axis::Horizontal,
        Some(v) => match v.as_str() {
            Some("horizontal") => Axis::Horizontal,
            Some("vertical") => Axis::Vertical,
            _ => {
                return Err(FmError::InvalidParams(
                    "axis must be \"horizontal\" or \"vertical\"".to_string(),
                ));
            }
        },
    };
    Ok((kind, axis))
}

/// Split the focused pane and give the new pane `kind`. Media stays single: an existing
/// Media pane is focused instead.
fn open(s: &mut Session, kind: PaneKind, axis: Axis) -> Result<(), FmError> {
    if kind == PaneKind::Media
        && let Some(existing) = s.layout.panes().into_iter().find(|id| {
            s.layout
                .state(*id)
                .is_some_and(|st| st.kind == PaneKind::Media)
        })
    {
        return s.layout.focus_pane(existing);
    }
    let focused = s.layout.tree_focused();
    let source = s
        .layout
        .state(focused)
        .map(|st| (st.kind, st.location.clone()));
    let new_id = s.layout.split(focused, axis, 0.5)?;
    // A local Files pane is copied as `pane.split` does (history, sort, tree); anything
    // else starts fresh, at the focused pane's local folder or at home, so the new pane
    // never inherits a terminal, a remote connection or a Content pane.
    let keep = matches!(&source, Some((PaneKind::Files, loc)) if loc.scheme() == Scheme::File);
    if !keep {
        let folder = source
            .map(|(_, loc)| loc)
            .filter(|loc| loc.scheme() == Scheme::File)
            .unwrap_or_else(crate::workspace::home_location);
        if let Some(state) = s.layout.state_mut(new_id) {
            *state = PaneState::new_rooted(folder, VfsUri::root_file());
        }
    }
    let applied = if kind == PaneKind::Files {
        let loc = s.layout.state(new_id).map(|st| st.location.clone());
        match loc {
            Some(loc) => s.ensure_read(loc).map(|_| ()),
            None => Ok(()),
        }
    } else {
        let params = serde_json::json!({ "kind": kind.as_str(), "pane": new_id });
        (crate::pane_kind_cmds::set_kind().run)(s, &params)
    };
    if let Err(err) = applied {
        // Leave the layout as it was rather than a half-made pane.
        let _ = s.layout.close(new_id);
        let _ = s.layout.focus_pane(focused);
        return Err(err);
    }
    s.layout.focus_pane(new_id)
}

/// `pane.open {kind, axis?}`
pub fn open_pane() -> CommandSpec {
    CommandSpec {
        id: "pane.open",
        label: "New Pane",
        menu: &["Panes", "New Pane"],
        shortcut: None,
        params: "{kind: \"files\"|\"terminal\"|\"content\"|\"sftp\"|\"network\"|\"trash\"|\"media\"|\"git\", axis?: \"horizontal\"|\"vertical\"}",
        enabled: |_s| true,
        run: |s, p: &Params| {
            let (kind, axis) = parse_open(p)?;
            open(s, kind, axis)
        },
    }
}

/// `pane.switcher` — open the Pane Switcher (pane kinds and workspaces).
pub fn switcher() -> CommandSpec {
    CommandSpec {
        id: "pane.switcher",
        label: "Pane Switcher…",
        menu: &["Panes", "Pane Switcher…"],
        shortcut: Some("Ctrl+Shift+Tab"),
        params: "none",
        enabled: |_s| true,
        run: |s, p: &Params| {
            if object(p)?.is_some_and(|m| !m.is_empty()) {
                return Err(FmError::InvalidParams("takes no parameters".to_string()));
            }
            s.pane_switcher = Some(PaneSwitcher {
                column: SwitcherColumn::Kinds,
                row: 0,
            });
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![open_pane(), switcher()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn kinds(s: &Session) -> Vec<PaneKind> {
        s.layout
            .panes()
            .into_iter()
            .filter_map(|id| s.layout.state(id).map(|st| st.kind))
            .collect()
    }

    #[test]
    fn opens_a_second_pane_of_the_same_kind() {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.open", &json!({"kind": "trash"}))
            .expect("first trash");
        let first = s.layout.focused();
        s.dispatch("pane.open", &json!({"kind": "trash"}))
            .expect("second trash");
        let second = s.layout.focused();
        assert_ne!(first, second);
        assert_eq!(
            kinds(&s),
            vec![PaneKind::Files, PaneKind::Trash, PaneKind::Trash]
        );
    }

    #[test]
    fn a_new_files_pane_beside_a_files_pane_keeps_its_folder() {
        let mut s = Session::new().expect("session");
        let first = s.layout.focused();
        let folder = s.layout.state(first).expect("state").location.clone();
        s.dispatch("pane.open", &json!({"kind": "files", "axis": "vertical"}))
            .expect("open");
        let new_id = s.layout.focused();
        assert_ne!(new_id, first);
        let state = s.layout.state(new_id).expect("new");
        assert_eq!(state.kind, PaneKind::Files);
        assert_eq!(state.location, folder);
    }

    #[test]
    fn a_files_pane_opened_from_another_kind_starts_fresh_at_a_local_folder() {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.open", &json!({"kind": "git"}))
            .expect("git");
        s.dispatch("pane.open", &json!({"kind": "files"}))
            .expect("files");
        let state = s.layout.state(s.layout.focused()).expect("new");
        assert_eq!(state.kind, PaneKind::Files);
        assert_eq!(state.location.scheme(), Scheme::File);
    }

    #[test]
    fn media_stays_single() {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.open", &json!({"kind": "media"}))
            .expect("media");
        let media = s.layout.focused();
        s.dispatch("pane.open", &json!({"kind": "files"}))
            .expect("files");
        let count = s.layout.panes().len();
        s.dispatch("pane.open", &json!({"kind": "media"}))
            .expect("focus media");
        assert_eq!(s.layout.panes().len(), count);
        assert_eq!(s.layout.focused(), media);
    }

    #[test]
    fn bad_params_leave_the_layout_alone() {
        let mut s = Session::new().expect("session");
        for bad in [
            json!(null),
            json!([]),
            json!("terminal"),
            json!({}),
            json!({"kind": 3}),
            json!({"kind": "smb-ish"}),
            json!({"kind": "files", "axis": "diagonal"}),
            json!({"kind": "files", "axis": 1}),
        ] {
            assert!(s.dispatch("pane.open", &bad).is_err(), "{bad}");
        }
        assert_eq!(s.layout.panes().len(), 1);
    }

    #[test]
    fn switcher_opens_on_the_kinds_column_and_rejects_params() {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.switcher", &Params::Null).expect("open");
        assert_eq!(
            s.pane_switcher,
            Some(PaneSwitcher {
                column: SwitcherColumn::Kinds,
                row: 0
            })
        );
        s.pane_switcher = None;
        assert!(s.dispatch("pane.switcher", &json!({"x": 1})).is_err());
        assert!(s.dispatch("pane.switcher", &json!(5)).is_err());
        assert!(s.pane_switcher.is_none());
    }

    #[test]
    fn workspace_pane_kinds_lists_each_kind_once() {
        let mut s = Session::new().expect("session");
        s.dispatch("pane.open", &json!({"kind": "git"}))
            .expect("git");
        s.dispatch("pane.open", &json!({"kind": "files"}))
            .expect("files");
        assert_eq!(
            s.workspace_pane_kinds(s.workspaces.active),
            vec![PaneKind::Files, PaneKind::Git]
        );
        assert!(s.workspace_pane_kinds(99).is_empty());
    }
}
