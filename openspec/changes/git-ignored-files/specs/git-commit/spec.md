## MODIFIED Requirements

### Requirement: Git pane
A pane of kind `Git` SHALL show the working-tree changes of one repository: groups *Staged*, *Changes*, *Unversioned Files* and *Ignored* with per-group counts, folders as collapsible nodes, a status letter per file, and virtualized rows. *Ignored* comes last, is folded until the user unfolds it, and each of its rows shows the rule that ignores it (pattern, file and line). By default the pane follows the repository of the focused Files pane; outside a repository it shows an empty state saying so. Its repository and tree state, including which groups are folded, SHALL be view state in `fm-layout` and survive workspace save and restore.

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

## ADDED Requirements

### Requirement: Staging ignored files is confirmed
Staging paths that are ignored SHALL NOT run git at once: the pane SHALL ask in a dialog that names each path with the rule ignoring it, says that git leaves ignored files out on purpose (local settings, build output, secrets) and, for an ignored folder, that everything inside it would be staged. **Stage anyway** SHALL run `git add -f -- <paths>`; Cancel SHALL run nothing. When a plain `git add` fails because git refuses paths as ignored (a rule the status did not see), the pane SHALL offer the same dialog for those paths instead of only reporting the failure. `git.stage` SHALL take `force: true` for the confirmed stage.

#### Scenario: Stage an ignored file
- **WHEN** the user ticks `.claude/settings.local.json` under *Ignored* and presses Stage
- **THEN** a dialog names the file and its rule, and no git command has run

#### Scenario: Stage anyway
- **WHEN** the user presses Stage anyway in that dialog
- **THEN** `git add -f -- .claude/settings.local.json` runs, it shows in the Console, and the file moves to *Staged*

#### Scenario: Cancel
- **WHEN** the user presses Cancel
- **THEN** nothing is staged and the file stays under *Ignored*, still ticked

#### Scenario: Git refuses an ignored path
- **WHEN** a plain stage fails with git's "The following paths are ignored" message
- **THEN** the dialog appears for the paths git listed
