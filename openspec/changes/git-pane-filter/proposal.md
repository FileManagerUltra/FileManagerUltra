## Why

A repository with many changed, unversioned or ignored files makes the Git pane long: finding the
one file to check, diff or roll back means scrolling and unfolding folders. The Files pane solves
the same problem with its quick filter (type to narrow the rows); the Git pane has nothing like it.

## What Changes

- A **filter bar** in the Git pane, the same as the Files pane's: typing while the change tree has
  focus opens it with the typed text, and View › Filter Listing (`view.filter`) opens it from the
  menu. Esc, the clear button or `view.filter.clear` closes it. It is per pane and transient (not
  saved with the workspace); it stays while the status refreshes and clears when the pane moves to
  another repository.
- The text matches the **whole repository path** of each row (`src/ui/git_panel.rs`): plain text is
  a case-insensitive substring (`ui` also matches everything under a `ui` folder), and wildcards
  (`* ? [..]`, alternatives with `;`) match the full path, so `*.rs` and `docs/*` both work.
- Every group (Staged, Changes, Unversioned, Ignored, Conflicts) shows only its matching files,
  with the folders above them and the group's count as "matching of total". Groups with no match
  are hidden. Folding still works and does not change what matches.
- The filter **never changes what is checked**. A group's checkbox (and a folder's) toggles only
  the rows it shows; checked files hidden by the filter stay checked, and the commit area says how
  many there are ("2 checked files are hidden by the filter") so a commit never includes a
  surprise.
- `view.filter` and `view.filter.clear` work for a focused Git pane as well as a Files pane; no new
  command ids, no new shortcut.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `git-commit`: a new requirement for filtering the Git pane, and for check-all acting on visible
  rows only.
- `file-listing`: the quick-filter commands also apply to a focused Git pane.

## Impact

- `fm-layout`: `GitPaneState` gains a transient `filter: Option<String>` and `filter_focus` (serde
  skip).
- `fm-engine`: `view.filter` / `view.filter.clear` accept a focused Git pane; a filtered row index
  next to `RepoPanel::group` (reusing `glob::NameTest`); `git.check` unchanged (it already takes
  explicit paths).
- `fm-ui`: `git_panel.rs` filter bar (shared look with the Files bar), `build_rows` over the
  filtered index, header counts, the hidden-checked note, typing in the tree opens the bar.
- Tests: engine filter/command tests incl. malformed params, UI interaction and accessibility tests,
  snapshots dark and light.
