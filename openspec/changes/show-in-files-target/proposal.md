## Why

After scrolling the tree elsewhere there is no quick way back to the folder a pane is in, and a Content pane cannot show where its file is. The Git pane and Find Files can, but their folder icon does not say so.

## What Changes

- One target icon means "show this in Files": in the header of Files, Content and Git panes, and on the rows of Find Files (replacing the folder icons on Git and Find Files rows).
- The Git pane's pin moves to the left of its toolbar, where the Content pane has it.
- `pane.reveal {pane?}` (Ctrl+Shift+L) does the same for the focused pane.
- Showing an item always uses the Files pane focused last and always brings its folder into view in the tree.

## Capabilities

### Modified Capabilities

- `navigation`: the `pane.reveal` command and which Files pane is used.
- `panes`: the target button in the header.
- `git-commit`, `file-search`: the row button's icon and name.

## Impact

`fm-engine` (`reveal_cmds.rs`, `show_in_files`), `fm-ui` headers, Git rows and Find Files, the Go menu.
