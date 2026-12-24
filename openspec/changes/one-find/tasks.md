## 1. Shared Find, used by the Content pane

- [x] 1.1 `engine/src/find.rs`: options with one checked reader, pattern and limits, source trait, worker with stop flag, stale check, windows, count, next/previous
- [x] 1.2 Unit tests on a small in-memory source: case, whole word, regex, bad and oversized pattern, empty matches, wrap-around, stepping past 10 000, outdated result dropped, stop flag ends a long search
- [x] 1.3 Move Content Find onto it; `content_find_far.rs` and loading another part stay in the Content pane's code (design D5)
- [x] 1.4 The existing Content Find tests pass unchanged, engine and UI

## 2. Diff

- [ ] 2.1 Test first: opening Find on a large diff does no matching in `prepare`; fails on the old code
- [ ] 2.2 `diff_find_cmds.rs`: the diff as a source (row, side, bytes); remove its own search, stepping and address check
- [ ] 2.3 Whole words and regex through `content.find.set`; bad types still return `Err`; an invalid pattern is an inline error
- [ ] 2.4 A running diff search counts as busy, so the result shows without input; test that a finished one does not
- [ ] 2.5 Release Find state when the pane closes, keep it while the workspace is parked; test both
- [ ] 2.6 Reloading or swapping the diff while a search runs never shows matches of the old one

## 3. Diff Find bar

- [ ] 3.1 `W` and `.*` buttons, searching and error text, "N of M" over all matches; named for screen readers like the preview's bar
- [ ] 3.2 Painting, reveal and the overview strip read the new matches; stepping past 10 000 works in split and unified view
- [ ] 3.3 Snapshots in dark and light: options on, invalid pattern, narrow pane

## 4. Wrap-up

- [ ] 4.1 Update `terminal-find` tasks where the module turned out differently than planned
- [ ] 4.2 `docs/architecture.md`: Find in one place; `GLOSSARY.md` if a new term is needed
- [ ] 4.3 CHANGELOG `[Unreleased]`
- [ ] 4.4 Command fuzz tests, clippy, fmt, layers, brand-check; `log/devlog.md` entry
- [ ] 4.5 Try by hand: a large diff while typing a query; Orca reads the new buttons and the count
