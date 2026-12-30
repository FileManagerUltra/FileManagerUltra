# sync-ui Specification

## Purpose
The sync view: folder pickers, mode selection, comparison grid, per-item decisions, summary and profile list.
## Requirements
### Requirement: Sync view layout
The sync view SHALL show a top bar (left folder, mode selector, right folder, Compare and Synchronize buttons), a comparison grid, a summary bar and a profile list. Folders SHALL be chosen through the existing path/place pickers.

#### Scenario: Open from panes
- **WHEN** `sync.open` runs with two panes open
- **THEN** the view opens with the panes' folders prefilled as left and right

### Requirement: Comparison grid
The grid SHALL be virtualized and list, per item: left name/size/mtime, an action marker (copy right, copy left, delete left, delete right, skip, conflict, equal), and right name/size/mtime. Rows SHALL be filterable by action type and sortable by path, size or time. Conflict rows SHALL be visually distinct.

#### Scenario: 100 000 rows
- **WHEN** a plan holds 100 000 items
- **THEN** only visible rows are laid out and a frame does not wait on I/O

### Requirement: Per-row action override
The user SHALL be able to change an item's action (including resolving a conflict by choosing a direction, or excluding the item) before running, through `sync.set_action`. The summary SHALL update immediately.

#### Scenario: Resolve conflict
- **WHEN** the user sets a conflict row to copy left to right
- **THEN** the conflict count drops by one and that file is copied on run

### Requirement: Summary and confirmation
The summary bar SHALL show counts and bytes per action, deletes (flagging permanent ones), conflicts and attribute warnings. Synchronize SHALL show the deletion confirmation required by the safeguards before running.

#### Scenario: Permanent deletes
- **WHEN** the plan contains permanent deletes
- **THEN** the confirmation names their number and the target

### Requirement: Progress and results
Running SHALL show progress in the jobs panel and per-item results (done, failed, warning with unpreserved attributes) in the grid; failures SHALL be actionable messages.

#### Scenario: Failure
- **WHEN** one file fails to copy
- **THEN** its row shows the error, the rest continue and the run ends as partially failed

### Requirement: Theming and thin UI
The view SHALL use only theme tokens (dark and light) and SHALL dispatch commands by id; it SHALL NOT call backends or `fm-sync` directly.

#### Scenario: Light theme snapshot
- **WHEN** the sync view is rendered with `Tokens::light()` and `Tokens::dark()`
- **THEN** both snapshots show readable text and distinct action markers

### Requirement: Guided setup navigation
Synchronize Folders SHALL expose Guided setup and Advanced as mode tabs with a separate Open saved action. Guided setup SHALL show a numbered list of seven steps with the current step identified by name and number. The form SHALL stack both labelled paths, each with Browse, with Swap folders between them. Back and destination-labelled Next SHALL respect existing validation. Navigation SHALL NOT initiate synchronization or bypass confirmation.

#### Scenario: Edit folder pair
- **WHEN** the user swaps two distinct paths, advances to Goal and returns with Back
- **THEN** both paths retain their swapped positions and Folders is current

#### Scenario: Invalid input
- **WHEN** a required folder is blank
- **THEN** the user cannot advance past Folders via Next or the step list

#### Scenario: Narrow window
- **WHEN** the step list would crowd out the form
- **THEN** a compact step number, total and title replace it and navigation remains reachable

### Requirement: Folders kept in sync are recognisable in Jobs
A sync that is kept going SHALL have its own mark in Jobs: two arrows that turn slowly, and faster while it compares or copies. While changes wait for the user's approval it SHALL have the waiting mark instead. The words SHALL say the same.

#### Scenario: Nothing to do
- **WHEN** two folders are kept in sync and match
- **THEN** Jobs shows the turning arrows and "Up to date"

