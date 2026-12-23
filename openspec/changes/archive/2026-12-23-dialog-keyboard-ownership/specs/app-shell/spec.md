## ADDED Requirements

### Requirement: An open dialog has the keyboard
While a dialog is open, no key press SHALL reach a pane or start a pane or file command. A dialog is a window that asks something or holds a form, including Find Files, Properties, Preferences, Synchronize Folders, sign-in and host-key windows and every question of a running job. A panel, such as Activity or the Equalizer, SHALL leave the keyboard to the panes except while one of its own fields has text focus.

#### Scenario: File exists over a Files pane
- **WHEN** "File exists" is open over a Files pane with a focused row and the user presses Enter or Delete
- **THEN** the row is not opened and no delete is started or asked for

#### Scenario: Dialog over a terminal
- **WHEN** a dialog is open while a Terminal pane is focused and the user types
- **THEN** nothing is sent to the shell

#### Scenario: Synchronize Folders
- **WHEN** Synchronize Folders is open and the user presses Delete
- **THEN** nothing is deleted in the pane behind it
- **AND** after the window is minimized, pane shortcuts work again

#### Scenario: Activity panel open
- **WHEN** the Activity panel is open and the user presses the Down arrow
- **THEN** the cursor moves in the focused Files pane

### Requirement: The last opened dialog gets Esc and Enter
When several dialogs are open, only the one opened last SHALL receive Esc and Enter, and one key press SHALL affect at most one dialog. An open drop-down or menu inside it SHALL get Esc first. The key press that opens a dialog SHALL NOT also answer it.

#### Scenario: Chooser opened from a form
- **WHEN** a folder chooser is opened from Find Files and the user presses Esc
- **THEN** the chooser closes and Find Files stays open

#### Scenario: One press, one dialog
- **WHEN** two dialogs are open and the user presses Esc once
- **THEN** only the one opened last closes
