## 1. fm-git

- [x] 1.1 Extend `RepoStatus` with index vs worktree state per path; keep `Mark` behaviour; tests on temp repos (staged, staged+modified, renamed, conflicted, untracked)
- [x] 1.2 `exec` module: locate `git`, run an argv with `GIT_TERMINAL_PROMPT=0`, stdin for messages, timeout, capped output, cancel; tests incl. hostile file names and missing git
- [x] 1.3 Repo state detection (merge/rebase/cherry-pick/revert), upstream and ahead/behind lookup

## 2. Engine

- [x] 2.1 `PaneKind::Git` in `fm-layout` with followed/pinned repo and tree state; persistence round-trip test
- [x] 2.2 `engine/src/git_cmds.rs`: `git.stage/unstage/commit/commit_push/rollback/refresh`, path validation, `enabled` reasons, job-lane execution, Console entries; register in `commands.rs`
- [x] 2.3 Graceful-failure and fuzz tests for every command (bad params return Err, no process started)
- [x] 2.4 Integration tests on temp repos: stage/unstage, commit, amend, hook failure, mid-merge refusal, push to a local bare remote, non-fast-forward, rollback with trash

## 3. UI

- [x] 3.1 Git pane widget: grouped selection-checkbox tree (tri-state), Stage and Unstage buttons, counts, virtualized rows, empty/not-a-repo/git-missing states
- [x] 3.2 Commit box: message, Commit, Commit and Push, Amend with prefill and pushed-commit warning, disabled reasons as tooltips, rollback confirmation
- [x] 3.3 Row select drives the linked Preview diff (staged vs unstaged); double-click reveals in Files
- [x] 3.4 Menu entries and shortcut in `fm-app` (View/Git); `egui_kittest` snapshots in dark and light

## 4. Wrap up

- [x] 4.1 Update `docs/architecture.md` (§12a), `docs/roadmap.md`, `CHANGELOG.md` (Added)
- [x] 4.2 clippy `-D warnings`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo fmt --check`, devlog entry
