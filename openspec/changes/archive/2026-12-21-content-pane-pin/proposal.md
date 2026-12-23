## Why

A Content pane's source is picked from an "Active pane" dropdown that lists Files panes by number (with a big number overlaid on each pane while the list is open), but it cannot list Git panes, even though following focus onto a Git pane already shows its diff. The numbered list is also an indirection users have to decode. A single pin, as the Git pane already has (as a lock), is simpler: show what is focused, and pin it to keep it.

## What Changes

- **BREAKING (UI)**: The Content pane's source dropdown ("Active pane", "Pane N", "Live: <name>") is removed. In its place the header shows a pin toggle.
  - Unpinned (default): the pane follows focus, Files or Git pane, as "Active pane (follows focus)" does today.
  - Clicking the pin pins the pane to the Files or Git pane it shows at that moment; clicking again follows focus. Pinning and unpinning are always manual.
  - A Content pane pinned to a Git pane shows that pane's selected change (diff) whatever has focus.
  - A live preview (started with `editor.open_live_preview`) shows as pinned to its editor; unpinning returns it to following focus.
- The number overlay over panes is removed. Hovering the pin outlines the pane the Content pane shows (pinned or followed), and a pinned source pane carries a small pin mark in its header.
- Edit mode no longer keeps following in Edit mode:
  - While the buffer holds unsaved changes the pane never changes file, and its pin shows an *implied* pin ("Held: unsaved changes"), without changing the real pin. It cannot be unpinned until the changes are saved or discarded. A source move no longer shows the unsaved-changes warning; the warning stays for explicit actions (leave Edit mode, close the pane, quit).
  - With a clean buffer, when the source moves to another file, the pane leaves Edit mode and previews the new file, pinned or not.
- The Git pane's lock toggle becomes the same pin glyph with the same meaning (pinned to this repository / follows the Files panes).
- `pane.content.source` accepts a Git pane id; the command stays for scripts and the pin dispatches it.

## Capabilities

### New Capabilities
<!-- none -->

### Modified Capabilities
- `content-pane`: "Preview follows a source Files pane" becomes pin-based and covers Git panes; "Content panes can edit" changes how Edit mode reacts to a source move; "Preview can follow an editor" drops the picker; the toolbar requirement names the pin instead of the source picker.
- `text-editor`: "Live preview source" no longer offers the picker entry; "Autosave on focus loss" no longer warns on a source move.
- `git-commit`: "Git pane" names the pin toggle that keeps the pane on its repository.

## Impact

- `fm-layout`: `content_git_source`/`content_target` honour a Content pane pinned to a Git pane.
- `fm-engine`: `pane.content.source` accepts Git panes; `editor_follow`/`editor_holds` switch to preview on a clean move and hold quietly when dirty.
- `fm-ui`: Content header pin toggle with hover outline, pin mark on the source pane header, removal of `source_picker` and `number_overlay`, Git pane lock → pin glyph (new `Glyph::Pin`/`Glyph::Unpin`).
- AccessKit: the pin is a toggle button with a name that says what it is pinned to and a pressed state; the implied pin reports itself as disabled with the reason.
- Snapshots of Content and Git pane headers change.
- Open decision (not in this change): whether *Autosave on focus loss* stays on by default.
