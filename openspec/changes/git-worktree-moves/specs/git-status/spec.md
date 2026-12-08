## MODIFIED Requirements

### Requirement: Index and worktree state
Repository status SHALL distinguish, per path, the index state (staged: added, modified, deleted, renamed) from the worktree state (modified, deleted, renamed, untracked, conflicted), so that a file can be both staged and further modified. Existing marks in Files panes SHALL keep their current meaning, except that a file moved in the worktree shows the Renamed mark instead of Untracked.

#### Scenario: Staged then edited
- **WHEN** a file is staged and then modified again
- **THEN** status reports it in both the staged and the unstaged set, and the Files pane mark is unchanged from before this change

## ADDED Requirements

### Requirement: Moves in the worktree
When a tracked file is missing from the worktree and an untracked file has the same or similar content (at least 50 % alike), status SHALL report one entry for the new path with the unstaged mark Renamed and the old path as its source, and SHALL NOT report the old path as deleted. Copies SHALL NOT be detected. The similarity search SHALL be bounded (git's default of 1000 candidate pairs); beyond it, files stay reported as deleted and untracked.

#### Scenario: File moved into a folder
- **WHEN** tracked `LICENSE` is moved to `docs/LICENSE` with `mv` and not staged
- **THEN** status lists `docs/LICENSE` as unstaged Renamed from `LICENSE`, and no entry for `LICENSE`

#### Scenario: Moved and edited
- **WHEN** a tracked file is renamed and a few lines of it are changed
- **THEN** it is still reported as one Renamed entry with its source

#### Scenario: Unrelated new file
- **WHEN** a tracked file is deleted and an untracked file with different content is created
- **THEN** status reports one deleted and one untracked entry, as before
