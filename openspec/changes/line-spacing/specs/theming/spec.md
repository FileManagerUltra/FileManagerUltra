## ADDED Requirements

### Requirement: Application line spacing
Preferences › Appearance SHALL offer Line spacing (`prefs.set` key `line_spacing_pct`), 100-200 % of the font's own line height in 5 % steps, default 130 %. It SHALL apply at once, without reopening anything, to text previews (code, plain text, logs, hex), Markdown, diffs and the Console, on top of a pane's own zoom, and to the terminal and the editor while these follow the application. File lists, trees and tables SHALL keep following Density; dialogs, menus, PDF pages and subtitles SHALL NOT change.

The same percentage SHALL give the same line height for the same font and size in every one of these views, in whole physical pixels. Text SHALL be centred in its line; selection, Find highlights and change backgrounds SHALL join without gaps between lines, and line numbers, pointer actions, Find, change navigation and the overview strip SHALL agree with the lines as drawn. When the spacing changes, the line at the top of a view SHALL stay there. `prefs.set` SHALL refuse values outside the range, not on a 5 % step, fractional or of the wrong type without changing preferences; hand-edited values SHALL be bounded to the range and step when read. The setting SHALL be a slider with a name and a percentage for assistive technologies, operable from the keyboard, with sample lines beside it that show the spacing.

#### Scenario: One setting for reading
- **WHEN** the user sets Line spacing to 170 % with a code preview, a Markdown file, a diff and the Console open
- **THEN** all four redraw with lines at 170 % of their font's line height, and file lists do not change

#### Scenario: Place kept
- **WHEN** a long file is scrolled to line 5 000 and the spacing changes from 130 % to 200 %
- **THEN** line 5 000 is still at the top, and Find's highlights are on the matching text

#### Scenario: Bad values
- **WHEN** `prefs.set` is given `line_spacing_pct` 95, 205, 112, 1.5 or "wide"
- **THEN** it returns an error and the preference is unchanged

#### Scenario: Screen reader
- **WHEN** a screen reader user moves to the slider and presses an arrow key
- **THEN** its name and the new percentage are announced and the open views follow
