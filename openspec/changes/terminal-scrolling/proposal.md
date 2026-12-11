## Why

The terminal pane shows history only through a "scrollback -N" label: there is no scroll bar to see
where you are or to jump, the wheel moves whole lines and drops small trackpad movements, and
selecting text past the edge of the view crawls at a fixed 20 lines per second. Selecting a long
command output, the most common reason to scroll a terminal, feels slow and jerky compared to the
Content pane and editor, which already scroll smoothly and speed up while selecting.

## What Changes

- A **scroll bar** on the right of every Terminal pane that has history: slim and faint at rest,
  wider under the pointer, in the same style as the Content pane and editor. Dragging the handle
  scrolls through history; clicking the track jumps there. It hides on the alternate screen (vim,
  less, htop), which has no history, and it never sends clicks to applications that use the mouse.
- **Speeding-up scroll while selecting**: dragging a selection near or past the top or bottom of the
  terminal scrolls slowly at the edge and faster the further the pointer goes (up to about 10×),
  also while the pointer is held still or outside the window.
- **Better wheel scrolling**: small trackpad movements add up instead of being dropped; a new
  Terminal scroll speed preference (50–300 %) scales the wheel; quick successive wheel notches in
  the same direction speed up (wheel acceleration, can be turned off in Preferences).
- **Pixel-smooth scrolling**: the view moves by pixels, not whole lines, for the wheel, trackpad,
  scroll bar and selection edge scrolling, so motion is fluid while reading and selecting. Keyboard
  paging (Shift+PageUp/PageDown) keeps jumping by whole pages; typing still returns to the live
  screen.
- **Screen readers**: the terminal area, the scroll bar (position as a value, scroll actions) and
  the new Preferences controls are exposed to screen readers.

No existing behaviour is removed. Application mouse reporting and its Shift bypass are unchanged.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `terminal-pane`: adds requirements for the scroll bar, pixel-smooth scrolling, wheel speed and
  acceleration (with two new Terminal preferences), and accelerating edge scrolling while
  selecting. Existing requirements (input routing, application mouse input, copy/paste/scrollback)
  stay as written; the new behaviour fits within them.

## Impact

- `crates/term` (`fm-term`): the screen snapshot also carries the history row just above the view,
  so a partly scrolled view can draw it.
- `crates/ui/src/terminal.rs`: scroll bar, sub-line scroll offset, wheel accumulation/acceleration,
  edge scrolling, painting and hit-testing with the offset. The editor's scroll handle and edge
  speed helpers may be shared (moved to `theme.rs`/`kit.rs`) instead of copied.
- `crates/engine` (`prefs.rs`, `prefs.set` validation, `term_cmds.rs` if a scroll helper is added):
  two new preferences, `terminal_scroll_speed_pct` and `terminal_wheel_acceleration`.
- `crates/ui/src/preferences.rs`: the two settings on the Terminal tab.
- No new dependencies; no new commands (scrolling stays view state, as it is today).
