## ADDED Requirements

### Requirement: Find in the terminal
A terminal pane SHALL offer Find (command `term.find.open`, Ctrl+F while the terminal pane has focus, as Ctrl+F finds in the focused Content pane or editor; the shell then does not receive Ctrl+F) with a find bar holding the query, Match case, Whole word and Regex options, previous and next buttons and a match count. Find SHALL search the retained scrollback and the screen, joining soft-wrapped rows into their logical line, off the UI thread, with the same limits as Content pane Find (query length, regex size, at most 10 000 matches, reported as capped). Matches SHALL be highlighted, the current one distinctly; next and previous SHALL scroll the terminal so the current match is visible. While the bar is open, new output SHALL refresh the matches (debounced). The match current at first SHALL be the newest one at or above the bottom of the view; new output and resizes SHALL keep the current match. Text is copied for the search in slices so that no frame waits for a long history; past 64 MiB of text the oldest rows are left out and the count shows a plus. The bar takes its own room above the terminal text and never covers it. Escape while the terminal pane has focus, in the bar or in the terminal itself, or the close button SHALL close the bar and clear the highlights; other keys typed while the bar is not focused SHALL still go to the shell.

#### Scenario: Find an earlier error
- **WHEN** a build printed "error[E0599]" 500 lines ago and the user searches "E0599"
- **THEN** the terminal scrolls back to show it highlighted and the count reads "1 of 1"

#### Scenario: Output keeps coming
- **WHEN** Find is open for "WARN" and the running program prints another WARN line
- **THEN** the count grows without the view jumping

#### Scenario: Keyboard
- **WHEN** the query field has the keyboard and the user types, presses Enter, F3 or Escape
- **THEN** nothing of it reaches the shell, and after Escape typing goes to the shell again

#### Scenario: Escape from the terminal
- **WHEN** the bar is open, the user clicked back into the terminal and presses Escape
- **THEN** the bar closes and the shell does not receive that Escape; the next one goes to the shell

#### Scenario: Screen reader
- **WHEN** the count or the current match changes
- **THEN** the current match with the whole word it is in, and its place in the count, are announced politely ("ldapsearch, 1 of 12" for the query "searc") once they have stayed the same for a moment, so that "Searching…" does not take their place, and every button of the bar has a name and state
- **AND** the search field has a description that tells how to go to the next and previous match

#### Scenario: Clicking an arrow or an option
- **WHEN** the user clicks an arrow or an option of the bar
- **THEN** the search field has the keyboard afterwards, so Enter goes to the next match and never reaches the shell

#### Scenario: The bar from the keyboard
- **WHEN** the user presses Tab or Shift+Tab in the search field or on a button of the bar
- **THEN** the next or previous option or button gets the keyboard and keeps it, Space and Enter press it, and no key pressed there reaches the shell
- **AND** Tab on the last button gives the shell the keyboard without typing a Tab in it

### Requirement: Terminal Find matches show on an overview strip
While terminal Find is open and has matches, the terminal SHALL show an overview strip beside it standing for the scrollback plus the screen, with a tick per match, the current one in the accent colour, and the visible screen shaded. A click or drag on the strip SHALL scroll the terminal there. The strip SHALL expose a name with the number of matches to assistive technologies.

#### Scenario: Jump through history
- **WHEN** the user clicks a tick near the top of the strip
- **THEN** the terminal scrolls back to that part of the scrollback

## MODIFIED Requirements

### Requirement: Input routing
Preferences and other open forms, or a focused text editor, SHALL own keyboard and
clipboard input ahead of an underlying Terminal pane. Copy/cut/paste in a dialog
SHALL NOT send control bytes or pasted text to the shell.

While a Terminal pane is focused, text, Enter, Backspace, Tab, arrows, Home/End, PageUp/Down, Delete, F1–F12 and `Ctrl+<letter>` SHALL be sent to the shell. Only `Ctrl+Shift+…` chords, `Ctrl+F` (Find in the terminal), `Ctrl+Tab` (switching workspace tabs) and `Ctrl+Shift+Tab` (the Pane Switcher) are handled as app shortcuts. Mouse wheel scrolls scrollback unless the application requested mouse reporting; typing returns to the live screen.

#### Scenario: Ctrl+C
- **WHEN** Ctrl+C is pressed in a focused terminal
- **THEN** byte 0x03 is sent to the shell and no app command runs

#### Scenario: Unfocused pane
- **WHEN** another pane is focused
- **THEN** key events are not sent to the terminal

#### Scenario: Switching workspaces from a terminal
- **WHEN** Ctrl+Tab is pressed in a focused terminal
- **THEN** the workspace tab changes as elsewhere and nothing is sent to the shell

#### Scenario: Pane Switcher from a terminal
- **WHEN** Ctrl+Shift+Tab is pressed in a focused terminal
- **THEN** the Pane Switcher opens and nothing is sent to the shell; panes are not swapped

#### Scenario: Find from a terminal
- **WHEN** Ctrl+F is pressed in a focused terminal
- **THEN** the terminal's Find bar opens and nothing is sent to the shell
