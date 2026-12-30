//! The workspace tool dock (capability `workspaces`): Git, Terminal and Jobs in a strip below
//! the panes. They open there whatever the panes themselves show.
//! Hiding or switching tools stops nothing: the panes and their shells live on.

use fm_layout::{DockTool, MAX_DOCK_HEIGHT, MIN_DOCK_HEIGHT, PaneState};
use fm_vfs::{FmError, VfsUri};

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

impl Session {
    /// Choose `tool` on the dock strip.
    fn dock_choose(&mut self, tool: DockTool) -> Result<(), FmError> {
        if self.layout.dock.showing() == Some(tool) {
            self.layout.collapse_dock();
            return Ok(());
        }
        self.dock_pane(tool)?;
        self.layout.expand_dock(tool);
        Ok(())
    }

    /// Make sure the dock has its pane for `tool`; nothing changes when it cannot be made.
    fn dock_pane(&mut self, tool: DockTool) -> Result<(), FmError> {
        if tool.kind().is_none() || self.layout.dock.pane(tool).is_some() {
            return Ok(());
        }
        let state = PaneState::new_rooted(crate::workspace::home_location(), VfsUri::root_file());
        let pane = self.layout.add_dock_pane(tool, state)?;
        if tool == DockTool::Terminal
            && let Err(err) = self.ensure_terminal(pane)
        {
            self.layout.close(pane)?;
            return Err(err);
        }
        Ok(())
    }

    /// Keep the dock on screen in every workspace, or give it back to one.
    fn dock_pin(&mut self, on: bool) -> Result<(), FmError> {
        if on == self.layout.dock.pinned() {
            return Ok(());
        }
        let active = self.workspaces.active;
        if on {
            self.layout.pin_dock();
            self.workspaces.dock_home = self.workspaces.tabs.get(active).map(|t| t.uid);
            return Ok(());
        }
        // It stays in this workspace.
        if self.layout.unpin_dock() {
            return Ok(());
        }
        // This workspace has a terminal or Git panel of its own, which comes back; the pinned
        // one returns to where it was pinned. Nothing is ended.
        let home = self.workspaces.dock_home;
        let home = self
            .workspaces
            .tabs
            .iter_mut()
            .find(|t| Some(t.uid) == home)
            .and_then(|t| Some((t.layout.as_mut()?, t.name.clone())));
        let Some((layout, name)) = home else {
            return Err(FmError::Unsupported(
                "this workspace has its own terminal or Git panel in the dock; switch this off from another workspace",
            ));
        };
        if let Some(dock) = self.layout.lift_dock() {
            layout.land_dock(dock);
            layout.unpin_dock();
        }
        self.info = Some((
            format!("The tool dock went back to {name}"),
            std::time::Instant::now(),
        ));
        self.restore_dock();
        Ok(())
    }

    /// Pin the dock again that was pinned when the app closed, with its tool and height but
    /// closed, as every dock is at the start. Call before the workspaces open.
    pub fn dock_startup(&mut self) {
        if let Some(mut dock) = self.prefs.pinned_dock.clone() {
            dock.open = false;
            self.layout.pin_restored(dock);
        }
    }

    /// Keep the pinned dock in the preferences, as it is now.
    pub(crate) fn dock_remember(&mut self) {
        let dock = &self.layout.dock;
        let now = dock.pinned().then(|| dock.shape());
        if self.prefs.pinned_dock != now {
            self.prefs.pinned_dock = now;
        }
    }

    /// Give a restored open dock its pane, without taking the focus. False when the tool is
    /// not available here: the dock is collapsed then.
    pub(crate) fn dock_restore(&mut self) -> bool {
        let Some(tool) = self.layout.dock.showing() else {
            return true;
        };
        match self.dock_pane(tool) {
            Ok(()) => true,
            Err(err) => {
                self.layout.collapse_dock();
                self.notice = Some(format!("{} could not open: {err}", tool.label()));
                false
            }
        }
    }
}

fn no_params(p: &Params) -> Result<(), FmError> {
    match object(p)? {
        Some(map) if !map.is_empty() => {
            Err(FmError::InvalidParams("takes no parameters".to_string()))
        }
        _ => Ok(()),
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "dock.git",
            label: "Git Panel",
            menu: &["View", "Tool Dock", "Git"],
            shortcut: None,
            params: "none (shows or hides Git in the dock)",
            enabled: |_| true,
            run: |s, p| {
                no_params(p)?;
                s.dock_choose(DockTool::Git)
            },
        },
        CommandSpec {
            id: "dock.terminal",
            label: "Terminal Panel",
            menu: &["View", "Tool Dock", "Terminal"],
            shortcut: None,
            params: "none (shows or hides a terminal in the dock)",
            enabled: |_| true,
            run: |s, p| {
                no_params(p)?;
                s.dock_choose(DockTool::Terminal)
            },
        },
        CommandSpec {
            id: "dock.jobs",
            label: "Jobs Panel",
            menu: &["View", "Tool Dock", "Jobs"],
            shortcut: None,
            params: "none (shows or hides jobs and messages in the dock)",
            enabled: |_| true,
            run: |s, p| {
                no_params(p)?;
                s.dock_choose(DockTool::Jobs)
            },
        },
        CommandSpec {
            id: "dock.collapse",
            label: "Hide Tool Dock",
            menu: &["View", "Tool Dock", "Hide"],
            shortcut: None,
            params: "none",
            enabled: |s| s.layout.dock.open,
            run: |s, p| {
                no_params(p)?;
                if s.layout.dock.open {
                    s.layout.collapse_dock();
                }
                Ok(())
            },
        },
        CommandSpec {
            id: "dock.pin",
            label: "Keep Tool Dock Open in All Workspaces",
            menu: &["View", "Tool Dock", "Keep Open in All Workspaces"],
            shortcut: None,
            params: "{on?: bool (default: toggle)}",
            enabled: |s| s.layout.dock.open || s.layout.dock.pinned(),
            run: |s, p| {
                let on = match object(p)?.and_then(|m| m.get("on")) {
                    None => !s.layout.dock.pinned(),
                    Some(on) => on
                        .as_bool()
                        .ok_or_else(|| FmError::InvalidParams("on: true or false".to_string()))?,
                };
                s.dock_pin(on)
            },
        },
        CommandSpec {
            id: "dock.resize",
            label: "Resize Tool Dock",
            menu: &["View", "Tool Dock", "Resize"],
            shortcut: None,
            params: "{height: number (120-2000 points)}",
            enabled: |s| s.layout.dock.open,
            run: |s, p| {
                let height = object(p)?
                    .and_then(|m| m.get("height"))
                    .and_then(Params::as_f64)
                    .map(|h| h as f32)
                    .filter(|h| (MIN_DOCK_HEIGHT..=MAX_DOCK_HEIGHT).contains(h))
                    .ok_or_else(|| {
                        FmError::InvalidParams(format!(
                            "height: {MIN_DOCK_HEIGHT} to {MAX_DOCK_HEIGHT}"
                        ))
                    })?;
                s.layout.dock.set_height(height);
                Ok(())
            },
        },
    ]
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use fm_layout::PaneKind;
    use serde_json::json;

    fn run(s: &mut Session, id: &str) {
        s.dispatch(id, &Params::Null).expect(id);
    }

    /// Close the first tab, "Work", and open it from the saved list.
    fn open_again(s: &mut Session) {
        run(s, "workspace.new");
        s.workspace_close_now(0).expect("close");
        s.dispatch("workspace.open", &json!({"name": "Work"}))
            .expect("open");
    }

    /// Whatever folder the panes show; a terminal in a pane follows them.
    #[cfg(target_os = "linux")]
    #[test]
    fn the_dock_terminal_starts_in_the_home_folder() {
        let tmp = tempfile::tempdir().expect("tmp");
        let dir = tmp.path().canonicalize().expect("dir");
        let home = crate::goto_cmds::home_dir().expect("home");
        let home = std::path::Path::new(&home).canonicalize().expect("home");
        let mut s = Session::new().expect("session");
        let files = s.layout.focused();
        let uri = VfsUri::parse(&dir.to_string_lossy()).expect("uri");
        s.layout.state_mut(files).expect("pane").navigate(uri);
        s.note_files_dir();
        let cwd = |s: &Session, pane| {
            let dir = s.terminal(pane).and_then(|t| t.cwd()).expect("folder");
            std::path::PathBuf::from(dir).canonicalize().expect("cwd")
        };
        run(&mut s, "dock.terminal");
        assert_eq!(cwd(&s, s.layout.focused()), home);
        run(&mut s, "dock.terminal");
        s.dispatch("pane.open", &json!({"kind": "terminal"}))
            .expect("pane");
        assert_eq!(cwd(&s, s.layout.focused()), dir);
    }

    #[test]
    fn a_tool_opens_below_the_panes_and_closes_again() {
        let mut s = Session::new().expect("session");
        run(&mut s, "pane.split.horizontal");
        let (tree, focused) = (s.layout.root.clone(), s.layout.focused());
        run(&mut s, "dock.git");
        assert_eq!(s.focused_kind(), Some(PaneKind::Git));
        assert_eq!(s.layout.root, tree, "the splits stay");
        // Another tool takes its place; its pane stays.
        run(&mut s, "dock.jobs");
        assert_eq!(s.layout.dock.showing(), Some(DockTool::Jobs));
        assert_eq!(s.layout.focused(), focused);
        assert!(s.layout.dock.pane(DockTool::Git).is_some());
        run(&mut s, "dock.jobs");
        assert!(!s.layout.dock.open);
        assert_eq!(s.layout.focused(), focused);
        assert!(!s.command_enabled("dock.collapse"));
    }

    #[test]
    fn collapsing_keeps_the_shell_and_reopening_shows_the_same_one() {
        let mut s = Session::new().expect("session");
        let files = s.layout.focused();
        run(&mut s, "dock.terminal");
        let pane = s.layout.focused();
        assert_eq!(s.pane_kind(pane), Some(PaneKind::Terminal));
        assert!(s.terminal(pane).is_some());
        run(&mut s, "dock.terminal");
        assert_eq!(s.layout.focused(), files);
        assert!(s.terminal(pane).is_some(), "the shell runs on");
        run(&mut s, "dock.git");
        assert!(s.terminal(pane).is_some());
        // Another workspace has its own dock.
        run(&mut s, "workspace.new");
        assert!(!s.layout.dock.open);
        assert!(s.terminal(pane).is_some());
        s.dispatch("workspace.switch", &json!({"n": 1}))
            .expect("back");
        run(&mut s, "dock.terminal");
        assert_eq!(s.layout.focused(), pane, "no second shell");
        assert_eq!(s.terminals.len(), 1);
        // Closing the pane ends it, with one pane in the tree too.
        run(&mut s, "pane.close");
        assert!(s.terminal(pane).is_none() && !s.layout.dock.open);
        assert_eq!(s.layout.focused(), files);
    }

    /// Capability `workspaces`: a pinned dock is on screen in every workspace, its shell runs
    /// on, and no workspace counts as changed by it.
    #[test]
    fn a_pinned_dock_stays_open_in_every_workspace() {
        let mut s = Session::new().expect("session");
        s.dispatch("workspace.save", &json!({"name": "Work"}))
            .expect("save");
        assert!(!s.command_enabled("dock.pin"), "nothing to pin");
        run(&mut s, "dock.terminal");
        let shell = s.layout.focused();
        run(&mut s, "workspace.save");
        run(&mut s, "dock.pin");
        assert!(s.workspace_unsaved().is_empty(), "pinning is no change");
        run(&mut s, "workspace.new");
        assert_eq!(s.layout.dock.open_pane(), Some(shell));
        assert!(s.terminal(shell).is_some());
        assert_eq!(s.focused_kind(), Some(PaneKind::Files));
        assert!(s.workspace_unsaved().is_empty());
        // Another tool and a collapsed dock move along as well.
        run(&mut s, "dock.git");
        s.dispatch("workspace.switch", &json!({"n": 1}))
            .expect("back");
        assert_eq!(s.layout.dock.showing(), Some(DockTool::Git));
        run(&mut s, "dock.collapse");
        s.dispatch("workspace.switch", &json!({"n": 2}))
            .expect("second");
        assert!(!s.layout.dock.open);
        run(&mut s, "dock.terminal");
        assert_eq!(s.layout.focused(), shell, "the same shell");
        assert_eq!(s.terminals.len(), 1);
        // Closing workspaces, the last one too, leaves it alone.
        s.workspace_close_now(1).expect("close");
        assert_eq!(s.layout.dock.open_pane(), Some(shell));
        s.workspace_close_now(0).expect("close the last");
        assert_eq!(s.layout.dock.open_pane(), Some(shell));
        assert!(s.terminal(shell).is_some());
        // Unpinned it belongs to the workspace it is in.
        run(&mut s, "dock.pin");
        run(&mut s, "workspace.new");
        assert!(!s.layout.dock.open);
        assert!(s.terminal(shell).is_some());
    }

    #[test]
    fn unpinning_over_a_terminal_of_the_workspace_ends_neither() {
        let mut s = Session::new().expect("session");
        run(&mut s, "dock.terminal");
        let own = s.layout.focused();
        run(&mut s, "workspace.new");
        run(&mut s, "dock.terminal");
        let pinned = s.layout.focused();
        run(&mut s, "dock.pin");
        s.dispatch("workspace.switch", &json!({"n": 1}))
            .expect("first");
        assert_eq!(s.layout.dock.open_pane(), Some(pinned));
        run(&mut s, "dock.pin");
        assert_eq!(s.layout.dock.open_pane(), Some(own));
        assert!(s.info.is_some(), "says where the other went");
        assert_eq!(s.terminals.len(), 2);
        s.dispatch("workspace.switch", &json!({"n": 2}))
            .expect("second");
        assert_eq!(s.layout.dock.open_pane(), Some(pinned));
        assert!(!s.layout.dock.pinned());
        // Its workspace is gone: refused, and both still run.
        run(&mut s, "dock.pin");
        s.workspace_close_now(1).expect("close");
        assert!(s.dispatch("dock.pin", &json!({"on": false})).is_err());
        assert_eq!(s.layout.dock.open_pane(), Some(pinned));
        assert_eq!(s.terminals.len(), 2);
    }

    #[test]
    fn a_pinned_dock_is_pinned_but_closed_after_a_restart() {
        let mut s = Session::new().expect("session");
        s.dispatch("workspace.save", &json!({"name": "Work"}))
            .expect("save");
        run(&mut s, "workspace.startup");
        run(&mut s, "dock.terminal");
        run(&mut s, "workspace.save");
        let text = s.workspace_tick().expect("file");
        run(&mut s, "dock.git");
        run(&mut s, "dock.pin");
        s.dispatch("dock.resize", &json!({"height": 300}))
            .expect("height");
        s.poll();
        let prefs = s.prefs.clone();
        let mut t = Session::new().expect("session");
        t.prefs = prefs;
        t.dock_startup();
        assert!(t.workspace_startup(&text).is_none());
        assert!(t.layout.dock.pinned());
        assert!(!t.layout.dock.open, "closed at the start");
        assert_eq!(t.layout.dock.tool, Some(DockTool::Git));
        assert_eq!(t.layout.dock.height(), 300.0);
        assert!(t.terminals.is_empty(), "nothing started");
        assert!(t.workspace_unsaved().is_empty());
        run(&mut t, "dock.git");
        run(&mut t, "workspace.new");
        assert_eq!(t.layout.dock.showing(), Some(DockTool::Git), "pinned");
        run(&mut t, "dock.pin");
        t.poll();
        assert_eq!(t.prefs.pinned_dock, None);
    }

    #[test]
    fn the_dock_opens_its_own_tool_beside_one_in_a_pane() {
        for (kind, id, tool) in [
            ("terminal", "dock.terminal", DockTool::Terminal),
            ("git", "dock.git", DockTool::Git),
        ] {
            let mut s = Session::new().expect("session");
            s.dispatch("pane.open", &json!({ "kind": kind }))
                .expect(kind);
            let (split, panes) = (s.layout.focused(), s.layout.panes());
            let shells = s.terminals.len();
            run(&mut s, id);
            assert_eq!(s.layout.dock.showing(), Some(tool));
            let docked = s.layout.focused();
            assert_ne!(docked, split);
            assert_eq!(s.layout.panes(), panes, "the panes stay");
            run(&mut s, id);
            assert!(!s.layout.dock.open);
            assert_eq!(s.layout.focused(), split, "back where the focus was");
            run(&mut s, id);
            assert_eq!(s.layout.focused(), docked, "the same one again");
            assert!(s.terminals.len() <= shells + 1);
        }
    }

    #[test]
    fn the_dock_is_saved_per_workspace_and_closed_at_the_start() {
        let mut s = Session::new().expect("session");
        s.dispatch("workspace.save", &json!({"name": "Work"}))
            .expect("save");
        run(&mut s, "workspace.startup");
        run(&mut s, "dock.git");
        assert_eq!(s.workspace_unsaved().len(), 1, "an open dock is set-up");
        run(&mut s, "dock.git");
        assert!(
            s.workspace_unsaved().is_empty(),
            "collapsed again: no change"
        );
        run(&mut s, "dock.git");
        s.dispatch("dock.resize", &json!({"height": 300}))
            .expect("height");
        run(&mut s, "workspace.save");
        let text = s.workspace_tick().expect("file");
        assert!(!text.contains("\"Git\",\"location\""), "no pane saved");

        let mut t = Session::new().expect("session");
        assert!(t.workspace_startup(&text).is_none());
        assert!(!t.layout.dock.open, "closed at the start");
        assert_eq!(t.layout.dock.tool, Some(DockTool::Git));
        assert_eq!(t.layout.dock.height(), 300.0);
        assert_eq!(t.layout.all_panes(), t.layout.panes());
        assert!(t.workspace_unsaved().is_empty(), "that is no change");
        // Opened later on, it is as it was saved.
        open_again(&mut t);
        assert_eq!(t.layout.dock.showing(), Some(DockTool::Git));
        let pane = t.layout.dock.open_pane().expect("a new pane");
        assert_eq!(t.pane_kind(pane), Some(PaneKind::Git));
        assert_eq!(t.focused_kind(), Some(PaneKind::Files), "focus stays");
        assert!(t.workspace_unsaved().is_empty());

        // A tool this version does not have: collapsed, and still not changed.
        let other = text.replace("\"tool\":\"Git\"", "\"tool\":\"Chat\"");
        assert_ne!(other, text);
        let mut t = Session::new().expect("session");
        assert!(t.workspace_startup(&other).is_none());
        assert!(!t.layout.dock.open);
        assert!(t.workspace_unsaved().is_empty());
        // Files from before the dock.
        assert!(text.contains("\"dock\""));
        let old = text.replace("\"dock\"", "\"unknown\"");
        let mut t = Session::new().expect("session");
        assert!(t.workspace_startup(&old).is_none());
        assert_eq!(t.layout.dock.showing(), None);
    }

    #[cfg(not(windows))]
    #[test]
    fn a_terminal_that_cannot_start_leaves_the_dock_collapsed() {
        let mut s = Session::new().expect("session");
        s.dispatch("workspace.save", &json!({"name": "Work"}))
            .expect("save");
        run(&mut s, "workspace.startup");
        run(&mut s, "dock.terminal");
        run(&mut s, "workspace.save");
        let text = s.workspace_tick().expect("file");
        let no_shell = || {
            let mut t = Session::new().expect("session");
            // Only Windows has it.
            t.prefs.terminal_shell = crate::prefs::TerminalShell::Cmd;
            t
        };
        let mut t = no_shell();
        assert!(t.workspace_startup(&text).is_none());
        assert!(t.notice.is_none(), "not tried at the start");
        open_again(&mut t);
        assert!(!t.layout.dock.open);
        assert!(t.notice.is_some());
        assert_eq!(t.layout.all_panes(), t.layout.panes());
        assert!(t.workspace_unsaved().is_empty());

        let mut t = no_shell();
        let before = t.layout.focused();
        assert!(t.dispatch("dock.terminal", &Params::Null).is_err());
        assert_eq!(t.layout.focused(), before);
        assert!(!t.layout.dock.open);
    }

    #[test]
    fn a_dock_pane_keeps_its_kind_and_panes_open_beside_the_tree() {
        let mut s = Session::new().expect("session");
        run(&mut s, "dock.git");
        let git = s.layout.focused();
        let bad = json!({"kind": "files", "pane": git});
        assert!(s.dispatch("pane.kind.set", &bad).is_err());
        assert_eq!(s.pane_kind(git), Some(PaneKind::Git));
        run(&mut s, "git.panel.show");
        assert_eq!(s.layout.panes().len(), 1, "the dock's Git pane is used");
        s.dispatch("pane.open", &json!({"kind": "files"}))
            .expect("open");
        assert_eq!(s.layout.panes().len(), 2);
        assert_eq!(s.focused_kind(), Some(PaneKind::Files));
        assert_eq!(s.layout.dock.showing(), Some(DockTool::Git));
    }

    #[test]
    fn bad_params_change_nothing() {
        let mut s = Session::new().expect("session");
        run(&mut s, "dock.jobs");
        for bad in [json!(5), json!([1]), json!({"on": "yes"})] {
            assert!(s.dispatch("dock.pin", &bad).is_err(), "{bad}");
        }
        assert!(!s.layout.dock.pinned());
        run(&mut s, "dock.jobs");
        for id in ["dock.git", "dock.terminal", "dock.jobs", "dock.collapse"] {
            for bad in [json!(5), json!([1]), json!({"x": 1})] {
                assert!(s.dispatch(id, &bad).is_err(), "{id} {bad}");
            }
        }
        assert!(!s.layout.dock.open);
        run(&mut s, "dock.jobs");
        let height = s.layout.dock.height();
        for bad in [
            json!(null),
            json!({}),
            json!({"height": "tall"}),
            json!({"height": 3}),
            json!({"height": 1e30}),
        ] {
            assert!(s.dispatch("dock.resize", &bad).is_err(), "{bad}");
        }
        assert_eq!(s.layout.dock.height(), height);
    }
}
