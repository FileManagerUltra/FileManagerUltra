## ADDED Requirements

### Requirement: Find in the terminal
A terminal pane SHALL offer Find (command `term.find.open`, Ctrl+F while the terminal pane has focus, as Ctrl+F finds in the focused Content pane or editor; the shell then does not receive Ctrl+F) with a find bar holding the query, Match case, Whole word and Regex options, previous and next buttons and a match count. Find SHALL search the retained scrollback and the screen, joining soft-wrapped rows into their logical line, off the UI thread, with the same limits as Content pane Find (query length, regex size, at most 10 000 matches, reported as capped). Matches SHALL be highlighted, the current one distinctly; next and previous SHALL scroll the terminal so the current match is visible. While the bar is open, new output SHALL refresh the matches (debounced). Escape or the close button SHALL close the bar and clear the highlights; keys typed while the bar is not focused SHALL still go to the shell.

#### Scenario: Find an earlier error
- **WHEN** a build printed "error[E0599]" 500 lines ago and the user searches "E0599"
- **THEN** the terminal scrolls back to show it highlighted and the count reads "1 of 1"

#### Scenario: Output keeps coming
- **WHEN** Find is open for "WARN" and the running program prints another WARN line
- **THEN** the count grows without the view jumping

### Requirement: Terminal Find matches show on an overview strip
While terminal Find is open and has matches, the terminal SHALL show an overview strip beside it standing for the scrollback plus the screen, with a tick per match, the current one in the accent colour, and the visible screen shaded. A click or drag on the strip SHALL scroll the terminal there. The strip SHALL expose a name with the number of matches to assistive technologies.

#### Scenario: Jump through history
- **WHEN** the user clicks a tick near the top of the strip
- **THEN** the terminal scrolls back to that part of the scrollback
