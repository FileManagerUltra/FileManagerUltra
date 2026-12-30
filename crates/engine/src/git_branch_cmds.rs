//! `git.branches` (the Git pane's branch picker) and `git.switch` (check out a branch) —
//! capability `git-commit`, "Switch branch".

use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::git_write_cmds::{bad, flag, git_on, repo, text};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// `git.branches {open?, repo?}` — open or close the branch picker (toggles without `open`).
/// With no Git pane yet, one is opened first so the picker has somewhere to show.
pub fn branches() -> CommandSpec {
    CommandSpec {
        id: "git.branches",
        label: "Switch Branch…",
        menu: &["Git", "Switch Branch…"],
        shortcut: None,
        params: "{open?: bool, repo?: string}",
        enabled: |s| git_on(s),
        run: |s, p: &Params| {
            let map = object(p)?;
            let open = flag(map, "open")?;
            text(map, "repo")?;
            let has_pane = s.layout.visible_panes().into_iter().any(|id| {
                s.layout
                    .state(id)
                    .is_some_and(|st| st.kind == fm_layout::PaneKind::Git)
            });
            if !has_pane && open != Some(false) {
                s.dispatch("git.panel.show", &Params::Null)?;
            }
            let root = repo(s, map)?;
            s.git_panel_branches(&root, open);
            Ok(())
        },
    }
}

fn run_switch(s: &mut Session, p: &Params) -> Result<(), FmError> {
    let map = object(p)?;
    let branch = text(map, "branch")?.ok_or_else(|| bad("branch is required"))?;
    let create = flag(map, "create")?.unwrap_or(false);
    let stash = flag(map, "stash")?.unwrap_or(false);
    fm_git::branch::check_name(branch).map_err(|e| bad(&e.to_string()))?;
    let root = repo(s, map)?;
    s.git_panel_switch(&root, branch, create, stash)
}

/// `git.switch {branch, create?, stash?, repo?}` — check out `branch` (`origin/x` uses the
/// local `x` or creates a tracking branch); `create` makes a new branch at HEAD; `stash`
/// stashes local changes first and puts them back after.
pub fn switch() -> CommandSpec {
    CommandSpec {
        id: "git.switch",
        label: "Switch to Branch",
        menu: &["Git", "Switch to Branch"],
        shortcut: None,
        params: "{branch: string, create?: bool, stash?: bool, repo?: string}",
        enabled: |s| git_on(s) && !s.git_panel_busy(),
        run: run_switch,
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![branches(), switch()]
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use crate::git_panel::tests::{git, repo, session_in};

    #[test]
    fn bad_parameters_fail_before_anything_starts() {
        let t = repo();
        let (mut s, root) = session_in(t.path());
        let r = root.to_string_lossy().to_string();
        for bad in [
            json!(null),
            json!({"repo": r}),
            json!({"repo": r, "branch": 3}),
            json!({"repo": r, "branch": "-f"}),
            json!({"repo": r, "branch": "a..b"}),
            json!({"repo": r, "branch": "ok", "create": "yes"}),
            json!({"repo": r, "branch": "ok", "stash": 1}),
            json!({"repo": "/nowhere", "branch": "ok"}),
        ] {
            assert!(s.dispatch("git.switch", &bad).is_err(), "{bad}");
        }
        assert!(s.git_panel.get(&root).is_none_or(|p| p.busy.is_none()));
        for bad in [json!({"open": "x"}), json!({"repo": 5})] {
            assert!(s.dispatch("git.branches", &bad).is_err(), "{bad}");
        }
        git(t.path(), &["status"]);
    }
}
