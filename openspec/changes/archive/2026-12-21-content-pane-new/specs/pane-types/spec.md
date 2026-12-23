## MODIFIED Requirements

### Requirement: Content pane shortcut is unchanged
The command that opens a new Content pane to the right of the active pane (`view.content.toggle`, formerly `view.preview.toggle`; the id is kept, its label is "New Content Pane") SHALL keep the shortcut `Ctrl+Shift+P`, shown next to its menu entry and in the shortcut list. It SHALL always open a new Content pane and SHALL NOT close any pane; focus SHALL stay on the pane it was pressed in, and a maximized pane SHALL be restored so the new pane is visible. Pressed in a Content pane in Edit mode, the new pane SHALL be a live preview of that editor (see `text-editor`, "Live preview source"); pressed anywhere else, it SHALL follow focus. The Pane Switcher letter `C` SHALL NOT change that shortcut, and no other command SHALL take `Ctrl+Shift+P`. `Ctrl+Shift+C` stays the terminal's copy.

#### Scenario: Open with the old shortcut
- **WHEN** the user presses Ctrl+Shift+P in a Files pane
- **THEN** a Content pane opens to the right of it, following focus, and the Files pane keeps focus

#### Scenario: Pressing again opens another
- **WHEN** a Content pane is open and the user presses Ctrl+Shift+P again
- **THEN** a second Content pane opens and no pane closes

#### Scenario: Pressed while editing
- **WHEN** the user presses Ctrl+Shift+P in a Content pane editing `README.md`
- **THEN** a new Content pane opens beside it as a live preview of that editor, its pin reads "Live preview of README.md", and the editor keeps focus

#### Scenario: Shortcut shown
- **WHEN** the user opens the View menu
- **THEN** its New Content Pane entry (formerly Content) shows `Ctrl+Shift+P`
