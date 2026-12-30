//! `view.density`: the row height of one Files pane, on its own or as in Preferences
//! (capability `listing-view-modes`). Text size, zoom, thumbnails and other panes stay.

use fm_layout::PaneDensity;
use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::view_mode_cmds::files_pane;

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "view.density",
        label: "Density",
        menu: &["View", "Density"],
        shortcut: None,
        params: "{pane?: number, density: \"inherit\" | \"compact\" | \"standard\" | \
                 \"comfortable\"} (inherit follows Preferences)",
        enabled: |s| s.focused_is_files(),
        run: |s, params| {
            let pane = files_pane(s, params)?;
            let density = object(params)?
                .and_then(|m| m.get("density"))
                .and_then(Params::as_str)
                .and_then(PaneDensity::parse)
                .ok_or_else(|| {
                    FmError::InvalidParams(
                        "density must be inherit, compact, standard or comfortable".into(),
                    )
                })?;
            if let Some(state) = s.layout.state_mut(pane) {
                state.density = density;
            }
            Ok(())
        },
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Session;
    use serde_json::json;

    #[test]
    fn it_changes_only_its_pane() {
        let mut s = Session::new().expect("session");
        let left = s.layout.focused();
        let right = s
            .layout
            .split(left, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        s.dispatch("view.density", &json!({"pane": left, "density": "compact"}))
            .expect("compact");
        let of = |s: &Session, pane| s.layout.state(pane).expect("pane").density;
        assert_eq!(of(&s, left), PaneDensity::Compact);
        assert_eq!(of(&s, right), PaneDensity::Inherit);
        // A split copies its pane, like the columns and the zoom.
        let new = s
            .layout
            .split(left, fm_layout::Axis::Vertical, 0.5)
            .expect("split");
        assert_eq!(of(&s, new), PaneDensity::Compact);
        s.dispatch("view.density", &json!({"pane": left, "density": "inherit"}))
            .expect("inherit");
        assert_eq!(of(&s, left), PaneDensity::Inherit);
    }

    #[test]
    fn bad_params_change_nothing() {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        s.dispatch("view.density", &json!({"density": "comfortable"}))
            .expect("set");
        for bad in [
            json!(null),
            json!({}),
            json!({"density": "huge"}),
            json!({"density": 2}),
            json!({"density": "compact", "pane": 999}),
            json!({"density": "compact", "pane": "x"}),
            json!(["compact"]),
        ] {
            assert!(s.dispatch("view.density", &bad).is_err(), "{bad}");
        }
        let state = s.layout.state_mut(pane).expect("pane");
        assert_eq!(state.density, PaneDensity::Comfortable);
        state.kind = fm_layout::PaneKind::Terminal;
        assert!(!s.command_enabled("view.density"));
        assert!(
            s.dispatch("view.density", &json!({"density": "compact"}))
                .is_err()
        );
    }
}
