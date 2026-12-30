## ADDED Requirements

### Requirement: Searchable Details column chooser
The Details header menu SHALL take the form of a searchable panel reachable by right-click, a keyboard-accessible Columns button, a small arrow after the last heading at the right end of the Details header, or `view.details.choose {pane?, open?}` (View › View mode › Choose Columns), which SHALL return `Err` for a pane that is not in Details view. It SHALL focus search on opening, filter catalogue labels case-insensitively, expose checkbox states and remain open after each immediate toggle. Filtering SHALL NOT change the listing. Escape or Close SHALL dismiss the panel and restore focus to the invoking pane without reverting changes.

#### Scenario: Choose multiple columns
- **WHEN** a user searches for "DATE TAKEN", checks Date taken, clears search and toggles Size
- **THEN** both changes apply to the originating pane, grouped browsing returns and the chooser stays open

#### Scenario: Search matches nothing
- **WHEN** no column label matches
- **THEN** the chooser indicates no matches and the current column set remains intact

#### Scenario: Narrow split
- **WHEN** docking the chooser would leave less than 160 logical pixels for the listing
- **THEN** it overlays the originating pane without changing saved widths or sibling geometry

### Requirement: Scannable Details rows
Details SHALL right-align sizes, align timestamp digits, use monospace permissions and highlight selected rows across the visible table without vertical body grid lines. Header resize handles SHALL remain discoverable.

#### Scenario: Compare permissions while scrolling
- **WHEN** the user selects a file and scrolls horizontally to Permissions
- **THEN** the pinned filename and visible permissions share a continuous selection highlight under aligned headers

### Requirement: Details presets and ordering
The chooser SHALL offer the following ordered built-ins after pinned Name:

- Standard: Size, Modified, Type.
- Developer: Size, Modified, Permissions (Attributes on Windows), Owner, Group.
- Photography: Dimensions, Camera model, ISO, F-number, Date taken.
- Music: Artist, Album, Duration, Bitrate.
- Documents: Author, Pages, Modified, Size.

Applying a preset SHALL replace only this pane's optional set, keep retained widths and fit newly introduced columns. Dragging an optional header or invoking Move left/right SHALL reorder without sorting or resizing. Preserve the relative order of retained columns during toggles. The current set SHALL show Custom when no built-in matches. Name SHALL remain first. Persist ordered IDs and widths via `view.details.columns`, retaining the 24-column limit, validation, grouped catalogue, lazy loading and platform Reset defaults. Reset is not Standard.

#### Scenario: Reorder and reopen
- **WHEN** a user applies Photography, moves ISO before Dimensions and reopens the saved workspace
- **THEN** Name leads, ISO follows and previously chosen widths survive

#### Scenario: Invalid reorder
- **WHEN** a requested order duplicates an ID or tries to move Name
- **THEN** the command rejects it without changing order, sort or widths
