## ADDED Requirements

### Requirement: Index and worktree state
Repository status SHALL distinguish, per path, the index state (staged: added, modified, deleted, renamed) from the worktree state (modified, deleted, untracked, conflicted), so that a file can be both staged and further modified. Existing marks in Files panes SHALL keep their current meaning.

#### Scenario: Staged then edited
- **WHEN** a file is staged and then modified again
- **THEN** status reports it in both the staged and the unstaged set, and the Files pane mark is unchanged from before this change
