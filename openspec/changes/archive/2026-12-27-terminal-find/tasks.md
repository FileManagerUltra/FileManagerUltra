## 1. Search

- [x] 1.1 `fm-term`: logical lines from retained rows (soft wraps joined), with absolute row and column for each match
- [x] 1.2 Engine `term_find_cmds.rs`: open/close/set/next/previous, on the shared `engine/src/find.rs` (change `one-find`, which goes first): a copy of the rows as its source, debounced refresh on output. `find.rs` starts again at the first match when the text changes, so keeping the current match and the view needs a small addition there; fuzz and bad-params tests

## 2. UI

- [x] 2.1 Find bar over the terminal (labelled fields, count, Escape closes), Ctrl+F routing in `fm-app` (terminal focused → `term.find.open`), with a chord test
- [x] 2.2 Match highlighting on screen, current match distinct; next/previous scroll to it
- [x] 2.3 Overview strip (shared widget) with ticks and click-to-scroll

## 3. Tests

- [x] 3.1 Finds a line far back in the scrollback and scrolls to it; wrapped match found
- [x] 3.2 New output refreshes the count without moving the view
- [x] 3.3 Keys go to the shell when the bar is not focused; snapshots of the bar

## 4. Wrap-up

- [x] 4.1 CHANGELOG `[Unreleased]`
- [x] 4.2 Clippy, fmt, layers, brand-check; `log/devlog.md` entry
- [x] 4.3 Try by hand, with Orca: the bar's names, the count being spoken
