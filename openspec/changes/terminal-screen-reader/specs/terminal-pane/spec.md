## ADDED Requirements

### Requirement: Terminal text for screen readers
A Terminal pane SHALL be exposed to assistive technology with the terminal role, named "Terminal"
and its current folder when known, and SHALL take the screen reader's focus when it has keyboard
focus. Its visible rows SHALL be exposed as text, one text run per row, in screen order, with soft
wrapped rows continuing the same line and hard line ends ending it, so screen readers can read and
navigate by character, word and line. The cursor SHALL be exposed as the caret; a selection within
the visible rows SHALL be exposed as the text selection. Wide characters SHALL count as one
character. The exposed text SHALL follow scrolling, resizing, zoom and the alternate screen; history
outside the view is reached by scrolling.

#### Scenario: Read the prompt
- **WHEN** a screen-reader user focuses a terminal showing a shell prompt
- **THEN** the screen reader announces the terminal and can read the current line, with the caret at the cursor

#### Scenario: Review by word and line
- **WHEN** the user moves the screen reader's review cursor through the terminal by word and by line
- **THEN** it reads the visible text in order, wrapped lines read as one line

#### Scenario: Selection
- **WHEN** the user selects text in the visible rows
- **THEN** the screen reader can report the selected text

### Requirement: Announce new terminal output
Completed lines of output on the normal screen SHALL be announced politely when "Announce new
output" is on (Preferences › Terminal only, key `terminal_announce_output`, default on), without
interrupting speech already in progress. Announcements SHALL be grouped until output has been
quiet for about 150 ms or at most every 500 ms, SHALL be capped at 1 000 characters each (ending
with "and N more lines" when cut), and SHALL NOT include the line still being edited at the cursor
or the echo of the command line the user just submitted. Output on the alternate screen (full-screen
programs) SHALL NOT be announced automatically. Only the terminal with keyboard focus SHALL
announce. `prefs.set` SHALL refuse a non-boolean value without changing preferences.

#### Scenario: Command output is read
- **WHEN** the user runs `ls` in a focused terminal with announcements on
- **THEN** the listing is announced once output stops, without the typed command line

#### Scenario: A flood of output
- **WHEN** a command prints 100 000 lines
- **THEN** at most two announcements per second are made, each at most 1 000 characters, and the app stays responsive

#### Scenario: Full-screen program
- **WHEN** htop runs on the alternate screen and redraws every second
- **THEN** nothing is announced automatically, and its screen text can still be read by review

#### Scenario: Announcements off
- **WHEN** "Announce new output" is off
- **THEN** no output is announced, and the text can still be read by review

### Requirement: Read the last output again
`term.read_output` (params `{pane?}`, a terminal pane, default the focused one) SHALL announce the
output of the last completed command again, capped like other announcements, or "No output" when
there is none. It SHALL be in the Terminal menu and the command list, with no default shortcut, and
SHALL return an error for a pane that is not a terminal or malformed params.

#### Scenario: Missed output
- **WHEN** the user runs a command, misses its announcement and runs `term.read_output`
- **THEN** the output of that command is announced again

#### Scenario: Bad params
- **WHEN** `term.read_output` names a Files pane or receives a wrong-typed `pane`
- **THEN** it returns an error and nothing is announced

### Requirement: Announce shell exit
When a terminal's shell exits and the pane stays open, "Process exited (code N)" SHALL be
announced, and the exit banner's Restart button SHALL be reachable by keyboard with its name.

#### Scenario: Exit with a screen reader
- **WHEN** the shell in the last remaining terminal exits
- **THEN** the screen reader announces "Process exited (code N)" and Tab reaches the Restart button

### Requirement: Terminal screen-reader support on Windows
The terminal's screen-reader support SHALL work on Windows with NVDA and Narrator (JAWS on a best
effort basis): the terminal text SHALL be readable and navigable through UI Automation, and new
output SHALL be announced. Output that ConPTY redraws (after a resize, a clear or a font, zoom or
line-spacing change) SHALL NOT be announced again. Command-line echo SHALL be skipped for PowerShell
(including PSReadLine's coloured redraws), cmd and WSL shells as for other shells.

#### Scenario: NVDA reads a command's output
- **WHEN** an NVDA user runs `dir` in a PowerShell terminal
- **THEN** NVDA reads the listing once, without the typed command line

#### Scenario: Narrator reviews the screen
- **WHEN** a Narrator user moves by line and word through a cmd terminal
- **THEN** Narrator reads the visible text in order

#### Scenario: ConPTY redraw after resize
- **WHEN** the terminal is resized and ConPTY repaints the whole screen
- **THEN** no output that was already announced is announced again

## MODIFIED Requirements

### Requirement: Terminal commands
`term.copy`, `term.paste`, `term.cd_here`, `term.clear_scrollback`, `term.restart` and `term.read_output` SHALL be registered commands, enabled only when the focused pane is a Terminal, with bad params returning `Err`. `term.cd_here` sends `cd` to the other Files pane's local directory, quoted for the running shell's dialect (POSIX `cd -- '…'`, cmd `cd /d "…"`, PowerShell `Set-Location -LiteralPath '…'` with every single-quote form doubled), after clearing the typed line; dropped paths use the same quoting.

#### Scenario: PowerShell quoting
- **WHEN** `term.cd_here` targets `C:\it's $(calc)` in a PowerShell terminal
- **THEN** the shell receives `Set-Location -LiteralPath 'C:\it''s $(calc)'` and nothing is evaluated

#### Scenario: cd_here quoting
- **WHEN** the other pane is `/tmp/a b'c`
- **THEN** the shell receives a correctly quoted `cd` and the name cannot inject commands
