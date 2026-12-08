## RENAMED Requirements

- FROM: `### Requirement: Editing is a mode of the Preview pane`
- TO: `### Requirement: Editing is a mode of the Content pane`

## MODIFIED Requirements

### Requirement: Editing is a mode of the Content pane
A Content pane SHALL have an Edit mode in which the previewed text file is shown in an editable view. The pane kind SHALL remain `Content`; no pane type is added. `editor.toggle` (F4, View menu, and a pencil button in the pane's toolbar) SHALL switch the focused pane between the rendered preview and Edit mode for the same file, keeping the scroll position as close as possible. Leaving Edit mode SHALL first save a dirty buffer (autosave on) or show the unsaved-changes warning (autosave off), then show the preview of the saved file. Toolbar and header SHALL show the mode and an unsaved-changes marker while the buffer is dirty. Edit mode SHALL look unmistakably different from the read-only preview: while the editor takes typing, the pane SHALL be framed in a dedicated editing colour (distinct from the focus accent and from warnings, in dark, light and high-contrast schemes), the header's mode label SHALL be a filled *Editing* chip with a pencil in that colour (requirement "Mode label in the header" of the Content pane capability), and the status bar SHALL carry an edge in it. A read-only or blocked editor SHALL show the mode label *Read-only* without the frame. Files that cannot be edited (images, media, PDFs, archives, directories) SHALL NOT offer Edit mode.

#### Scenario: Toggle into edit
- **WHEN** a Content pane shows `notes.md` and the user presses F4
- **THEN** the pane shows the editable Markdown text with the caret at the first visible line, framed in the editing colour, and the header's mode label reads *Editing*

#### Scenario: Back to preview saves first
- **WHEN** the user edits in Edit mode with autosave on and toggles back to the rendered view
- **THEN** the file is saved and the preview shows the saved text

#### Scenario: Not editable
- **WHEN** the Content pane shows a PNG
- **THEN** `editor.toggle` returns an error saying the file type cannot be edited and the pane is unchanged

#### Scenario: Read-only file
- **WHEN** a file the user may not write is opened in Edit mode
- **THEN** the header's mode label reads *Read-only*, muted, and the pane has no editing frame
