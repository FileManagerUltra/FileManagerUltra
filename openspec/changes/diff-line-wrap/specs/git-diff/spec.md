## ADDED Requirements

### Requirement: Diffs can wrap long lines
The Content pane's Wrap button (`content.toggle_wrap`, per pane, defaulting to the Content word wrap preference) SHALL be enabled while a text diff is shown and SHALL wrap the diff's lines, in side-by-side and unified layout alike. A wrapped line SHALL continue on the next visual line at the width of its text column, breaking after whitespace or punctuation when one falls in the last third of the line and otherwise between characters; tabs and wide characters SHALL count at their displayed width, and a single character wider than the column SHALL take a visual line of its own. Continuation lines SHALL show no line number and a faint wrap mark in the gutter. In side-by-side layout both halves of a row SHALL be as tall as its taller side, the shorter side filled with its row background. While wrapping, there SHALL be no horizontal scrolling. Word-level highlights, Find matches and the current-match outline, text selection and copy, the current-change bar and outline, `content.diff.next`/`content.diff.prev` centring and "Change N of M" SHALL work across wrapped lines, and copying SHALL give the original text without inserted line breaks. Rows SHALL stay virtualized. Turning wrapping on or off and resizing the pane SHALL keep the line at the top of the view in place. The Wrap button SHALL stay disabled, with its explanatory tooltip, for picture comparisons and binary or oversized notices. It SHALL expose its pressed state to assistive technologies.

#### Scenario: Wrap a side-by-side diff
- **WHEN** a side-by-side diff has a changed line longer than its column and the user turns Wrap on
- **THEN** the line continues on following visual lines within its column, with no line number on the continuation lines
- **AND** the other side of the row grows to the same height so the next row starts level on both sides
- **AND** the horizontal scrollbar is gone

#### Scenario: Wrap follows the pane
- **WHEN** Wrap is turned on in one Content pane showing a diff
- **THEN** only that pane wraps, and switching it from the diff to the file preview keeps wrapping on there too

#### Scenario: Navigate and find in a wrapped diff
- **WHEN** wrapping is on and the user presses F7, or moves to the next Find match
- **THEN** the change or the match's line is centred by its visual position and marked as with wrapping off

#### Scenario: Copy across a wrap
- **WHEN** the user selects text from the first visual line of a wrapped line into its continuation and copies it
- **THEN** the clipboard holds the original text, without a line break at the wrap point

#### Scenario: Resize keeps the reading position
- **WHEN** wrapping is on and the pane is made narrower or wider
- **THEN** the line that was at the top of the view stays at the top

#### Scenario: Wrap not available
- **WHEN** the diff shows two pictures, or a "binary files differ" or size notice
- **THEN** the Wrap button is disabled and hovering it shows why

#### Scenario: Large wrapped diff
- **WHEN** both sides are near the 2 MiB cap and wrapping is on
- **THEN** only visible rows are laid out and painted each frame, and the wrap layout is recomputed only when the column width, font size or diff changes
