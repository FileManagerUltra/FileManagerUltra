## 1. Pipeline (`fm-ops`)

- [x] 1.1 `OpReport::merged`: files whose original is gone and folders, from both passes
- [x] 1.2 `UndoRecord::Moved` holds whole and merged items; stack bound
- [x] 1.3 Undo: check everything, make folders, return files (rename, else copy → verify → remove), remove empty folders the move made
- [x] 1.4 Tests: nested folders on both sides, overwrite, Keep both, skip, files added later, no rename, stale record, a mix of merged and whole items

## 2. Engine (`fm-engine`)

- [x] 2.1 Undo report: replaced files and failures reach the Activity panel; panes on touched folders re-read
- [x] 2.2 Tests through `file.move` and `edit.undo`, also after answers given at the end

## 3. Wrap-up

- [x] 3.1 `docs/architecture.md` (Undo), CHANGELOG `[Unreleased]` → Fixed
- [x] 3.2 Suites of the touched crates, clippy, layers, brand-check, fmt; `log/devlog.md` entry
