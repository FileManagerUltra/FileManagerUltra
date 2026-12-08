## Context

`fm_git::status` walks the repository with gix's status platform: tree-to-index changes (staged, with rename tracking, so a staged move already shows as `R new ← old`) and index-to-worktree changes plus untracked files. gix can also track rewrites between the index and the worktree (`Platform::index_worktree_rewrites`): it pairs index entries missing from disk with untracked files and emits one `Item::Rewrite` whose location is the new path and whose `source` is the old one. That option is off by default, so a move shows as a deletion plus an untracked file.

## Goals / Non-Goals

**Goals:** one row per worktree move; Stage records a git rename; Roll Back moves the file back; the diff of any renamed row compares against the old content.

**Non-Goals:** copy detection; detecting moves of whole untracked folders (untracked files are listed one by one, so files inside moved folders pair individually); configuration of the similarity threshold.

## Decisions

- **gix's rewrite tracking with `Rewrites::default()`** (renames only, 50 % similarity, limit 1000 pairs, empty files not tracked). Git has no setting for index-to-worktree renames; these match git's tree rename defaults. Exact matches are found by hash first; similarity only runs when needed and is bounded by the limit, so a large deletion plus many new files cannot stall the status worker.
- **The move lives on the unstaged side**: `Change { unstaged: Some(Renamed), from: Some(old) }`. A destination is untracked, so it never also carries a staged rename; one `from` field per entry suffices. `groups_of` already puts any unstaged mark other than Untracked under *Changes*.
- **Stage** appends each ticked move's `from` to the `git add` paths (as Unstage already does for staged renames). `git add` on a removed path stages the removal.
- **Roll Back** (user decision: move it back): the plan restores the old path like any tracked path (`git restore --source=HEAD --staged --worktree`, or from the index when the old path was only ever staged as added) and trashes the new file, through `ops::trash` like other untracked files. Edits made after the move are discarded, behind the existing confirmation; the trash keeps them recoverable.
- **Diff**: the selected row's rename source is passed to the diff setup; staged renamed rows diff `HEAD:<old>` against `:<new>`, unstaged moves `:<old>` against the worktree file. Only rows whose own side is Renamed use the source.
- **UI text**: `← old-name` within one folder; `← /old/path` (root-anchored) across folders, so `LICENSE ← /LICENSE` cannot be misread as a rename to itself.

## Risks / Trade-offs

- Files panes now mark a moved file Renamed rather than Untracked; that is the intended, more accurate meaning.
- A false pairing (a new file ≥50 % like a deleted one) shows as a move; staging it gives the same commit either way, and git would pair them the same way at commit time.
- Rewrite tracking makes gix sort the worktree walk; the status worker already runs off the UI thread.
