## ADDED Requirements

### Requirement: Show in Files
`pane.reveal {pane?}` (Go › Show in Files, Ctrl+Shift+L; default the focused pane) SHALL show what a pane is about in a Files pane. For a Content pane this is the edited file, else the thumbnail selected in it (the first of several), else the shown file (the first of several) or the shown folder itself; for a Git pane the selected row. The item's folder SHALL be opened in the Files pane focused last, or in a new Files pane when there is none; that pane SHALL take focus, its tree SHALL expand to and scroll to the folder, and the item SHALL be selected and scrolled into view, clearing a quick filter. This SHALL also hold when the pane is in that folder already. A server pane focused last SHALL give way to a Files pane, or a pane on the same kind of server, when it does not suit the location. For a Files pane, its own folder SHALL be expanded to and scrolled into view in its tree and its cursor scrolled into view in the list, keeping the selection. With nothing to show the command SHALL be disabled and return an error.

#### Scenario: The tree was scrolled away
- **WHEN** a Files pane is in `/work/youwe`, its tree is scrolled elsewhere and the user presses Ctrl+Shift+L
- **THEN** the tree scrolls to `youwe` and the selection in the list is unchanged

#### Scenario: A selected thumbnail
- **WHEN** a Content pane shows the thumbnails of `/work` and its subfolders, `/work/a/hooks/pre-push` is selected, and the user clicks the target button
- **THEN** the Files pane opens `/work/a/hooks` with `pre-push` selected, and its tree shows `hooks`

#### Scenario: A previewed file
- **WHEN** a pinned Content pane shows `/work/a/notes.md` while the Files pane is in `/tmp`, and the user clicks its target button
- **THEN** the Files pane opens `/work/a` with `notes.md` selected and its tree shows `a`
