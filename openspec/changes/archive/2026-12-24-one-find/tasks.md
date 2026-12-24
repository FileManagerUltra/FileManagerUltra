## 1. Shared Find, used by the Content pane

- [x] 1.1 `engine/src/find.rs`: options with one checked reader, pattern and limits, source trait, worker with stop flag, stale check, windows, count, next/previous
- [x] 1.2 Unit tests on a small in-memory source: case, whole word, regex, bad and oversized pattern, empty matches, wrap-around, stepping past 10 000, outdated result dropped, stop flag ends a long search
- [x] 1.3 Move Content Find onto it; `content_find_far.rs` and loading another part stay in the Content pane's code (design D5)
- [x] 1.4 The existing Content Find tests pass unchanged, engine and UI

## 2. Diff

- [x] 2.1 Test: `prepare` on a large diff only starts the search (`a_large_diff_is_searched_in_the_background…`). Written together with the change, not run on the old code; the old test there relied on one `prepare` call having the matches
- [x] 2.2 `diff_find_cmds.rs`: the diff as a source (row, side, bytes); remove its own search, stepping and address check
- [x] 2.3 Whole words and regex through `content.find.set`; bad types still return `Err`; an invalid pattern is an inline error
- [x] 2.4 A running diff search counts as busy, so the result shows without input; test that a finished one does not
- [x] 2.5 Release Find state when the pane closes, keep it while the workspace is parked; test both
- [x] 2.6 Reloading or swapping the diff while a search runs never shows matches of the old one

## 3. Diff Find bar

- [x] 3.1 `W` and `.*` buttons, searching and error text, "N of M" over all matches; named for screen readers like the preview's bar
- [x] 3.2 Painting, reveal and the overview strip read the new matches; stepping past 10 000 works in split and unified view
- [x] 3.3 Snapshots in dark and light: options on, invalid pattern, narrow pane

## 3a. Larger diffs (user request, 2026-12-24)

- [x] 3a.1 Limits 32 MiB and 1 000 000 lines a side
- [x] 3a.2 Large files compared on a thread of their own, one at a time, skipped when no pane waits; tests
- [x] 3a.3 Wrapping skips measuring lines that clearly fit
- [x] 3a.4 Moved to docs/roadmap.md, not done here (user decision 2026-12-24): measure wrapping off the UI thread: toggling Wrap or resizing a wrapped 30 MiB diff takes about 0.15 s in an optimised build, over 1 s in a dev build

## 4. Wrap-up

- [x] 4.1 Update `terminal-find` tasks where the module turned out differently than planned
- [x] 4.2 `docs/architecture.md`: Find in one place; `GLOSSARY.md` if a new term is needed
- [x] 4.3 CHANGELOG `[Unreleased]`
- [x] 4.4 Command fuzz tests, clippy, fmt, layers, brand-check; `log/devlog.md` entry
- [x] 4.5 Try by hand: a large diff while typing a query (user, 2026-12-24: works). Orca not confirmed; names and states are covered by the UI test
