## MODIFIED Requirements

### Requirement: Git pane
A pane of kind `Git` SHALL show the working-tree changes of one repository: groups *Staged*, *Changes*, *Unversioned Files* and *Ignored* with per-group counts, folders as collapsible nodes, a status letter per file, and virtualized rows. *Ignored* comes last, is folded until the user unfolds it, and each of its rows shows the rule that ignores it (pattern, file and line). By default the pane follows the repository of the focused Files pane; outside a repository it shows an empty state saying so. A pin toggle in the pane (the same pin glyph the Content pane uses; `git.pin`) SHALL keep the pane on the repository it shows; clicking it again returns to following the Files panes. It SHALL be exposed to assistive technology as a toggle button, "Pinned to this repository" or "Follows the Files panes", with the pin state as its pressed state. Its repository and tree state, including which groups are folded, SHALL be view state in `fm-layout` and survive workspace save and restore.

#### Scenario: Open beside a Files pane
- **WHEN** the user switches a pane to `Git` while a Files pane shows a folder inside a repository
- **THEN** the Git pane lists that repository's changes grouped as above

#### Scenario: Not a repository
- **WHEN** the followed folder is not inside a git repository
- **THEN** the pane shows "Not a Git repository" and no controls act

#### Scenario: 100 000 changed files
- **WHEN** a repository has 100 000 untracked files
- **THEN** only visible rows are laid out and the UI thread does not block

#### Scenario: Ignored files are folded away
- **WHEN** a repository has ignored files and the pane opens
- **THEN** an *Ignored* group header with its count shows last, folded; unfolding it lists each ignored entry with its rule, e.g. `**/.claude/settings.local.json  (~/.config/git/ignore:1)`

#### Scenario: Pin the repository
- **WHEN** a Git pane shows repository `app` and the user clicks its pin, then focuses a Files pane in repository `lib`
- **THEN** the Git pane keeps showing `app` and its pin reads as pinned; clicking it again shows `lib`
