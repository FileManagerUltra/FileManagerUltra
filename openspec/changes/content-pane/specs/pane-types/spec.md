## ADDED Requirements

### Requirement: Content is the pane's name
The pane kind formerly called Preview SHALL be `Content` (`PaneKind::Content`, kind `content` in `pane.kind.set`) and SHALL be shown to users as **Content** in the kind selector, View ▸ Pane Type, the Pane Switcher, menus, command labels, tooltips, Preferences, the shortcut list and the documentation. Its commands SHALL use `content.*` ids. Only the read-only mode of that pane SHALL be called *Preview*, in text and in code. Saved data SHALL keep loading: a workspace pane of kind `"Preview"`, a `preview_source` field and preference fields named `preview_*` SHALL be read as their `Content` / `content_*` counterparts and saved under the new names, and `pane.kind.set {"kind":"preview"}` SHALL be accepted as `content`.

#### Scenario: Kind selector
- **WHEN** the user opens a pane's kind selector
- **THEN** it lists *Content* and no entry named *Preview*

#### Scenario: Old workspace
- **WHEN** a workspace saved with a `"Preview"` pane is loaded
- **THEN** that pane opens as a Content pane with its source and zoom as saved

#### Scenario: Old kind name
- **WHEN** `pane.kind.set {"kind":"preview"}` runs
- **THEN** the pane becomes a Content pane

#### Scenario: Old preferences
- **WHEN** preferences saved by 0.4.5 with `preview_mermaid: false` are loaded
- **THEN** Mermaid diagrams stay off, and the next save writes `content_mermaid: false`

### Requirement: Header titles show content, not the kind
The title area of a pane header SHALL show what the pane holds and SHALL NOT repeat the pane's kind, which the kind selector in the same header shows: Files panes their location, Content panes their mode label and subject, Terminal its shell's current folder when known (home as `~`), Git the name of the repository it shows, Media the title of the current item. A pane with nothing of its own to name (Trash, a Terminal whose folder is unknown, a Git pane outside a repository, an idle Media pane) SHALL leave the title area empty.

#### Scenario: Terminal header
- **WHEN** a Terminal pane's shell is in `~/code/FileManagerUltra`
- **THEN** its header title is `~/code/FileManagerUltra` and the word *Terminal* appears only in the kind selector

#### Scenario: Git header
- **WHEN** a Git pane follows the repository `FileManagerUltra`
- **THEN** its header title is `FileManagerUltra`

#### Scenario: Trash header
- **WHEN** a pane is switched to Trash
- **THEN** its header shows the kind selector and no title text
