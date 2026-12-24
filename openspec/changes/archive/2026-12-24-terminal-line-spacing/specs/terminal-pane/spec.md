## ADDED Requirements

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

### Requirement: Terminal line spacing on Windows
Line spacing SHALL look and behave the same on Windows as on Linux and macOS: text and app-drawn box
and block characters SHALL stay sharp and join without seams at display scaling of 100, 125, 150 and
175 %, and changing the setting SHALL resize each Windows shell (ConPTY) once when the value
settles, not for every intermediate slider position.

#### Scenario: Fractional scaling
- **WHEN** Windows display scaling is 125 % and line spacing is 130 %
- **THEN** rows have a whole number of pixels, text is not blurred and double-line boxes have no seams

#### Scenario: Dragging the slider with PowerShell open
- **WHEN** the user drags Line spacing from 100 % to 200 % while a PowerShell terminal is open
- **THEN** the terminal previews the spacing while dragging and PowerShell is resized once when the slider is released or stops moving

## MODIFIED Requirements

### Requirement: Rendering
The terminal SHALL render the visible grid (text, 16/256/true colour, bold/italic/underline/inverse, cursor) with a monospace font and theme-token default colours, in both dark and light. Cells are virtualised to the visible size; resizing the pane resizes the pty (rows/cols) with a minimum of 2×2. Row height follows the Line spacing preference (requirement "Terminal line spacing").

Box-drawing characters (U+2500–U+257F: light, heavy, double and mixed lines, corners, tees and
crosses, rounded corners; dashed forms drawn solid) and block elements (U+2580–U+259F: full, half,
eighth and quadrant blocks, light/medium/dark shades) SHALL be drawn by the app to fill their cell
exactly in the cell's foreground colour, so lines and blocks join their neighbours horizontally and
vertically at any line spacing and zoom. Other characters use the font.

Width changes SHALL reflow normal-screen content and retained scrollback at character-cell
boundaries, joining soft wraps but preserving explicit line breaks, attributes and
wide/combining characters. The cursor and saved cursor SHALL follow their content;
an existing scrolled view SHALL remain anchored to its logical line while retained.
History remains bounded to the session's configured visual-row limit; narrowing may evict oldest history.
As with height resizing, excess bottom rows may be discarded to keep the cursor visible.
Alternate-screen applications SHALL NOT be reflowed: they redraw after the pty resize.
Existing text selections may be cleared when grid dimensions change.

#### Scenario: Resize
- **WHEN** the pane is resized
- **THEN** the pty and parser grid are resized to the new rows/cols

#### Scenario: Narrow and widen shell output
- **WHEN** long normal-screen output is narrowed and widened again within the retained-history limit
- **THEN** soft-wrapped text and scrollback reflow without losing characters or merging hard newlines, and subsequent typing continues at the mapped cursor

#### Scenario: Resize a full-screen application
- **WHEN** an alternate-screen application such as vim is resized
- **THEN** its grid is resized without reflow and the application can redraw; the hidden normal buffer reflows for restoration on exit

#### Scenario: Line-drawing boxes
- **WHEN** a curses/dialog program designates the DEC Special Graphics set (`ESC ( 0`, or `ESC ) 0` + SO) and prints `lqqk`/`x`/`mqqj`
- **THEN** the cells hold `┌──┐`/`│`/`└──┘`, and light box characters are painted edge to edge so borders join without gaps

#### Scenario: Heavy, double and block characters join
- **WHEN** a program prints a double-line box (`╔══╗`/`║`/`╚══╝`), a heavy line and a column of `█` and `▄` at 200 % line spacing
- **THEN** the box lines, heavy line and blocks touch their neighbours with no gaps between rows or columns, in dark and light themes
