//! Branch switching from the Git pane (capability `git-commit`, "Switch branch").
//!
//! The switch runs the user's `git switch`, never a force or discard. It is tried plainly
//! first, so git carries local changes that fit the target branch. When git refuses
//! because files would be overwritten, the pane asks before stashing. A stash made here is
//! always put back: on the new branch after a switch, or on the old branch when the switch
//! did not happen.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use fm_git::RepoState;
use fm_git::branch::{check_name, overwritten};
use fm_vfs::FmError;

use crate::git_panel::{
    COMMIT, Confirm, OpKind, OpResult, QUICK, Runner, done, failed, step_failed,
};
use crate::jobs::JobLane;
use crate::session::Session;

/// What `git switch` is asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Plan {
    args: Vec<String>,
    /// The branch HEAD names afterwards.
    target: String,
}

impl Session {
    /// Open or close the branch picker of `root`'s panel (`None` toggles). Opening lists
    /// the branches on a worker.
    pub fn git_panel_branches(&mut self, root: &Path, open: Option<bool>) {
        let panel = self.git_panel.entry(root);
        let open = open.unwrap_or(!panel.picker);
        panel.picker = open;
        if !open {
            return;
        }
        panel.refs_error = None;
        let done = self.git_panel.refs_done.clone();
        let root: PathBuf = root.to_path_buf();
        self.jobs.submit(JobLane::Local, move |_ctx| {
            let listed = fm_git::refs::list(&root).map_err(|e| e.to_string());
            done.lock()
                .unwrap_or_else(|p| p.into_inner())
                .push((root, listed));
            Ok(())
        });
    }

    /// Apply finished branch listings; true when one landed.
    pub(crate) fn pump_git_refs(&mut self) -> bool {
        let listed = std::mem::take(
            &mut *self
                .git_panel
                .refs_done
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        let changed = !listed.is_empty();
        for (root, result) in listed {
            let panel = self.git_panel.entry(&root);
            match result {
                Ok(refs) => {
                    panel.refs = Some(Arc::new(refs));
                    panel.refs_error = None;
                }
                Err(e) => panel.refs_error = Some(e),
            }
        }
        changed
    }

    /// Check out `branch` in `root`: a local branch, a remote one (`origin/x`, through the
    /// local `x` or a new tracking branch) or, with `create`, a new branch at HEAD. With
    /// `stash`, local changes are stashed first and put back afterwards.
    pub fn git_panel_switch(
        &mut self,
        root: &Path,
        branch: &str,
        create: bool,
        stash: bool,
    ) -> Result<(), FmError> {
        check_name(branch).map_err(|e| FmError::InvalidParams(e.to_string()))?;
        if let Some(status) = self.git.status_of(root)
            && status.state != RepoState::Clean
        {
            return Err(FmError::InvalidParams(format!(
                "cannot switch branch: {}",
                status.state.label().unwrap_or_default()
            )));
        }
        let branch = branch.to_string();
        self.git_start(root, OpKind::Switch, move |_root, run| {
            switch(run, &branch, create, stash)
        })?;
        self.git_panel.entry(root).picker = false;
        Ok(())
    }
}

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| (*a).to_string()).collect()
}

/// The full ref name HEAD points at (`HEAD` itself when detached).
fn head(run: &mut Runner<'_>) -> Option<String> {
    run.query(&["rev-parse", "--symbolic-full-name", "HEAD"])
}

fn exists(run: &mut Runner<'_>, full: &str) -> bool {
    run.query(&["rev-parse", "--verify", "-q", full]).is_some()
}

/// Work out the `git switch` arguments; `Ok(None)` means HEAD is already there.
fn plan(run: &mut Runner<'_>, branch: &str, create: bool) -> Result<Option<Plan>, String> {
    let current = head(run);
    let on = |name: &str| current.as_deref() == Some(&format!("refs/heads/{name}"));
    let local = |target: &str| Plan {
        args: strings(&["switch", "--no-guess", target]),
        target: target.to_string(),
    };
    if create {
        if exists(run, &format!("refs/heads/{branch}")) {
            return Err(format!("A branch named {branch} already exists"));
        }
        return Ok(Some(Plan {
            args: strings(&["switch", "--no-guess", "-c", branch]),
            target: branch.to_string(),
        }));
    }
    if exists(run, &format!("refs/heads/{branch}")) {
        return Ok((!on(branch)).then(|| local(branch)));
    }
    if exists(run, &format!("refs/remotes/{branch}")) {
        let name = branch
            .split_once('/')
            .map(|(_, rest)| rest)
            .filter(|rest| check_name(rest).is_ok())
            .ok_or_else(|| format!("{branch} has no usable local name"))?;
        if exists(run, &format!("refs/heads/{name}")) {
            return Ok((!on(name)).then(|| local(name)));
        }
        return Ok(Some(Plan {
            args: strings(&["switch", "--no-guess", "--track", branch]),
            target: name.to_string(),
        }));
    }
    Err(format!("There is no branch named {branch}"))
}

fn switch(run: &mut Runner<'_>, branch: &str, create: bool, stash: bool) -> OpResult {
    let plan = match plan(run, branch, create) {
        Ok(Some(plan)) => plan,
        Ok(None) => return done(format!("Already on {branch}")),
        Err(why) => return failed("Not switched", why),
    };
    if stash {
        return stash_and_switch(run, &plan);
    }
    let before = head(run);
    let step = run.step(&plan.args, None, COMMIT);
    let target = &plan.target;
    match step {
        Ok(out) if out.success() => switched(format!("Switched to {target}")),
        Ok(out) if head(run) != before => {
            // HEAD moved, then a post-checkout hook failed or was stopped.
            let mut result = step_failed(&format!("Switched to {target}"), Ok(out));
            result.failure = format!(
                "Switched to {target}, but a hook after the switch did not finish: {}",
                result.failure
            );
            result.switched = true;
            result
        }
        Ok(out) if !out.cancelled && !out.timed_out => {
            let files = overwritten(&out.stderr);
            if files.is_empty() {
                return step_failed("Not switched", Ok(out));
            }
            let n = files.len();
            OpResult {
                ok: false,
                summary: "Not switched: local changes are in the way".to_string(),
                failure: format!(
                    "Not switched: switching to {target} would overwrite your changes to {}.",
                    if n == 1 {
                        "1 file".to_string()
                    } else {
                        format!("{n} files")
                    }
                ),
                confirm: Some(Confirm::SwitchStash {
                    branch: branch.to_string(),
                    create,
                    files,
                }),
                ..Default::default()
            }
        }
        other => step_failed("Not switched", other),
    }
}

fn switched(summary: String) -> OpResult {
    OpResult {
        switched: true,
        ..done(summary)
    }
}

/// Stash (untracked files included), switch, then put the stash back. A stash that was made
/// is restored on the original branch when the switch does not happen, even after Cancel.
fn stash_and_switch(run: &mut Runner<'_>, plan: &Plan) -> OpResult {
    let target = &plan.target;
    let stash_ref =
        |run: &mut Runner<'_>| run.query(&["rev-parse", "-q", "--verify", "refs/stash"]);
    let previous = stash_ref(run);
    let message = format!("{}: switch to {target}", fm_brand::APP_NAME);
    // `stash` names no user paths, and git's stash breaks on untracked files under the
    // literal-pathspec setting `exec` uses for everything else (git 2.53), so it is off here.
    let push = strings(&[
        "--no-literal-pathspecs",
        "stash",
        "push",
        "--include-untracked",
        "-m",
        &message,
    ]);
    match run.step(&push, None, QUICK) {
        Ok(out) if out.success() => {}
        other => return step_failed("Not switched: the stash failed", other),
    }
    let ours = stash_ref(run).filter(|now| Some(now) != previous.as_ref());
    let before = head(run);
    let step = run.step(&plan.args, None, COMMIT);
    let moved = matches!(&step, Ok(out) if out.success()) || head(run) != before;
    let Some(ours) = ours else {
        // Nothing needed stashing after all.
        return if moved {
            switched(format!("Switched to {target}"))
        } else {
            step_failed("Not switched", step)
        };
    };
    let restored = restore(run, &ours);
    if !moved {
        let why = step_failed("Not switched", step).failure;
        return match restored {
            Ok(()) => failed(
                "Not switched",
                format!("{why}\nYour changes were put back where they were."),
            ),
            Err(e) => failed(
                "Not switched",
                format!(
                    "{why}\nYour changes could not be put back ({e}); they are kept in the stash (stash@{{0}})."
                ),
            ),
        };
    }
    match restored {
        Ok(()) => switched(format!("Switched to {target}; your changes were put back")),
        Err(e) => {
            let conflicts = run
                .query(&["diff", "--name-only", "--diff-filter=U"])
                .map_or(0, |out| {
                    out.lines().filter(|l| !l.trim().is_empty()).count()
                });
            let text = if conflicts > 0 {
                format!(
                    "Switched to {target}. Your changes conflict with it in {}: they are listed under Conflicts. Edit them, then stage them to mark them resolved. Your changes are also kept in the stash (stash@{{0}}).",
                    if conflicts == 1 {
                        "1 file".to_string()
                    } else {
                        format!("{conflicts} files")
                    }
                )
            } else {
                format!(
                    "Switched to {target}, but your changes could not be put back: {e}\nThey are kept in the stash (stash@{{0}}); run `git stash pop` once that is sorted out."
                )
            };
            OpResult {
                ok: false,
                switched: true,
                summary: format!("Switched to {target}; your changes need attention"),
                failure: text,
                ..Default::default()
            }
        }
    }
}

/// `git stash pop` of the stash this switch made, ignoring Cancel. Refuses when the newest
/// stash is no longer ours.
fn restore(run: &mut Runner<'_>, ours: &str) -> Result<(), String> {
    let top = run.query(&["rev-parse", "-q", "--verify", "refs/stash"]);
    if top.as_deref() != Some(ours) {
        return Err("the newest stash is no longer the one made for this switch".to_string());
    }
    let pop = strings(&["--no-literal-pathspecs", "stash", "pop"]);
    match run.step_with(&pop, None, QUICK, false) {
        Ok(out) if out.success() => Ok(()),
        Ok(out) => Err(out.message()),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;
    use std::process::Command;

    use serde_json::json;

    use crate::git_panel::tests::{git, idle, repo, session_in, settle, wait_for, with};
    use crate::git_panel::{Confirm, Group};
    use crate::session::Session;

    fn current(dir: &Path) -> String {
        let out = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "HEAD"])
            .current_dir(dir)
            .output()
            .expect("git");
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    fn stash_count(dir: &Path) -> usize {
        let out = Command::new("git")
            .args(["stash", "list"])
            .current_dir(dir)
            .output()
            .expect("git");
        String::from_utf8_lossy(&out.stdout).lines().count()
    }

    /// `main` with a.txt "one", and `other` where a.txt is "other".
    fn two_branches() -> tempfile::TempDir {
        let t = repo();
        let d = t.path();
        git(d, &["switch", "-q", "-c", "other"]);
        std::fs::write(d.join("a.txt"), "other\n").expect("write");
        git(d, &["commit", "-q", "-am", "other"]);
        git(d, &["switch", "-q", "main"]);
        t
    }

    fn switch(s: &mut Session, root: &Path, extra: serde_json::Value) {
        settle(s, root, |_| true);
        s.dispatch("git.switch", &with(root, extra))
            .expect("starts");
    }

    #[test]
    fn a_clean_tree_switches_and_says_so() {
        let t = two_branches();
        let (mut s, root) = session_in(t.path());
        switch(&mut s, &root, json!({"branch": "other"}));
        let panel = idle(&mut s, &root);
        let outcome = panel.outcome.expect("outcome");
        assert!(outcome.ok, "{}", outcome.text);
        assert_eq!(outcome.text, "Switched to other");
        assert_eq!(current(t.path()), "other");
        switch(&mut s, &root, json!({"branch": "other"}));
        let again = idle(&mut s, &root).outcome.expect("outcome");
        assert_eq!(again.text, "Already on other");
    }

    #[test]
    fn changes_that_fit_are_carried_along() {
        let t = two_branches();
        let d = t.path();
        std::fs::write(d.join("b.txt"), "edited\n").expect("write");
        let (mut s, root) = session_in(d);
        switch(&mut s, &root, json!({"branch": "other"}));
        assert!(idle(&mut s, &root).outcome.expect("outcome").ok);
        assert_eq!(current(d), "other");
        assert_eq!(
            std::fs::read_to_string(d.join("b.txt")).expect("read"),
            "edited\n"
        );
    }

    #[test]
    fn colliding_changes_ask_then_stash_and_switch_puts_them_back() {
        let t = two_branches();
        let d = t.path();
        std::fs::write(d.join("b.txt"), "mine\n").expect("write");
        // Collides with `other`, but only in b.txt? No: a.txt differs there.
        std::fs::write(d.join("a.txt"), "mine\n").expect("write");
        let (mut s, root) = session_in(d);
        switch(&mut s, &root, json!({"branch": "other"}));
        let panel = idle(&mut s, &root);
        assert_eq!(current(d), "main", "nothing changed");
        let Some(Confirm::SwitchStash {
            branch,
            create,
            files,
        }) = panel.confirm
        else {
            panic!("expected a question, got {:?}", panel.outcome);
        };
        assert_eq!((branch.as_str(), create), ("other", false));
        assert_eq!(files, ["a.txt"]);
        assert!(!panel.outcome.expect("outcome").ok);

        // Stash and switch: a.txt conflicts with `other`, b.txt comes back cleanly.
        switch(&mut s, &root, json!({"branch": "other", "stash": true}));
        let panel = idle(&mut s, &root);
        let outcome = panel.outcome.expect("outcome");
        assert_eq!(current(d), "other");
        assert!(outcome.text.contains("Conflicts"), "{}", outcome.text);
        assert!(outcome.text.contains("stash@{0}"), "{}", outcome.text);
        assert_eq!(stash_count(d), 1, "the stash is kept");
        let status = settle(&mut s, &root, |st| {
            st.changes
                .iter()
                .any(|c| c.unstaged == Some(fm_git::Mark::Conflicted))
        });
        let panel = wait_for(&mut s, |s| {
            let p = s.git_panel.get(&root)?;
            (!p.group(Group::Conflicts).is_empty()).then(|| {
                p.group(Group::Conflicts)
                    .iter()
                    .filter_map(|i| status.changes.get(*i as usize))
                    .map(|c| c.path.to_string())
                    .collect::<Vec<_>>()
            })
        });
        assert_eq!(panel, ["a.txt"]);
        let block = s.git_commit_block(&root).expect("blocked");
        assert!(block.contains("conflicts"), "{block}");
    }

    #[test]
    fn stash_and_switch_without_conflicts_restores_everything() {
        let t = two_branches();
        let d = t.path();
        std::fs::write(d.join("b.txt"), "mine\n").expect("write");
        std::fs::write(d.join("new.txt"), "untracked\n").expect("write");
        let (mut s, root) = session_in(d);
        switch(&mut s, &root, json!({"branch": "other", "stash": true}));
        let outcome = idle(&mut s, &root).outcome.expect("outcome");
        assert!(outcome.ok, "{}", outcome.text);
        assert!(outcome.text.contains("put back"), "{}", outcome.text);
        assert_eq!(current(d), "other");
        assert_eq!(
            std::fs::read_to_string(d.join("b.txt")).expect("b"),
            "mine\n"
        );
        assert!(d.join("new.txt").exists());
        assert_eq!(stash_count(d), 0);
    }

    #[test]
    fn a_switch_that_fails_after_stashing_never_loses_the_changes() {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let t = two_branches();
            let d = t.path();
            std::fs::write(d.join("a.txt"), "mine\n").expect("write");
            let (mut s, root) = session_in(d);
            // A hook refusing the HEAD update makes `git switch` fail after the stash, with
            // the files already rewritten, so the stash cannot go back cleanly.
            let hook = d.join(".git/hooks/reference-transaction");
            std::fs::write(
                &hook,
                "#!/bin/sh\nif [ \"$1\" = prepared ] && grep -q 'ref:refs/heads/other HEAD'; then exit 1; fi\nexit 0\n",
            )
            .expect("hook");
            std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o755)).expect("chmod");
            switch(&mut s, &root, json!({"branch": "other", "stash": true}));
            let outcome = idle(&mut s, &root).outcome.expect("outcome");
            std::fs::remove_file(&hook).expect("unhook");
            assert!(!outcome.ok);
            assert_eq!(current(d), "main", "{}", outcome.text);
            // git's own wording differs between versions ("ref updates aborted by hook",
            // "in 'prepared' phase, update aborted by the reference-transaction hook").
            let first = outcome.text.lines().next().unwrap_or_default();
            assert!(
                first.starts_with("fatal: ")
                    && first.contains("aborted by")
                    && first.contains("hook"),
                "{}",
                outcome.text
            );
            let restored = std::fs::read_to_string(d.join("a.txt")).expect("a") == "mine\n";
            if restored {
                assert!(
                    outcome.text.contains("put back where they were"),
                    "{}",
                    outcome.text
                );
                assert_eq!(stash_count(d), 0);
            } else {
                assert!(outcome.text.contains("stash@{0}"), "{}", outcome.text);
                assert_eq!(stash_count(d), 1, "the changes are kept in the stash");
            }
        }
    }

    #[test]
    fn new_and_remote_branches() {
        let t = two_branches();
        let d = t.path();
        let (mut s, root) = session_in(d);
        switch(&mut s, &root, json!({"branch": "topic", "create": true}));
        assert!(idle(&mut s, &root).outcome.expect("outcome").ok);
        assert_eq!(current(d), "topic");
        switch(&mut s, &root, json!({"branch": "topic", "create": true}));
        let dup = idle(&mut s, &root).outcome.expect("outcome");
        assert!(
            !dup.ok && dup.text.contains("already exists"),
            "{}",
            dup.text
        );

        // A remote with a branch that has no local copy.
        let remote = tempfile::tempdir().expect("remote");
        git(remote.path(), &["init", "-q", "--bare"]);
        let url = remote.path().to_string_lossy().to_string();
        git(d, &["remote", "add", "origin", &url]);
        git(d, &["push", "-q", "origin", "other:fix", "main:main"]);
        git(d, &["fetch", "-q", "origin"]);
        switch(&mut s, &root, json!({"branch": "origin/fix"}));
        let o = idle(&mut s, &root).outcome.expect("outcome");
        assert!(o.ok, "{}", o.text);
        assert_eq!(current(d), "fix");
        let up = Command::new("git")
            .args(["rev-parse", "--abbrev-ref", "fix@{u}"])
            .current_dir(d)
            .output()
            .expect("git");
        assert_eq!(String::from_utf8_lossy(&up.stdout).trim(), "origin/fix");
        // origin/main maps onto the existing local main.
        switch(&mut s, &root, json!({"branch": "origin/main"}));
        assert!(idle(&mut s, &root).outcome.expect("outcome").ok);
        assert_eq!(current(d), "main");
        switch(&mut s, &root, json!({"branch": "nope"}));
        let o = idle(&mut s, &root).outcome.expect("outcome");
        assert!(
            !o.ok && o.text.contains("no branch named nope"),
            "{}",
            o.text
        );
    }

    #[test]
    fn the_picker_lists_branches_and_a_switch_closes_it() {
        let t = two_branches();
        let (mut s, root) = session_in(t.path());
        settle(&mut s, &root, |_| true);
        s.dispatch("git.branches", &with(&root, json!({"open": true})))
            .expect("open");
        let refs = wait_for(&mut s, |s| s.git_panel.get(&root)?.refs.clone());
        assert_eq!(refs.local, ["main", "other"]);
        assert_eq!(refs.current.as_deref(), Some("main"));
        assert!(s.git_panel.get(&root).is_some_and(|p| p.picker));
        switch(&mut s, &root, json!({"branch": "other"}));
        assert!(s.git_panel.get(&root).is_some_and(|p| !p.picker));
        idle(&mut s, &root);
        assert!(s.git_panel.get(&root).is_some_and(|p| p.refs.is_none()));
    }

    #[test]
    fn switching_mid_merge_is_refused() {
        let t = two_branches();
        let d = t.path();
        git(d, &["switch", "-q", "-c", "side"]);
        std::fs::write(d.join("a.txt"), "side\n").expect("write");
        git(d, &["commit", "-q", "-am", "side"]);
        let out = Command::new("git")
            .args([
                "-c",
                "user.name=t",
                "-c",
                "user.email=t@t",
                "merge",
                "other",
            ])
            .current_dir(d)
            .output()
            .expect("merge");
        assert!(!out.status.success(), "the merge conflicts");
        let (mut s, root) = session_in(d);
        settle(&mut s, &root, |st| st.state != fm_git::RepoState::Clean);
        let err = s
            .dispatch("git.switch", &with(&root, json!({"branch": "main"})))
            .expect_err("refused");
        assert!(err.to_string().contains("merge"), "{err}");
        assert_eq!(current(d), "side");
    }
}
