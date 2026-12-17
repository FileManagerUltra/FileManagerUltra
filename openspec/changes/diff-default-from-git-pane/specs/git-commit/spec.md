## MODIFIED Requirements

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
