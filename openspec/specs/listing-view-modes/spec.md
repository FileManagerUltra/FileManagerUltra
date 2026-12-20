# listing-view-modes Specification

## Purpose
TBD - created by archiving change add-listing-view-modes. Update Purpose after archive.
## Requirements
### Requirement: Each Files pane has a view mode
Every Files pane SHALL have a view mode, one of List, Regular and Details. The mode SHALL be saved per pane in the workspace state (including saved workspaces) and restored with it. A new Files pane (a new workspace, a split, a pane turned into Files) and a pane from a state file saved before view modes existed SHALL start in the default view mode from Preferences (see "The default view mode is a preference"). Changing the mode SHALL NOT re-read the folder, change the selection, the focused entry or the sort, and SHALL keep the focused entry visible.

#### Scenario: Old state files load in the default mode
- **WHEN** the default view mode preference is Regular and a workspace saved before view modes is restored
- **THEN** every Files pane shows the Regular layout

#### Scenario: Switching keeps the selection and focus
- **WHEN** three entries are selected, the cursor is on the 150th entry and the user switches from Regular to List
- **THEN** the same three entries are selected, the cursor is on the same entry, it is visible, and no job is submitted

#### Scenario: Saved workspaces keep each pane's mode
- **WHEN** the left pane is in List and the right pane in Details, the workspace is saved, the app restarts and the saved workspace is opened
- **THEN** each pane comes back in its own mode, whatever the default view mode preference says

### Requirement: The default view mode is a preference
Preferences › Files SHALL offer "Default view" as a choice row (List, Regular, Details), Regular out of the box, set through `prefs.listing.view {mode: "list" | "regular" | "details"}`; any other params SHALL return `Err` and change nothing, and a hand-edited prefs file with an unknown value SHALL read as Regular. Changing the preference SHALL apply to Files panes created afterwards and SHALL NOT change the mode of open panes or of panes in saved workspaces.

#### Scenario: New panes follow the preference
- **WHEN** the user sets Default view to Details and splits a pane
- **THEN** the new Files pane shows Details, and the existing panes keep their modes

#### Scenario: Bad preference params
- **WHEN** `prefs.listing.view` is dispatched with `{mode: "grid"}`
- **THEN** it returns `Err` and the preference is unchanged

### Requirement: View mode commands, menu flyout and shortcuts
The modes SHALL be set through commands: `view.mode.list`, `view.mode.regular` and `view.mode.details` (params `{pane?}`), and `view.mode.cycle {pane?}` going List → Regular → Details → List. Without `pane` they act on the focused Files pane; on a pane that is not a Files pane they SHALL fail with a notice and change nothing. The View menu SHALL contain a "View mode" flyout submenu holding List, Regular and Details as a radio group that marks the focused pane's mode and shows each shortcut, followed by a separator and "Next view mode" (`view.mode.cycle`); the flyout SHALL be disabled when the focused pane is not a Files pane. Default shortcuts SHALL be Ctrl+F1 (List), Ctrl+F2 (Regular) and Ctrl+F3 (Details), the same in every pane and context; `view.mode.cycle` has no default shortcut but can be bound. Malformed params SHALL return `Err` without changing state.

#### Scenario: Choose from the flyout
- **WHEN** the user opens View › View mode and chooses List
- **THEN** the focused Files pane switches to List and the flyout now marks List

#### Scenario: Shortcut in a Files pane
- **WHEN** a Files pane has focus and the user presses Ctrl+F1
- **THEN** that pane switches to List

#### Scenario: Flyout with a terminal focused
- **WHEN** the focused pane is a Terminal pane
- **THEN** View › View mode is disabled

#### Scenario: Bad params
- **WHEN** `view.mode.list` is dispatched with `{pane: "nope"}` or a non-object params value
- **THEN** it returns `Err` and no pane changes mode

### Requirement: A header toggle button cycles the mode
The listing header SHALL be shown in every mode. Its right end SHALL hold one view-mode toggle button whose icon shows the pane's current mode. Clicking it SHALL dispatch `view.mode.cycle` for that pane (List → Regular → Details → List) and the icon SHALL change on the same frame. Its tooltip SHALL name the current mode, the mode a click switches to, and the shortcuts. The button SHALL be a keyboard focus stop activated by Enter or Space, follow the theme tokens and render correctly in dark, light and high-contrast.

#### Scenario: Click the toggle in Regular
- **WHEN** a pane is in Regular and the user clicks the header's view-mode button
- **THEN** the pane switches to Details and the button shows the Details icon

#### Scenario: Click the toggle in Details
- **WHEN** a pane is in Details and the user clicks the button
- **THEN** the pane switches to List

### Requirement: List view flows names in columns
In List view the listing SHALL show each entry as an icon and its display name, without size, time or type. Entries SHALL fill a column top to bottom, then continue in the next column to the right; the number of rows per column SHALL be the number of whole rows that fit the pane's height (at least one). The `.` and `..` rows SHALL be the first two cells of the first column. All columns SHALL share one width: the widest display name in the folder plus icon and padding, measured once per directory revision and font scale (never per frame), clamped to 120..=360 logical pixels and never wider than the pane. Dragging the right edge of any column SHALL set that width for all columns (120..=900, never wider than the pane), for the folder shown: it is not saved, another folder fits its own names again, and double-clicking an edge fits the names at once. Longer names SHALL be truncated with an ellipsis inside their cell and show the full name in a tooltip. Git marks, hidden and cut dimming, the selection and the focus SHALL look the same as in Regular.

#### Scenario: Column-major order
- **WHEN** a folder holds 298 entries and 28 rows fit the pane
- **THEN** the first column shows `.`, `..` and the first 26 entries in sort order, and the second column continues with the 27th entry

#### Scenario: A long name is truncated
- **WHEN** one name is far longer than the 360 px cap
- **THEN** its cell ends with an ellipsis, no text overlaps the next column, and hovering shows the full name

#### Scenario: Resizing the pane
- **WHEN** the pane is made shorter so fewer rows fit
- **THEN** the entries reflow into more columns and the focused entry stays visible

#### Scenario: Resize the List columns once
- **WHEN** the user drags the right edge of the first column in List view 120 px to the right
- **THEN** every column becomes 120 px wider at once; after opening another folder the columns fit that folder's names again

### Requirement: List view scrolls horizontally and stays virtualized
List view SHALL scroll horizontally only. The mouse wheel and vertical touchpad scrolling SHALL scroll it horizontally. Only the columns that intersect the visible area SHALL be laid out and painted, so a folder of 200 000 entries costs no more per frame than one screenful. The horizontal offset SHALL be saved with the pane like the vertical offset of Regular, and a refresh SHALL NOT move it. Keyboard moves that scroll SHALL scroll by whole columns, and the furthest scroll position SHALL be a whole number of columns, so the leftmost column is not cut in half (blank space may follow the last column instead).

#### Scenario: 200 000 entries
- **WHEN** a folder of 200 000 entries is shown in List view
- **THEN** only the visible columns' cells are painted and scrolling stays smooth

#### Scenario: Wheel scrolls sideways
- **WHEN** the user turns the mouse wheel down over a List view
- **THEN** the listing scrolls to the right

#### Scenario: End shows whole columns
- **WHEN** the user presses End in a List view wider than the pane
- **THEN** the last entry is in view and the leftmost visible column starts at its left edge

#### Scenario: Refresh keeps the position
- **WHEN** the folder is refreshed while scrolled to the tenth column
- **THEN** the tenth column is still in view and the cursor has not moved

### Requirement: List view keyboard navigation follows the columns
In List view Up and Down SHALL move the cursor one entry back or forward in sort order, continuing into the previous or next column. Left and Right SHALL move it one column (rows-per-column entries) back or forward, landing on the first or last entry when the jump would pass either end. PageUp and PageDown SHALL move by the number of fully visible columns minus one, times rows-per-column. Home and End SHALL behave as in Regular (Home lands on `.`). Shift SHALL extend the selection for every one of these keys exactly as in Regular, and the listing SHALL scroll on the same frame to keep the cursor's column visible.

#### Scenario: Right jumps a column
- **WHEN** 28 rows fit and the cursor is on the third cell of the first column
- **THEN** pressing Right puts it on the third cell of the second column

#### Scenario: Right in the last column
- **WHEN** the cursor is in the last, partly filled column and the cell to its right does not exist
- **THEN** pressing Right moves the cursor to the last entry

#### Scenario: Down wraps to the next column
- **WHEN** the cursor is on the bottom cell of a column
- **THEN** pressing Down moves it to the top cell of the next column

#### Scenario: Shift Right extends the selection
- **WHEN** the user holds Shift and presses Right
- **THEN** every entry in sort order from the anchor through the new cursor is selected

### Requirement: List view mouse interaction matches Regular
Clicking, Ctrl/Shift-clicking, double-clicking, the context menu (on a cell, and the folder menu on empty space), dragging out and dropping onto a folder cell SHALL behave as on the same entry's Regular row, through the same row code. Below the cells a thin position bar SHALL show the horizontal position and SHALL scroll the view when clicked or dragged.

#### Scenario: Drop onto a folder cell
- **WHEN** files are dropped onto a folder's cell in List view
- **THEN** they are copied or moved into that folder exactly as when dropped on its Regular row

#### Scenario: Context menu on empty space
- **WHEN** the user right-clicks below the last cell of a column
- **THEN** the folder's context menu opens, as below the last Regular row

### Requirement: List view sorts through a dropdown button
In List view the header SHALL show, instead of column headers, a sort dropdown button labelled with the current sort key and a direction arrow. Its menu SHALL list Name, Size, Modified and Type, the current direction (Ascending / Descending) and Folders first; choosing an entry SHALL dispatch the existing sort commands, choosing the current key again SHALL reverse the direction. The dropdown SHALL be reachable and operable by keyboard.

#### Scenario: Change the sort in List view
- **WHEN** the user opens the sort dropdown and chooses Modified
- **THEN** `view.sort.mtime` is dispatched, the entries reflow in modification order without a re-read, and the button reads "Modified" with an arrow

#### Scenario: Choose the current key again
- **WHEN** the listing is sorted by Name ascending and the user chooses Name in the dropdown
- **THEN** it sorts by Name descending

