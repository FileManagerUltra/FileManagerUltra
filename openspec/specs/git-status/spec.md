# git-status Specification

## Purpose
TBD - created by archiving change git-status-and-diff. Update Purpose after archive.
## Requirements
### Requirement: Git status is shown for local repositories
For every Files pane whose folder lies inside a git working tree, the listing and the tree SHALL
show each entry's status as a colored name and a gutter status letter: Modified, Added,
Removed, Renamed, Untracked, Ignored, Conflicted. Clean entries show no marker. Status SHALL
come from the pure-Rust `gix` library; no `git` binary is required or invoked.

#### Scenario: Modified and untracked files
- **WHEN** a tracked file is edited and a new file is created in a repo folder shown by a pane
- **THEN** the edited file shows the Modified marker and the new file the Untracked marker without user action

#### Scenario: Folder aggregation
- **WHEN** a folder contains a modified file at any depth
- **THEN** the folder shows a "contains changes" marker; clean folders show none and ignored folders are dimmed

#### Scenario: Outside a repository
- **WHEN** a pane shows a folder not inside a repository, or an SFTP/SMB location
- **THEN** no gutter column or marker is shown and no error occurs

### Requirement: Line-ending conversion is not a change
A file that differs from the index only by CRLF line endings SHALL NOT be reported as modified when `core.autocrlf` is `true` or `input` (re-checked for at most 1 000 files per scan). On Windows the
system default `true` is assumed when the repository sets nothing.

#### Scenario: CRLF checkout
- **WHEN** `core.autocrlf=true` and a tracked file has CRLF endings but identical content
- **THEN** it shows no marker

### Requirement: Status never blocks and stays small
Repository discovery and status SHALL run on the `local` job lane, single-flight per repository,
debounced, and cached per repository (not per pane). Only changed entries are stored, capped at
200 000 with a visible "status incomplete" notice, and at most 8 repositories are cached.

#### Scenario: Large repository
- **WHEN** a pane shows a repository with 100 000 files
- **THEN** the UI stays responsive, the pane lists immediately and markers appear when status completes

#### Scenario: Unchanged repository is not rescanned
- **WHEN** focus returns and `.git/index`, `.git/HEAD` and the branch `HEAD` names (its ref file, or `packed-refs`) are unchanged
- **THEN** no status scan runs

### Requirement: Status stays current
Status SHALL refresh after live-watch invalidation of a visible repo folder, on focus regain and
on `git.refresh`, and the branch name SHALL be shown for the focused pane's repository.

#### Scenario: External commit
- **WHEN** changes are committed in a terminal
- **THEN** the markers clear within a few seconds and the branch name stays correct

#### Scenario: Commit that leaves the index file alone
- **WHEN** a commit (e.g. through a pre-commit hook) only moves the branch ref
- **THEN** the markers still clear within a few seconds

### Requirement: Git integration is configurable
`prefs.git.enabled` (default true) SHALL disable discovery and markers entirely; colors and
letters SHALL be individually toggleable. Marker colors come from theme tokens in both themes.

#### Scenario: Disabled
- **WHEN** git integration is disabled
- **THEN** no repository is opened and no markers render

### Requirement: Index and worktree state
Repository status SHALL distinguish, per path, the index state (staged: added, modified, deleted, renamed) from the worktree state (modified, deleted, renamed, untracked, conflicted), so that a file can be both staged and further modified. Existing marks in Files panes SHALL keep their current meaning, except that a file moved in the worktree shows the Renamed mark instead of Untracked.

#### Scenario: Staged then edited
- **WHEN** a file is staged and then modified again
- **THEN** status reports it in both the staged and the unstaged set, and the Files pane mark is unchanged from before this change

### Requirement: Ignored entries match the user's git
Ignored entries SHALL be those `git status --ignored` reports for the user: the repository's `.gitignore` files and `info/exclude`, plus the user's global ignore file, taken from `core.excludesFile` in the repository config, else in the user's global git config (`~` expanded), else git's default `$XDG_CONFIG_HOME/git/ignore` (`~/.config/git/ignore`). Only that file's patterns SHALL be read from outside the repository; no other user or system configuration applies to status. A missing or unreadable global ignore file SHALL count as empty, without error.

#### Scenario: Globally ignored file
- **WHEN** `~/.config/git/ignore` contains `**/.claude/settings.local.json` and that file exists in a repository
- **THEN** the listing shows it with the Ignored marker and the Git pane does not list it under *Unversioned Files*

#### Scenario: No global ignore file
- **WHEN** the user has no global ignore file
- **THEN** status works as before and reports no error

### Requirement: Ignored entries and their rules
Status SHALL keep the ignored entries of a repository, an ignored folder as one entry, sorted by path and capped at 10 000 with a truncation flag, and for each the rule that ignores it: the pattern as written, the file it comes from and its line number.

#### Scenario: Rule of an ignored file
- **WHEN** `.gitignore` line 3 is `*.log` and `debug.log` exists
- **THEN** status lists `debug.log` as ignored with rule `*.log`, source `.gitignore`, line 3

#### Scenario: Ignored folder
- **WHEN** `target/` is ignored and holds 100 000 files
- **THEN** status lists `target` once, as a folder

### Requirement: Moves in the worktree
When a tracked file is missing from the worktree and an untracked file has the same or similar content (at least 50 % alike), status SHALL report one entry for the new path with the unstaged mark Renamed and the old path as its source, and SHALL NOT report the old path as deleted. Copies SHALL NOT be detected. The similarity search SHALL be bounded (git's default of 1000 candidate pairs); beyond it, files stay reported as deleted and untracked.

#### Scenario: File moved into a folder
- **WHEN** tracked `LICENSE` is moved to `docs/LICENSE` with `mv` and not staged
- **THEN** status lists `docs/LICENSE` as unstaged Renamed from `LICENSE`, and no entry for `LICENSE`

#### Scenario: Moved and edited
- **WHEN** a tracked file is renamed and a few lines of it are changed
- **THEN** it is still reported as one Renamed entry with its source

#### Scenario: Unrelated new file
- **WHEN** a tracked file is deleted and an untracked file with different content is created
- **THEN** status reports one deleted and one untracked entry, as before

