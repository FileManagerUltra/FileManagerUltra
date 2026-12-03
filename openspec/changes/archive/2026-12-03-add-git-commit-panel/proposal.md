## Why

`git-status-and-diff` made version control visible (status marks, Diff view) but
read-only; to commit, users leave for a terminal or another IDE. A commit panel in
the style of PHPStorm's (changes grouped in a checkbox tree, message box, Commit and
Commit and Push) closes the loop for everyday work and fits the multi-pane model.
It stays close to git: staging is an explicit button press, and the terminal pane and the panel
always agree about the index.

## What Changes

- **A new pane kind `Git`** (`pane.kind.set {"kind":"git"}`) bound to the repository
  of the focused Files pane's folder (follows it, or can be pinned). Layout, split
  and workspace persistence work as for other kinds.
- **Changes tree** with groups *Staged*, *Changes* (unstaged) and *Unversioned
  Files*, folders collapsed per directory, status letters and colours from the
  existing status marks, counts per group. The *Staged* group is the real index.
  Checkboxes only select files (a group or folder box selects all its files, tri-state
  when partly selected); nothing changes until the user presses **Stage** (`git add`)
  or **Unstage** (`git restore --staged`) in the toolbar, which act on the ticked files.
  A file both staged and modified again appears in both groups.
- **Selecting a row** shows its diff in a linked Preview pane (reuses the Diff view);
  double-click reveals the file in a Files pane.
- **Commit box**: message, *Commit*, *Commit and Push*, *Amend* (loads the last
  message, amends with the index). Disabled with a reason when nothing is staged,
  the message is empty, or the repo is mid-merge/rebase/cherry-pick (shown, not
  attempted). Toolbar: refresh, rollback (discard changes, always confirmed),
  expand/collapse all.
- **Git is run, not reimplemented.** Writes (add, restore, commit, push) run the
  user's `git` executable off the UI thread on a job lane, so hooks, signing, config
  and credential helpers behave exactly as in the terminal. Reads keep using `gix`.
  The app never sees or stores credentials; prompts are disabled (`GIT_TERMINAL_PROMPT=0`)
  so a push needing interactive auth fails with a clear message instead of hanging.
- **Every git command is written to the Console** (`add-console-log`): the exact
  command line, exit status and stdout/stderr.
- Everything is a command (`git.stage`, `git.unstage`, `git.commit`,
  `git.commit_push`, `git.rollback`, `git.refresh`) with bad-parameter tests.
- **Out of scope** (later): hunk/line staging, branches and checkout, shelf/stash tabs,
  merge/rebase conflict resolution, history/log view, signing key UI, remote editing.

## Capabilities

### New Capabilities
- `git-commit`: the Git pane, staging by checkbox, commit/amend/push, safety rules and commands

### Modified Capabilities
- `pane-types`: adds the `Git` pane kind
- `git-status`: status gains staged versus unstaged distinction needed by the tree
- `security`: git write operations never handle credentials and are path-safe

## Impact

- `fm-git`: extend status with index vs worktree state; small `exec` module wrapping the `git` process (argument vectors only, no shell).
- `fm-layout`: `PaneKind::Git`; `fm-engine`: `git_cmds.rs`, job on the `local` lane; `fm-ui`: Git pane widget; `fm-app`: menu entries.
- Depends on `add-console-log` landing first. No new dependencies. Requires `git` on PATH at runtime; without it the pane explains how to install it and stays read-only.
