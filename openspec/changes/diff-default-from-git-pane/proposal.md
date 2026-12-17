## Why

Today a Content pane opens the Diff view on its own for every modified text file in a git
repository, wherever the file was selected. Browsing a repository in a Files pane then shows
diffs where the user wanted to read the file. The diff is what the Git pane is for: there a
selected change should still open as a diff.

## What Changes

- A file selected in a Files pane (or opened with Preview) SHALL open in the normal preview,
  modified or not. The **Diff** button still offers the revision diff; choosing it sticks for
  following files in that pane, as before.
- A row selected in the Git pane SHALL keep opening as a diff in the linked Content pane.
- A diff shown only because a Git pane row was selected SHALL NOT carry over as the pane's
  choice when the pane later shows a file from a Files pane.

## Capabilities

### Modified Capabilities

- `git-diff`: "Content pane shows a diff against a revision" (default view only Preview), "The
  view choice and revision follow the pane" (only an explicit choice carries over).
- `git-commit`: "Diff and navigation from the tree" (the Git pane opens the diff by default).

## Impact

- `crates/engine/src/diff_cmds.rs` (`sync_pane_diffs` default and sticky choice).
- `crates/engine/tests/diff_pane.rs`, `crates/engine/src/git_panel.rs` tests.
- `docs/architecture.md` (diff paragraph), `CHANGELOG.md`.
