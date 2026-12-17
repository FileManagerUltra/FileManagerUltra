## Why

Long lines in a diff (Markdown paragraphs, generated config, minified files) run off the right
edge, so the change inside them can only be read by scrolling sideways, one side at a time. The
Content pane bar already has a Wrap button for text previews, but it is greyed out while a diff is
shown, so there is no way to read a long changed line in full.

## What Changes

- The existing **Wrap** button in the Content pane bar (`content.toggle_wrap`, per pane, defaulting
  to the Content word wrap preference) SHALL also wrap the **diff view**: text diffs of files,
  Compare and git revisions, in side-by-side and unified layout.
- While wrapping, long lines continue on the next visual line at the column width instead of
  scrolling sideways: they break after a space or punctuation where one fits, otherwise mid-word.
  The shared horizontal scrollbar is not shown.
- Continuation lines carry no line number and show a faint wrap mark in the gutter, so a
  wrapped line still reads as one line.
- In side-by-side view both halves of a row take the height of the taller side, so the old and
  new line stay level; the shorter side is padded with its row background.
- Word-level change highlights, the Find match highlight, text selection (drag, double-click a
  word, copy), the current-change bar and outline, F7/Shift+F7 centring and the "Change N of M"
  position all work across wrapped lines. Copy gives the original lines, never inserted breaks.
- Rows stay virtualized: a 2 MiB diff scrolls as smoothly wrapped as unwrapped.
- Turning wrapping on or off, or resizing the pane, keeps the line at the top of the view in place.

No existing behaviour is removed; with wrapping off the diff looks and scrolls as today.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `git-diff`: adds a requirement for wrapping long lines in the diff view (both layouts), its
  interaction with navigation, Find, selection and linked horizontal scrolling, and its bounds.

## Impact

- `crates/ui/src/diff.rs`: row layout moves from a fixed row height to a per-row visual-line
  count with prefix sums (new module `diff_wrap.rs` for the wrap computation); painting, hit
  testing, selection, Find and change-jump offsets go through it.
- `crates/ui/src/content.rs`: the Wrap button is enabled for text diffs (still disabled, with its
  tooltip, for picture diffs and binary notices).
- `crates/engine`: no new command; `content.toggle_wrap` and `prefs.content.wrap` already cover
  the state. Its menu label and the Preferences text mention diffs.
- Tests: wrap-layout unit tests (break points, wide characters, tabs, padding), selection/copy
  across a wrap, F7 centring with wrapped rows, kittest snapshots of wrapped side-by-side and
  unified diffs in dark and light, and an AccessKit check of the Wrap toggle's pressed state.
- No new dependencies.
