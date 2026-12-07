## MODIFIED Requirements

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
