//! The Details column chooser (capability `listing-columns`): which pane has it open and what
//! is typed in its search field. Never saved; it closes when its pane leaves Details view, goes
//! away or its workspace is switched.

use fm_layout::{ListingView, PaneId};
use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Longest search text kept.
pub const MAX_SEARCH: usize = 64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnChooser {
    /// Runtime id of the workspace it was opened in: pane ids repeat between workspaces.
    workspace: u64,
    pub pane: PaneId,
    /// Text in the search field.
    pub search: String,
    /// The search field takes the keyboard in the next frame.
    pub focus: bool,
}

impl Session {
    fn active_workspace_uid(&self) -> Option<u64> {
        self.workspaces
            .tabs
            .get(self.workspaces.active)
            .map(|t| t.uid)
    }

    fn shows_details(&self, pane: PaneId) -> bool {
        self.layout.state(pane).is_some_and(|p| p.kind.is_files())
            && crate::view_mode_cmds::view_of(self, pane) == ListingView::Details
    }

    /// The chooser, when it is open for `pane` of the workspace on screen.
    pub fn column_chooser(&self, pane: PaneId) -> Option<&ColumnChooser> {
        self.column_chooser.as_ref().filter(|c| {
            c.pane == pane
                && Some(c.workspace) == self.active_workspace_uid()
                && self.shows_details(pane)
        })
    }

    /// Keep what the user typed in the open chooser's search field.
    pub fn set_column_search(&mut self, text: &str) {
        if let Some(c) = self.column_chooser.as_mut() {
            c.search = text.chars().take(MAX_SEARCH).collect();
            c.focus = false;
        }
    }

    /// Drop a chooser whose pane, view or workspace is gone, so it does not come back later.
    pub(crate) fn settle_column_chooser(&mut self) {
        if let Some(pane) = self.column_chooser.as_ref().map(|c| c.pane)
            && self.column_chooser(pane).is_none()
        {
            self.column_chooser = None;
        }
    }

    fn choose_columns(&mut self, pane: PaneId, open: Option<bool>) -> Result<(), FmError> {
        if self.layout.state(pane).is_none() {
            return Err(FmError::NotFound(format!("pane {pane}")));
        }
        if !self.shows_details(pane) {
            return Err(FmError::Unsupported("columns apply to the Details view"));
        }
        let shown = self.column_chooser(pane).is_some();
        if open.unwrap_or(!shown) {
            let workspace = self
                .active_workspace_uid()
                .ok_or_else(|| FmError::NotFound("workspace".into()))?;
            let search = self
                .column_chooser(pane)
                .map(|c| c.search.clone())
                .unwrap_or_default();
            self.column_chooser = Some(ColumnChooser {
                workspace,
                pane,
                search,
                focus: true,
            });
        } else if shown {
            self.column_chooser = None;
        } else {
            return Ok(());
        }
        // Opened from this pane, and back to its rows when closed.
        self.layout.focus_pane(pane)?;
        if let Some(state) = self.layout.state_mut(pane) {
            state.tree.active = false;
        }
        Ok(())
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "view.details.choose",
        label: "Choose Columns…",
        menu: &["View", "View mode", "Choose columns"],
        shortcut: None,
        params: "{pane?: number, open?: bool} — default the focused pane; without open it toggles",
        enabled: |s| s.shows_details(s.layout.focused()),
        run: |s, p: &Params| {
            let map = object(p)?;
            let pane = match map.and_then(|m| m.get("pane")) {
                None | Some(Params::Null) => s.layout.focused(),
                Some(v) => v
                    .as_u64()
                    .ok_or_else(|| FmError::InvalidParams("pane must be a number".into()))?,
            };
            let open =
                match map.and_then(|m| m.get("open")) {
                    None | Some(Params::Null) => None,
                    Some(v) => Some(v.as_bool().ok_or_else(|| {
                        FmError::InvalidParams("open must be true or false".into())
                    })?),
                };
            s.choose_columns(pane, open)
        },
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn session() -> (Session, PaneId) {
        let mut s = Session::new().expect("session");
        s.dispatch("view.mode.details", &json!({}))
            .expect("details");
        let pane = s.layout.focused();
        (s, pane)
    }

    #[test]
    fn it_opens_searches_and_closes_for_its_own_pane() {
        let (mut s, pane) = session();
        let other = s
            .layout
            .split(pane, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        s.layout.focus_pane(other).expect("focus");
        s.dispatch("view.details.choose", &json!({"pane": pane}))
            .expect("open");
        assert!(s.column_chooser(pane).is_some_and(|c| c.focus));
        assert!(s.column_chooser(other).is_none());
        assert_eq!(s.layout.focused(), pane);
        s.set_column_search(&"é".repeat(500));
        let c = s.column_chooser(pane).expect("open");
        assert_eq!(c.search.chars().count(), MAX_SEARCH);
        assert!(!c.focus);
        // Asking to open it again keeps the search and takes the keyboard back.
        s.dispatch("view.details.choose", &json!({"open": true}))
            .expect("again");
        assert!(
            s.column_chooser(pane)
                .is_some_and(|c| c.focus && !c.search.is_empty())
        );
        s.dispatch("view.details.choose", &json!({}))
            .expect("toggle");
        assert!(s.column_chooser(pane).is_none());
        s.dispatch("view.details.choose", &json!({"open": false}))
            .expect("closed already");
    }

    #[test]
    fn it_closes_with_its_view_its_workspace_and_its_pane() {
        let (mut s, pane) = session();
        let open = |s: &mut Session| {
            s.dispatch("view.details.choose", &json!({"pane": pane, "open": true}))
                .expect("open");
        };
        open(&mut s);
        s.dispatch("view.mode.list", &json!({})).expect("list");
        s.settle_column_chooser();
        s.dispatch("view.mode.details", &json!({}))
            .expect("details");
        assert!(s.column_chooser(pane).is_none());

        open(&mut s);
        s.dispatch("workspace.new", &json!({})).expect("new");
        s.settle_column_chooser();
        s.dispatch("workspace.switch", &json!({"n": 1}))
            .expect("back");
        assert!(s.column_chooser(pane).is_none());

        open(&mut s);
        s.layout
            .split(pane, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        s.dispatch("pane.close", &json!({"pane": pane}))
            .expect("close");
        s.settle_column_chooser();
        assert!(s.column_chooser.is_none());
    }

    #[test]
    fn bad_params_and_other_views_are_errors() {
        let (mut s, pane) = session();
        for p in [
            json!({"pane": 999}),
            json!({"pane": "x"}),
            json!({"open": 1}),
            json!([1]),
        ] {
            assert!(s.dispatch("view.details.choose", &p).is_err(), "{p}");
        }
        s.dispatch("view.mode.regular", &json!({}))
            .expect("regular");
        assert!(!s.command_enabled("view.details.choose"));
        assert!(
            s.dispatch("view.details.choose", &json!({"pane": pane}))
                .is_err()
        );
    }

    #[test]
    fn a_refused_order_keeps_columns_widths_and_sort() {
        let (mut s, pane) = session();
        s.dispatch(
            "view.details.columns",
            &json!({"columns": [{"id": "iso", "width": 70}, {"id": "dimensions"}],
                    "name_width": 300}),
        )
        .expect("columns");
        s.dispatch("view.sort.column", &json!({"id": "iso"}))
            .expect("sort");
        let state = |s: &Session| {
            let p = s.layout.state(pane).expect("pane");
            (p.details.clone(), p.details_name, p.listing.sort.clone())
        };
        let before = state(&s);
        for columns in [
            json!([{"id": "dimensions"}, {"id": "iso"}, {"id": "dimensions"}]),
            json!([{"id": "dimensions"}, {"id": "name"}, {"id": "iso"}]),
            json!([{"id": "dimensions"}, {"id": "iso", "width": 5}]),
            json!([{"id": "dimensions"}, {"id": "nope"}]),
        ] {
            let p = json!({"columns": columns, "name_width": 200});
            assert!(s.dispatch("view.details.columns", &p).is_err(), "{p}");
            assert_eq!(state(&s), before, "{p}");
        }
        let p = json!({"columns": [{"id": "dimensions"}], "name_width": 3});
        assert!(s.dispatch("view.details.columns", &p).is_err());
        assert_eq!(state(&s), before);
    }

    #[test]
    fn a_new_order_and_its_widths_survive_saving() {
        let (mut s, pane) = session();
        let photo = s
            .layout
            .state(pane)
            .expect("pane")
            .details
            .with_preset(fm_layout::ColumnPreset::Photography, cfg!(windows))
            .with_widths(&[120.0, 0.0, 64.5])
            .moved(fm_layout::ColumnId::Iso, 0)
            .expect("moved");
        let columns: Vec<_> = photo
            .columns()
            .iter()
            .map(|c| json!({"id": c.id.as_str(), "width": c.width}))
            .collect();
        s.dispatch("view.details.columns", &json!({"columns": columns}))
            .expect("columns");
        let saved = serde_json::to_string(&s.layout).expect("save");
        let back: fm_layout::Layout = serde_json::from_str(&saved).expect("load");
        let details = &back.state(pane).expect("pane").details;
        assert_eq!(*details, photo);
        assert_eq!(
            details.columns().first().map(|c| (c.id, c.width)),
            Some((fm_layout::ColumnId::Iso, 64.5))
        );
    }
}
