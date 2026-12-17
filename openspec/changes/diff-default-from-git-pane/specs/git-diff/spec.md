## MODIFIED Requirements

### Requirement: Content pane shows a diff against a revision
A Content pane showing a single local file inside a git repository SHALL offer a **Diff** view
next to the normal preview. The diff compares the working copy (right) with the file at a
revision (left, default `HEAD`) in aligned columns. Added, removed and changed lines are
highlighted, and changed line pairs highlight the differing words. Folders, larger multi-selections,
and files outside a repository have no revision Diff view. A file selected in a Files pane or
opened with Preview SHALL open in the normal preview, also when it is modified; only a row
selected in the Git pane opens as a diff by default (see `git-commit`).

#### Requirement note: file-vs-file comparison
When exactly two files are selected, the pane offers a **Diff** toggle that compares them directly
(no git needed, never auto-shown, no revision picker). **File > Compare With…** and the context menu
open an in-app file picker; the chosen pair stays pinned until the selection moves. Files may be
local or on SFTP/SMB; each side is size-capped and loaded on its backend's job lane.

Each column has a header exactly as wide as the column below it, naming its side (the file name,
or `file @ revision` and "Working copy"): red over the old left side, green over the new right
side. A two-file comparison offers **Swap** (`content.diff.swap`) to exchange the sides, so the
newer file can sit on the right where additions are green; it is an error for a revision diff.
Padding where the other side has no line is neutral, not red.

#### Scenario: Modified file opens in Preview
- **WHEN** a Modified, Added, Renamed or Conflicted file is selected in a Files pane
- **THEN** the Content pane shows the normal preview, and `content.diff.toggle {show:true}` switches to Diff with changed lines highlighted

#### Scenario: Unmodified file opens in Preview
- **WHEN** the previewed file is clean
- **THEN** the pane shows the normal preview and `content.diff.toggle {show:true}` switches to Diff

#### Scenario: Identical inputs
- **WHEN** the working copy matches the revision
- **THEN** the view says there are no changes against that revision

### Requirement: The view choice and revision follow the pane
The pane SHALL carry over the user's Preview/Diff choice, the chosen revision (within the same
repository), the layout mode and the ignore-line-endings option when the pane moves to another file.
Only a choice the user made carries over: a diff shown because a Git pane row was selected
SHALL NOT make the next file from a Files pane open as a diff.

#### Scenario: Next file keeps Diff and the branch
- **WHEN** the pane shows the diff against branch `topic` and the selection moves to another file in the same repository
- **THEN** that file is also shown as a diff against `topic`, even if it is unmodified

#### Scenario: A Git pane diff does not stick
- **WHEN** the pane showed a Git pane row's diff without the user choosing Diff, and then shows a modified file selected in a Files pane
- **THEN** that file opens in the normal preview
