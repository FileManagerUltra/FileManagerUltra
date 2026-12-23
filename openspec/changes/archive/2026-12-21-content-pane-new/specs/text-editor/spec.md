## MODIFIED Requirements

### Requirement: Live preview source
`editor.open_live_preview` (File › Editor menu and the editor toolbar's Live button) SHALL open or reuse a second Content pane beside the editor whose source is the editor pane, and return focus to the editor. Ctrl+Shift+P (`view.content.toggle`, see `pane-types`) pressed in the editor SHALL always open a new follower of that editor instead of reusing one. The follower's pin SHALL read as pinned to the editor; unpinning it returns the follower to following focus (see `content-pane`). The follower SHALL render the editor's current buffer, including unsaved text, through the Content pane's normal renderers: the first render of a file at once, later ones after a typing pause of 250 ms plus 100 ms per MiB, re-rendering only when the buffer version changed and never blocking typing. Relative links and images SHALL resolve against the edited file's folder. Buffers over 8 MiB SHALL show "Live preview is off for files over 8 MiB" instead. When the editor leaves Edit mode the follower SHALL show the file as the editor pane previews it.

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

#### Scenario: Shortcut opens another follower
- **WHEN** a Content pane already follows this editor and the user presses Ctrl+Shift+P in the editor
- **THEN** a second follower opens beside the editor and the first one stays

#### Scenario: Editor closes
- **WHEN** the editor pane closes while a follower exists
- **THEN** the follower reverts to following the most recently focused Files pane

#### Scenario: Wrong pane
- **WHEN** `editor.open_live_preview` runs while a Files pane is focused
- **THEN** it is disabled and nothing happens
