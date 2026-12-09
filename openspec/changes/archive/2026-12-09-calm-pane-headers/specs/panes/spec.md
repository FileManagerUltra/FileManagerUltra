## MODIFIED Requirements

### Requirement: Panes have a close button
Every pane header SHALL show a close button while more than one pane exists, dispatching `pane.close {pane}`. The button SHALL be a drawn X in a target of at least 24×24 points, the same size and stroke as the maximize icon beside it, named "Close pane". `pane.close` SHALL accept an optional `pane` id (default: the focused pane) and reject a non-numeric or unknown id with `Err` and no change. Ctrl+Shift+W (Cmd+Shift+W on macOS) SHALL run `pane.close` for the focused pane in every pane kind, a terminal included; Ctrl+W keeps closing the workspace tab.

#### Scenario: Close by id
- **WHEN** `pane.close {"pane": <id>}` is dispatched with three panes open
- **THEN** exactly that pane is closed and the other two remain

#### Scenario: Close from the keyboard
- **WHEN** a terminal pane is focused beside another pane and the user presses Ctrl+Shift+W
- **THEN** the terminal pane closes and the workspace tab stays open

## ADDED Requirements

### Requirement: Quiet and minimal pane headers
The icon buttons in a pane header (zoom magnifier, maximize/restore, close) SHALL be drawn in the muted text colour at rest, and in the full text colour while hovered or keyboard-focused or while their state is active (the pane is zoomed or maximized); the muted colour SHALL keep at least 4.5:1 contrast against the header in both themes. Preferences › Appearance SHALL offer **Minimal pane headers** (`prefs.set {key: "minimal_pane_headers", value: bool}`, off by default, saved with the preferences). When on, pane headers SHALL leave out the zoom magnifier, the maximize/restore button, the close button and the back/forward arrows, which keys, the mouse and the menus still reach (Ctrl+mouse wheel and View › Pane, Ctrl+Shift+X, Ctrl+Shift+W and Panes › Close, Alt+Left/Right and the mouse's thumb buttons); the pane title or location and the pane type picker SHALL stay.

#### Scenario: Minimal headers
- **WHEN** Minimal pane headers is on and two Files panes are open
- **THEN** each header shows the location and the pane type picker only, and Ctrl+Shift+X, Ctrl+Shift+W and Alt+Left still maximize, close and go back

#### Scenario: Quiet icons light up
- **WHEN** the pointer rests on a pane's close button
- **THEN** its X is drawn in the full text colour on the hover fill, while the other header icons stay muted
