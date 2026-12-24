## Context

Read at `3d2991e`:

| | Content pane | Diff | Editor |
|---|---|---|---|
| Where | `content_find_cmds.rs`, `content_find_far.rs` | `diff_find_cmds.rs` | `editor_cmds.rs`, `fm-editor/find.rs` |
| Runs on | worker | UI thread, in `prepare` while drawing | worker over 1 MiB |
| Options | case, word, regex | case | case, word, regex, replace |
| Regex size limit | 1 MiB | library default | 1 MiB |
| Matches | 10 000 listed, all counted and reachable | first 10 000 | up to 1 000 000 |
| Is a result current | holds the document, compares it | compares the address of a result it does not hold | buffer version |

The diff's check can go wrong: once the old result is freed, a new one may get the same address, and its matches would be taken for current. This follows from the code and has not been reproduced.

The Content pane sets a worker's stop flag only when the search is dropped, and only the scan of a large file looks at it. A new query therefore waits for the old search to end.

Whole-word matching is already shared (`fm_editor::find_matches`) and so is the bar (`fm-ui` `find_bar.rs`). What is not shared is everything between them.

## Goals / Non-Goals

**Goals:** one place for limits, worker, stale check, counting and stepping; the diff keeps golden rule 4; a new view needs only its text and its match positions; search rules testable without a session.

**Non-Goals:** editor find and replace; log and table filters; a new look for the bar; searching text that is not loaded, other than what the Content pane does today; keeping the current match while text is being added (that comes with `terminal-find`, which needs it).

## Decisions

- **D1 One module, `engine/src/find.rs`.** It owns the options, the pattern, the worker, the matches and the current match. It does not know about panes, documents or egui. Alternative: only move Diff to a worker and leave the copies; rejected, because the terminal would copy it all again.
- **D2 A view supplies a source.** A source can say whether it is the same as another one, and can walk its text, reporting each match at a position of its own type: segment and bytes for a document, row, side and bytes for a diff, row and columns for the terminal later. The module is generic over that position and never looks inside it.
- **D3 The module holds the source it searched.** "Same" compares held `Arc`s, never bare addresses, so freed memory cannot pass for current. For documents, raw/pretty and the drawn diagrams are part of the source.
- **D4 Content first, then Diff.** The Content pane's code is the most complete and the best tested, so it is moved, not rewritten. Two real users show that the split is right before the terminal comes. Alternative: Diff and Terminal only, leaving Content alone; rejected, because two implementations would stay.
- **D5 Large files stay in Content.** Going to a match outside the loaded part means loading another part. The module reports matches before and after the searched text as counts only; `content_find_far.rs` and the loading stay in the Content pane's code. If this needs more than a small hook in `find.rs`, stop and keep the far search outside it.
- **D6 Stopping.** A search gets a stop flag that is checked at least once per 256 pieces of text (line, paragraph, diff row). When the query, options or source change, the flag is set and the new search starts once the old one has ended. There is still at most one worker per pane.
- **D7 Limits.** The Content pane's limits hold for all: 1024 characters, 1 MiB for a compiled pattern, windows of 10 000 matches, all counted. They live in `find.rs`; a view cannot raise them.
- **D8 Commands.** `content.find.*` keeps its ids, and still acts on the diff while one is shown. Options are read by one function, so an option is either used or refused.
- **D9 Diff positions.** An unchanged row still counts once, on the right side. Matches keep row order, left before right, which the painting and the overview strip rely on.
- **D10 Waking the UI.** A running search counts as busy in `Session::is_busy`, for a diff as for a document, so its result shows without input.
- **D11 Release.** The diff's Find state follows the same rule as the pane's other diff state: kept while its workspace is parked, dropped when the pane closes.

## Risks / Trade-offs

- [Content Find is used daily and has special cases] → it moves in its own commit with its tests unchanged; if a test has to change, that is a behaviour change to explain.
- [A diff's matches now appear a moment after typing] → the bar shows that it is searching; the old highlights are removed at once, so none is ever wrong.
- [A generic module can be harder to read than the copies] → one trait with two methods. If it needs more, revisit D2 before going on.
- [Tests that call `diff_find_cmds::prepare` once and look at the result] → they wait for the search with the shared helper.

## Migration Plan

Three commits, each leaving the tree green: Content onto `find.rs`, Diff onto `find.rs`, then the clean-up. No saved data changes.
