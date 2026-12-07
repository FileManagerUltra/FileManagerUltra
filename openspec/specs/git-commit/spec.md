# git-commit Specification

## Purpose
TBD - created by archiving change add-git-commit-panel. Update Purpose after archive.
## Requirements
### Requirement: Git pane
A pane of kind `Git` SHALL show the working-tree changes of one repository: groups *Staged*, *Changes* and *Unversioned Files* with per-group counts, folders as collapsible nodes, a status letter per file, and virtualized rows. By default it follows the repository of the focused Files pane; outside a repository it shows an empty state saying so. Its repository and tree state SHALL be view state in `fm-layout` and survive workspace save and restore.

#### Scenario: Open beside a Files pane
- **WHEN** the user switches a pane to `Git` while a Files pane shows a folder inside a repository
- **THEN** the Git pane lists that repository's changes grouped as above

#### Scenario: Not a repository
- **WHEN** the followed folder is not inside a git repository
- **THEN** the pane shows "Not a Git repository" and no controls act

#### Scenario: 100 000 changed files
- **WHEN** a repository has 100 000 untracked files
- **THEN** only visible rows are laid out and the UI thread does not block

### Requirement: Staging by explicit action
Checkboxes SHALL only select files and SHALL NOT run git; folder and group checkboxes select all contained files and show a mixed state when partly selected. A **Stage** button SHALL run `git add -- <paths>` on the ticked files and an **Unstage** button SHALL run `git restore --staged -- <paths>` on them; each is disabled, with a reason, when nothing applicable is ticked. The *Staged*, *Changes* and *Unversioned Files* groups SHALL always reflect the real index after refresh, including changes made in a terminal. Selection SHALL drop paths that no longer exist after a refresh.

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
`git.rollback {paths}` SHALL discard working-tree changes of the given tracked files (and delete given untracked files by moving them to the trash) only after an explicit confirmation naming the file count; it SHALL never touch staged content that was not listed and SHALL never run `git clean` or `reset --hard`.

#### Scenario: Confirm
- **WHEN** Rollback is invoked on two modified files and confirmed
- **THEN** both return to their index/HEAD content and the Console lists the command

#### Scenario: Declined
- **WHEN** the user cancels the confirmation
- **THEN** nothing changes

### Requirement: Diff and navigation from the tree
Selecting a row SHALL show its diff in the linked Preview pane (staged rows diff index against HEAD, unstaged rows worktree against index); double-clicking SHALL reveal the file in a Files pane.

#### Scenario: Staged diff
- **WHEN** a staged row is selected
- **THEN** the Preview pane shows the index-versus-HEAD diff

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

