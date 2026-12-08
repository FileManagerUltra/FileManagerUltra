## 1. Status

- [x] 1.1 Enable index-to-worktree rewrite tracking (`Rewrites::default()`) in `fm_git::status` and keep the source path of unstaged moves in `Change::from`
- [x] 1.2 Tests: a moved file is one unstaged Renamed entry with its source and no deletion; moved and edited still pairs; unrelated delete + add stays two entries

## 2. Git pane actions

- [x] 2.1 Stage adds the old path of each ticked move
- [x] 2.2 Roll Back of a move restores the old path and trashes the new file
- [x] 2.3 Renamed rows (staged or unstaged) diff against the old path
- [x] 2.4 Engine tests: staging a move records a rename in git; rolling it back restores the old file and leaves no change; the diff of an unedited move has no changed lines

## 3. UI

- [x] 3.1 Show the root-anchored old path when a move crossed folders
- [x] 3.2 Snapshot of the Git pane with a moved file

## 4. Wrap-up

- [x] 4.1 CHANGELOG entry, clippy, `cargo xtask layers`, `cargo xtask brand-check`, fmt, devlog entry
