## Why

The terminal change (`terminal-screen-reader`) makes the terminal readable, but the part of the app
people use most, the file panel and its dialogs, is only half exposed. Probing the accessibility
tree of a Files pane and the New folder dialog shows:

- Listing rows are `ListItem`s with a name and selected state, but no list container, no position
  ("3 of 120"), no size, date, type or Git status, and the description is the full path. Folders read
  "docs/" (the slash is spoken). The keyboard cursor is app state, so the screen reader never learns
  which row is "current" when arrows move it.
- Nothing is announced when a folder opens or fails to load, when the selection changes, when a copy
  finishes or fails, or when a notice or status message appears.
- Places, the folder tree, the current-folder row and column headers show as `Unknown` nodes or as
  plain buttons with leading blanks ("   docs"), with no level, expanded or sort state.
- Dialogs are `Window`s, not dialogs. Text fields can be unnamed (New folder's field has no label),
  and a validation message ("Not a valid name") is plain text that is never announced.

## What Changes

- The Files listing exposes a list with one item per visible row: name, kind, size, modified time,
  type, Git status and any visible Details columns, plus position and set size. The keyboard cursor
  is the list's active item, so the screen reader follows arrow-key navigation. Paths move to the
  tooltip only.
- App events are announced politely through one live region: entering a folder (name and item count,
  "empty", or the error), selection changes ("3 selected"), file-job completion and failure, notices
  and status messages. Errors in dialogs are announced assertively.
- Folder tree and Places get tree/list roles with level, expanded and selected state; the
  current-folder row, column headers (with sort direction), breadcrumbs, the status bar counts and
  context-menu items get roles and names.
- Every dialog is a modal `Dialog` named by its title and described by its message; every field is
  labelled; validation errors are linked to their field and announced; focus moves into the dialog
  on open and returns to the pane on close.
- Preferences › General › Screen reader › "Announce file panel changes" (default on) turns the
  announcements off.
- No visual change except the tooltip text; nothing is built while no assistive technology runs.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `accessibility`: (introduced by the unarchived `terminal-screen-reader`; archive it first) adds
  app-wide live announcements and accessible dialogs.
- `file-listing`: the listing's accessibility nodes, cursor and announcements.
- `file-tree`: tree and Places accessibility nodes.

## Impact

- `fm-engine`: a generic announcement queue on `Session` (generalising the terminal `Announcer`),
  hooks where folders load, selections change, jobs finish and notices are set, new pref
  `announce_file_changes`.
- `fm-ui`: new `a11y.rs` helpers (list, dialog, live region), changes in `listing.rs`,
  `listing_details.rs`, `tree.rs`, `places.rs`, `locationbar.rs`, `dialogs.rs` and the other dialog
  files, `preferences.rs`; `fm-app` status bar and context menus.
- Tests: `egui_kittest` tests on roles, names and state; engine tests on what is announced; manual
  Orca, NVDA, Narrator and VoiceOver checks in `docs/development.md`.
- No new dependencies.
