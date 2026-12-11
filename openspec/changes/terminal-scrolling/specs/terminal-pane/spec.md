## ADDED Requirements

### Requirement: Terminal scroll bar
A Terminal pane SHALL show a vertical scroll bar on its right edge whenever its normal screen has
retained history. The bar SHALL use the shared scroll-handle style of the Content pane and editor:
a slim, rounded handle that stays faintly visible at rest and widens and strengthens under the
pointer or while dragged, in theme colours, in both dark and light themes. It SHALL float over the
pane's edge without changing the number of columns. The handle's size SHALL reflect the visible rows
against the whole buffer (at least 24 points) and its position SHALL follow the view, including
sub-line positions. Dragging the handle SHALL scroll the view with the pointer, keeping the point
where it was grabbed; clicking the track SHALL move the view so the handle centres on the pointer.
Pressing on the bar SHALL NOT start, extend or clear a text selection and SHALL NOT be reported to an
application, whether or not it requested mouse input. The bar SHALL be hidden on the alternate
screen and when there is no history.

#### Scenario: Bar appears with history
- **WHEN** a shell prints more lines than the pane shows
- **THEN** a slim scroll handle appears at the right edge, at the bottom of its track

#### Scenario: Drag through history
- **WHEN** the user drags the handle to the middle of the track
- **THEN** the view shows the middle of the buffer and the handle stays under the pointer at the point where it was grabbed

#### Scenario: Click the track
- **WHEN** the user clicks the track above the handle
- **THEN** the view moves so the handle is centred on the click, and no selection starts

#### Scenario: Full-screen application
- **WHEN** vim, less or htop switches to the alternate screen
- **THEN** no scroll bar is shown, and it returns when the application exits

#### Scenario: Application with mouse reporting
- **WHEN** an application on the normal screen enables mouse reporting and the user drags the scroll handle
- **THEN** the view scrolls and the application receives no mouse report for that drag

### Requirement: Smooth terminal scrolling
Scrolling the terminal's history SHALL move the view by pixels, not whole lines, for the
wheel, a trackpad, the scroll bar and selection edge scrolling: a partly scrolled view SHALL show the top
row partly and the row above it partly, and text, selection, cursor and links SHALL move together.
Pointer actions SHALL map to the row actually under the pointer, including the partly shown top row.
The view SHALL stop exactly at the live screen and at the oldest retained row. Shift+PageUp and
Shift+PageDown SHALL keep scrolling by whole pages; typing, pasting and clearing the scrollback SHALL
return to the live screen with no partial row. Scrolling SHALL NOT change the buffer, the copied text
or application mouse coordinates.

#### Scenario: Slow trackpad scroll
- **WHEN** the user moves two fingers slowly on a trackpad over a terminal with history, by less than half a line per frame
- **THEN** the view moves gradually by those pixels instead of staying put

#### Scenario: Select on a partly shown row
- **WHEN** the view is scrolled half a line and the user double-clicks a word on the partly shown top row
- **THEN** that word is selected, and copying gives that word

#### Scenario: Back to live output
- **WHEN** the view is scrolled back by a fraction of a line and the user types a character
- **THEN** the view returns to the live screen with whole rows and the character is sent to the shell

### Requirement: Terminal wheel speed and acceleration
One mouse-wheel notch SHALL scroll 3 lines over a terminal without application mouse reporting
(or with Shift held), scaled by the Terminal scroll speed preference (Preferences › Terminal,
50–300 %, default 100 %, key `terminal_scroll_speed_pct`), eased over about a tenth of a second.
Trackpad pixel deltas SHALL be scaled by the same preference and applied as they arrive. Wheel
input that arrives in fractions of a line (Windows precision touchpads and high-resolution or
free-spinning wheels, which Windows reports as partial wheel steps) SHALL be treated like trackpad
input: scaled and applied as it arrives, not eased and not accelerated; only whole wheel steps count
as notches. Fractions of
a line SHALL accumulate rather than be dropped. When wheel acceleration is on (Preferences ›
Terminal, key `terminal_wheel_acceleration`, default on), wheel notches arriving in quick succession
in the same direction SHALL scroll progressively further per notch, up to 4 times the base distance;
a pause or a change of direction SHALL return to the base distance. Trackpad input SHALL NOT be
accelerated. Both settings SHALL be changeable only in the Preferences dialog, not from the
terminal pane's header, context menu or a shortcut. `prefs.set` SHALL refuse out-of-range, fractional or wrong-typed values for these keys
without changing preferences; hand-edited out-of-range values SHALL be clamped when read. Wheel input
reported to applications SHALL keep its existing behaviour.

#### Scenario: Faster wheel
- **WHEN** the user sets Terminal scroll speed to 200 % and turns the wheel one notch
- **THEN** the terminal scrolls 6 lines

#### Scenario: Accelerated wheel
- **WHEN** acceleration is on and the user spins the wheel quickly in one direction
- **THEN** each later notch scrolls further than the first, never more than 4 times as far
- **AND** after a short pause the next notch scrolls the base distance again

#### Scenario: Acceleration off
- **WHEN** acceleration is off and the user spins the wheel quickly
- **THEN** every notch scrolls the same distance

#### Scenario: Settings live in Preferences only
- **WHEN** the user looks at a Terminal pane's header and context menu
- **THEN** neither scroll speed nor wheel acceleration is offered there; both are on Preferences › Terminal

#### Scenario: Bad preference values
- **WHEN** `prefs.set` is given `terminal_scroll_speed_pct` 10, 301, 1.5 or "fast", or `terminal_wheel_acceleration` "yes"
- **THEN** it returns an error and the previous values stay

### Requirement: Accelerating edge scroll while selecting
Selection dragging SHALL scroll the terminal's history while the pointer is held within 24 points
of the top or bottom edge, or past it (outside the pane or the window), in that direction, slowly at the edge and faster the further the pointer is past it, up to about ten times
the edge speed, using the same speed curve as the Content pane's preview and editor. Scrolling SHALL
continue smoothly while the pointer is held still, and the selection's moving end SHALL follow the
row under the pointer as the view scrolls; the anchor SHALL stay on its original buffer text.
Scrolling SHALL stop at the live screen and at the oldest retained row, and when the button is
released.

#### Scenario: Select a long output quickly
- **WHEN** the user starts a selection and drags the pointer far above the top of the terminal
- **THEN** the history scrolls up quickly and keeps going while the pointer is held still
- **AND** moving the pointer back towards the edge slows the scrolling down

#### Scenario: Selection follows the scroll
- **WHEN** the selection drag scrolls the view by 50 rows and the user releases the button
- **THEN** the selection spans from the original anchor to the row under the pointer, and copying includes all those rows

### Requirement: Terminal scrolling for screen readers
The terminal scrolling controls SHALL be usable with a screen reader (Orca, Narrator, VoiceOver)
through the accessibility tree. The terminal area SHALL be exposed with the terminal role and a
name ("Terminal" and its folder when known). While shown, the scroll bar SHALL be exposed as a
vertical scroll bar named "Terminal history" that controls the terminal, with its current value,
minimum and maximum in lines (0 = oldest retained row, maximum = live screen), updated as the view
scrolls. Screen-reader scroll actions on the bar or the terminal (scroll up/down, set value) SHALL
scroll the history the same way the wheel and the bar do; a set value outside the range SHALL be
clamped. The scroll bar SHALL NOT take keyboard focus: Shift+PageUp/PageDown remain the keyboard way
to scroll. The scroll speed and wheel acceleration settings in Preferences SHALL be exposed as a
labelled slider (with its value in percent) and a labelled checkbox, operable by keyboard.

#### Scenario: Read the position
- **WHEN** a screen-reader user moves to the terminal's scroll bar while the view is in the middle of the history
- **THEN** it is announced as the "Terminal history" scroll bar with its current value out of its maximum

#### Scenario: Scroll by screen-reader action
- **WHEN** the screen reader sends a scroll-up action or sets the bar's value to 0
- **THEN** the view scrolls up, or to the oldest retained row, and the bar's value follows

#### Scenario: No bar, no node
- **WHEN** the terminal is on the alternate screen or has no history
- **THEN** the accessibility tree has no terminal scroll bar

#### Scenario: Preferences with a screen reader
- **WHEN** a screen-reader user tabs through Preferences › Terminal
- **THEN** the scroll speed slider is announced with its name and percentage, and wheel acceleration as a checkbox with its state, and both can be changed from the keyboard

### Requirement: Terminal scrolling on Windows
Terminal scrolling SHALL behave the same on Windows as on Linux and macOS, with mouse wheels,
precision touchpads and high-resolution wheels, at display scaling of 100, 125, 150 and 175 %. The
scroll bar, row positions and the partly shown top row SHALL stay sharp at fractional scaling.
Selection edge scrolling SHALL continue while the pointer is outside the window during a drag.

#### Scenario: Precision touchpad on Windows
- **WHEN** a Windows user scrolls a terminal with a precision touchpad
- **THEN** the view follows the fingers smoothly, small movements add up, and no acceleration is applied

#### Scenario: Notched mouse wheel on Windows
- **WHEN** a Windows user turns a notched mouse wheel one step
- **THEN** the terminal scrolls 3 lines (at 100 %), eased, and quick steps accelerate as on other platforms

#### Scenario: Fractional display scaling
- **WHEN** Windows display scaling is 125 % or 150 %
- **THEN** the scroll handle and text are drawn without blur, and a half-line scroll shows no seams between rows

#### Scenario: Selecting past the window edge on Windows
- **WHEN** a Windows user drags a selection above the window and holds the pointer there
- **THEN** the history keeps scrolling faster the further away the pointer is, and the selection follows
