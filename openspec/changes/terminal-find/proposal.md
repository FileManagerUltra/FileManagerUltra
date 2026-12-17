## Why

Terminal output scrolls away fast: a build error, a URL or a path printed a few hundred lines
ago can only be found by scrolling and reading. Every other text view in the app has Find; the
terminal does not.

## What Changes

- **Terminal › Find (Ctrl+F while a terminal has focus)** opens a find bar over the terminal
  pane, like the Content pane's, following the app's rule that Ctrl+F finds in what has focus
  (Ctrl+Shift+F stays Find Files Everywhere). The shell no longer receives Ctrl+F (readline's
  forward-char, the same as →). The bar has: query, Match case, Whole word,
  Regex, previous/next, a match count.
- It searches the whole retained scrollback plus the screen, as text (soft-wrapped rows joined
  into their logical line, so a wrapped match is found). Matches are highlighted on screen,
  Enter/Shift+Enter step through them and scroll the terminal so the match is visible.
- The search runs off the UI thread over a copy of the rows, capped (matches, bytes), and is
  refreshed as new output arrives while the bar is open (debounced).
- An **overview strip** beside the terminal shows where the matches are in the scrollback, the
  current one in accent and the visible screen shaded; click or drag scrolls there. It uses the
  shared widget from `find-overview-strip`.
- Typing in the terminal still goes to the shell while the bar is not focused; Escape closes
  the bar.
- Screen readers: the bar's fields are labelled, and the current match and count are announced.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `terminal-pane`: Find in the terminal, with the overview strip.

## Impact

- `crates/term`: search over retained rows (`read_rows`) with logical-line joining.
- `crates/engine`: `term_find_cmds.rs` (open/close/set/next/previous, worker, caps, refresh on
  output); fuzz tests for the new commands.
- `crates/ui`: find bar in `terminal.rs`, match highlighting, strip.
- `fm-app` Ctrl+F routing (Terminal → `term.find.open`, like Content → `content.find.open`); `security` caps for regex size and match counts (reuse Content
  Find's limits).
