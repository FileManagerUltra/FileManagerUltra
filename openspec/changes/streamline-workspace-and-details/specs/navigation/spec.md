## MODIFIED Requirements

### Requirement: Show in Files
`pane.reveal {pane?}` (Go > Show in Files, Ctrl+Shift+L, focused pane by default) SHALL reveal a Files pane's current folder in its own tree, expanding the sidebar if necessary, and scroll its cursor into view without changing selection. For Content, reveal the edited file, else first shown item or folder. For Git, reveal the selected row. These external reveals SHALL use the last focused compatible Files pane or open one when needed, focus it, clear its quick filter, expand and scroll its tree to the parent and select and scroll to the item even if already in that directory. With no target the command SHALL be disabled and return an error.

#### Scenario: The tree was scrolled away
- **WHEN** the user invokes the Files header target in a recursive gallery rooted at Holiday
- **THEN** the tree reveals Holiday even if a tile in France is selected

#### Scenario: A selected thumbnail
- **WHEN** the user invokes the tile context action Show in Files for `/work/a/hooks/pre-push`
- **THEN** the originating Files pane navigates to `/work/a/hooks`, selects `pre-push` and Back returns to the prior gallery root

#### Scenario: A previewed file
- **WHEN** a pinned preview of `/work/a/notes.md` invokes its target while Files shows `/tmp`
- **THEN** Files opens `/work/a`, reveals its tree node and selects `notes.md`

## ADDED Requirements

### Requirement: Editable breadcrumb path
Files SHALL present clickable path segments with an editable full-path alternative and Back, Forward and Up navigation. Narrow layouts SHALL collapse intermediate segments before truncating the current folder and expose omitted ancestors from an overflow control. Existing path completion, remote locations and history SHALL remain usable.

#### Scenario: Long paths
- **WHEN** a user selects a hidden ancestor then goes Back
- **THEN** the previous directory returns in that pane without moving the adjacent pane
