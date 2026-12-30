# listing-view-modes Specification

## Purpose
TBD - created by archiving change add-listing-view-modes. Update Purpose after archive.
## Requirements
### Requirement: Each Files pane has a view mode
Every Files pane SHALL persist List, Regular, Details or Thumbnails independently, including in named workspaces. New panes and pre-mode layouts SHALL use the default preference. Switching SHALL reuse current directory data without re-reading it, preserve sort, selection and focused entry where representable, and keep the cursor visible. Only requested recursion may require an additional walk. When leaving a recursive gallery, descendant-only selections SHALL NOT become targets of commands in the root listing. Keep them as transient gallery state until the root or selection changes.

#### Scenario: Old state files load in the default mode
- **WHEN** a layout predates view modes and the default is Regular
- **THEN** restored Files panes use Regular

#### Scenario: Switching keeps the selection and focus
- **WHEN** three entries are selected with the cursor on the 150th entry and the user switches from Regular to List or non-recursive Thumbnails
- **THEN** selection and cursor remain visible at the same entries without a directory job

#### Scenario: Saved workspaces keep each pane's mode
- **WHEN** a user saves a List pane beside a Thumbnails pane and changes the preference before restoring
- **THEN** both modes restore as saved

### Requirement: The default view mode is a preference
Preferences > Files SHALL offer List, Regular, Details and Thumbnails through `prefs.listing.view {mode}` accepting `list`, `regular`, `details`, `thumbnails`. Regular SHALL remain the factory and unknown-on-disk fallback. Invalid commands SHALL return `Err` without mutation. Preference changes SHALL affect only subsequently created panes.

#### Scenario: New panes follow the preference
- **WHEN** the default becomes Thumbnails and the user creates another Files pane
- **THEN** only the new pane adopts Thumbnails

#### Scenario: Bad preference params
- **WHEN** the mode is `grid`
- **THEN** the command fails without changing the preference

### Requirement: View mode commands, menu flyout and shortcuts
`view.mode.list`, `view.mode.regular`, `view.mode.details`, `view.mode.thumbnails` and `view.mode.cycle` SHALL accept `{pane?}`, default to focused Files and reject invalid parameters or unsupported pane kinds without mutation. The View > View mode radio group SHALL mark the active mode and show bound shortcuts, followed by Next view mode. Cycle order SHALL be List, Regular, Details, Thumbnails, List. Retain Ctrl+F1/F2/F3 for the first three; Thumbnails and cycle SHALL be bindable without stealing existing bindings.

#### Scenario: Choose from the flyout
- **WHEN** Thumbnails is chosen
- **THEN** that pane changes and the flyout marks Thumbnails

#### Scenario: Shortcut in a Files pane
- **WHEN** Ctrl+F1 is pressed in Thumbnails
- **THEN** the pane switches to List

#### Scenario: Flyout with a terminal focused
- **WHEN** a terminal is focused
- **THEN** the flyout is disabled

#### Scenario: Bad params
- **WHEN** an invalid pane ID is dispatched
- **THEN** an error is returned and all panes keep their mode

### Requirement: A header toggle button cycles the mode
Each Files pane in use (active, or its header hovered or reached by keyboard) SHALL show exactly one keyboard-accessible view-mode button in every mode: in the pane header, among the icons at its right end, or at the right end of the listing header where the pane header is too narrow or Minimal. Its main action SHALL cycle that pane on click, Enter or Space, updating its icon immediately. A separate dropdown affordance SHALL select directly and offer Density. The tooltip SHALL identify current and next modes and shortcuts. Use theme tokens including high contrast.

#### Scenario: Click the toggle in Regular
- **WHEN** the user cycles Regular
- **THEN** the pane shows Details

#### Scenario: One view button
- **WHEN** a Files pane with Full headers is made narrower until the view button no longer fits in its header
- **THEN** the button appears in the listing header instead, and never in both

#### Scenario: Click the toggle in Details
- **WHEN** the user cycles Details twice
- **THEN** the first click shows Thumbnails and the second List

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

### Requirement: Pane density override
Each Files pane SHALL offer Inherit, Compact, Standard and Comfortable with Inherit as the backward-compatible default. Target unscaled row heights are 22, 28 and 36 logical points, increased as needed for font metrics, line spacing and accessible controls. Persist overrides per pane. Density SHALL NOT change thumbnail resolution or sibling layouts.

#### Scenario: Pane override
- **WHEN** the left pane is Compact, the right inherits and global density changes
- **THEN** only the right pane follows the new density and both keep their focused entry in view

