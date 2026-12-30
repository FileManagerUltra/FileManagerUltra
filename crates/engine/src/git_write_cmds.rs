//! `git.*` commands of the commit panel (capability `git-commit`): check, select, stage,
//! unstage, commit, push, rollback, amend.
//!
//! Nothing here runs git itself: each command validates its parameters, then asks the
//! session to start a job. Bad parameters return an error before any process exists.

use std::path::PathBuf;

use fm_layout::{Axis, PaneId, PaneKind};
use fm_vfs::{FmError, VfsUri};

use crate::file_cmds::object;
use crate::git_panel::Group;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

pub(crate) type Obj = serde_json::Map<String, serde_json::Value>;

pub(crate) fn bad(message: &str) -> FmError {
    FmError::InvalidParams(message.to_string())
}

fn field<'a>(map: Option<&'a Obj>, name: &str) -> Option<&'a Params> {
    map.and_then(|m| m.get(name)).filter(|v| !v.is_null())
}

pub(crate) fn flag(map: Option<&Obj>, name: &str) -> Result<Option<bool>, FmError> {
    match field(map, name) {
        None => Ok(None),
        Some(v) => v
            .as_bool()
            .map(Some)
            .ok_or_else(|| bad(&format!("{name} must be true or false"))),
    }
}

pub(crate) fn text<'a>(map: Option<&'a Obj>, name: &str) -> Result<Option<&'a str>, FmError> {
    match field(map, name) {
        None => Ok(None),
        Some(v) => v
            .as_str()
            .map(Some)
            .ok_or_else(|| bad(&format!("{name} must be a string"))),
    }
}

pub(crate) fn paths(map: Option<&Obj>) -> Result<Option<Vec<String>>, FmError> {
    let Some(value) = field(map, "paths") else {
        return Ok(None);
    };
    let list = value
        .as_array()
        .ok_or_else(|| bad("paths must be a list"))?;
    if list.len() > fm_git::exec::MAX_ARGS {
        return Err(bad("too many paths"));
    }
    list.iter()
        .map(|v| {
            let path = v.as_str().ok_or_else(|| bad("paths must be strings"))?;
            fm_git::exec::check_path(path).map_err(|e| bad(&e.to_string()))?;
            Ok(path.to_string())
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

fn group(map: Option<&Obj>) -> Result<Group, FmError> {
    let name = text(map, "group")?.ok_or_else(|| bad("group is required"))?;
    Group::parse(name)
        .ok_or_else(|| bad("group must be conflicts, staged, changes, unversioned or ignored"))
}

/// The repository to act on: the `repo` parameter (a repository already open) or the one
/// the Git pane shows.
pub(crate) fn repo(s: &mut Session, map: Option<&Obj>) -> Result<PathBuf, FmError> {
    match text(map, "repo")? {
        Some(path) => s.git_known_repo(path),
        None => s
            .git_active_repo()
            .ok_or_else(|| FmError::NotFound("no git repository to work on".to_string())),
    }
}

pub(crate) fn git_on(s: &Session) -> bool {
    s.prefs.git_enabled
}

/// Paths to act on: the ones named, else what is checked on `staged`'s side.
fn paths_or_checked(
    s: &Session,
    root: &std::path::Path,
    map: Option<&Obj>,
    staged: bool,
) -> Result<Vec<String>, FmError> {
    match paths(map)? {
        Some(list) => Ok(list),
        None => {
            let list = s
                .git_panel
                .get(root)
                .map(|p| p.checked_paths(staged))
                .unwrap_or_default();
            if list.is_empty() {
                Err(bad("no files are checked"))
            } else {
                Ok(list)
            }
        }
    }
}

/// `git.check {group, paths, on?, repo?}` — check or uncheck rows (default: check).
pub fn check() -> CommandSpec {
    CommandSpec {
        id: "git.check",
        label: "Check Git Rows",
        menu: &["Git", "Check Rows"],
        shortcut: None,
        params: "{group: \"staged\"|\"changes\"|\"unversioned\", paths: [string], on?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let group = group(map)?;
            let list = paths(map)?.ok_or_else(|| bad("paths are required"))?;
            let on = flag(map, "on")?.unwrap_or(true);
            let root = repo(s, map)?;
            s.git_panel_check(&root, group.is_staged(), &list, on);
            Ok(())
        },
    }
}

/// `git.select {group, path, repo?}` — the row whose diff the Content shows; no `path`
/// clears it.
pub fn select() -> CommandSpec {
    CommandSpec {
        id: "git.select",
        label: "Select Git Row",
        menu: &["Git", "Select Row"],
        shortcut: None,
        params: "{group?: string, path?: string, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let root = repo(s, map)?;
            let row = match text(map, "path")? {
                None => None,
                Some(path) => {
                    fm_git::exec::check_path(path).map_err(|e| bad(&e.to_string()))?;
                    Some((group(map)?.is_staged(), path.into()))
                }
            };
            s.git_panel_select(&root, row);
            Ok(())
        },
    }
}

/// `git.add {paths?, repo?}` — put unversioned files under version control without
/// staging them (`git add --intent-to-add`), default the checked Unversioned rows.
pub fn add() -> CommandSpec {
    CommandSpec {
        id: "git.add",
        label: "Add Checked Files to Git",
        menu: &["Git", "Add"],
        shortcut: None,
        params: "{paths?: [string], repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let named = paths(map)?;
            let root = repo(s, map)?;
            let list = s.git_unversioned(&root, named);
            s.git_panel_add(&root, list)
        },
    }
}

/// `git.stage {paths?, force?, repo?}` — `git add` the paths, default the checked Changes,
/// Unversioned and Ignored rows. Ignored paths ask first unless `force` (`git add -f`).
pub fn stage() -> CommandSpec {
    CommandSpec {
        id: "git.stage",
        label: "Stage Checked Files",
        menu: &["Git", "Stage"],
        shortcut: None,
        params: "{paths?: [string], force?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let force = flag(map, "force")?.unwrap_or(false);
            let root = repo(s, map)?;
            let list = paths_or_checked(s, &root, map, false)?;
            s.git_panel_stage(&root, list, force)
        },
    }
}

/// `git.unstage {paths?, repo?}` — take the paths out of the index, default the checked
/// Staged rows.
pub fn unstage() -> CommandSpec {
    CommandSpec {
        id: "git.unstage",
        label: "Unstage Checked Files",
        menu: &["Git", "Unstage"],
        shortcut: None,
        params: "{paths?: [string], repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let root = repo(s, map)?;
            let list = paths_or_checked(s, &root, map, true)?;
            s.git_panel_unstage(&root, list)
        },
    }
}

fn commit_with(s: &mut Session, p: &Params, push: bool) -> Result<(), FmError> {
    let map = object(p)?;
    let root = repo(s, map)?;
    let message = match text(map, "message")? {
        Some(m) => m.to_string(),
        None => s
            .git_panel
            .get(&root)
            .map(|panel| panel.message.clone())
            .unwrap_or_default(),
    };
    let amend = match flag(map, "amend")? {
        Some(a) => a,
        None => s.git_panel.get(&root).is_some_and(|panel| panel.amend),
    };
    if let Some(reason) = s.git_write_block(&root) {
        return Err(bad(&reason));
    }
    s.git_panel_commit(&root, &message, amend, push)
}

/// `git.commit {message?, amend?, repo?}` — commit the index (hooks run).
pub fn commit() -> CommandSpec {
    CommandSpec {
        id: "git.commit",
        label: "Commit",
        menu: &["Git", "Commit"],
        shortcut: None,
        params: "{message?: string, amend?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| commit_with(s, p, false),
    }
}

/// `git.commit_push {message?, amend?, repo?}` — commit, then push (never forced).
pub fn commit_push() -> CommandSpec {
    CommandSpec {
        id: "git.commit_push",
        label: "Commit and Push",
        menu: &["Git", "Commit and Push"],
        shortcut: None,
        params: "{message?: string, amend?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| commit_with(s, p, true),
    }
}

/// `git.push {set_upstream?, repo?}` — push the branch; `set_upstream` confirms creating
/// the upstream branch.
pub fn push() -> CommandSpec {
    CommandSpec {
        id: "git.push",
        label: "Push",
        menu: &["Git", "Push"],
        shortcut: None,
        params: "{set_upstream?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let root = repo(s, map)?;
            let set_upstream = flag(map, "set_upstream")?.unwrap_or(false);
            s.git_panel_push(&root, set_upstream)
        },
    }
}

/// `git.rollback {paths?, confirm?, repo?}` — discard changes. Without `confirm` it only
/// asks; tracked files go back to HEAD, new files go to the trash.
pub fn rollback() -> CommandSpec {
    CommandSpec {
        id: "git.rollback",
        label: "Roll Back",
        menu: &["Git", "Roll Back"],
        shortcut: None,
        params: "{paths?: [string], confirm?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let root = repo(s, map)?;
            let confirmed = flag(map, "confirm")?.unwrap_or(false);
            let list = match paths(map)? {
                Some(list) => list,
                None => {
                    let mut all = s
                        .git_panel
                        .get(&root)
                        .map(|panel| {
                            let mut v = panel.checked_paths(false);
                            v.extend(panel.checked_paths(true));
                            v
                        })
                        .unwrap_or_default();
                    all.sort_unstable();
                    all.dedup();
                    all
                }
            };
            s.git_panel_rollback(&root, list, confirmed)
        },
    }
}

/// `git.amend {on?, repo?}` — amend the last commit instead of making a new one (toggles
/// without `on`).
pub fn amend() -> CommandSpec {
    CommandSpec {
        id: "git.amend",
        label: "Amend Last Commit",
        menu: &["Git", "Amend"],
        shortcut: None,
        params: "{on?: bool, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let root = repo(s, map)?;
            let on = match flag(map, "on")? {
                Some(on) => on,
                None => !s.git_panel.get(&root).is_some_and(|panel| panel.amend),
            };
            s.git_panel_amend(&root, on)
        },
    }
}

/// `git.dismiss {repo?}` — hide the last result or question.
pub fn dismiss() -> CommandSpec {
    CommandSpec {
        id: "git.dismiss",
        label: "Dismiss Git Message",
        menu: &["Git", "Dismiss Message"],
        shortcut: None,
        params: "{repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let root = repo(s, object(p)?)?;
            s.git_panel_dismiss(&root);
            Ok(())
        },
    }
}

/// `git.cancel {repo?}` — stop the running operation (git and the hooks it started).
pub fn cancel() -> CommandSpec {
    CommandSpec {
        id: "git.cancel",
        label: "Cancel Git Operation",
        menu: &["Git", "Cancel"],
        shortcut: None,
        params: "{repo?: string}",
        enabled: |s| git_on(s) && s.git_panel_busy(),
        run: |s, p: &Params| {
            let root = repo(s, object(p)?)?;
            s.git_panel_cancel(&root);
            Ok(())
        },
    }
}

/// `git.reveal {path, repo?}` — show a changed file in the latest Files pane.
pub fn reveal() -> CommandSpec {
    CommandSpec {
        id: "git.reveal",
        label: "Show in Files",
        menu: &["Git", "Show in Files"],
        shortcut: None,
        params: "{path: string, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let path = text(map, "path")?.ok_or_else(|| bad("path is required"))?;
            let root = repo(s, map)?;
            s.git_panel_reveal(&root, path)
        },
    }
}

/// `git.copy_path {path, repo?}` — put a row's path from the repository root on the
/// clipboard (`src/main.rs`), as `git` itself names it.
pub fn copy_path() -> CommandSpec {
    CommandSpec {
        id: "git.copy_path",
        label: "Copy Relative Path",
        menu: &["Git", "Copy Relative Path"],
        shortcut: None,
        params: "{path: string, repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let path = text(map, "path")?.ok_or_else(|| bad("path is required"))?;
            fm_git::exec::check_path(path).map_err(|e| bad(&e.to_string()))?;
            repo(s, map)?;
            crate::item_cmds::copy_text(s, vec![path.to_string()], "path");
            Ok(())
        },
    }
}

fn git_pane(s: &Session, map: Option<&Obj>) -> Result<PaneId, FmError> {
    let pane = match field(map, "pane") {
        None => s.layout.focused(),
        Some(v) => v
            .as_u64()
            .and_then(|n| PaneId::try_from(n).ok())
            .ok_or_else(|| bad("pane must be a pane number"))?,
    };
    match s.layout.state(pane) {
        Some(state) if state.kind == PaneKind::Git => Ok(pane),
        Some(_) => Err(bad("that pane is not a Git pane")),
        None => Err(FmError::NotFound(format!("pane {pane}"))),
    }
}

/// `git.collapse {group, on?, pane?}` — fold or unfold a group of a Git pane.
pub fn collapse() -> CommandSpec {
    CommandSpec {
        id: "git.collapse",
        label: "Fold Git Group",
        menu: &["Git", "Fold Group"],
        shortcut: None,
        params: "{group: string, on?: bool, pane?: number}",
        enabled: |_s| true,
        run: |s, p: &Params| {
            let map = object(p)?;
            let which = group(map)?;
            let on = flag(map, "on")?;
            let pane = git_pane(s, map)?;
            let state = s
                .layout
                .state_mut(pane)
                .ok_or_else(|| FmError::NotFound(format!("pane {pane}")))?;
            if which == Group::Ignored {
                let open = &mut state.git.ignored_open;
                *open = on.map_or(!*open, |folded| !folded);
            } else if let Some(slot) = state.git.collapsed.get_mut(which.index()) {
                *slot = on.unwrap_or(!*slot);
            }
            Ok(())
        },
    }
}

/// `git.pin {on?, pane?}` — keep a Git pane on the repository it shows now instead of
/// following the Files panes (toggles without `on`).
pub fn pin() -> CommandSpec {
    CommandSpec {
        id: "git.pin",
        label: "Pin Git Repository",
        menu: &["Git", "Pin Repository"],
        shortcut: None,
        params: "{on?: bool, pane?: number}",
        enabled: |s| {
            s.layout.visible_panes().into_iter().any(|id| {
                s.layout
                    .state(id)
                    .is_some_and(|st| st.kind == PaneKind::Git)
            })
        },
        run: |s, p: &Params| {
            let map = object(p)?;
            let pane = git_pane(s, map)?;
            let pinned = s
                .layout
                .state(pane)
                .is_some_and(|state| state.git.pinned.is_some());
            let on = flag(map, "on")?.unwrap_or(!pinned);
            let target = if on {
                match s.git_panel_target(pane) {
                    crate::git_panel::Target::Repo(root) => {
                        Some(VfsUri::parse(&root.to_string_lossy())?)
                    }
                    _ => {
                        s.info = Some((
                            "There is no repository to pin".to_string(),
                            std::time::Instant::now(),
                        ));
                        return Ok(());
                    }
                }
            } else {
                None
            };
            if let Some(state) = s.layout.state_mut(pane) {
                state.git.pinned = target;
            }
            Ok(())
        },
    }
}

/// `git.panel.show` — focus the Git pane, opening one beside the focused pane if needed.
pub fn show() -> CommandSpec {
    CommandSpec {
        id: "git.panel.show",
        label: "Git",
        menu: &["View", "Git"],
        shortcut: Some("Ctrl+Shift+G"),
        params: "none",
        enabled: |_s| true,
        run: |s, _p: &Params| {
            let existing = s.layout.visible_panes().into_iter().find(|id| {
                s.layout
                    .state(*id)
                    .is_some_and(|st| st.kind == PaneKind::Git)
            });
            if let Some(pane) = existing {
                return s.layout.focus_pane(pane);
            }
            let focused = s.layout.focused();
            // The Files pane that is focused now is what the new pane follows.
            let new = s.layout.split(focused, Axis::Vertical, 0.6)?;
            s.dispatch(
                "pane.kind.set",
                &serde_json::json!({"kind": "git", "pane": new}),
            )
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        show(),
        check(),
        select(),
        add(),
        stage(),
        unstage(),
        commit(),
        commit_push(),
        push(),
        rollback(),
        amend(),
        dismiss(),
        cancel(),
        reveal(),
        copy_path(),
        collapse(),
        pin(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn bad_parameters_fail_before_anything_starts() {
        let mut s = Session::new().expect("session");
        for (id, params) in [
            ("git.stage", json!({"paths": "a.txt"})),
            ("git.stage", json!({"paths": ["../etc/passwd"]})),
            ("git.stage", json!({"paths": [1]})),
            ("git.stage", json!({"repo": 5})),
            ("git.unstage", json!({"paths": ["/abs"]})),
            ("git.commit", json!({"message": 7})),
            ("git.commit", json!({"amend": "yes"})),
            ("git.push", json!({"set_upstream": 1})),
            ("git.rollback", json!({"paths": ["a\u{0}b"]})),
            ("git.check", json!({"group": "nope", "paths": []})),
            ("git.check", json!({"paths": ["a"]})),
            ("git.select", json!({"path": "a"})),
            ("git.reveal", json!({})),
            ("git.copy_path", json!({})),
            ("git.add", json!({"paths": "a"})),
            ("git.add", json!({"paths": ["../x"]})),
            ("git.add", json!({"repo": 3})),
            ("git.ignore", json!({"paths": "a"})),
            ("git.ignore", json!({"paths": ["../x"]})),
            ("git.ignore", json!({"paths": ["/etc/passwd"]})),
            ("git.ignore", json!({"paths": ["a\nb"]})),
            ("git.copy_path", json!({"path": "../etc/passwd"})),
            ("git.copy_path", json!({"path": 7})),
            ("git.collapse", json!({"group": "staged"})),
            ("git.pin", json!({"pane": 999})),
            ("git.stage", json!({"repo": "/not/open"})),
        ] {
            assert!(s.dispatch(id, &params).is_err(), "{id} {params}");
        }
        assert!(s.git_panel.get(std::path::Path::new("/not/open")).is_none());
    }

    #[test]
    fn nothing_is_checked_means_nothing_to_stage() {
        let mut s = Session::new().expect("session");
        assert!(s.dispatch("git.stage", &Params::Null).is_err());
        assert!(s.dispatch("git.commit_push", &Params::Null).is_err());
    }

    #[test]
    fn the_panel_command_opens_one_git_pane_and_focuses_it_again() {
        let mut s = Session::new().expect("session");
        let before = s.layout.panes().len();
        s.dispatch("git.panel.show", &Params::Null).expect("show");
        let panes = s.layout.panes();
        assert_eq!(panes.len(), before + 1);
        let git: Vec<_> = panes
            .iter()
            .filter(|id| {
                s.layout
                    .state(**id)
                    .is_some_and(|st| st.kind == PaneKind::Git)
            })
            .collect();
        assert_eq!(git.len(), 1);
        assert_eq!(s.layout.focused(), *git[0]);
        s.dispatch("pane.focus.next", &Params::Null).ok();
        s.dispatch("git.panel.show", &Params::Null)
            .expect("show again");
        assert_eq!(s.layout.panes().len(), before + 1, "no second pane");
        assert_eq!(s.layout.focused(), *git[0]);
    }

    #[test]
    fn groups_fold_and_the_pin_toggles_on_a_git_pane() {
        let mut s = Session::new().expect("session");
        s.dispatch("git.panel.show", &Params::Null).expect("show");
        let pane = s.layout.focused();
        s.dispatch("git.collapse", &json!({"group": "changes"}))
            .expect("fold");
        assert_eq!(
            s.layout.state(pane).expect("pane").git.collapsed,
            [false, true, false]
        );
        s.dispatch("git.collapse", &json!({"group": "changes", "on": false}))
            .expect("unfold");
        assert_eq!(
            s.layout.state(pane).expect("pane").git.collapsed,
            [false; 3]
        );
        // Ignored starts folded and has its own flag.
        let open = |s: &Session| s.layout.state(pane).expect("pane").git.ignored_open;
        assert!(!open(&s));
        s.dispatch("git.collapse", &json!({"group": "ignored"}))
            .expect("unfold ignored");
        assert!(open(&s));
        s.dispatch("git.collapse", &json!({"group": "ignored", "on": true}))
            .expect("fold ignored");
        assert!(!open(&s));
        assert_eq!(
            s.layout.state(pane).expect("pane").git.collapsed,
            [false; 3]
        );
    }
}
