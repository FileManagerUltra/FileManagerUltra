## 1. Search

- [ ] 1.1 `fm-term`: logical lines from retained rows (soft wraps joined), with absolute row and column for each match
- [ ] 1.2 Engine `term_find_cmds.rs`: open/close/set/next/previous, on the shared `engine/src/find.rs` (change `one-find`, which goes first): a copy of the rows as its source, debounced refresh on output. `find.rs` starts again at the first match when the text changes, so keeping the current match and the view needs a small addition there; fuzz and bad-params tests

## 2. UI

- [ ] 2.1 Find bar over the terminal (labelled fields, count, Escape closes), Ctrl+F routing in `fm-app` (terminal focused → `term.find.open`), with a chord test
- [ ] 2.2 Match highlighting on screen, current match distinct; next/previous scroll to it
- [ ] 2.3 Overview strip (shared widget) with ticks and click-to-scroll

## 3. Tests

- [ ] 3.1 Finds a line far back in the scrollback and scrolls to it; wrapped match found
- [ ] 3.2 New output refreshes the count without moving the view
- [ ] 3.3 Keys go to the shell when the bar is not focused; snapshots of the bar

## 4. Wrap-up

- [ ] 4.1 CHANGELOG `[Unreleased]`
- [ ] 4.2 Clippy, fmt, layers, brand-check; Orca check of the bar and announcements; `log/devlog.md` entry
