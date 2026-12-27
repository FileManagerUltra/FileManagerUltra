## MODIFIED Requirements

### Requirement: Terminal line spacing
Terminal rows SHALL be spaced by the Line spacing preference (Preferences › Terminal only, key
`terminal_line_spacing_pct`, 75–200 % of the font's line height in 5 % steps, default 130 %). The
setting SHALL apply to every terminal at once, without restarting, on top of each terminal's own
zoom, and SHALL NOT be offered in the pane header, context menu or a shortcut. Text SHALL be centred
vertically in each row and stay sharp; cell backgrounds, selection, cursor and link highlights
SHALL fill the whole row. Below 100 % rows are shorter than the font's line height and letters may
reach into the neighbouring rows: all text SHALL then be drawn above every row's backgrounds,
selection, cursor and app-drawn box and block characters, so no part of a letter is covered. Pointer actions, links and the rows reported to the shell SHALL use the
spaced row height. `prefs.set` SHALL refuse values outside the range, not on a 5 % step, fractional
or of the wrong type without changing preferences; hand-edited values SHALL be bounded to the range
and step when read. The setting SHALL be exposed to screen readers as a labelled slider with its
percentage and be operable from the keyboard.

A *Same as application* checkbox beside it (`terminal_line_spacing_same`, default off) SHALL make
every terminal use the application's line spacing (capability `theming`) instead. While it is on,
the slider SHALL be disabled and show the application's value; switching it off SHALL restore the
terminal's own value. Setting `terminal_line_spacing_pct` SHALL switch it off. Dragging the
application's slider SHALL resize each shell once, after the drag.

#### Scenario: Default spacing
- **WHEN** a user without the setting stored opens a terminal
- **THEN** rows are 130 % of the font's line height and the shell is told the matching number of rows

#### Scenario: Change spacing live
- **WHEN** the user sets Line spacing to 140 % while two terminals are open
- **THEN** both terminals redraw with taller rows, report fewer rows to their shells, and keep their own zoom

#### Scenario: Old look
- **WHEN** the user sets Line spacing to 100 %
- **THEN** rows are exactly the font's line height, as before this change

#### Scenario: Tight spacing
- **WHEN** the user sets Line spacing to 75 %
- **THEN** rows are 75 % of the font's line height, the shell is told the matching (larger) number of rows, and the descenders of a line stay visible over a coloured background, selection or block characters in the line below

#### Scenario: Selection fills the row
- **WHEN** the user selects three lines at 130 %
- **THEN** the selection highlight is one continuous block with no gaps between rows

#### Scenario: Bad values
- **WHEN** `prefs.set` is given `terminal_line_spacing_pct` 70, 205, 112, 1.1 or "wide"
- **THEN** it returns an error and the previous value stays

#### Scenario: Follow the application
- **WHEN** the terminal's own spacing is 130 %, the application's is 160 % and the user switches Same as application on, and later off
- **THEN** terminals go to 160 %, follow later changes in Appearance, and return to 130 % when it is switched off

#### Scenario: Update keeps the terminal as it was
- **WHEN** a user with a stored terminal spacing of 110 % updates
- **THEN** terminals stay at 110 %
