## MODIFIED Requirements

### Requirement: Preview follows a source Files pane
A Content pane SHALL display the entry focused in its source pane. By default the source SHALL be the most recently focused Files or Git pane (following focus): a Files pane's source is its focused entry, a Git pane's source is its selected change, shown as specified in `git-commit` and `git-diff`. The pane header SHALL show a pin toggle in place of a source picker. Clicking it while unpinned SHALL pin the pane to the Files or Git pane it shows at that moment, so that focusing other panes no longer changes it; clicking it while pinned SHALL return the pane to following focus. Pinning and unpinning SHALL only ever happen by the user's action (the pin toggle or `pane.content.source`), never as a side effect of editing, saving or focus. A pinned source that closes SHALL revert to following focus. A Content pane is never its own source. With nothing to pin to (no Files or Git pane), the pin SHALL be disabled with a tooltip saying so. While a Content pane holds unsaved PDF form values or placed signatures, it SHALL keep showing that document instead of following the source, until the changes are saved or discarded.

Hovering the pin SHALL outline the pane the Content pane currently shows (pinned or followed) in the accent colour; a pane that a Content pane is pinned to SHALL carry a small pin mark in its header, with a tooltip naming the Content pane. No numbers SHALL be painted over panes. The pin SHALL be exposed to assistive technology as a toggle button whose name says what the pane shows (for example "Pinned to Files: ~/code/app" or "Follows focus, now Git: app") and whose pressed state is the pin state.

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

#### Scenario: Hover shows the source
- **WHEN** the pointer rests on a Content pane's pin
- **THEN** the pane it shows is outlined, and no number overlay appears on any pane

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

### Requirement: Content panes can edit
A Content pane SHALL be able to enter Edit mode as specified in `text-editor`. While in Edit mode, read-only preview commands that act on rendered content (`content.toggle_pretty`, zoom of images, video commands) SHALL be disabled, `content.toggle_wrap` SHALL control the editor's soft wrap, and Content Find SHALL be replaced by the editor's find. Pane state saved in workspaces SHALL record the file, caret and scroll of an edited file but never its unsaved content.

A Content pane in Edit mode SHALL react to its source moving to another file as follows, whether or not it is pinned:
- While its buffer holds unsaved changes (or is saving, or has an open conflict or unsaved-changes prompt), it SHALL NOT change file and SHALL NOT prompt. Its pin SHALL show an *implied pin*: drawn pinned but marked as held, disabled, with the tooltip and accessible description "Held on this file: unsaved changes. Save or discard to follow again". The implied pin SHALL NOT change the pane's real pin state, and the pane SHALL NOT be unpinnable until the changes are saved or discarded.
- With a clean buffer, it SHALL leave Edit mode and show the preview of the new file (a pinned pane: the new file of its pinned source).
- A move back to the file being edited SHALL NOT leave Edit mode.
Once a held pane's changes are saved or discarded, the next move of its source SHALL be handled as for a clean buffer; a move that happened while it was held SHALL NOT be replayed.

#### Scenario: Dirty buffer holds the pane quietly
- **WHEN** a Content pane follows a Files pane, is in Edit mode with unsaved changes (autosave off), and the user selects another file in that Files pane
- **THEN** the pane keeps its buffer and Edit mode, no warning is shown, and its pin shows the implied pin

#### Scenario: Implied pin cannot be unpinned
- **WHEN** the user clicks the implied pin of a held pane
- **THEN** nothing changes and the tooltip explains that the changes must be saved or discarded first

#### Scenario: Clean buffer returns to preview
- **WHEN** a Content pane is in Edit mode on `a.md` with no unsaved changes and the source moves to `b.md`
- **THEN** the pane leaves Edit mode and shows the preview of `b.md`

#### Scenario: Pinned editor returns to preview
- **WHEN** a Content pane pinned to Files pane A is in Edit mode on `a.md`, clean, and the cursor in pane A moves to `b.md`
- **THEN** the pane leaves Edit mode, previews `b.md` and stays pinned to pane A

#### Scenario: Save, then move
- **WHEN** a held pane's changes are saved and the source then moves to another file
- **THEN** the pane leaves Edit mode and previews that file, and its pin shows the real pin state again

#### Scenario: Workspace restore
- **WHEN** a workspace saved with a Content pane in Edit mode is restored
- **THEN** the pane reopens the same file in Edit mode at the same caret and scroll, loaded from disk

#### Scenario: Old state file
- **WHEN** a pane state saved before this change is loaded
- **THEN** the Content pane opens in preview mode as before

### Requirement: Preview can follow an editor
A Content pane's source MAY be a Content pane in Edit mode in addition to a Files or Git pane; such a follower is started by `editor.open_live_preview` (see `text-editor`) or by `pane.content.source`. A follower SHALL show the editor's current buffer as specified in `text-editor`, its pin SHALL read as pinned to that editor ("Live preview of <name>"), and it SHALL stay on that source until the user unpins it (it then follows focus), the editor pane closes (it then follows focus), or it is set to another source. A Content pane SHALL NOT be its own source, and a follower SHALL NOT itself be used as the source of another pane. `pane.content.source` SHALL accept an Edit-mode Content pane id; it SHALL refuse ids that name the pane itself or a follower.

#### Scenario: Live preview shows as pinned
- **WHEN** the user opens a live preview of `README.md` from its editor
- **THEN** the follower renders the buffer, updates as the text changes, and its pin reads "Live preview of README.md", pressed

#### Scenario: Unpin a live preview
- **WHEN** the user clicks the pin of a live-preview follower
- **THEN** it follows the most recently focused Files or Git pane again

#### Scenario: Cycle refused
- **WHEN** `pane.content.source` is given the pane's own id, or the id of a pane that follows it
- **THEN** it returns an error and the source is unchanged

#### Scenario: Source stops being an editor
- **WHEN** the source pane leaves Edit mode
- **THEN** the follower keeps showing that pane's file as a normal preview of the same content

### Requirement: One toolbar layout for every preview and Edit mode
Every Content pane SHALL use the same toolbar layout, whatever it shows (text, structured data, Markdown, SVG, images, PDFs, tables, logs, folders, cards, diffs) and in Edit mode: the pin toggle (and, in Edit mode, the mode and unsaved marker) on the left, and at the right edge, always in this order and at the same place, Wrap, Find and the Edit/Preview switch (a pencil that enters Edit mode, an eye in Edit mode that returns to the rendered preview). These three SHALL always be shown, disabled with an explanatory tooltip where they do not apply, so they never move. The view's own tools (Source for Markdown, SVG and tables; Pretty; Diff; image zoom and rotation; SVG background; PDF page controls; table options; folder thumbnail options; Reload; in Edit mode Live preview, Go to line, Line numbers and Open in External Editor) SHALL sit left of them as painted icons with a tooltip and an accessible name, and SHALL fold into the View options menu as labelled toggles when the pane is too narrow. Save (Edit mode) and Fill & Sign (PDF) SHALL never fold. The left side SHALL be clipped rather than overlap the tools, but the pin SHALL never be clipped. Diff SHALL be a toggle: a second click returns to the file view.

#### Scenario: Same spot in preview and Edit mode
- **WHEN** the user switches a Markdown preview to Edit mode and back
- **THEN** the pin, Wrap, Find and the switch stay at the same place on the bar, the switch showing a pencil in the preview and an eye in Edit mode

#### Scenario: Image preview
- **WHEN** an image is previewed
- **THEN** Wrap, Find and Edit are shown disabled at their usual place, and zoom and rotation sit to their left

#### Scenario: Narrow pane
- **WHEN** the pane is too narrow for the view's tools
- **THEN** they move into the View options menu while the pin, Wrap, Find and the switch stay on the bar
