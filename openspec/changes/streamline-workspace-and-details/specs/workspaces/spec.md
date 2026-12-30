## ADDED Requirements

### Requirement: Compact horizontal workspace navigation
The window SHALL show flat text tabs with existing shortcut digits, an active underline and close controls revealed on hover or keyboard focus without shifting adjacent tabs. It SHALL preserve unsaved indicators and access to workspace creation. When tabs overflow, the active tab SHALL remain visible and a keyboard-accessible control SHALL show the hidden count and list hidden workspaces in tab order.

#### Scenario: Switch to a hidden workspace
- **WHEN** nine workspaces are open, seven fit and the user chooses the ninth from "2 more"
- **THEN** the ninth becomes visible and underlined with digit 9, without changing workspace order

#### Scenario: Keyboard access to close
- **WHEN** keyboard focus enters a tab without pointer hover
- **THEN** its close action is visible and reachable without moving the other tabs

### Requirement: Browser-style workspace actions
The tab strip SHALL switch whole workspaces, retain Ctrl+1 through Ctrl+9, Ctrl+0 and Ctrl+Tab with existing context exceptions, and support creation via +, drag reorder with insertion feedback, middle-click close, double-click rename and a keyboard-accessible context menu for rename, duplicate, pin/unpin and closing other tabs. Pinning SHALL keep tabs in a leading group without renumbering shortcuts independently of actual tab order. A duplicate SHALL copy configuration, not live processes or in-flight jobs. Every close path SHALL honour existing unsaved-work, last-tab and running-terminal policies. Overflow SHALL expose hidden tabs first and allow searching all workspaces. Escape restores focus without switching.

#### Scenario: Close others with unsaved work
- **WHEN** Close others reaches a workspace with unsaved changes and the user cancels
- **THEN** that workspace stays open with its changes and remaining closes stop

#### Scenario: Search without reordering
- **WHEN** a matching tab is selected from overflow after filtering by name
- **THEN** that workspace becomes active without changing the order or interrupting background terminals

### Requirement: Restore legacy galleries in place
Opening named or startup layouts SHALL convert each active legacy Content thumbnail pane into Files in Thumbnails mode in the same leaf, preserving its ID, resolved folder, thumbnail size, grouping, sorting and recursion. Use the saved gallery location, then linked Files location, then the normal startup location with a notice. Ordinary previews with dormant gallery preferences SHALL remain Content. Migration SHALL preserve siblings, splits, focus and unrelated pins and SHALL NOT mark the layout dirty by itself.

#### Scenario: Mixed saved layout
- **WHEN** a layout containing Files, a Content gallery, a pinned code preview and a terminal is restored, saved and restored again
- **THEN** there are still four leaves, only the gallery has changed kind and the second restore produces the same layout

### Requirement: Collapsible workspace tool dock
The shell SHALL provide a bottom strip with Git, Terminal and Jobs, initially collapsed. Selecting a tool SHALL expand it below the working area without rewriting the saved split tree, also when a split already shows a terminal or Git pane, which stays as it is. Selecting the expanded tool again SHALL collapse it and restore prior focus. Switching tools or collapsing SHALL NOT stop jobs or terminals. Every tool SHALL take the same height below the same slim border, whatever its contents need, so switching tools moves nothing in the panes above. Persist chosen tool, visibility and height per workspace, not running processes; restore collapsed if a tool is unavailable. When the application starts, the dock SHALL be collapsed in every workspace whatever was saved, keeping its tool and height, and this SHALL NOT count as a change to a workspace. The dock's terminal SHALL start in the user's home folder, whatever the panes show. Jobs SHALL list its entries as rows over the full width, running work first and ended work and messages below it: a state mark, name and result on one line, with progress, speed or age, actions and dismiss at the right end. A result that does not fit beside the name, and every per-item error, SHALL show in full below it. State SHALL never be told by colour alone.

The dock's header SHALL have a "Keep open in all workspaces" toggle, one for all its tools, called pinning here. Its icon SHALL NOT be the pin, which means staying on one file or repository. While pinned, the dock SHALL keep its tool, visibility, height and running terminal in whichever workspace is shown, and survive closing any workspace. After a restart it SHALL still be pinned, but collapsed. It SHALL NOT count as a change to a workspace or be saved with one. A workspace's own dock SHALL wait behind it with its terminal running, and return when the dock is unpinned. Unpinning SHALL leave the dock in the workspace shown; when that workspace has a terminal or Git panel of its own waiting, the pinned dock SHALL return to the workspace it was pinned in, or unpinning SHALL be refused with the reason when that one is closed. Unpinning SHALL never end a terminal.

#### Scenario: Starting the application
- **WHEN** the application was closed with the dock open, pinned or not, and is started again
- **THEN** the dock is collapsed, no shell has started and no workspace is marked as changed

#### Scenario: Home folder
- **WHEN** a Files pane shows `/var/log` and the user opens Terminal on the dock
- **THEN** its shell starts in the home folder

#### Scenario: Pinned terminal across workspaces
- **WHEN** the user pins the dock with a running terminal and switches to, creates or closes workspaces
- **THEN** the same terminal stays open below the panes and keeps running, and no workspace is marked as changed

#### Scenario: Unpinning over another terminal
- **WHEN** the workspace shown has its own dock terminal waiting and the user unpins
- **THEN** that terminal returns here, the pinned one goes back to the workspace it was pinned in, and both keep running

#### Scenario: Terminal already open
- **WHEN** a pane in the workspace is a terminal and the user invokes Terminal on the dock
- **THEN** the dock opens with its own terminal and the focus, the pane keeps its shell, and invoking Terminal again collapses the dock and returns the focus

#### Scenario: Reading finished jobs
- **WHEN** the dock shows a running copy, a finished copy and an error message in a wide window
- **THEN** each takes one line, the running copy is on top with its progress bar and Cancel, and the dismiss crosses are in one column

#### Scenario: Background activity
- **WHEN** the dock is collapsed while a job runs
- **THEN** the Jobs indicator retains activity and errors and reopening shows the same job
