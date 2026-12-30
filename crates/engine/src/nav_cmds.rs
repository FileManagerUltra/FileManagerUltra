//! Navigation commands: open, up, back, forward, refresh.

use fm_vfs::{FmError, VfsUri};

use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// The pane navigation acts on: the focused Files pane, or the one a focused Content pane shows.
pub(crate) fn nav_pane(s: &Session) -> fm_layout::PaneId {
    let focused = s.layout.focused();
    s.layout
        .content_target(focused)
        .filter(|_| {
            s.layout
                .state(focused)
                .is_some_and(|p| p.kind == fm_layout::PaneKind::Content)
        })
        .unwrap_or(focused)
}

fn focused_pane(s: &Session) -> Option<&fm_layout::PaneState> {
    s.layout
        .state(s.layout.focused())
        .filter(|p| p.kind.is_files())
}

/// Pull a `uri` string out of the untrusted params (`"…"` or `{"uri": "…"}`).
fn uri_param(params: &Params) -> Result<String, FmError> {
    if let Some(s) = params.as_str() {
        return Ok(s.to_string());
    }
    if let Some(map) = params.as_object()
        && let Some(s) = map.get("uri").and_then(|v| v.as_str())
    {
        return Ok(s.to_string());
    }
    Err(FmError::InvalidParams(
        "expected a uri string (or {\"uri\": string})".to_string(),
    ))
}

/// A navigation that did not start in the tree also expands the directory it lands on
/// (tree clicks toggle that node themselves).
fn expand_unless_tree_driven(pane: &mut fm_layout::PaneState) {
    if !pane.tree.active && pane.location != pane.tree.root {
        let loc = pane.location.clone();
        pane.tree.expand(loc);
    }
}

/// `nav.open` — navigate the focused pane (or the Files pane a focused Content pane shows) to a uri.
pub fn open() -> CommandSpec {
    CommandSpec {
        id: "nav.open",
        label: "Open",
        menu: &["Go", "Open…"],
        shortcut: None,
        params: "uri: string (absolute path or file:// uri)",
        enabled: |_s| true,
        run: |s, params: &Params| {
            let raw = uri_param(params)?;
            let to = VfsUri::parse(&raw)
                .map_err(|_| FmError::invalid_uri(format!("nav.open: {raw}")))?;
            if s.volumes.blocks(&to) {
                return Err(FmError::backend(
                    "devices",
                    "This volume is disconnected or being removed",
                ));
            }
            if s.needs_sftp_login_to(&to, true) || s.needs_login_to(&to, true) {
                return Ok(());
            }
            // A restored archive location mounts its archive again.
            crate::archive_cmds::ensure_registered(s, &to)?;
            // No backend → error before committing the location (no ghost "loading").
            s.backends.require(&to)?;
            {
                let target = nav_pane(s);
                let pane = s
                    .layout
                    .state_mut(target)
                    .ok_or_else(|| FmError::NotFound("focused pane".to_string()))?;
                pane.navigate(to.clone());
                expand_unless_tree_driven(pane);
            }
            s.note_visit(&to);
            s.ensure_read(to)?;
            Ok(())
        },
    }
}

/// `nav.up` — parent of the current location (no-op at the pane's tree root).
pub fn up() -> CommandSpec {
    CommandSpec {
        id: "nav.up",
        label: "Up",
        menu: &["Go", "Up"],
        shortcut: Some("Backspace"),
        params: "none",
        enabled: |s| {
            focused_pane(s).is_some_and(|p| {
                p.up_target().is_some() || crate::archive_cmds::up_from_root(&p.location).is_some()
            })
        },
        run: |s, _p: &Params| {
            // From an archive's root, Up leaves the archive with the cursor on it.
            let from_archive =
                focused_pane(s).and_then(|p| crate::archive_cmds::up_from_root(&p.location));
            let (target, reveal) = match from_archive {
                Some((dir, name)) => (dir, Some(name)),
                None => match focused_pane(s).and_then(|p| p.up_target()) {
                    Some(t) => (t, None),
                    None => return Ok(()), // at the root, or no pane: no-op
                },
            };
            crate::archive_cmds::ensure_registered(s, &target)?;
            s.backends.require(&target)?;
            let focused = s.layout.focused();
            if let Some(pane) = s.layout.state_mut(focused) {
                pane.navigate(target.clone());
                if reveal.is_some() {
                    pane.listing.reveal = reveal;
                }
                expand_unless_tree_driven(pane);
            }
            s.note_visit(&target);
            s.ensure_read(target)?;
            Ok(())
        },
    }
}

/// The pane `nav.back`/`nav.forward` act on: `{pane}` (a header button or the mouse's
/// back/forward button over it) or the focused pane.
fn history_pane(s: &Session, params: &Params) -> Result<fm_layout::PaneId, FmError> {
    let pane = match crate::file_cmds::object(params)?.and_then(|m| m.get("pane")) {
        None | Some(Params::Null) => return Ok(s.layout.focused()),
        Some(v) => v
            .as_u64()
            .ok_or_else(|| FmError::InvalidParams("pane must be a number".to_string()))?,
    };
    if s.layout.state(pane).is_none() {
        return Err(FmError::NotFound(format!("pane {pane}")));
    }
    Ok(pane)
}

/// One step through `pane`'s history; nothing happens at either end or on a pane that is
/// not a Files pane.
fn step(s: &mut Session, params: &Params, back: bool) -> Result<(), FmError> {
    let pane = history_pane(s, params)?;
    let moved = s
        .layout
        .state_mut(pane)
        .filter(|p| p.kind.is_files())
        .is_some_and(|p| {
            let moved = if back { p.go_back() } else { p.go_forward() };
            expand_unless_tree_driven(p);
            moved
        });
    if moved && let Some(loc) = s.layout.state(pane).map(|p| p.location.clone()) {
        s.note_visit(&loc);
        s.ensure_read(loc)?;
    }
    Ok(())
}

/// `nav.back` — step back in a pane's history (this session only; not saved).
pub fn back() -> CommandSpec {
    CommandSpec {
        id: "nav.back",
        label: "Back",
        menu: &["Go", "Back"],
        shortcut: Some("Alt+Left"),
        params: "{pane?: number} — default the focused pane",
        enabled: |s| focused_pane(s).is_some_and(|p| p.can_go_back()),
        run: |s, p: &Params| step(s, p, true),
    }
}

/// `nav.forward` — step forward in a pane's history.
pub fn forward() -> CommandSpec {
    CommandSpec {
        id: "nav.forward",
        label: "Forward",
        menu: &["Go", "Forward"],
        shortcut: Some("Alt+Right"),
        params: "{pane?: number} — default the focused pane",
        enabled: |s| focused_pane(s).is_some_and(|p| p.can_go_forward()),
        run: |s, p: &Params| step(s, p, false),
    }
}

/// `nav.refresh` — invalidate and re-read the focused pane's directory or an explicit folder.
pub fn refresh() -> CommandSpec {
    CommandSpec {
        id: "nav.refresh",
        label: "Refresh",
        menu: &["Go", "Refresh"],
        shortcut: Some("Ctrl+R"),
        params: "{uri?: string}",
        enabled: |_s| true,
        run: |s, params: &Params| {
            let explicit = crate::file_cmds::object(params)?
                .and_then(|m| m.get("uri"))
                .map(crate::file_cmds::parse_uri)
                .transpose()?;
            // A Content pane has no folder of its own: refresh the Files pane it shows.
            let pane = s.layout.focused();
            let pane = match s.layout.state(pane) {
                Some(st) if st.kind == fm_layout::PaneKind::Content => {
                    s.layout.content_target(pane).unwrap_or(pane)
                }
                _ => pane,
            };
            let loc = match explicit.or_else(|| s.layout.state(pane).map(|p| p.location.clone())) {
                Some(loc) => loc,
                None => return Ok(()),
            };
            s.backends.require(&loc)?;
            s.galleries.restart(&loc);
            s.refresh_read(loc)?;
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![open(), up(), back(), forward(), refresh()]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::registry::Params;
    use fm_testkit::MemFs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    fn mem_session() -> (Session, MemFs, VfsUri) {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/docs").expect("mkdirs");
        mem.mkdirs_str("/home/alice/pics").expect("mkdirs");
        mem.put_str("/home/alice/docs/a.txt", b"a").expect("put");
        s.backends.register(Arc::new(mem.clone()));
        let home = VfsUri::parse("/home/alice").expect("uri");
        s.layout.state_mut(1).expect("pane").location = home.clone();
        s.submit_read(home.clone()).expect("submit");
        (s, mem, home)
    }

    fn wait_ready(s: &mut Session, uri: &VfsUri) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            s.poll();
            if s.dirs.state(uri).is_ready() {
                return;
            }
            assert!(Instant::now() < deadline, "read never ready");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn opening_an_unconnected_smb_location_signs_in_instead_of_failing() {
        let (mut s, _mem, home) = mem_session();
        let share = VfsUri::parse("smb://192.168.0.50/media").expect("uri");
        (open().run)(&mut s, &Params::String(share.as_str())).expect("open signs in");
        let prompt = s.remote.login_prompt.as_ref().expect("login prompt");
        assert_eq!(prompt.host, "192.168.0.50");
        assert_eq!(prompt.uri, share);
        assert!(prompt.navigate, "lands on the share once connected");
        // The pane stays where it was until the connection lands.
        assert_eq!(s.layout.state(1).expect("pane").location, home);
        assert!(s.notice.is_none());
    }

    #[test]
    fn back_and_forward_act_on_the_given_pane_and_reject_bad_ones() {
        let (mut s, _mem, home) = mem_session();
        let (docs, pics) = (
            home.join("docs").expect("uri"),
            home.join("pics").expect("uri"),
        );
        (open().run)(&mut s, &Params::String(docs.to_string())).expect("docs");
        (open().run)(&mut s, &Params::String(pics.to_string())).expect("pics");
        let a = s.layout.focused();
        let b = s
            .layout
            .split(a, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        assert_eq!(s.layout.focused(), b);
        (back().run)(&mut s, &serde_json::json!({ "pane": a })).expect("back");
        assert_eq!(s.layout.state(a).expect("a").location, docs);
        assert_eq!(s.layout.state(b).expect("b").location, pics, "b stays");
        assert_eq!(s.layout.focused(), b, "focus stays");
        (forward().run)(&mut s, &serde_json::json!({ "pane": a })).expect("fwd");
        assert_eq!(s.layout.state(a).expect("a").location, pics);

        for bad in [
            serde_json::json!({ "pane": 999_999 }),
            serde_json::json!({ "pane": "one" }),
            serde_json::json!({ "pane": -1 }),
            serde_json::json!("junk"),
        ] {
            assert!((back().run)(&mut s, &bad).is_err(), "{bad}");
            assert!((forward().run)(&mut s, &bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn open_changes_location_and_loads_listing() {
        let (mut s, _mem, home) = mem_session();
        wait_ready(&mut s, &home);
        let docs = home.join("docs").expect("join");
        let params = Params::String(docs.to_string());
        (open().run)(&mut s, &params).expect("open");
        assert_eq!(s.layout.state(1).expect("pane").location, docs);
        wait_ready(&mut s, &docs);
        let (entries, _) = s.pane_view(1).expect("view");
        assert_eq!(entries.len(), 1, "a.txt");
    }

    #[test]
    fn open_expands_and_focuses_the_directory_in_the_tree() {
        let (mut s, _mem, home) = mem_session();
        let docs = home.join("docs").expect("uri");
        (open().run)(&mut s, &Params::String(docs.to_string())).expect("open");
        let pane = s.layout.state(s.layout.focused()).expect("pane");
        assert!(pane.tree.is_expanded(&docs));
        assert_eq!(pane.tree.focused.as_ref(), Some(&docs));
    }

    #[test]
    fn open_accepts_an_object_param_and_rejects_garbage() {
        let (mut s, _mem, _home) = mem_session();
        let mut map = serde_json::Map::new();
        map.insert("uri".to_string(), Params::String("/tmp".to_string()));
        (open().run)(&mut s, &Params::Object(map)).expect("open");
        assert_eq!(
            s.layout.state(1).expect("pane").location,
            VfsUri::parse("/tmp").expect("uri")
        );
        // Wrong types and junk strings are Err, never panic.
        assert!((open().run)(&mut s, &Params::Bool(true)).is_err());
        assert!((open().run)(&mut s, &Params::Number(3.into())).is_err());
        assert!((open().run)(&mut s, &Params::String("\u{0}:::".into())).is_err());
    }

    #[test]
    fn up_back_forward_walk_history() {
        let (mut s, _mem, home) = mem_session();
        wait_ready(&mut s, &home);
        let docs = home.join("docs").expect("join");
        let pics = home.join("pics").expect("join");
        (open().run)(&mut s, &Params::String(docs.to_string())).expect("open docs");
        (open().run)(&mut s, &Params::String(pics.to_string())).expect("open pics");
        assert!((back().enabled)(&s));
        (back().run)(&mut s, &Params::Null).expect("back");
        assert_eq!(s.layout.state(1).expect("pane").location, docs);
        assert!((forward().enabled)(&s));
        (forward().run)(&mut s, &Params::Null).expect("forward");
        assert_eq!(s.layout.state(1).expect("pane").location, pics);
        // Up from pics → home
        (up().run)(&mut s, &Params::Null).expect("up");
        assert_eq!(s.layout.state(1).expect("pane").location, home);
        // Back at the start of history: no-op, no error
        {
            let pane = s.layout.state_mut(1).expect("pane");
            while pane.go_back() {}
        }
        assert!(!(back().enabled)(&s));
        (back().run)(&mut s, &Params::Null).expect("noop back");
    }

    #[test]
    fn up_at_the_tree_root_is_a_disabled_noop() {
        let (mut s, _mem, home) = mem_session();
        // Root the pane at its location: up_target is None.
        s.layout.state_mut(1).expect("pane").tree = fm_layout::TreeState::new(home);
        assert!(!(up().enabled)(&s));
        (up().run)(&mut s, &Params::Null).expect("noop");
        assert_eq!(
            s.layout.state(1).expect("pane").location,
            VfsUri::parse("/home/alice").expect("uri")
        );
    }

    #[test]
    fn refresh_rereads_and_invalidates() {
        let (mut s, _mem, home) = mem_session();
        wait_ready(&mut s, &home);
        _mem.put_str("/home/alice/new.txt", b"n").expect("put");
        (refresh().run)(&mut s, &Params::Null).expect("refresh");
        wait_ready(&mut s, &home);
        let (entries, _) = s.pane_view(1).expect("view");
        assert_eq!(entries.len(), 3, "fresh listing includes new.txt");
    }

    #[test]
    fn refresh_in_a_content_pane_refreshes_the_files_pane_it_shows() {
        let (mut s, mem, home) = mem_session();
        wait_ready(&mut s, &home);
        let files = s.layout.focused();
        let content = s
            .layout
            .split(files, fm_layout::Axis::Horizontal, 0.5)
            .expect("split");
        let st = s.layout.state_mut(content).expect("state");
        st.kind = fm_layout::PaneKind::Content;
        st.location = VfsUri::parse("network:///").expect("uri");
        s.layout.focus_pane(content).expect("focus");
        mem.put_str("/home/alice/new.txt", b"n").expect("put");
        (refresh().run)(&mut s, &Params::Null).expect("refresh from preview");
        wait_ready(&mut s, &home);
        assert_eq!(s.dirs.entries(&home).expect("entries").len(), 3);
    }

    #[test]
    fn refresh_can_target_a_tree_folder_without_navigation() {
        let (mut s, mem, home) = mem_session();
        let docs = home.join("docs").expect("folder");
        mem.put_str("/home/alice/docs/new.txt", b"new")
            .expect("file");
        (refresh().run)(&mut s, &serde_json::json!({"uri": docs.to_string()})).expect("refresh");
        wait_ready(&mut s, &docs);
        assert!(
            s.dirs
                .entries(&docs)
                .expect("entries")
                .iter()
                .any(|e| e.name == "new.txt")
        );
        assert_eq!(s.layout.state(1).expect("pane").location, home);
        for bad in [
            serde_json::json!({"uri": 7}),
            serde_json::json!({"uri": ""}),
        ] {
            assert!((refresh().run)(&mut s, &bad).is_err());
        }
    }

    #[test]
    fn opening_an_unconnected_sftp_server_requests_login_without_moving_the_pane() {
        let mut s = Session::default();
        let before = s.layout.state(1).expect("pane").location.clone();
        let result = (open().run)(&mut s, &Params::String("sftp://host/dir".to_string()));
        assert!(result.is_ok());
        let prompt = s.remote.sftp_prompt.as_ref().expect("login dialog");
        assert!(prompt.navigate);
        assert_eq!(prompt.host, "host");
        assert_eq!(prompt.landing.as_ref().map(VfsUri::path_str), Some("/dir"));
        assert!(s.notice.is_none());
        assert_eq!(
            s.layout.state(1).expect("pane").location,
            before,
            "location must not move without a backend"
        );
    }

    /// A refresh is a reload, not a jump: the pane keeps its selection, its
    /// focused row, its scroll offset and the tree's expanded/focused/scroll
    /// state; only the cached entries are replaced.
    #[test]
    fn refresh_preserves_selection_focus_and_tree_state() {
        let (mut s, _mem, home) = mem_session();
        wait_ready(&mut s, &home);
        let docs = home.join("docs").expect("join");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.listing.select_only(Some("docs"), 1);
            pane.listing.scroll = 42.0;
            pane.tree.expand(docs.clone());
            pane.tree.focused = Some(docs.clone());
            pane.tree.scroll = 7.0;
        }
        (refresh().run)(&mut s, &Params::Null).expect("refresh");
        wait_ready(&mut s, &home);
        let pane = s.layout.state(1).expect("pane");
        assert!(pane.listing.is_selected("docs"), "selection survives");
        assert_eq!(pane.listing.focused_row, 1, "focused row survives");
        assert_eq!(pane.listing.scroll, 42.0, "scroll survives");
        assert!(pane.tree.is_expanded(&docs), "expansion survives");
        assert_eq!(
            pane.tree.focused.as_ref(),
            Some(&docs),
            "tree focus survives"
        );
        assert_eq!(pane.tree.scroll, 7.0, "tree scroll survives");
        assert_eq!(pane.location, home, "the location itself must not move");
    }

    /// Re-opening the current directory keeps the pane's place and does not
    /// push a duplicate history entry.
    #[test]
    fn reopening_the_current_directory_keeps_the_panes_place() {
        let (mut s, _mem, home) = mem_session();
        wait_ready(&mut s, &home);
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.listing.select_only(Some("docs"), 1);
            pane.listing.scroll = 42.0;
        }
        (open().run)(&mut s, &Params::String(home.to_string())).expect("reopen");
        let pane = s.layout.state(1).expect("pane");
        assert_eq!(pane.location, home);
        assert!(pane.listing.is_selected("docs"));
        assert_eq!(pane.listing.focused_row, 1);
        assert_eq!(pane.listing.scroll, 42.0);
        assert!(!pane.can_go_back(), "no duplicate history entry");
    }
}
