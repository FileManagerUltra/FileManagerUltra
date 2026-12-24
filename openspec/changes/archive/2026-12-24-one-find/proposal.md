## Why

Find is implemented three times (Content pane, diff, editor), and `terminal-find` would add a fourth. The copies differ where users notice. Find in a diff searches up to 100 000 lines a side on the UI thread while drawing, against the rule that the UI never waits. It offers Match case only, and `content.find.set` accepts `whole_word` and `regex` for a diff and silently ignores them. It also stops at 10 000 matches without a way to reach the rest, which the Content pane does offer.

## What Changes

- One Find module in the engine does what every view needs: check the query, build the pattern, search in the background, drop outdated results, count, and step through the matches. A view only supplies its text and says when that text changed.
- The Content pane moves onto it first, without a visible change.
- **Find in a diff** moves onto it and gains Whole words and Regular expression, inline messages for a bad pattern, and stepping through all matches past 10 000. It no longer searches while drawing.
- A search that is no longer wanted is stopped, instead of running to its end before the next one starts.
- Find state of a closed Content pane's diff is released.
- **Larger diffs** (user request while trying this change, 2026-12-24): text up to 32 MiB and 1 000 000 lines a side, was 2 MiB and 100 000. Large files are compared beside the job lanes.
- `terminal-find` then becomes a third view on the same module. It stays its own change.

Not in this change: the editor's find and replace (it searches from the caret in a text being edited, and has its own limits), the log's record filter, and the table's quick filter. Searching the rest of a very large file stays with the Content pane.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `content-pane`: the Find bar offers the same options in a diff as in the preview; outdated searches stop.
- `git-diff`: Find in a diff runs in the background, with whole words, regular expressions and every match reachable.

## Impact

- `crates/engine`: new `find.rs`; `content_find_cmds.rs` keeps its commands and what is special to documents and large files; `diff_find_cmds.rs` shrinks to the diff's text and match positions; `diff_cmds.rs` releases the state of closed panes.
- `crates/ui`: the diff's Find bar and match painting in `diff.rs`, `diff_overview.rs`; snapshots of the diff's Find bar change.
- Command ids, shortcuts and parameters stay the same. No new dependencies, no change to saved files.
- `terminal-find`: its engine task builds on `find.rs` instead of its own worker.
