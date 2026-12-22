//! Pane-local preview magnification, independent of application UI zoom.

use fm_vfs::FmError;

use crate::{
    CommandSpec, Params, Session,
    content_cmds::{ContentSlot, has_content},
};

pub const MIN_SCALE: f32 = 0.5;
pub const MAX_SCALE: f32 = 4.0;

pub(crate) fn change(s: &mut Session, params: &Params, mode: i8) -> Result<(), FmError> {
    if !params.is_null() {
        let object = params
            .as_object()
            .ok_or_else(|| FmError::InvalidParams("expected {pane?: number}".into()))?;
        if object.keys().any(|key| key != "pane") {
            return Err(FmError::InvalidParams("expected {pane?: number}".into()));
        }
        if object.get("pane").is_some_and(|p| p.as_u64().is_none()) {
            return Err(FmError::InvalidParams(
                "pane must be a non-negative integer".into(),
            ));
        }
    }
    let pane = s.content_pane(params)?;
    let slot = s
        .contents
        .slots
        .entry(pane)
        .or_insert_with(ContentSlot::new);
    slot.pane_mut().scale = match mode {
        1 | -1 => fm_layout::zoom_step(slot.pane().scale, mode, MIN_SCALE, MAX_SCALE),
        _ => 1.0,
    };
    Ok(())
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "content.scale.in",
            label: "Zoom Content In",
            menu: &["View", "Content Controls", "Zoom In"],
            shortcut: Some("Ctrl+="),
            params: "{pane?: number}",
            enabled: has_content,
            run: |s, p| change(s, p, 1),
        },
        CommandSpec {
            id: "content.scale.out",
            label: "Zoom Content Out",
            menu: &["View", "Content Controls", "Zoom Out"],
            shortcut: Some("Ctrl+-"),
            params: "{pane?: number}",
            enabled: has_content,
            run: |s, p| change(s, p, -1),
        },
        CommandSpec {
            id: "content.scale.reset",
            label: "Reset Content Zoom",
            menu: &["View", "Content Controls", "Reset Zoom"],
            shortcut: Some("Ctrl+0"),
            params: "{pane?: number}",
            enabled: has_content,
            run: |s, p| change(s, p, 0),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_layout::PaneKind;
    use serde_json::json;

    #[test]
    fn zoom_is_pane_local_bounded_and_rejects_bad_params() {
        let mut s = Session::new().expect("session");
        let first = s.layout.focused();
        s.layout.state_mut(first).expect("pane").kind = PaneKind::Content;
        s.dispatch("pane.split.horizontal", &Params::Null)
            .expect("split");
        let second = s.layout.focused();
        s.layout.state_mut(second).expect("pane").kind = PaneKind::Content;
        for id in [
            "content.scale.in",
            "content.scale.out",
            "content.scale.reset",
        ] {
            for bad in [
                json!("x"),
                json!([]),
                json!({"pane": -1}),
                json!({"scale": 100}),
                json!({"pane": 999999}),
            ] {
                assert!(s.dispatch(id, &bad).is_err());
            }
        }
        let global = s.prefs.zoom;
        for _ in 0..50 {
            s.dispatch("content.scale.in", &json!({"pane": first}))
                .expect("zoom");
        }
        assert_eq!(s.content_slot(first).expect("slot").pane().scale, MAX_SCALE);
        assert_eq!(s.content_slot(second).map_or(1.0, |s| s.pane().scale), 1.0);
        assert_eq!(s.prefs.zoom, global);
        for _ in 0..50 {
            s.dispatch("content.scale.out", &json!({"pane": first}))
                .expect("zoom");
        }
        assert_eq!(s.content_slot(first).expect("slot").pane().scale, MIN_SCALE);
        s.dispatch("content.scale.reset", &json!({"pane": first}))
            .expect("reset");
        assert_eq!(s.content_slot(first).expect("slot").pane().scale, 1.0);
    }
}
