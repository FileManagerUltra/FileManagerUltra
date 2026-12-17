## 1. Engine

- [x] 1.1 `sync_pane_diffs`: default to Diff only for Git pane rows (staged, or unstaged and modified); remove `diffable_by_default`
- [x] 1.2 The sticky view choice records only an explicit Preview/Diff choice, not a Git-pane default
- [x] 1.3 Tests: a modified file opened from Files shows the preview and Diff on request; a Git pane row shows the diff by default; a Git-pane default does not carry over to a Files selection; an explicit Diff choice still carries over

## 2. Docs and gate

- [x] 2.1 `docs/architecture.md` diff paragraph; CHANGELOG Changed line
- [x] 2.2 Gate: fm-engine tests, clippy (engine, ui, app), fmt, layers, brand-check
- [x] 2.3 Manual check (user): modified file in Files → preview; same file in Git pane → diff
