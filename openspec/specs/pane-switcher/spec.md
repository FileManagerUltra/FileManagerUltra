# pane-switcher Specification

## Purpose
The Switcher (Ctrl+Shift+Tab) opens a new pane of any kind with one letter, switches workspace with a digit and adds a workspace with `W`, without another chord to learn.

## Requirements
### Requirement: Opening the Pane Switcher
`Ctrl+Shift+Tab` SHALL open the Pane Switcher (command `pane.switcher`, menu Panes ▸ Pane Switcher…) whenever no `Ctrl+Tab` workspace walk is in progress, including while a Terminal pane has focus and when there is only one workspace. An open dialog or a focused text field keeps the keys, as for `Ctrl+Tab`. The switcher has two columns: pane types on the left (selected when it opens) and open workspaces on the right. Up/Down (and Tab / Shift+Tab, Ctrl+Tab / Ctrl+Shift+Tab) SHALL move the selection within the current column, and Left/Right SHALL move it to the other column.

#### Scenario: Open from a Files pane
- **WHEN** a Files pane is focused and the user presses Ctrl+Shift+Tab
- **THEN** the Pane Switcher appears over the window and no workspace changes

#### Scenario: Open from a terminal
- **WHEN** a Terminal pane is focused and the user presses Ctrl+Shift+Tab
- **THEN** the switcher opens and nothing is sent to the shell

#### Scenario: Single workspace
- **WHEN** only one workspace exists and the user presses Ctrl+Shift+Tab
- **THEN** the switcher opens, with that one workspace in the right column

#### Scenario: Move between columns
- **WHEN** the switcher is open with Terminal selected and the user presses Right
- **THEN** the selection moves to the active workspace in the right column; Left returns to the pane types

### Requirement: Pane type list
The switcher SHALL list every pane kind offered by the pane kind selector, in this order and with these letters: Files `F`, Terminal `T`, Preview `P`, SFTP `S`, Network `N`, Trash `B`, Media `M`, Git `G`. Each row SHALL show its letter, the kind's icon and its label. A kind that already has a pane in the current workspace SHALL show a marker. Below the list, the folder of the focused pane SHALL be shown. Colours come from theme tokens, and the popup SHALL render correctly in dark and light and at every UI zoom.

#### Scenario: Rows and markers
- **WHEN** the workspace has a Files pane and a Terminal pane and the switcher opens
- **THEN** it shows eight rows with letters F, T, P, S, N, B, M, G, and only Files and Terminal carry the marker

### Requirement: Choosing a type opens a new pane
Pressing a row's letter (with or without Ctrl/Shift still held), pressing Enter on the selected row, or clicking a row SHALL close the switcher and dispatch `pane.open` for that kind. A new pane SHALL open even when a pane of that kind already exists; the only exception is Media, which follows the single-Media-pane rule. The UI SHALL pass the axis that splits the focused pane along its longer side (wider than tall → right, otherwise down).

#### Scenario: Second terminal
- **WHEN** a Terminal pane is focused, the switcher is open and the user presses T
- **THEN** a second Terminal pane opens beside it, focused, and the first terminal keeps running

#### Scenario: Another Files pane
- **WHEN** the workspace already has a Files pane and the user chooses Files with the mouse
- **THEN** a new Files pane opens next to the focused pane

#### Scenario: Media already open
- **WHEN** a Media pane exists and the user presses M in the switcher
- **THEN** the existing Media pane is focused and no pane is added

#### Scenario: Tall pane
- **WHEN** the focused pane is taller than it is wide and the user presses G
- **THEN** the new Git pane opens below it

### Requirement: Workspace list
The right column SHALL list the open workspaces in tab order, each with its digit (`1`–`9`, then `0` for the tenth, matching Ctrl+1…9/0), its name, and small icons of the pane kinds it contains. The active workspace SHALL be marked. Pressing a workspace's digit (with or without modifiers held), pressing Enter on a selected workspace, or clicking it SHALL close the switcher and dispatch `workspace.switch` to that workspace. When there are more than ten workspaces, the ones past the tenth SHALL be listed without a digit, reachable by arrows and the mouse. Choosing the active workspace closes the switcher and changes nothing.

#### Scenario: Switch by digit
- **WHEN** three workspaces are open, the first is active, the switcher is open and the user presses 3
- **THEN** the switcher closes and the third workspace is active, as with Ctrl+3

#### Scenario: Switch with arrows
- **WHEN** the user presses Right, Down and Enter in the switcher
- **THEN** the workspace below the active one becomes active

#### Scenario: Pane icons
- **WHEN** a workspace holds a Files pane and a Git pane
- **THEN** its row shows the Files and Git icons after its name

### Requirement: New workspace from the switcher
The right column SHALL end with a "New Workspace" row, with a plus icon and the key `W`. Pressing `W` or `+` (with or without modifiers held, numpad plus included), pressing Enter on that row, or clicking it SHALL close the switcher and dispatch `workspace.new`, exactly as Ctrl+T does.

#### Scenario: New workspace by key
- **WHEN** two workspaces are open, the switcher is open and the user presses W
- **THEN** the switcher closes, a third workspace exists and it is active

#### Scenario: New workspace with arrows
- **WHEN** the user presses Right, then End, then Enter in the switcher
- **THEN** a new workspace is created and becomes active

### Requirement: Closing without a choice
Escape, a click outside the popup, or the window losing focus SHALL close the switcher without changing anything. Releasing Ctrl/Shift SHALL NOT close it or pick a row. Keys that are not a row letter, a workspace digit, `W`/`+` or a navigation key SHALL be ignored while it is open, and SHALL NOT reach the pane underneath.

#### Scenario: Release modifiers
- **WHEN** the user presses Ctrl+Shift+Tab and releases all keys
- **THEN** the switcher stays open with the first row selected, and pressing T then opens a terminal

#### Scenario: Escape
- **WHEN** the switcher is open and the user presses Escape
- **THEN** it closes and the layout is unchanged

#### Scenario: Other keys are swallowed
- **WHEN** the switcher is open over a terminal and the user presses X
- **THEN** nothing happens and nothing is sent to the shell

