## Why

Moving or renaming a tracked file without git (in a Files pane, an editor, a terminal `mv`) shows in the Git pane as two unrelated rows: `D LICENSE` under *Changes* and `? docs/LICENSE` under *Unversioned Files*. The user has to work out that they belong together, tick both to stage the move, and Roll Back on one of them leaves the other behind. Git itself only recognises the rename once both halves are staged.

## What Changes

- Status pairs a tracked file missing from the worktree with an untracked file of the same or similar content (at least 50 % alike, as git's rename detection) and reports one moved entry: the new path, marked Renamed, with the path it came from. The deletion row disappears; Files panes mark the new file Renamed instead of Untracked.
- The Git pane lists the move as one row under *Changes*: `R LICENSE ← /LICENSE` (a rename within the same folder shows just the old name).
- **Stage** on a moved row stages both halves (`git add -- <new> <old>`), so git records a rename.
- **Roll Back** on a moved row (after the usual confirmation) moves it back: the old path returns with its committed content and the new file goes to the trash.
- The diff of a renamed row (staged or not) compares against the old path's content, so it shows what changed in the move rather than a whole added file.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `git-status`: worktree moves are detected and reported with their source path.
- `git-commit`: the Git pane shows moves as one row; Stage, Roll Back and the diff act on both paths.

## Impact

- `crates/git` (`fm-git`): index-to-worktree rewrite tracking in `status`, `Change::from` for unstaged moves.
- `crates/engine`: `git_panel` (stage brings the old path, rollback plan restores it and trashes the new one), `diff_cmds` (renamed rows diff against the old path).
- `crates/ui`: the `←` source text shows the folder when the move crossed folders.
- No new dependencies.
