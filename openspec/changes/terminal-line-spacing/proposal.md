## Why

Terminal rows sit exactly one font line apart, which reads as cramped, especially for longer
output and for users with low vision. A little extra line spacing makes output easier to scan, and
how much is a personal choice.

## What Changes

- A **Line spacing** setting for terminals: 100–200 % of the font's line height in 5 % steps,
  default **130 %** (so every user sees slightly roomier terminals after the update). It is only on
  Preferences › Terminal, not in the pane header, context menu or a shortcut. It applies to all
  terminals at once, live, on top of each terminal's own zoom.
- Text is centred vertically in the taller rows; cell backgrounds, selection and cursor fill the
  whole row so they still join without gaps.
- **Box and block characters keep joining** across the extra space: besides the light box lines
  already drawn edge to edge, heavy and double box lines, their mixed corners and junctions, rounded
  corners and the block elements (U+2580–U+259F: full/half/eighth blocks, shades, quadrants) are
  drawn by the app to fill their cell exactly.
- The terminal reports fewer rows to the shell when the spacing grows (normal pty resize).

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `terminal-pane`: `Rendering` gains line spacing and app-drawn box/block characters; a new
  requirement covers the Line spacing preference, its range, validation and accessibility.

## Impact

- `crates/engine/src/prefs.rs` (+ `prefs.set` validation): `terminal_line_spacing_pct`.
- `crates/ui/src/theme.rs` (token for the spacing, read from prefs like `term_font_size`),
  `crates/ui/src/terminal.rs` (`metrics`, painting, box/block drawing), `crates/ui/src/preferences.rs`.
- Terminal snapshots change (taller rows); the default changes the look for everyone.
- Works with the planned `terminal-scrolling` (its line height is the spaced row height) and
  `terminal-screen-reader` (text-run bounds use the same row height). No new dependencies.
