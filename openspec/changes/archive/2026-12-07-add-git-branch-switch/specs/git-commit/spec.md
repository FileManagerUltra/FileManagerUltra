## ADDED Requirements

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
