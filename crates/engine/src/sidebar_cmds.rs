//! The sidebar of a Files pane (Places, Bookmarks, Devices and the folder tree): collapsed or
//! not, per pane, saved with the workspace (capability `panes`).

use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

fn run(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let map = object(params)?;
    let pane = match map.and_then(|m| m.get("pane")) {
        None | Some(Params::Null) => s.layout.focused(),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| FmError::InvalidParams("pane must be a number".into()))?,
    };
    let show = match map.and_then(|m| m.get("show")) {
        None | Some(Params::Null) => None,
        Some(v) => Some(
            v.as_bool()
                .ok_or_else(|| FmError::InvalidParams("show must be true or false".into()))?,
        ),
    };
    let state = s
        .layout
        .state_mut(pane)
        .ok_or_else(|| FmError::NotFound(format!("pane {pane}")))?;
    if !state.kind.is_files() {
        return Err(FmError::Unsupported("only Files panes have a sidebar"));
    }
    let show = show.unwrap_or(state.sidebar_hidden);
    state.show_sidebar(show);
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![CommandSpec {
        id: "pane.sidebar",
        label: "Sidebar",
        menu: &["View", "Sidebar"],
        shortcut: Some("F9"),
        params: "{pane?: number, show?: bool} — default the focused pane; without show it toggles",
        enabled: |s| s.focused_is_files(),
        run,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_layout::{Axis, PaneKind};
    use serde_json::json;

    #[test]
    fn it_toggles_one_pane_and_rejects_bad_params() {
        let mut s = Session::default();
        s.registry = crate::Registry::from_specs(crate::commands::specs()).expect("registry");
        let a = s.layout.focused();
        let b = s.layout.split(a, Axis::Horizontal, 0.5).expect("split");
        let hidden = |s: &Session, p| s.layout.state(p).expect("pane").sidebar_hidden;
        s.dispatch("pane.sidebar", &json!({"pane": a})).expect("a");
        assert!(hidden(&s, a) && !hidden(&s, b));
        assert_eq!(s.layout.focused(), b, "focus stays");
        s.dispatch("pane.sidebar", &json!({"pane": a, "show": false}))
            .expect("again");
        assert!(hidden(&s, a));
        s.dispatch("pane.sidebar", &Params::Null).expect("focused");
        assert!(hidden(&s, b));
        s.dispatch("pane.sidebar", &json!({"show": true}))
            .expect("show");
        assert!(!hidden(&s, b));
        for bad in [
            json!({"pane": 999}),
            json!({"pane": "x"}),
            json!({"pane": a, "show": 1}),
            json!([1]),
            json!("x"),
        ] {
            assert!(s.dispatch("pane.sidebar", &bad).is_err(), "{bad}");
        }
        assert!(hidden(&s, a) && !hidden(&s, b), "unchanged");
        s.layout.state_mut(b).expect("pane").kind = PaneKind::Terminal;
        assert!(!s.command_enabled("pane.sidebar"));
        assert!(s.dispatch("pane.sidebar", &json!({"pane": b})).is_err());
    }
}
