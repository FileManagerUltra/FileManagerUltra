## MODIFIED Requirements

### Requirement: Quiet and minimal pane headers
Preferences > Appearance SHALL retain Full and Minimal headers (`prefs.set` key `minimal_pane_headers`, default false). Full headers SHALL keep title/location, type picker, pane-local zoom and applicable targets. The target, maximize, view-mode button and zoom SHALL appear on header hover, keyboard focus or active pane focus without moving existing controls; close and the type picker SHALL always be visible. The right end SHALL be the same in every pane: `…`, type picker, close. The other icons SHALL form one group before it, and before Disconnect and Connect in SFTP and Network panes. Hidden controls SHALL leave no gap between the others and not change the height of the header. A zoom other than 100 % SHALL stay visible. Use muted icons at rest (4.5:1 minimum), full foreground on focus, hover or active state. Minimal SHALL retain title/location, the type picker and, on the same terms, the Files target, omitting zoom, maximize, close and back/forward buttons. Omitted actions SHALL remain reachable by commands, shortcuts and menus.

#### Scenario: Minimal headers
- **WHEN** two Files panes use Minimal headers
- **THEN** both show their type, the active one its target, and Ctrl+Shift+X, Ctrl+Shift+W and Alt+Left still maximize, close and go back respectively

#### Scenario: Quiet icons light up
- **WHEN** a close button is hovered
- **THEN** its icon uses full foreground while inactive controls remain muted

### Requirement: Panes have a close button
In Full headers with room and more than one pane, each pane SHALL always show a drawn X named "Close pane" as the last control at the top right of its header, after the type picker, whether or not the pane is active, at least 24 by 24 points, matching maximize. `pane.close {pane?}` SHALL close the specified or focused pane and reject unknown or invalid IDs without changes. Ctrl+Shift+W (Cmd+Shift+W on macOS) SHALL close the focused pane even in terminals. Ctrl+W remains workspace close.

#### Scenario: Close by id
- **WHEN** a user clicks Close on an inactive pane in a three-pane layout
- **THEN** only that pane closes

#### Scenario: Close is always in the corner
- **WHEN** a pane is inactive and the pointer is elsewhere
- **THEN** its X is visible in the top right corner, and nothing in the header moves when the pointer reaches it

#### Scenario: Close from the keyboard
- **WHEN** a terminal beside a Files pane has focus and Ctrl+Shift+W is pressed
- **THEN** the terminal pane closes and the workspace stays open

### Requirement: Target button in the header
Every Files pane (including SFTP and Network) SHALL offer a keyboard-reachable crosshair, first of the header icons, named "Show current folder in the tree". It SHALL show in the active pane, on header hover and on keyboard focus, including in Minimal and narrow headers, and be hidden at rest. The header SHALL shorten the path rather than leave the target out or move it into overflow; where even a short path does not fit beside it, a Files header leaves out other controls first (back/forward, zoom, the Connect label, then maximize), all of which keys and menus still reach.

Content and Git panes SHALL show the crosshair named "Show in Files" before maximize on the same terms, except in Minimal headers or when too narrow to fit it beside the title. It SHALL be disabled for empty Content or Git without a selected row. Other pane kinds SHALL NOT show it. All targets SHALL be at least 24×24 points, keyboard reachable, muted at rest and dispatch `pane.reveal` with the invoking pane's ID.

#### Scenario: Two independent Files panes
- **WHEN** both trees are scrolled away and the user points at the inactive pane's header and clicks its target
- **THEN** its tree expands and scrolls to its current folder, preserving selection and leaving the other pane's tree unchanged

#### Scenario: A narrow pane
- **WHEN** a Files pane and a Content pane are each 360 points wide
- **THEN** only Files shows its target when in use, nothing overlaps, and Ctrl+Shift+L still works

#### Scenario: Minimal headers
- **WHEN** Pane headers is set to Minimal
- **THEN** Files headers in use retain their targets, Content and Git omit them, and Ctrl+Shift+L still works

## ADDED Requirements

### Requirement: Independent Files navigation
Each Files pane SHALL own a resizable, independently collapsible sidebar with Places, Bookmarks, Devices and the folder tree. A visible, named sidebar toggle SHALL restore the prior width. No listing mode SHALL move the tree into Name. Each pane SHALL show its own item count, selected count and known selection size and free space as space permits. It SHALL NOT initiate a recursive summary for the footer. In a low pane the places list SHALL take up to about two thirds of the sidebar; a list that does not fit SHALL end partway through a row, so that it never looks complete, and opening Bookmarks SHALL scroll them into view.

#### Scenario: Bookmarks in a low pane
- **WHEN** the user opens Bookmarks in a pane too low for the whole places list
- **THEN** the bookmarks scroll into view and the folder tree keeps at least a third of the sidebar

#### Scenario: Copying between two views
- **WHEN** the left Files pane changes from Details to Thumbnails and the right sidebar is collapsed
- **THEN** the left tree retains its width, expanded paths and scroll position and the right folder, mode and selection do not change

### Requirement: Pane-local actions
Full headers SHALL keep zoom local with the existing zoom menu, reset and non-default percentage. Ctrl+wheel or pinch SHALL target the pane under the pointer, not the active pane behind a popup. Content and Git SHALL keep pin first in their own toolbar with persistent pressed indication. Hover or focus on a Content pin SHALL identify the linked source. Git SHALL retain branch access, counts, refresh and selection actions even for long branch names. Media SHALL keep transport, timeline, volume and playlist accessible. Secondary controls MAY move to a named More menu.

#### Scenario: Long branch and pinned preview
- **WHEN** six panes are visible and a long branch name exceeds available width
- **THEN** the name truncates with its full value accessible, pin and refresh remain operable, and the preview's pin remains visible while a terminal is focused
