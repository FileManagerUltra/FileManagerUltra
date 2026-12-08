## MODIFIED Requirements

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
Selecting a row SHALL show its diff in the linked Preview pane (staged rows diff index against HEAD, unstaged rows worktree against index); for a renamed row the left side SHALL be the old path's content, so the diff shows what changed in the move. Double-clicking SHALL reveal the file in a Files pane.

#### Scenario: Staged diff
- **WHEN** a staged row is selected
- **THEN** the Preview pane shows the index-versus-HEAD diff

#### Scenario: Diff of a move
- **WHEN** the row of a file moved without edits is selected
- **THEN** the diff shows no changed lines

## ADDED Requirements

### Requirement: Moves are one row
The Git pane SHALL list a worktree move as one row under *Changes*, at its new path, with the Renamed letter and its old path after an arrow: just the old name when it stayed in the same folder (`new.rs ← old.rs`), the repository-relative path from the root when it moved between folders (`LICENSE ← /LICENSE`). The old path SHALL NOT get a row of its own.

#### Scenario: Moved into a folder
- **WHEN** `LICENSE` was moved to `docs/LICENSE`
- **THEN** *Changes* shows `docs/` with the row `R LICENSE ← /LICENSE`, and *Unversioned Files* does not list it
