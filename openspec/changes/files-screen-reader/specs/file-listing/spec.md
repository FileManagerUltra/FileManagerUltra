## ADDED Requirements

### Requirement: The listing is exposed to screen readers
The listing SHALL expose a list node named "<folder name> files" whose items are the rows drawn,
each with: a name (the file name without a trailing slash), its kind (folder, file or link, and
"cannot be opened" for unusable names), its size, modified time and type as shown, its Git status,
its selected state, and its position and the number of rows in the folder (the listing is
virtualized, only drawn rows exist as nodes, the set size is the folder's). In Details view the
description SHALL also give each visible column's header and value. Paths SHALL be in the tooltip
only. Control characters in names SHALL be replaced as they are on screen. The column headers SHALL
be exposed as column headers with their sort direction, and the current-folder row and the
parent-folder row SHALL be named ("Current folder", "Parent folder") and say where they lead.

#### Scenario: Reading a row
- **WHEN** the cursor is on `report.pdf` (12 KB, modified 10 Dec 2026), the 3rd of 120 rows
- **THEN** the screen reader reads "report.pdf, PDF document, 12 KB, modified 10 Dec 2026, 3 of 120",
  and "selected" when it is selected

#### Scenario: A folder
- **WHEN** the cursor is on the folder `docs`
- **THEN** it is read as "docs, folder", not "docs/"

#### Scenario: Sorted column
- **WHEN** Details view is sorted by Size, descending
- **THEN** the Size column header is exposed as sorted descending

### Requirement: The cursor row is the list's active item
While a pane has keyboard focus, its list SHALL hold the screen reader's focus and name the cursor
row as the list's active item, so that Up, Down, Home, End, Page Up and Page Down are read as
moving to that row. Space and Ctrl+Space (selection) SHALL be reported by the row's selected state
changing. The cursor row SHALL be scrolled into view and, when it is not yet drawn, SHALL still be
reachable by the screen reader's review commands once it is.

#### Scenario: Arrow navigation
- **WHEN** the user presses Down in the listing
- **THEN** the next row is announced with its name, kind, size and position

#### Scenario: Selecting
- **WHEN** the user presses Space on a row
- **THEN** the row's selected state changes and "selected" is read

#### Scenario: Switching panes
- **WHEN** the user switches to another Files pane
- **THEN** the screen reader moves to that pane's list and reads its cursor row
