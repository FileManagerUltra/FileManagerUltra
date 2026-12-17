## ADDED Requirements

### Requirement: Running programs hold up quitting
A terminal whose foreground process group is not its shell's SHALL count as running work when the app quits, so the quit prompt lists it under "Still running" with Keep running and Quit anyway, as running copies and syncs are. The entry SHALL name the program where the system shows it without FFI (Linux: the foreground group's command name, with control characters removed and at most 32 characters), as "“name” in a terminal", and otherwise read "A program in a terminal". A terminal with only its idle shell, or whose shell has exited, SHALL NOT hold up quitting. Where the platform cannot tell (Windows), terminals SHALL NOT add to the prompt. The prompt's note SHALL say that quitting ends programs running in terminals.

#### Scenario: A build runs in a terminal
- **WHEN** a terminal runs `cargo build` and the user quits
- **THEN** one prompt lists "“cargo” in a terminal" under Still running, with Keep running and Quit anyway

#### Scenario: Idle shell
- **WHEN** every terminal only shows its shell prompt and nothing else is unsaved or running
- **THEN** the app quits without asking

#### Scenario: Keep running
- **WHEN** the prompt lists a terminal program and the user chooses Keep running
- **THEN** the app stays open and the program keeps running

### Requirement: Running programs hold up closing their pane or tab
Closing a pane, or a workspace tab, whose terminal runs a program besides its shell SHALL ask first through the same one prompt used for unsaved changes, listing each such program under "Still running" with the same names as on quit. With nothing unsaved, the prompt SHALL be titled "Close while a program is running?" and offer Keep running (Esc) and Close anyway; its note SHALL say that closing ends the programs running in these terminals. Close anyway SHALL close and end them; Keep running SHALL leave the pane, the tab and the programs as they were. Terminals that stay open, and other running work (copies, syncs), SHALL NOT be listed. An idle shell SHALL NOT hold up closing.

#### Scenario: Close a pane running a build
- **WHEN** a terminal pane runs `cargo build` and the user closes that pane
- **THEN** the prompt lists "“cargo” in a terminal", and Close anyway closes the pane and ends the build

#### Scenario: Keep running on close
- **WHEN** the prompt for closing a pane or a tab lists a terminal program and the user chooses Keep running
- **THEN** the pane or tab stays open and the program keeps running

#### Scenario: Idle terminal pane
- **WHEN** a terminal pane only shows its shell prompt and the user closes it
- **THEN** it closes without asking
