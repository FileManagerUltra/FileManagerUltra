# workspaces Specification

## Purpose
TBD - created by archiving change workspaces. Update Purpose after archive.
## Requirements
### Requirement: Workspace tabs
The window SHALL show a tab bar of open workspaces. Each workspace owns its full pane layout; switching tabs MUST NOT disturb the others, and background terminals keep running. Closing the last tab replaces it with a fresh default. Dragging a tab (`workspace.move {from, to}`) SHALL reorder the tabs and the saved workspaces that are open as tabs, so they open at the next start in the order last arranged; saved workspaces that are not open keep their place, and a reorder is not an unsaved change. While a tab is dragged, a bar between the tabs SHALL show where it will land.

#### Scenario: Terminals reopen where they were
- **WHEN** a workspace with a Terminal pane whose shell was moved to `D:\work` is saved, closed and opened again
- **THEN** the terminal starts in `D:\work`, and moving the shell after saving does not mark the workspace unsaved

#### Scenario: Tab order survives a restart
- **WHEN** workspaces A, B and C open at startup and the user drags C before A, quits and starts again
- **THEN** the tabs open as C, A, B

#### Scenario: Switch keeps state
- **WHEN** the user changes a pane in tab 1, opens tab 2 and returns to tab 1
- **THEN** tab 1's layout is unchanged and pane ids never clash across tabs

#### Scenario: Shortcuts
- **WHEN** Ctrl+1..9/0 is pressed
- **THEN** the Nth open tab becomes active; Ctrl+T / Ctrl+W add / close, and are ignored while a terminal pane has focus
- **AND** while Preview has focus, Ctrl+0 resets preview zoom instead of switching to tab 10; Ctrl+1..9 still switch tabs
- **AND** text fields and dialogs retain keyboard ownership; macOS uses Cmd for these application shortcuts

#### Scenario: Digit keys, whatever they type
- **WHEN** Ctrl+Shift+1..9 is pressed (Shift+1 types `!` on US layouts), or Ctrl plus a digit key on a layout where digits need Shift (AZERTY)
- **THEN** the tab of that digit key becomes active, exactly as with Ctrl+1..9
- **AND** Ctrl+Shift+0 keeps resetting the zoom

#### Scenario: Bad params
- **WHEN** `workspace.switch {n: 0}` or an out-of-range tab runs
- **THEN** the command returns an error and nothing changes

### Requirement: Reopening a closed tab
`workspace.reopen` (Ctrl+Alt+W, Workspace menu, and the context menus of the tabs and the `+` button) SHALL bring back the most recently closed workspace tab at its old place in the tab row, with its panes, locations, name and unsaved state, and make it active. The last ten closed tabs SHALL be kept, in memory only (not across restarts). Closing the untouched built-in tab keeps nothing. With nothing to reopen the command SHALL fail with a notice and change nothing.

#### Scenario: Undo an accidental close
- **WHEN** the user closes the tab "Media" (third of four) and then presses Ctrl+Alt+W
- **THEN** "Media" is the third tab again, active, with the same panes as before it was closed

### Requirement: Saved workspaces
At most 10 workspaces SHALL be saved, with unique case-insensitive names of 1–40 characters without control characters. Each has Auto-save, Open at startup and Default flags. Auto-save writes changes back continuously; otherwise only `workspace.save` writes.

#### Scenario: Cap
- **WHEN** an 11th workspace is saved
- **THEN** the command fails with an actionable error

### Requirement: Startup restore
On start, saved workspaces flagged Open at startup SHALL open; else the Default one; else a built-in single pane. Corrupt, oversized or invalid entries MUST be skipped with a notice and never crash.

#### Scenario: Round trip
- **WHEN** a saved workspace is written and the app restarts
- **THEN** its panes, locations and per-pane settings are restored

### Requirement: Unsaved changes prompt
Quitting or closing a non-auto-save workspace with unsaved changes (or a never-saved user tab) SHALL prompt Save / Discard / Cancel. Auto-save workspaces never prompt.

A workspace has unsaved changes only when its set-up differs from how it was saved or opened: the pane tree, split ratios, zoomed pane, pane kinds, sort, column and tree widths, pane zoom, the zoom mode and thumbnail settings of previews and collapsed Places sections. Navigation and momentary state SHALL NOT count: the folder a pane shows, its history, tree expansion and focus, the selection and cursor, which pane has focus, scrolling, the magnification of a preview, the settings a preview has for the shown file (Pretty, source view, Wrap), and pane id renumbering on restore. A workspace without Auto-save keeps the folders it was explicitly saved with; Auto-save keeps where its panes are.

#### Scenario: Navigating is no change
- **WHEN** the user opens a saved workspace, goes to other folders, selects files, expands the tree or focuses another pane, and quits
- **THEN** no prompt appears and the saved workspace still opens at its saved folders

#### Scenario: Set-up is a change
- **WHEN** the user changes a pane's sort, splits a pane or resizes a column
- **THEN** the tab is marked unsaved and quitting prompts

#### Scenario: Cancel
- **WHEN** the user cancels the quit prompt
- **THEN** the app keeps running with all tabs intact

#### Scenario: Don't ask again
- **WHEN** the user ticks "Don't ask again" and answers Save or Don't save
- **THEN** later quits and tab closes apply that answer without prompting, until the user sets "When quitting or closing a tab" back to Ask in Preferences › Workspaces; Cancel remembers nothing, and a remembered Save that fails prompts instead

#### Scenario: Preview settings of a file are no change
- **WHEN** the user magnifies a preview, turns on Wrap or Pretty in it, or selects another file and they reset
- **THEN** the tab is not marked unsaved

### Requirement: Persistence is private
`workspaces.json` SHALL contain no credentials, SHALL be written atomically with owner-only permissions, and SHALL be size-capped when read.

#### Scenario: Hostile file
- **WHEN** `workspaces.json` is oversized, malformed, or contains duplicate or oversize pane trees
- **THEN** the offending entries are skipped, a notice is shown, and the app starts normally

### Requirement: Switching tabs with Ctrl+Tab
Ctrl+Tab SHALL run `workspace.next` (Cmd on macOS keeps Ctrl here, as browsers do), including while a terminal pane has focus; an open dialog or text field keeps the keys (Preferences uses them for its topics). `workspace.prev` SHALL have no shortcut of its own: Ctrl+Shift+Tab opens the Pane Switcher, except during a held Ctrl+Tab walk, where it steps back as described below. The preference `workspace_tab_order` SHALL choose the order: `recent` (default) or `cycle`. With `recent`, the first Ctrl+Tab activates the most recently used other tab; pressing Tab again while Ctrl stays held moves to the next older one (Shift+Tab goes back), and releasing Ctrl makes the tab reached the most recently used one; switching by any other means also counts as use. With `cycle`, Ctrl+Tab activates the tab to the right, wrapping around; the tab to the left is reached through Workspace ▸ Previous. With one tab both commands do nothing and are disabled.

#### Scenario: Back and forth
- **WHEN** order is `recent`, the user works in tab 3, switches to tab 1 with Ctrl+1, then presses and releases Ctrl+Tab
- **THEN** tab 3 is active; pressing and releasing Ctrl+Tab again returns to tab 1

#### Scenario: Holding Ctrl walks further back
- **WHEN** order is `recent`, tabs were used in the order 2, 4, 1 (1 active), and the user holds Ctrl and presses Tab twice
- **THEN** tab 2 is active after the second press, and after releasing Ctrl the recent order is 2, 1, 4

#### Scenario: Shift+Tab inside a walk
- **WHEN** order is `recent`, the user holds Ctrl, presses Tab twice and then Shift+Tab
- **THEN** the walk steps back one tab and the Pane Switcher does not open

#### Scenario: Ctrl+Shift+Tab outside a walk
- **WHEN** no walk is in progress and the user presses Ctrl+Shift+Tab
- **THEN** the Pane Switcher opens and the active workspace is unchanged

#### Scenario: Cycle order
- **WHEN** order is `cycle`, the last tab is active and Ctrl+Tab is pressed
- **THEN** the first tab becomes active; Workspace ▸ Previous from the first tab activates the last

#### Scenario: Bad params
- **WHEN** `workspace.next` or `workspace.prev` receives malformed params, or `workspace_tab_order` is set to an unknown value
- **THEN** the command returns an error and nothing changes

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

The dock's header SHALL have a "Keep open in all workspaces" toggle, one for all its tools, called pinning here. Its icon SHALL be a paperclip and not the pin, which means staying on one file or repository. While pinned, the dock SHALL keep its tool, visibility, height and running terminal in whichever workspace is shown, and survive closing any workspace. After a restart it SHALL still be pinned, but collapsed. It SHALL NOT count as a change to a workspace or be saved with one. A workspace's own dock SHALL wait behind it with its terminal running, and return when the dock is unpinned. Unpinning SHALL leave the dock in the workspace shown; when that workspace has a terminal or Git panel of its own waiting, the pinned dock SHALL return to the workspace it was pinned in, or unpinning SHALL be refused with the reason when that one is closed. Unpinning SHALL never end a terminal.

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

