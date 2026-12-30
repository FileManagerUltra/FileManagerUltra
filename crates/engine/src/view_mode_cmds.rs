//! View modes of the Files listing (List, Regular, Details, Thumbnails), the Details column set and
//! sorting by any catalogue column (capabilities `listing-view-modes`, `listing-columns`).
//! Switching never re-reads the folder: selection, cursor and sort stay as they are.

use fm_layout::{ColumnId, ColumnPref, DetailsColumns, ListingView, PaneId, SortDir, SortKey};
use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// The pane a command acts on: `pane` when given, else the focused pane; it must be a Files
/// pane.
pub(crate) fn files_pane(s: &Session, params: &Params) -> Result<PaneId, FmError> {
    let pane = match object(params)?.and_then(|m| m.get("pane")) {
        None => s.layout.focused(),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| FmError::InvalidParams("pane must be a number".into()))?,
    };
    let state = s
        .layout
        .state(pane)
        .ok_or_else(|| FmError::NotFound(format!("pane {pane}")))?;
    if !state.kind.is_files() {
        return Err(FmError::Unsupported("view modes apply to Files panes"));
    }
    Ok(pane)
}

/// Params must be absent, null or an object (`object` rejects anything else).
fn set_view(
    s: &mut Session,
    params: &Params,
    pick: fn(ListingView) -> ListingView,
) -> Result<(), FmError> {
    let pane = files_pane(s, params)?;
    let default = s.prefs.default_view;
    if let Some(state) = s.layout.state_mut(pane) {
        let now = state.view_or(default);
        let next = pick(now);
        state.view = Some(next);
        if next == ListingView::Thumbnails && now != next {
            state.view_before = Some(now);
        }
        // The other axis' offset means nothing in the new layout; the cursor is scrolled into
        // view by the listing on the next frame.
        state.listing.scroll_x = 0.0;
        state.listing.reveal_cursor = true;
        if now == ListingView::Thumbnails && now != next {
            s.thumbs.cancel(pane);
            s.galleries.set_window(pane, None);
        }
    }
    crate::gallery::settle(s);
    Ok(())
}

/// Thumbnails on or off (`None` flips): off goes back to the view the pane had before.
pub(crate) fn toggle_thumbnails(
    s: &mut Session,
    params: &Params,
    on: Option<bool>,
) -> Result<(), FmError> {
    let pane = files_pane(s, params)?;
    let showing = view_of(s, pane) == ListingView::Thumbnails;
    if on.unwrap_or(!showing) {
        return set_view(s, params, |_| ListingView::Thumbnails);
    }
    if !showing {
        return Ok(());
    }
    let before = s.layout.state(pane).and_then(|st| st.view_before);
    set_view(s, params, |_| ListingView::Regular)?;
    if let Some(state) = s.layout.state_mut(pane) {
        state.view = Some(
            before
                .filter(|v| *v != ListingView::Thumbnails)
                .unwrap_or_default(),
        );
    }
    Ok(())
}

/// The effective view of `pane` (its own, else the default preference).
pub fn view_of(s: &Session, pane: PaneId) -> ListingView {
    s.layout
        .state(pane)
        .map_or(s.prefs.default_view, |st| st.view_or(s.prefs.default_view))
}

/// Give every Files pane without a view mode the default view preference: new panes, splits
/// and panes from state files written before view modes. Runs from `Session::poll`, so the
/// preference only ever reaches panes that had no mode yet.
pub fn apply_default_view(s: &mut Session) {
    let default = s.prefs.default_view;
    for state in s.layout.states.values_mut() {
        if state.view.is_none() && state.kind.is_files() {
            state.view = Some(default);
        }
    }
}

/// The command that switches a pane to `view`.
pub fn command_of(view: ListingView) -> &'static str {
    match view {
        ListingView::List => "view.mode.list",
        ListingView::Regular => "view.mode.regular",
        ListingView::Details => "view.mode.details",
        ListingView::Thumbnails => "view.mode.thumbnails",
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "view.mode.list",
            label: "List View",
            menu: &["View", "View mode", "List"],
            shortcut: Some("Ctrl+F1"),
            params: "{pane?: number}",
            enabled: |s| s.focused_is_files(),
            run: |s, p| set_view(s, p, |_| ListingView::List),
        },
        CommandSpec {
            id: "view.mode.regular",
            label: "Regular View",
            menu: &["View", "View mode", "Regular"],
            shortcut: Some("Ctrl+F2"),
            params: "{pane?: number}",
            enabled: |s| s.focused_is_files(),
            run: |s, p| set_view(s, p, |_| ListingView::Regular),
        },
        CommandSpec {
            id: "view.mode.details",
            label: "Details View",
            menu: &["View", "View mode", "Details"],
            shortcut: Some("Ctrl+F3"),
            params: "{pane?: number}",
            enabled: |s| s.focused_is_files(),
            run: |s, p| set_view(s, p, |_| ListingView::Details),
        },
        CommandSpec {
            id: "view.mode.thumbnails",
            label: "Thumbnails View",
            menu: &["View", "View mode", "Thumbnails"],
            shortcut: None,
            params: "{pane?: number}",
            enabled: |s| s.focused_is_files(),
            run: |s, p| set_view(s, p, |_| ListingView::Thumbnails),
        },
        CommandSpec {
            id: "view.mode.cycle",
            label: "Next View Mode",
            menu: &["View", "View mode", "Next view mode"],
            shortcut: None,
            params: "{pane?: number}",
            enabled: |s| s.focused_is_files(),
            run: |s, p| set_view(s, p, ListingView::next),
        },
        CommandSpec {
            id: "view.details.columns",
            label: "Details Columns",
            menu: &["View", "Columns", "Details columns"],
            shortcut: None,
            params: "{pane?: number, columns: [{id: string, width?: number}], name_width?: number} \
                     (Name is implicit; width 0 = fit content, else 40..=600; at most 24; \
                     name_width 0 = automatic, else 160..=4000, omitted = unchanged)",
            enabled: |s| s.focused_is_files(),
            run: run_details_columns,
        },
        CommandSpec {
            id: "view.sort.column",
            label: "Sort by Column",
            menu: &["View", "Sort", "Column"],
            shortcut: None,
            params: "{pane?: number, id: string, toggle?: bool} (a catalogue column id; \
                     toggle reverses the direction when it is already the key)",
            enabled: |s| s.focused_is_files(),
            run: run_sort_column,
        },
    ]
}

fn run_details_columns(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let pane = files_pane(s, params)?;
    let bad = |why: &str| FmError::InvalidParams(format!("columns: {why}"));
    let list = object(params)?
        .and_then(|m| m.get("columns"))
        .and_then(Params::as_array)
        .ok_or_else(|| bad("a list is required"))?;
    if list.len() > fm_layout::MAX_DETAILS_COLUMNS {
        return Err(bad("too many columns"));
    }
    let mut columns = Vec::with_capacity(list.len());
    for item in list {
        let map = item
            .as_object()
            .ok_or_else(|| bad("each column is an object"))?;
        let id = map
            .get("id")
            .and_then(Params::as_str)
            .and_then(ColumnId::parse)
            .ok_or_else(|| bad("unknown column id"))?;
        let width = match map.get("width") {
            None => 0.0,
            Some(w) => {
                let w = w.as_f64().ok_or_else(|| bad("width must be a number"))?;
                if !w.is_finite() {
                    return Err(bad("width must be finite"));
                }
                w as f32
            }
        };
        columns.push(ColumnPref { id, width });
    }
    let set = DetailsColumns::new(columns).map_err(|e| bad(&e.to_string()))?;
    let name = match object(params)?.and_then(|m| m.get("name_width")) {
        None => None,
        Some(w) => {
            let w = w
                .as_f64()
                .filter(|w| w.is_finite())
                .map(|w| w as f32)
                .filter(|w| fm_layout::details_name_width_ok(*w))
                .ok_or_else(|| bad("name_width must be 0 or 160..=4000"))?;
            Some(w)
        }
    };
    if let Some(state) = s.layout.state_mut(pane) {
        state.details = set;
        if let Some(w) = name {
            state.details_name = w;
        }
    }
    Ok(())
}

fn run_sort_column(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let pane = files_pane(s, params)?;
    let map = object(params)?.ok_or_else(|| FmError::InvalidParams("id is required".into()))?;
    let id = map
        .get("id")
        .and_then(Params::as_str)
        .and_then(ColumnId::parse)
        .ok_or_else(|| FmError::InvalidParams("unknown column id".into()))?;
    let toggle = match map.get("toggle") {
        None => false,
        Some(v) => v
            .as_bool()
            .ok_or_else(|| FmError::InvalidParams("toggle must be true or false".into()))?,
    };
    let key = SortKey::of_column(id);
    if let Some(state) = s.layout.state_mut(pane) {
        let sort = &mut state.listing.sort;
        if toggle {
            sort.header_click(key);
        } else if sort.key != key {
            sort.key = key;
            sort.dir = SortDir::Asc;
        }
    }
    s.invalidate_view(pane);
    Ok(())
}

/// `prefs.listing.view` — the view mode new Files panes start in.
pub fn default_view_pref() -> CommandSpec {
    CommandSpec {
        id: "prefs.listing.view",
        label: "Default View",
        menu: &["File", "Preferences", "Default view"],
        shortcut: None,
        params: "{mode: \"list\" | \"regular\" | \"details\" | \"thumbnails\"}",
        enabled: |_s| true,
        run: |s, params| {
            let mode = object(params)?
                .and_then(|m| m.get("mode"))
                .and_then(Params::as_str)
                .and_then(ListingView::parse)
                .ok_or_else(|| {
                    FmError::InvalidParams(
                        "mode must be list, regular, details or thumbnails".into(),
                    )
                })?;
            s.prefs.default_view = mode;
            Ok(())
        },
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn session() -> Session {
        Session::new().expect("session")
    }

    #[test]
    fn modes_switch_the_focused_pane_and_cycle() {
        let mut s = session();
        apply_default_view(&mut s);
        let pane = s.layout.focused();
        assert_eq!(view_of(&s, pane), ListingView::Regular);
        s.dispatch("view.mode.list", &json!({})).expect("list");
        assert_eq!(view_of(&s, pane), ListingView::List);
        s.dispatch("view.mode.cycle", &Params::Null).expect("cycle");
        assert_eq!(view_of(&s, pane), ListingView::Regular);
        s.dispatch("view.mode.cycle", &json!({"pane": pane}))
            .expect("cycle");
        assert_eq!(view_of(&s, pane), ListingView::Details);
        s.dispatch("view.mode.cycle", &Params::Null).expect("cycle");
        assert_eq!(view_of(&s, pane), ListingView::Thumbnails);
        s.dispatch("view.mode.cycle", &Params::Null).expect("cycle");
        assert_eq!(view_of(&s, pane), ListingView::List);
        s.dispatch("view.mode.thumbnails", &json!({"pane": pane}))
            .expect("thumbnails");
        assert_eq!(view_of(&s, pane), ListingView::Thumbnails);
    }

    #[test]
    fn switching_keeps_selection_cursor_and_sort() {
        let mut s = session();
        let pane = s.layout.focused();
        let names: Vec<String> = (0..200).map(|i| format!("f{i}")).collect();
        if let Some(st) = s.layout.state_mut(pane) {
            st.listing.select_only(Some("f3"), 3);
            st.listing.toggle("f7", 7);
            st.listing.focus_absolute(&names, 150, true);
            st.listing.sort.key = SortKey::Size;
        }
        let before = s
            .layout
            .state(pane)
            .map(|st| st.listing.clone())
            .expect("state");
        s.dispatch("view.mode.details", &Params::Null)
            .expect("details");
        let after = s
            .layout
            .state(pane)
            .map(|st| st.listing.clone())
            .expect("state");
        assert_eq!(after.sort, before.sort);
        assert_eq!(after.focused_row, before.focused_row);
        assert_eq!(after.selected_count(), before.selected_count());
        assert!(after.reveal_cursor);
    }

    #[test]
    fn the_default_view_reaches_only_panes_without_a_mode() {
        let mut s = session();
        let first = s.layout.focused();
        s.dispatch("view.mode.list", &Params::Null).expect("list");
        s.dispatch("prefs.listing.view", &json!({"mode": "details"}))
            .expect("pref");
        let second = s
            .layout
            .split(first, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        apply_default_view(&mut s);
        assert_eq!(view_of(&s, first), ListingView::List);
        assert_eq!(view_of(&s, second), ListingView::Details);
        s.dispatch("prefs.listing.view", &json!({"mode": "regular"}))
            .expect("pref");
        apply_default_view(&mut s);
        assert_eq!(view_of(&s, second), ListingView::Details);
    }

    #[test]
    fn bad_params_change_nothing() {
        let mut s = session();
        apply_default_view(&mut s);
        let pane = s.layout.focused();
        for (id, bad) in [
            ("view.mode.list", json!({"pane": "nope"})),
            ("view.mode.list", json!(7)),
            ("view.mode.cycle", json!({"pane": 999})),
            ("prefs.listing.view", json!({"mode": "grid"})),
            ("prefs.listing.view", json!({})),
            ("view.details.columns", json!({"columns": [{"id": "nope"}]})),
            ("view.details.columns", json!({"columns": [{"id": "name"}]})),
            (
                "view.details.columns",
                json!({"columns": [], "name_width": 20}),
            ),
            (
                "view.details.columns",
                json!({"columns": [], "name_width": "wide"}),
            ),
            (
                "view.details.columns",
                json!({"columns": [], "name_width": 9e9}),
            ),
            (
                "view.details.columns",
                json!({"columns": [{"id": "owner"}, {"id": "owner"}]}),
            ),
            (
                "view.details.columns",
                json!({"columns": [{"id": "owner", "width": 5}]}),
            ),
            ("view.details.columns", json!({"columns": "owner"})),
            ("view.sort.column", json!({"id": "nope"})),
            ("view.sort.column", json!({"id": "owner", "toggle": 1})),
        ] {
            assert!(s.dispatch(id, &bad).is_err(), "{id} {bad}");
        }
        let many: Vec<_> = ColumnId::ALL[1..=25]
            .iter()
            .map(|c| json!({"id": c.as_str()}))
            .collect();
        assert!(
            s.dispatch("view.details.columns", &json!({"columns": many}))
                .is_err()
        );
        assert_eq!(view_of(&s, pane), ListingView::Regular);
        assert_eq!(s.prefs.default_view, ListingView::Regular);
        let st = s.layout.state(pane).expect("state");
        assert_eq!(st.details, DetailsColumns::default());
        assert_eq!(st.listing.sort.key, SortKey::Name);
    }

    #[test]
    fn details_columns_and_column_sort() {
        let mut s = session();
        let pane = s.layout.focused();
        s.dispatch(
            "view.details.columns",
            &json!({"columns": [{"id": "owner"}, {"id": "date_taken", "width": 120}]}),
        )
        .expect("columns");
        let ids: Vec<_> = s
            .layout
            .state(pane)
            .expect("state")
            .details
            .columns()
            .iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, [ColumnId::Owner, ColumnId::DateTaken]);
        let name = |s: &Session| s.layout.state(pane).expect("state").details_name;
        assert_eq!(name(&s), 0.0, "automatic until set");
        s.dispatch(
            "view.details.columns",
            &json!({"columns": [{"id": "owner"}], "name_width": 320}),
        )
        .expect("name width");
        assert_eq!(name(&s), 320.0);
        s.dispatch(
            "view.details.columns",
            &json!({"columns": [{"id": "owner"}]}),
        )
        .expect("columns");
        assert_eq!(name(&s), 320.0, "kept when not given");
        s.dispatch(
            "view.details.columns",
            &json!({"columns": [{"id": "owner"}], "name_width": 0}),
        )
        .expect("automatic");
        assert_eq!(name(&s), 0.0);
        s.dispatch("view.sort.column", &json!({"id": "owner"}))
            .expect("sort");
        let sort = s.layout.state(pane).expect("state").listing.sort.clone();
        assert_eq!(
            (sort.key, sort.dir),
            (SortKey::Column(ColumnId::Owner), SortDir::Asc)
        );
        s.dispatch("view.sort.column", &json!({"id": "owner", "toggle": true}))
            .expect("toggle");
        assert_eq!(
            s.layout.state(pane).expect("state").listing.sort.dir,
            SortDir::Desc
        );
        s.dispatch("view.sort.column", &json!({"id": "modified"}))
            .expect("sort");
        assert_eq!(
            s.layout.state(pane).expect("state").listing.sort.key,
            SortKey::Mtime
        );
    }

    #[test]
    fn a_hand_edited_default_view_reads_leniently() {
        let p: crate::prefs::Prefs = toml::from_str("default_view = \"grid\"").expect("prefs");
        assert_eq!(p.default_view, ListingView::Regular);
        let p: crate::prefs::Prefs = toml::from_str("default_view = 3").expect("prefs");
        assert_eq!(p.default_view, ListingView::Regular);
        let p: crate::prefs::Prefs = toml::from_str("default_view = \"details\"").expect("prefs");
        assert_eq!(p.default_view, ListingView::Details);
    }

    #[test]
    fn non_files_pane_is_refused() {
        let mut s = session();
        let pane = s.layout.focused();
        if let Some(st) = s.layout.state_mut(pane) {
            st.kind = fm_layout::PaneKind::Terminal;
        }
        assert!(s.dispatch("view.mode.list", &Params::Null).is_err());
    }
}
