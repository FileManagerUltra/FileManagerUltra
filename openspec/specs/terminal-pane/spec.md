# terminal-pane Specification

## Purpose
TBD - created by archiving change pane-types. Update Purpose after archive.
## Requirements
### Requirement: Terminal session lifecycle
A Terminal pane SHALL own one pty-backed shell session, started on first show in the first local folder of: the active pane (a Files pane's folder, or a terminal's current folder; a pane being switched to Terminal counts as the Files pane it was), the pane active just before it (for a split, the terminal it was split from), the most recently active Files pane's folder in any workspace, and finally the user's home directory. A terminal pane's stored location SHALL NOT be used; a terminal restored from a saved workspace SHALL instead start once in the folder its shell was in when the workspace was saved, when that folder still exists. A terminal's current folder SHALL be the shell's working directory where the OS exposes it without FFI (Linux), otherwise the folder the shell last reported, otherwise the folder it started in or was last sent to by `term.cd_here`. A reported folder is an OSC 7 (`file://host/path`, percent-decoded) or OSC 9;9 (`"C:\path"`) sequence; it SHALL be UTF-8 without control characters, absolute and at most 4096 bytes, and is used only while it exists. So that Windows shells report their folder, PowerShell SHALL start with `-NoExit -EncodedCommand` wrapping the prompt it already has (from its profile) to send OSC 9;9 for file-system locations, and cmd SHALL get `$e]9;9;$P$e\` in front of its `PROMPT` (the user's own, or `$P$G`). `term.restart` SHALL start the new shell in the old shell's current folder. The shell follows the `terminal_shell` preference (`prefs.terminal.shell`, applied to new sessions): `default` is PowerShell on Windows (PowerShell 7 `pwsh` from `PATH`, else the built-in Windows PowerShell, else `%COMSPEC%`) and the login shell (`$SHELL`) elsewhere; `powershell` and `cmd` select those explicitly and fail with an error where they do not exist. It runs with `TERM=xterm-256color`. Closing the pane or quitting SHALL terminate the child; no orphan process remains.

#### Scenario: Start in pane directory
- **WHEN** a Files pane at a local directory `/tmp/x` switches to Terminal
- **THEN** the shell's working directory is `/tmp/x`

#### Scenario: Split a terminal
- **WHEN** the user runs `cd /tmp/y` in a terminal on Linux and splits that terminal
- **THEN** the new terminal starts in `/tmp/y`, whatever the pane's stored location or the workspace's Files panes say

#### Scenario: Workspace without Files panes
- **WHEN** the user last worked in a Files pane at `/home/alice` in workspace 1 and opens a terminal in workspace 2, which has only terminals that have never been told a folder
- **THEN** the terminal starts in `/home/alice`

#### Scenario: PowerShell on Windows
- **WHEN** a Windows user opens a Terminal pane with the default shell setting
- **THEN** PowerShell starts; choosing `cmd` in Preferences makes new terminals start cmd.exe

#### Scenario: Close terminates child
- **WHEN** a Terminal pane is closed
- **THEN** the child process has exited and its pty is closed
- **AND** the remainder of that frame does not render or restart the removed pane or report a stale pane-not-found error

### Requirement: Non-blocking I/O
Reading and writing the pty SHALL happen off the UI thread; each frame the UI only drains an already-buffered, size-bounded queue. Output flooding (e.g. `yes`) MUST NOT stall frames.

#### Scenario: Flood
- **WHEN** the child prints continuously
- **THEN** each frame processes at most a bounded number of bytes and input stays responsive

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

### Requirement: Application mouse input
When a terminal application requests mouse input, pointer events SHALL be sent through `term.mouse`, using the application's requested protocol: X10 (`?9`), press/release (`?1000`), button motion (`?1002`) or any motion (`?1003`), with default byte, UTF-8 (`?1005`) or SGR (`?1006`) encoding. Reports SHALL contain one-based screen-cell coordinates, left/middle/right buttons, wheel up/down and modifiers; movement is reported only when the cell changes and the requested mode permits it. Legacy bytes MUST NOT be converted to UTF-8; coordinates outside a legacy encoding's range are not reported at a different location.

Holding Shift SHALL bypass application mouse input for local text selection and scrollback. Without application mouse reporting, existing local mouse behavior SHALL be preserved. Applications receive no clicks originating outside their pane or under a popup. A captured button SHALL be released even if the pointer leaves the pane/window or Shift is subsequently held. Wheel accumulation SHALL retain fractional steps and emit at most 32 reports per event. Disabling/resetting mouse mode restores local behavior. Mouse input SHALL use the bounded asynchronous terminal write queue.

#### Scenario: Click and scroll in a terminal application
- **WHEN** mc or btop enables mouse reporting and the user clicks a menu item or turns the wheel over the terminal
- **THEN** the application receives the corresponding button or wheel reports at that cell, rather than a local text selection or scrollback action

#### Scenario: Drag outside the pane
- **WHEN** a button is pressed in an application with button-motion reporting and dragged outside the pane
- **THEN** movement uses bounded screen coordinates and the eventual release reaches the application

#### Scenario: Select text while mouse reporting is active
- **WHEN** the user holds Shift and drags or scrolls over a terminal application
- **THEN** local selection or scrollback is used and no new application mouse gesture starts

#### Scenario: Malformed mouse command
- **WHEN** `term.mouse` receives an unknown action/button, wrong-typed modifier, negative/oversized coordinate or a cell outside the current grid
- **THEN** it returns an error without writing to the shell or panicking

### Requirement: Copy, paste, scrollback
`Ctrl+Shift+C` SHALL copy the selection and `Ctrl+Shift+V` SHALL paste (bracketed when the app enabled it). A right-click SHALL open a menu with Copy (off while nothing is selected in that terminal) and Paste, each showing its shortcut and acting on that terminal. Where dragging selects text the pointer SHALL be the text cursor, except over the history bar and over a Ctrl-hovered link. While an application uses the mouse, both follow the selection rule: a plain right-click goes to the application, and the text cursor and the menu need Shift. Scrollback MUST be capped by the persisted `terminal_scrollback_rows` preference: integer values from 5 000 through 1 000 000 visual rows, default 10 000, excluding the visible screen. Preferences > Terminal SHALL expose this through `prefs.set` and explain the memory cost of large histories. Rows SHALL allocate as output arrives, not upfront. Changes SHALL apply only to new or restarted terminals, leaving running sessions unchanged. Invalid command values SHALL fail without changing preferences; hand-edited out-of-range values SHALL be bounded when used. Paste larger than 1 MiB is rejected with a notice.

#### Scenario: Copy from the right-click menu
- **WHEN** the user selects text in a terminal and right-clicks it
- **THEN** a menu offers Copy and Paste, and Copy puts the selected text on the clipboard

#### Scenario: Right-click in a program that uses the mouse
- **WHEN** htop or vim has mouse reporting on and the user right-clicks
- **THEN** the program gets the click and no menu opens; Shift+right-click opens the menu

#### Scenario: Configure terminal history
- **WHEN** the user changes scrollback to 5 000 or 1 000 000 rows
- **THEN** the value persists and new or restarted terminals use that limit
- **AND** already-running terminals retain their previous limit
- **WHEN** the command receives 4 999, 1 000 001, a fraction or a non-number
- **THEN** it returns an error and preserves the previous setting

Selections SHALL be anchored in retained buffer rows, not viewport rows. Mouse
wheel and Shift+PageUp/PageDown SHALL preserve selection, and dragging near the
top/bottom edge SHALL scroll to extend it beyond one viewport. Shift-click SHALL
extend an existing selection. Copy SHALL include off-screen selected text without
moving the view. Application mouse reporting SHALL retain its existing Shift
bypass. Resizing, buffer resets or eviction of selected history MAY clear selection
to avoid copying different text.

#### Scenario: Copy more than one screen
- **WHEN** the user drags a selection, scrolls into history and extends it
- **THEN** the anchor stays on its original buffer text and copying includes every selected row
- **AND** scrolling alone neither clears nor relocates the selection

#### Scenario: Oversized paste
- **WHEN** more than 1 MiB is pasted
- **THEN** nothing is sent and a notice explains why

### Requirement: Web links in output
Ctrl+click (Cmd on macOS) on an `http`/`https` URL in the visible screen SHALL open it in the default browser; while the key is held the link under the pointer SHALL be underlined over every row it covers. URLs are capped at 2048 characters and end at whitespace, control characters and `<>"\``, without trailing sentence punctuation or unbalanced closing brackets. A URL SHALL continue over a soft wrap, and over a hard line break that looks like a program's own wrapping: the row is filled to within 3 columns of the right edge and ends in a URL character, and the next row starts at the same indent and does not start a new `http` URL; that indent is not part of the URL. Any other hard line break SHALL end the URL.

#### Scenario: A URL wrapped by a chat program
- **WHEN** a program prints `  https://git.example.com/projects/pull-` filling the row, then `  requests?create` on the next row
- **THEN** Ctrl+clicking either row opens `https://git.example.com/projects/pull-requests?create`

#### Scenario: Short lines stay apart
- **WHEN** a row holding `https://a.org/x` ends well before the right edge and the next row starts with text
- **THEN** the link is `https://a.org/x` alone

### Requirement: Shell exit and restart
When the shell exits the pane SHALL show "process exited (code N)" and offer `term.restart`; it MUST NOT close the pane or crash.

#### Scenario: Exit
- **WHEN** the user types `exit`
- **THEN** the exit banner appears and `term.restart` starts a fresh shell

### Requirement: Terminal queries
The emulator SHALL answer cursor-position (`CSI 6 n`), status (`CSI 5 n`) and device-attribute (`CSI c`, `CSI > c`) requests in stream order, with the cursor position as of the request, and the replies SHALL be bounded so a query flood cannot grow memory.

#### Scenario: Windows ConPTY start-up
- **WHEN** a shell starts on Windows and ConPTY asks for the cursor position before drawing
- **THEN** the request is answered and the prompt appears

### Requirement: Hostile output
Escape sequences are untrusted. The parser MUST bound line width, title/OSC lengths and scrollback, ignore unsupported sequences, and never execute or open anything from output (no hyperlink launching, no clipboard-write sequences honoured, no title used unescaped).

#### Scenario: Garbage
- **WHEN** the child emits random bytes and oversized OSC strings
- **THEN** the session stays alive, memory stays bounded and no panic occurs

### Requirement: Terminal commands
`term.copy`, `term.paste`, `term.cd_here`, `term.clear_scrollback` and `term.restart` SHALL be registered commands, enabled only when the focused pane is a Terminal, with bad params returning `Err`. `term.cd_here` sends `cd` to the other Files pane's local directory, quoted for the running shell's dialect (POSIX `cd -- '…'`, cmd `cd /d "…"`, PowerShell `Set-Location -LiteralPath '…'` with every single-quote form doubled), after clearing the typed line; dropped paths use the same quoting.

#### Scenario: PowerShell quoting
- **WHEN** `term.cd_here` targets `C:\it's $(calc)` in a PowerShell terminal
- **THEN** the shell receives `Set-Location -LiteralPath 'C:\it''s $(calc)'` and nothing is evaluated

#### Scenario: cd_here quoting
- **WHEN** the other pane is `/tmp/a b'c`
- **THEN** the shell receives a correctly quoted `cd` and the name cannot inject commands

### Requirement: Close on shell exit
A terminal pane whose shell exits (exit, Ctrl-D) SHALL close. The last remaining pane stays and shows the restart banner.

#### Scenario: Exit closes the pane
- **WHEN** the shell in a terminal pane exits and other panes exist
- **THEN** the pane is closed

### Requirement: Per-terminal zoom
Each terminal pane SHALL have its own text zoom from 50% to 400% in ×1.2 steps, applied on top of the terminal font size, independent of other terminals and of the interface zoom, and saved with the pane in its workspace. Its zoom controls SHALL be the pane header's zoom (requirement "Pane zoom" in `panes`); nothing SHALL float over the terminal's text. `term.zoom.in`, `term.zoom.out` and `term.zoom.reset` take `{pane?}` (a terminal pane, default the focused one) and have no shortcut of their own. A shortcut SHALL do the same in every pane: while a terminal has focus, Ctrl+Shift+=, Ctrl+Shift+- and Ctrl+Shift+0 SHALL keep changing the interface zoom of the whole application. A stored zoom that is not a finite number in range SHALL be read as bounded (100% when not a number).

#### Scenario: One terminal larger
- **WHEN** two terminals are open and the user opens the left one's header zoom and clicks + twice
- **THEN** the left terminal's text is 144% and re-flows to fewer columns and rows, the right one is unchanged, and the interface zoom and terminal font size preferences are unchanged

#### Scenario: Keyboard
- **WHEN** a terminal has focus and the user presses Ctrl+Shift+= then Ctrl+Shift+0
- **THEN** the whole application zooms in one step and back to 100%, as from any other pane; that terminal's own zoom is unchanged and nothing is sent to the shell

#### Scenario: Bad params
- **WHEN** a zoom command names a pane that is not a terminal, or receives malformed params
- **THEN** it returns an error and no zoom changes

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

