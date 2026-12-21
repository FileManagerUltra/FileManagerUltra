## MODIFIED Requirements

### Requirement: Live preview source
`editor.open_live_preview` (File › Editor menu and the editor toolbar's Live button) SHALL open or reuse a second Content pane beside the editor whose source is the editor pane, and return focus to the editor. The follower's pin SHALL read as pinned to the editor; unpinning it returns the follower to following focus (see `content-pane`). The follower SHALL render the editor's current buffer, including unsaved text, through the Content pane's normal renderers: the first render of a file at once, later ones after a typing pause of 250 ms plus 100 ms per MiB, re-rendering only when the buffer version changed and never blocking typing. Relative links and images SHALL resolve against the edited file's folder. Buffers over 8 MiB SHALL show "Live preview is off for files over 8 MiB" instead. When the editor leaves Edit mode the follower SHALL show the file as the editor pane previews it.

#### Scenario: Live Markdown
- **WHEN** the user opens a live preview of `README.md` and types a new heading
- **THEN** the follower shows the heading within about a quarter of a second after typing pauses, without the file being saved

#### Scenario: Relative image
- **WHEN** the buffer contains `![logo](img/logo.png)` for `/home/a/docs/README.md`
- **THEN** the follower loads `/home/a/docs/img/logo.png`

#### Scenario: Large buffer
- **WHEN** live preview is requested for a 20 MiB log file in Edit mode
- **THEN** the follower shows "Live preview is off for files over 8 MiB" and typing is unaffected

#### Scenario: No chains
- **WHEN** a follower is asked to follow itself or another follower, or a pane in Edit mode is asked to follow an editor
- **THEN** `pane.content.source` returns `Err(InvalidParams)`

#### Scenario: Reuse the follower
- **WHEN** a Content pane already follows this editor and the command runs again
- **THEN** that pane is focused or refreshed and no new pane is created

#### Scenario: Editor closes
- **WHEN** the editor pane closes while a follower exists
- **THEN** the follower reverts to following the most recently focused Files pane

#### Scenario: Wrong pane
- **WHEN** `editor.open_live_preview` runs while a Files pane is focused
- **THEN** it is disabled and nothing happens

### Requirement: Autosave on focus loss
By default the editor SHALL save a dirty buffer automatically when it loses focus: when focus moves to another pane, when the application window loses focus, when the pane's file changes (navigation, opening another file in the pane), when the pane closes, and when the application exits. `prefs.editor_autosave {enabled}` and Preferences → Editor SHALL turn this off. When it is off, any of those triggers with a dirty buffer SHALL show a warning with Save, Discard and Cancel, whose text mentions that *Autosave on focus loss* can be enabled in Preferences; switching to another application is the exception (no warning: it is not leaving the editor). A move of the pane's source to another file is not a trigger: it saves nothing and warns about nothing, and a dirty buffer holds the pane on its file as specified in `content-pane` ("Content panes can edit"). A failed autosave SHALL leave the buffer dirty and report the error, and SHALL NOT retry in a tight loop.

#### Scenario: Focus moves to the Files pane
- **WHEN** autosave is on, the buffer is dirty and the user clicks a Files pane
- **THEN** the file is saved and the dirty marker clears

#### Scenario: Autosave off
- **WHEN** autosave is off, the buffer is dirty and the user closes the pane
- **THEN** a warning offers Save, Discard and Cancel and mentions the autosave preference; Cancel keeps the pane open

#### Scenario: Window blur
- **WHEN** autosave is on, the buffer is dirty and the user switches to another application
- **THEN** the file is saved

#### Scenario: Exit with unsaved edits
- **WHEN** autosave is off and the app is closed with a dirty buffer
- **THEN** the close guard shows the same warning before quitting

#### Scenario: Source moves while dirty
- **WHEN** autosave is off, the buffer is dirty and the pane's source moves to another file
- **THEN** no warning is shown, nothing is saved, and the pane stays on its file in Edit mode
