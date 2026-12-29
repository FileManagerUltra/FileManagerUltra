# git-commit Specification

## Purpose
The Git pane: staging, commit, amend, push and rollback through the user's own `git`, with live output and Cancel, and switching branches without ever discarding local changes.
## Requirements
### Requirement: Git pane
A pane of kind `Git` SHALL show the working-tree changes of one repository: groups *Staged*, *Changes*, *Unversioned Files* and *Ignored* with per-group counts, folders as collapsible nodes, a status letter per file, and virtualized rows. *Ignored* comes last, is folded until the user unfolds it, and each of its rows shows the rule that ignores it (pattern, file and line). By default the pane follows the repository of the focused Files pane; outside a repository it shows an empty state saying so. A pin toggle in the pane (the same pin glyph the Content pane uses; `git.pin`) SHALL keep the pane on the repository it shows; clicking it again returns to following the Files panes. It SHALL be exposed to assistive technology as a toggle button, "Pinned to this repository" or "Follows the Files panes", with the pin state as its pressed state. Its repository and tree state, including which groups are folded, SHALL be view state in `fm-layout` and survive workspace save and restore.

#### Scenario: Open beside a Files pane
- **WHEN** the user switches a pane to `Git` while a Files pane shows a folder inside a repository
- **THEN** the Git pane lists that repository's changes grouped as above

#### Scenario: Not a repository
- **WHEN** the followed folder is not inside a git repository
- **THEN** the pane shows "Not a Git repository" and no controls act

#### Scenario: 100 000 changed files
- **WHEN** a repository has 100 000 untracked files
- **THEN** only visible rows are laid out and the UI thread does not block

#### Scenario: Ignored files are folded away
- **WHEN** a repository has ignored files and the pane opens
- **THEN** an *Ignored* group header with its count shows last, folded; unfolding it lists each ignored entry with its rule, e.g. `**/.claude/settings.local.json  (~/.config/git/ignore:1)`

#### Scenario: Pin the repository
- **WHEN** a Git pane shows repository `app` and the user clicks its pin, then focuses a Files pane in repository `lib`
- **THEN** the Git pane keeps showing `app` and its pin reads as pinned; clicking it again shows `lib`

### Requirement: Staging by explicit action
Checkboxes SHALL only select files and SHALL NOT run git; folder and group checkboxes select all contained files and show a mixed state when partly selected. A **Stage** button SHALL run `git add -- <paths>` on the ticked files, adding the old path of each ticked worktree move so git records the rename, and an **Unstage** button SHALL run `git restore --staged -- <paths>` on them; each is disabled, with a reason, when nothing applicable is ticked. The *Staged*, *Changes* and *Unversioned Files* groups SHALL always reflect the real index after refresh, including changes made in a terminal. Selection SHALL drop paths that no longer exist after a refresh.

#### Scenario: Ticking does nothing yet
- **WHEN** the user ticks `a.txt` under *Changes*
- **THEN** no git command runs and `git status --short` in a Terminal pane is unchanged

#### Scenario: Stage and verify in the terminal
- **WHEN** the user ticks `a.txt` and presses Stage
- **THEN** the file moves to *Staged* and `git status --short` shows `A  a.txt` (or `M `)

#### Scenario: Unstage
- **WHEN** a file under *Staged* is ticked and Unstage is pressed
- **THEN** it returns to *Changes* (or *Unversioned Files*)

#### Scenario: Staged elsewhere
- **WHEN** a file is staged from a terminal and the pane refreshes
- **THEN** it appears under *Staged*

#### Scenario: Stage a move
- **WHEN** `LICENSE` was moved to `docs/LICENSE` and the user ticks its row and presses Stage
- **THEN** `git add -- docs/LICENSE LICENSE` runs and `git status --short` shows `R  LICENSE -> docs/LICENSE`

### Requirement: Add without staging
An **Add** button before Stage SHALL run `git add --intent-to-add -- <paths>` (`git.add`) on the ticked *Unversioned Files* rows only, so they become tracked and move to *Changes* as new files with nothing staged; it is disabled, with a reason, when no unversioned row is ticked. Right-clicking an unversioned file or folder row SHALL offer **Add to Git** for that file or the folder's unversioned files. Paths are validated like Stage's and passed after `--`.

#### Scenario: Add moves a file to Changes
- **WHEN** `new.txt` under *Unversioned Files* and `a.txt` under *Changes* are ticked and the user presses Add
- **THEN** `new.txt` appears under *Changes*, nothing is staged, and `a.txt` is untouched

### Requirement: Ignore from the pane
An **Ignore** button beside Add SHALL add the ticked *Unversioned Files* rows to the nearest `.gitignore` (`git.ignore {paths?, repo?}`), and right-clicking an unversioned file or folder row SHALL offer **Add to .gitignore** for it. The nearest `.gitignore` is the one in the item's own folder or the closest parent folder up to the repository root, created at the root when none exists on the way. Each rule SHALL be anchored to that file's folder (`/name`), end in `/` for a folder, and escape the characters git reads as patterns (`* ? [ ] \ ! #` and trailing spaces); a rule already in the file SHALL NOT be added again. A name containing a line break SHALL be refused, a `.gitignore` that is a link SHALL NOT be written through, and one over 1 MiB SHALL be left alone. The work SHALL run on a job lane, and the status SHALL be read again afterwards. The toolbar buttons SHALL wrap in a narrow pane.

#### Scenario: Ignore a file into the nearest .gitignore
- **WHEN** `src/.gitignore` exists and the user ignores `src/deep/x.tmp` and `top.txt`
- **THEN** `/deep/x.tmp` is appended to `src/.gitignore`, `/top.txt` to a new root `.gitignore`, and both files move to *Ignored*

#### Scenario: Ignore a folder
- **WHEN** the user chooses Add to .gitignore on the unversioned folder row `build/`
- **THEN** the root `.gitignore` gains `/build/`

### Requirement: Commit and Amend
`git.commit {message, amend?}` SHALL commit the index with the given message. Commit SHALL be disabled, with the reason as tooltip, when the index is empty (unless amending), the message is empty or whitespace-only, or the repository is in a merge, rebase, cherry-pick or revert. *Amend* SHALL prefill the last commit's message when ticked and rewrite the last commit; if that commit exists on a remote branch the UI SHALL warn before amending. After success the message box clears and the tree refreshes.

#### Scenario: Plain commit
- **WHEN** one file is staged, the message is "Fix typo" and Commit is pressed
- **THEN** a commit with that message exists, the tree no longer lists the file, and the Console shows the `git commit` line and its output

#### Scenario: Hook rejects the commit
- **WHEN** a pre-commit hook fails
- **THEN** no commit is made, the message text is kept, and the hook's output is shown in the pane and the Console

#### Scenario: Mid-merge
- **WHEN** the repository has an unresolved merge
- **THEN** Commit is disabled with "merge in progress" and nothing runs

### Requirement: Commit and Push
`git.commit_push` SHALL commit and then push the current branch to its upstream. If the commit fails nothing is pushed. If there is no upstream, the UI SHALL say so and offer to push with `--set-upstream origin <branch>` only after explicit confirmation. A rejected (non-fast-forward) push SHALL be reported as such; the app SHALL NOT force-push.

#### Scenario: Push needs authentication it cannot prompt for
- **WHEN** the remote requires interactive credentials and no helper supplies them
- **THEN** the push fails within seconds with an actionable message, the commit stays, and no password prompt is attempted

#### Scenario: Non-fast-forward
- **WHEN** the remote has newer commits
- **THEN** the pane reports the push was rejected and that the commit is local only

### Requirement: Rollback is confirmed
`git.rollback {paths}` SHALL discard working-tree changes of the given tracked files (and delete given untracked files by moving them to the trash) only after an explicit confirmation naming the file count; a worktree move SHALL be rolled back by restoring its old path and moving the new file to the trash. It SHALL never touch staged content that was not listed and SHALL never run `git clean` or `reset --hard`.

#### Scenario: Confirm
- **WHEN** Rollback is invoked on two modified files and confirmed
- **THEN** both return to their index/HEAD content and the Console lists the command

#### Scenario: Declined
- **WHEN** the user cancels the confirmation
- **THEN** nothing changes

#### Scenario: Move it back
- **WHEN** Rollback is confirmed on the moved row `docs/LICENSE ← /LICENSE`
- **THEN** `LICENSE` is back with its committed content, `docs/LICENSE` is in the trash, and the pane shows no change

### Requirement: Diff and navigation from the tree
Selecting a row SHALL show its diff in the linked Content pane (staged rows diff index against HEAD, unstaged rows worktree against index; when the file has nothing staged the index equals HEAD, so its old side is shown as HEAD rather than "staged"); for a renamed row the left side SHALL be the old path's content, so the diff shows what changed in the move. Double-clicking SHALL reveal the file in a Files pane. The diff SHALL show without the user choosing Diff, unlike a file selected in a Files pane, which opens in the preview (see `git-diff`).

#### Scenario: Staged diff
- **WHEN** a staged row is selected
- **THEN** the Content pane shows the index-versus-HEAD diff

#### Scenario: Diff of a move
- **WHEN** the row of a file moved without edits is selected
- **THEN** the diff shows no changed lines

#### Scenario: A changed row opens as a diff
- **WHEN** an unstaged row of a modified text file is selected
- **THEN** the linked Content pane shows the diff, not the preview, without the user choosing Diff

### Requirement: Show in Files and copying from a row
The target button in the pane header (`pane.reveal`) SHALL reveal the selected file row in the latest Files pane, as double-clicking a file row does; rows SHALL NOT carry a button of their own. Right-clicking a row SHALL select it (file rows) and offer Show in Files, Copy Name, Copy Relative Path (from the repository root, `git.copy_path`) and Copy Full Path. Ctrl+C in a focused Git pane SHALL copy the selected row as Copy does in a Files pane (`file.clip_copy`: pastable into a Files pane, its full path on the OS clipboard); Cut and Paste SHALL NOT act on Git rows.

#### Scenario: Copy a relative path
- **WHEN** the user right-clicks the row `src/main.rs` and chooses Copy Relative Path
- **THEN** the clipboard holds `src/main.rs`

#### Scenario: Ctrl+C on a Git row
- **WHEN** the Git pane is focused with `notes.txt` selected and the user presses Ctrl+C
- **THEN** pasting into a Files pane copies `notes.txt` there, and pasting into a text field gives its full path

### Requirement: Git runs off the UI thread and is logged
Every write operation SHALL run on a job lane as an argument vector of the `git` executable (never through a shell), with `GIT_TERMINAL_PROMPT=0`, a bounded runtime, and bounded captured output. Each run SHALL write a `git` Console entry with the command line, exit status and output. If `git` is not found the pane SHALL stay read-only and say how to install it.

#### Scenario: Hostile file name
- **WHEN** a file is named `--force; rm -rf ~` or contains a newline and is staged
- **THEN** it is passed after `--` as a single argument, only that file is staged, and nothing else executes

#### Scenario: Git missing
- **WHEN** no `git` executable is on PATH
- **THEN** the pane shows the read-only tree with a notice, and all write commands return an error

### Requirement: Live output and cancel
While a write operation runs, every line git and its hooks print (stdout and stderr, split on newlines and carriage returns, each capped at 1000 bytes) SHALL reach the Console as it arrives. The pane SHALL show what is running, how long it has been running, the latest line and a Cancel button, plus an Output button that opens the Console when it is closed. Cancel (`git.cancel {repo?}`, disabled when nothing runs) SHALL stop git together with every process it started (hooks and their children: its own process group on Unix, its process tree on Windows); the operation then reports "Cancelled", nothing is committed or pushed by it, and the commit message is kept. A timeout stops the same process tree.

#### Scenario: Slow pre-commit hook
- **WHEN** a pre-commit hook prints `checking 1 of 3` and then sleeps
- **THEN** that line appears in the Console and in the pane while the commit is still running, with the elapsed time and Cancel

#### Scenario: Cancel stops the hook
- **WHEN** the user presses Cancel during that hook
- **THEN** within two seconds the pane reports the commit as cancelled, the hook's own child processes no longer run, HEAD is unchanged and the message is kept

#### Scenario: Nothing to cancel
- **WHEN** no git operation runs
- **THEN** `git.cancel` is disabled and running it changes nothing

### Requirement: Git commands
`git.stage {paths}`, `git.unstage {paths}`, `git.commit {message, amend?}`, `git.commit_push {message, amend?}`, `git.rollback {paths, confirm}`, and `git.refresh` SHALL be registered commands. Malformed params (missing or non-array `paths`, non-string entries, paths outside the repository or containing NUL, oversized message or path lists, non-object params) SHALL return an error and run nothing.

#### Scenario: Path escape
- **WHEN** `git.stage {"paths":["../../etc/passwd"]}` runs
- **THEN** it returns an error and no process starts

### Requirement: Switch branch
The Git pane SHALL show the current branch as a button that opens a branch picker with a search box and the sections Recent, Local and Remote. `git.switch {repo?, branch, create?, stash?}` SHALL check out the chosen branch by running the user's `git switch`. A remote branch SHALL use the local branch of the same name when one exists; otherwise it SHALL create a tracking branch. A typed name that matches no branch SHALL be offered as a new branch from the current one. Branch names SHALL be validated before any process starts. Switching SHALL be disabled, with the reason, during a merge, rebase, cherry-pick or revert, while another git operation runs, and when `git` is missing.

#### Scenario: Switch to a local branch
- **WHEN** the working tree is clean and the user picks `feature/a` in the picker
- **THEN** HEAD is `feature/a`, the toolbar shows it, and the Console shows the `git switch` line

#### Scenario: Remote branch without a local copy
- **WHEN** the user picks `origin/fix` and no local `fix` exists
- **THEN** a local `fix` tracking `origin/fix` is created and checked out

#### Scenario: New branch
- **WHEN** the user types `topic` in the search box and picks "New branch"
- **THEN** `topic` is created at the current commit and checked out

#### Scenario: Hostile name
- **WHEN** `git.switch` is dispatched with branch `-f` or `a..b`
- **THEN** it returns an error and no git process starts

### Requirement: Local changes when switching
A switch SHALL first run without stashing, so that git carries uncommitted changes that do not collide with the target branch. When git refuses because local or untracked files would be overwritten, the pane SHALL list those files and offer *Stash and switch* or *Cancel*. It SHALL never offer to discard changes or force the switch. *Stash and switch* SHALL stash, including untracked files, then switch, then restore the stash. If the switch fails or is cancelled after stashing, the stash SHALL be restored on the original branch.

#### Scenario: Changes that fit
- **WHEN** `a.txt` is modified and is identical on both branches
- **THEN** the switch succeeds and `a.txt` is still modified on the new branch

#### Scenario: Changes that collide
- **WHEN** `a.txt` is modified and differs on the target branch
- **THEN** nothing changes, and the pane names `a.txt` and offers *Stash and switch*

#### Scenario: Switch fails after stashing
- **WHEN** the stash succeeds but the switch fails
- **THEN** the changes are restored on the original branch and the pane says the switch did not happen

### Requirement: Conflicts after switching
When restoring the stash on the new branch conflicts, the switch SHALL count as done. The stash SHALL be kept and the outcome SHALL say so. Conflicted files SHALL be listed in a *Conflicts* group, shown first and only while non-empty. Commit SHALL be disabled with "Resolve the conflicts first" while any conflicted file remains.

#### Scenario: Stash restore conflicts
- **WHEN** *Stash and switch* restores a change that conflicts with the new branch
- **THEN** HEAD is the new branch, the file is listed under *Conflicts* with `U`, the pane says the changes are kept in the stash, and Commit is disabled

### Requirement: Staging ignored files is confirmed
Staging paths that are ignored SHALL NOT run git at once: the pane SHALL ask in a dialog that names each path with the rule ignoring it, says that git leaves ignored files out on purpose (local settings, build output, secrets) and, for an ignored folder, that everything inside it would be staged. **Stage anyway** SHALL run `git add -f -- <paths>`; Cancel SHALL run nothing. When a plain `git add` fails because git refuses paths as ignored (a rule the status did not see), the pane SHALL offer the same dialog for those paths instead of only reporting the failure. `git.stage` SHALL take `force: true` for the confirmed stage.

#### Scenario: Stage an ignored file
- **WHEN** the user ticks `.claude/settings.local.json` under *Ignored* and presses Stage
- **THEN** a dialog names the file and its rule, and no git command has run

#### Scenario: Stage anyway
- **WHEN** the user presses Stage anyway in that dialog
- **THEN** `git add -f -- .claude/settings.local.json` runs, it shows in the Console, and the file moves to *Staged*

#### Scenario: Cancel
- **WHEN** the user presses Cancel
- **THEN** nothing is staged and the file stays under *Ignored*, still ticked

#### Scenario: Git refuses an ignored path
- **WHEN** a plain stage fails with git's "The following paths are ignored" message
- **THEN** the dialog appears for the paths git listed

### Requirement: Moves are one row
The Git pane SHALL list a worktree move as one row under *Changes*, at its new path, with the Renamed letter and its old path after an arrow: just the old name when it stayed in the same folder (`new.rs ← old.rs`), the repository-relative path from the root when it moved between folders (`LICENSE ← /LICENSE`). The old path SHALL NOT get a row of its own.

#### Scenario: Moved into a folder
- **WHEN** `LICENSE` was moved to `docs/LICENSE`
- **THEN** *Changes* shows `docs/` with the row `R LICENSE ← /LICENSE`, and *Unversioned Files* does not list it

