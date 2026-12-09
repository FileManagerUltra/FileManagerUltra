## MODIFIED Requirements

### Requirement: Columns show identity, size, time and kind, and are sortable
In Regular view the listing SHALL show name, size, modified time and entry kind; in Details view it SHALL show name and the pane's chosen columns (capability `listing-columns`); in List view it SHALL show names only, sorted through the header's sort dropdown (capability `listing-view-modes`). Clicking a column header SHALL sort by that column, toggling ascending/descending on repeat, with directories-first as a toggleable option — sorting is a command, executed over the cached entries.

#### Scenario: File times use the operating system timezone
- **WHEN** a file timestamp is displayed in a listing, Properties or a conflict dialog
- **THEN** it uses the operating system timezone detected at startup, respecting daylight-saving rules at the file's timestamp and the selected date format
- **AND** local and remote files use the same local display timezone; stored timestamps and sorting remain unchanged
- **AND** timezone detection and timezone-data loading occur before rendering, never per row or per frame
- **AND** if timezone detection fails, UTC is used with a visible notice and a diagnostic rather than silently claiming local time
- **AND** explicitly UTC log filters and log source timestamps are unchanged

#### Scenario: Header click sorts without a re-read
- **WHEN** the user clicks the Size header
- **THEN** the cached entries are re-sorted in memory, the header shows the sort direction, and no job is submitted

#### Scenario: Directories first
- **WHEN** `view.sort.dirs_first` is on (default)
- **THEN** directories sort ahead of files within every sort column

### Requirement: Keyboard navigation moves the focus row
Arrow keys and Home/End SHALL move the focused row within the listing, including the `.` and `..` rows; with Shift held the movement extends the selection over entry rows; plain movement clears a multi-selection to the focused row. Home SHALL land on `.`, and Up from `..` SHALL reach `.`. In List view Left and Right SHALL move by one column as specified in `listing-view-modes`; in Regular and Details they keep their current behaviour.

#### Scenario: Arrow down with a multi-selection
- **WHEN** three rows are selected and the user presses Down without a modifier
- **THEN** the selection collapses to the new focused row

#### Scenario: Home reaches the current-folder row
- **WHEN** the user presses Home in the listing
- **THEN** the cursor is on `.`

#### Scenario: Up walks through the special rows
- **WHEN** the cursor is on the first entry and the user presses Up twice
- **THEN** the first press moves to `..` and the second to `.`

#### Scenario: Left and Right in List view
- **WHEN** the pane is in List view and the user presses Right
- **THEN** the cursor moves one column to the right, not into another pane or the tree

### Requirement: Page keys move a screenful
PageUp and PageDown SHALL move the focused row by one visible screenful (minus one row so a row of context survives; in List view minus one column), with Shift extending the selection exactly like the arrow keys; the list SHALL scroll to keep the focused row visible on the same frame.

#### Scenario: Page down
- **WHEN** the user presses PageDown in the listing
- **THEN** the focused row advances by one screenful and the listing scrolls to it

#### Scenario: Shift page down
- **WHEN** the user holds Shift and presses PageDown
- **THEN** the selection grows from the anchor through the new focused row

#### Scenario: Page down in List view
- **WHEN** four columns of 28 rows are fully visible in List view and the user presses PageDown
- **THEN** the cursor advances by 3 × 28 entries and its column is scrolled into view
