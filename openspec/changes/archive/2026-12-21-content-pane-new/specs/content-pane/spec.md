## MODIFIED Requirements

### Requirement: Items can be opened in an existing or new Content pane
The shared file-row/thumbnail context menu SHALL offer **Open in Content Pane**
through `content.open {uri}`. It SHALL show the pointed item rather than a stale
selection, reusing a Content pane in the active workspace (preferring one already
connected to the source Files pane). If no Content pane exists it SHALL create
one to the right of that Files pane. The panel SHALL be connected to the source
Files pane and subsequent selections there SHALL continue to update it.

#### Scenario: Explicit preview opening is not a toggle
- **WHEN** the action is selected with a Content pane already open
- **THEN** the pane is reused, retargeted to the source Files pane if necessary, and never closed
- **AND** repeated actions do not create extra panes, and pane zoom is cleared so the Content pane is visible
- **AND** the source Files pane remains focused and only the pointed item is selected

#### Scenario: Open a thumbnail in Preview
- **WHEN** the action is selected on an item in a directory thumbnail grid
- **THEN** the connected Files pane navigates to its parent if necessary and selects it, and an existing Content pane is reused
- **AND** all file reads and rendering remain background jobs

#### Scenario: Bad or stale target
- **WHEN** parameters are malformed or the requested URI is no longer in the source listing/grid
- **THEN** the command returns an error without changing the layout
- **AND** Ctrl+Shift+P still opens a new Content pane

### Requirement: Preview follows a source Files pane
A Content pane SHALL display the entry focused in its source pane. By default the source SHALL be the most recently focused Files pane, Git pane or Content pane in Edit mode (following focus): a Files pane's source is its focused entry, a Git pane's source is its selected change, shown as specified in `git-commit` and `git-diff`, and an editor's source is its current buffer, shown live as specified in "Preview can follow an editor". A Content pane in Edit mode SHALL NOT follow an editor; focusing a Content pane that is not editing SHALL NOT change what following panes show. The pane header SHALL show a pin toggle in place of a source picker. Clicking it while unpinned SHALL pin the pane to the Files pane, Git pane or editor it shows at that moment, so that focusing other panes no longer changes it; clicking it while pinned SHALL return the pane to following focus. Pinning and unpinning SHALL only ever happen by the user's action (the pin toggle or `pane.content.source`), never as a side effect of editing, saving or focus. A pinned source that closes SHALL revert to following focus. A Content pane is never its own source. With nothing to pin to (no Files or Git pane), the pin SHALL be disabled with a tooltip saying so. While a Content pane holds unsaved PDF form values or placed signatures, it SHALL keep showing that document instead of following the source, until the changes are saved or discarded.

Hovering the pin SHALL outline the pane the Content pane currently shows (pinned or followed, which is the pane a click pins to) in the accent colour and paint a large pin badge in its middle, with at least 4.5:1 contrast in dark, light and high-contrast schemes; a pane that a Content pane is pinned to (including an editor with a pinned live preview) SHALL carry a small pin mark in its header, with a tooltip naming the Content pane. No numbers SHALL be painted over panes. The pin SHALL be exposed to assistive technology as a toggle button whose name says what the pane shows (for example "Pinned to Files: ~/code/app" or "Follows focus, now Git: app") and whose pressed state is the pin state.

`pane.content.source {source: number|"focus"}` SHALL accept a Files pane, a Git pane or an Edit-mode Content pane (live preview, see "Preview can follow an editor"), and SHALL refuse any other pane kind, unknown ids and the pane itself with an error, leaving the source unchanged.

#### Scenario: Follow focus
- **WHEN** two Files panes and a Content pane exist and the user focuses the second Files pane and moves its cursor
- **THEN** the preview shows the entry under that cursor

#### Scenario: Follow a Git pane
- **WHEN** an unpinned Content pane exists and the user focuses a Git pane and selects a changed file
- **THEN** the Content pane shows that change's diff

#### Scenario: Pin what is shown
- **WHEN** an unpinned Content pane shows the selection of Files pane A and the user clicks its pin, then focuses Files pane B and moves its cursor
- **THEN** the Content pane keeps showing pane A's focused entry and its pin reads as pinned

#### Scenario: Pin a Git pane
- **WHEN** a Content pane following focus shows a Git pane's selected change, the user clicks the pin, then focuses a Files pane
- **THEN** the Content pane keeps showing the Git pane's selected change and follows that Git pane's selection

#### Scenario: Unpin
- **WHEN** a pinned Content pane's pin is clicked
- **THEN** it follows the most recently focused Files or Git pane again

#### Scenario: Follow an editor
- **WHEN** an unpinned Content pane exists and the user clicks into a Content pane editing `README.md`
- **THEN** the unpinned pane shows the editor's unsaved text live and its pin reads "Follows focus, now live preview of README.md"

#### Scenario: Pin what is shown, an editor
- **WHEN** that unpinned pane's pin is clicked
- **THEN** it is pinned to the editor, as a live preview, and focusing a Files pane no longer changes it

#### Scenario: Hover shows the source
- **WHEN** the pointer rests on a Content pane's pin
- **THEN** the pane it shows is outlined with a large pin in its middle, and no number overlay appears on any pane

#### Scenario: Pinned source closes
- **WHEN** the pinned source pane is closed
- **THEN** the preview follows the most recently focused Files or Git pane again and the pin reads as unpinned

#### Scenario: Bad source kind
- **WHEN** `pane.content.source` is given a Terminal pane, an unknown id or the pane's own id
- **THEN** it returns an error and the source is unchanged

#### Scenario: Unsaved PDF holds the preview
- **WHEN** a Content pane has unsaved PDF form values and the source cursor moves to another file
- **THEN** the Content pane keeps the PDF and its values, and following resumes after Save or Discard

#### Scenario: Screen reader
- **WHEN** a screen reader reaches the pin of a Content pane pinned to a Files pane showing `~/code/app`
- **THEN** it announces a toggle button "Pinned to Files: ~/code/app", pressed

### Requirement: Preview can follow an editor
A Content pane's source MAY be a Content pane in Edit mode in addition to a Files or Git pane; such a follower is started by `editor.open_live_preview` (see `text-editor`) or by `pane.content.source`. A Content pane following focus SHALL also show an editor live while that editor is the most recently focused source (see "Preview follows a source Files pane"); clicking its pin then pins it to the editor. A follower SHALL show the editor's current buffer as specified in `text-editor`, its pin SHALL read as pinned to that editor ("Live preview of <name>"), and it SHALL stay on that source until the user unpins it (it then follows focus), the editor pane closes (it then follows focus), or it is set to another source. A Content pane SHALL NOT be its own source, and a follower SHALL NOT itself be used as the source of another pane. `pane.content.source` SHALL accept an Edit-mode Content pane id; it SHALL refuse ids that name the pane itself or a follower.

#### Scenario: Live preview shows as pinned
- **WHEN** the user opens a live preview of `README.md` from its editor
- **THEN** the follower renders the buffer, updates as the text changes, and its pin reads "Live preview of README.md", pressed

#### Scenario: Unpin a live preview
- **WHEN** the user clicks the pin of a live-preview follower while the editor was the last source focused
- **THEN** it follows focus and still shows the editor live, and a second click pins it to the editor again
- **AND** once the user focuses a Files or Git pane it shows that pane's selection

#### Scenario: Cycle refused
- **WHEN** `pane.content.source` is given the pane's own id, or the id of a pane that follows it
- **THEN** it returns an error and the source is unchanged

#### Scenario: Source stops being an editor
- **WHEN** the source pane leaves Edit mode
- **THEN** the follower keeps showing that pane's file as a normal preview of the same content
