## Context

The terminal's history lives in the vendored `vt100` crate (see `vendor/FM-VENDORED.md`). The
emulator exposes a whole-line scroll offset (`Emulator::scroll`, `set_scrollback`), and each frame
the UI takes a `Snapshot` of the visible rows with `scrollback_offset` and `scrollback_len`.
`set_scrollback` is cheap (it touches only the visible rows), even with 1 000 000 rows of history.

Current behaviour in `crates/ui/src/terminal.rs`:

- Wheel: `(smooth_scroll_delta.y / line_height).round()` each frame; the remainder is lost, so slow
  trackpad movement never scrolls and flicks lose distance. The Content pane's Scroll speed
  preference is not applied.
- Selection edge scroll: within one line of the top/bottom, 1 line per 50 ms, whatever the distance.
- Position: a "scrollback -N (type to return)" label top right; no scroll bar.

The editor (`crates/ui/src/editor.rs`) already has a hand-drawn scroll bar (`scroll_thumb`,
click-to-jump, drag with grab offset), an accelerating edge scroll (`edge_scroll_px`, 240 pt/s at
the edge up to 10× past it) and pixel scrolling. The Content pane uses egui's floating bars styled
by `theme::scroll_style`. The terminal can't use `egui::ScrollArea`: its content is a fixed grid
fed by the emulator, not a laid-out widget.

## Goals / Non-Goals

**Goals:**

- Scroll bar with the look and feel of the Content pane/editor bars.
- Smooth, pixel-precise scrolling for wheel, trackpad, scroll bar and selection edge scrolling.
- Edge scrolling that speeds up with distance, as in the editor and preview.
- Wheel speed preference and optional acceleration for discrete wheel notches.
- No change to the emulator's grid, reflow, copy or application mouse reporting.

**Non-Goals:**

- Horizontal scrolling (the grid always fits the pane width).
- Scrolling the alternate screen (it has no history; applications scroll themselves).
- Kinetic/momentum scrolling beyond what the OS already delivers for trackpads.
- A command for scrolling: scrolling is view state, as the wheel and Shift+PageUp already are.

## Decisions

### D1. Scroll position = whole-line offset in the emulator + fraction in the UI

The emulator keeps its integer `scrollback_offset` (vt100 can only show whole rows). The UI keeps a
per-pane fraction `frac ∈ [0, 1)` of a line in egui temp memory (ephemeral like the existing
`MouseState`, not persisted, not in `fm-layout`). The displayed position, in lines above the live
screen, is `offset + frac`. One helper, `scroll_by_px(s, pane, px, line_h)`, adds pixels, carries
whole lines into `terminal_scroll`, and clamps: `frac = 0` at the live screen (offset 0, scrolling
down) and at the top of history (offset = scrollback_len). Every scroll source (wheel, trackpad,
bar, edge scroll) goes through it; keyboard paging, typing, `term.clear_scrollback` and resizes
reset `frac` to 0.

*Alternative:* sub-line offsets inside `fm-term`. Rejected: the emulator would carry purely visual
state, and `text_between`/reflow would have to ignore it.

### D2. Snapshot carries one lead row

To draw a partly scrolled view the row just above the visible screen must be painted, shifted.
`Snapshot` gains `lead: Vec<Cell>` (the history row at buffer index
`scrollback_len - scrollback_offset - 1`; empty when there is none, e.g. at the top of history or
on the alternate screen) and `lead_wrapped: bool`. Painting translates the grid down by
`frac * line_h`, paints the lead row at `top - line_h + frac * line_h`, and clips to the pane;
the bottom row may be partly hidden. Cost: one extra row per snapshot.

Reading the lead row needs `set_scrollback(offset + 1)` and back, as `text_between` already does; it
happens inside `Emulator::snapshot`, so snapshot takes `&mut self` or the lead row is read through
the grid directly (`visible_rows` of the vendored grid with one more row). Prefer a small vendored
accessor `Screen::scrollback_row(i)` over toggling the offset; record it in `FM-VENDORED.md`.

*Alternative:* render `rows + 1` rows always. Rejected: changes `Snapshot::rows` semantics that
mouse reporting, links and selection rely on.

### D3. Hit-testing honours the fraction

`cell_at` subtracts the shift, so a point over the lead row maps to buffer row `top - 1`
(`Snapshot::buffer_cell` gains a signed row or a `lead` case). Selections, links and double/triple
click work on the lead row too. Application mouse reports always use the unshifted grid: when an
application has mouse reporting on and the user scrolls with Shift, reports are not sent anyway, and
typing resets the fraction.

### D4. Wheel: accumulate, scale, accelerate, animate

- Read raw `Event::MouseWheel { unit, delta, .. }` instead of `smooth_scroll_delta`:
  - `Point` (trackpads): pixels × speed preference, applied directly (already smooth from the OS).
  - `Line`/`Page` (mouse wheels): one notch = 3 lines × speed preference × acceleration, added to
    a per-pane *pending* distance that is eased out over ~100 ms (exponential approach, repainting
    while pending ≠ 0). Page = one screen.
- Acceleration (preference, default on): a notch in the same direction within 120 ms of the last one
  raises a factor by 0.5, up to 4×; a pause or a direction change resets it to 1×. Trackpad input is
  never accelerated (the OS already does).
- The application-mouse path (`MouseState::wheel`) is unchanged.

### D5. Scroll bar

- Track: the right `SCROLL_BAR_WIDE` points of the pane, floating over the padding and the last
  column (like the Content pane's floating bars), so the column count never changes.
- Drawn with the editor's handle style; move `scroll_thumb` (and the thumb geometry helper
  `thumb_top`) to a shared place (`crate::kit` or `theme`) so editor and terminal share one look.
- Shown only when `scrollback_len > 0` and not on the alternate screen. Thumb height =
  `rows / (rows + scrollback_len)` of the track, at least 24 pt; position from `offset + frac`.
- Interaction registered after the grid's `click_and_drag`, so it wins under the pointer: dragging
  keeps the grab offset; clicking the track centres the thumb on the pointer (as in the editor).
  Bar drags go through `scroll_by_px`-equivalent absolute positioning (`set position in lines`) and
  never start a selection or reach `term.mouse`.
- The "scrollback -N (type to return)" label stays, moved left of the bar.

### D6. Accelerating edge scroll while selecting

Reuse the editor's formula (`EDGE_ZONE` 24 pt inside the edge, 240 pt/s growing to 2400 pt/s
past it, `dt` clamped to 0.1 s), extracted to a shared helper so editor, preview and terminal stay
in step. Feed it to `scroll_by_px` every frame while a selection drag is held near/past the edge,
with `request_repaint()` instead of the 50 ms timer, and update the selection head after scrolling
(as today). `drag_pos` already keeps the last pointer position when the pointer leaves the window.

### D7. Preferences

`terminal_scroll_speed_pct: u64` (50–300, default 100) and `terminal_wheel_acceleration: bool`
(default true) in `Prefs`, with `#[serde(default)]`, validated by `prefs.set` (out of range,
fraction, wrong type → `Err`, value unchanged), clamped when read. Shown only on Preferences › Terminal: no control in the pane header, context
menu or shortcuts (set once, not changed while working).
Separate from the Content pane's Scroll speed because terminals are often read at a different pace,
and the Terminal tab is where users look for terminal settings.

### D8. Accessibility (screen readers)

egui builds an AccessKit tree; the terminal grid is painted, so it adds nodes explicitly:

- Terminal area: `Role::Terminal` with a label ("Terminal", plus the folder when known).
- Scroll bar: its own `Id`, `Role::ScrollBar`, vertical orientation, numeric value / min / max
  (`ctx.accesskit_node_builder`), `controls` pointing at the terminal node. Value in whole lines from
  the oldest retained row, so it reads sensibly; fractions are not announced.
- Actions: handle `Action::ScrollUp`, `Action::ScrollDown` (one screen, like Shift+PageUp/Down) and
  `Action::SetValue` (clamped) through `consume_accesskit_action_requests`, all via `scroll_by_px`.
- The bar is pointer-only for focus (no Tab stop); keyboard users have Shift+PageUp/PageDown.
- Preferences controls use the regular egui slider and checkbox with visible labels, which carry
  their names into the tree.

Tested with `egui_kittest` queries (role, label, value, min/max; action requests move the view), and
by hand with Orca (see `docs/development.md` manual checks).

Not in scope: exposing the terminal's text itself (rows, cursor, new output) to screen readers.
Today the terminal publishes no text to the accessibility tree at all; that needs its own change
(text runs per row, live-region announcements for new output, bounded for large outputs).

### D9. Windows

- **Wheel classification:** winit on Windows reports *every* wheel source, including precision
  touchpads, as `LineDelta` (`WM_MOUSEWHEEL` / 120); touchpads and high-resolution wheels send
  fractions. Classify per event, not per unit: a `Line` delta that is a whole number of steps is a
  notch (eased, accelerated); a fractional `Line` delta is smooth input (converted to pixels with the
  3-lines-per-step factor, applied directly, never accelerated). The same rule covers Linux
  high-resolution wheels. `Point` deltas (macOS/Wayland touchpads, momentum) stay smooth input.
- **System wheel setting:** Windows' "lines per notch" setting is not read (it would need Win32 FFI
  in workspace code); the Terminal scroll speed preference covers it. Note this in the Preferences
  help text.
- **Pointer outside the window:** winit captures the mouse while a button is held on Windows, so
  positions outside the window still arrive; `drag_pos` keeps its last-position fallback for other
  platforms.
- **Rendering:** Windows uses wgpu (D3D flip model) and the vendored `egui-winit` move patch; the
  continuous repaint while easing or edge scrolling only runs while needed, which keeps window drags
  unaffected. Row offsets, the lead row and the handle are rounded to physical pixels
  (`pixels_per_point` of 1.25/1.5/1.75 is common on Windows laptops) to avoid seams and blur.

## Risks / Trade-offs

- [Output arriving while scrolled back with full history shifts buffer rows] → unchanged from today:
  the emulator keeps the offset; the bar follows. The spec already allows clearing a selection whose
  history was evicted.
- [Continuous repaint while easing or edge scrolling costs CPU] → repaint only while pending
  distance ≠ 0 or a selection drag is at the edge; stop at the history limits.
- [The wide (hovered) bar covers part of the last column] → same trade-off as the Content pane;
  the slim bar at rest fits mostly in the 4 pt padding. Selecting the last column still works from
  the left of the bar.
- [Lead row read from the vendored grid] → a small accessor in the vendored crate, documented in
  `FM-VENDORED.md` and covered by `fm-term` tests; re-check on vt100 bumps.
- [Acceleration can overshoot for users with motor difficulties] → off switch in Preferences; cap 4×.

## Open Questions

- Should the "scrollback -N" label go away now that the bar shows the position (keep it only as the
  handle's tooltip)? Proposed: keep it; revisit after trying.
- Should Shift+PageUp/PageDown also animate? Proposed: no, paging stays instant.
