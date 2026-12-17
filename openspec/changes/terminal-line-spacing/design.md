## Context

`metrics()` in `crates/ui/src/terminal.rs` measures the cell size from the laid-out glyph "M" in the
terminal font (`cw`, `ch`). Every position uses `ch`: painting, cell hit-testing, links, the cursor
and the rows/cols handed to `terminal_resize`. `box_arms`/`paint_box` already draw the 11 light box
characters edge to edge; everything else is drawn from the font with `painter.text` at the cell's
top-left.

## Goals / Non-Goals

**Goals:** user-adjustable row height for terminals (default 130 %), text centred in the row, box
and block characters still joining, everything else (selection, links, mouse, resize) following
automatically.

**Non-Goals:** letter spacing / wider cells; line spacing in the editor or Content pane (separate
settings exist or can follow); drawing braille, Powerline or legacy-computing (U+1FB00) glyphs.

## Decisions

### D1. Preference and token

`terminal_line_spacing_pct: u64` with `#[serde(default = 130)]`, range 75–200, step 5;
`prefs.set` refuses values out of range, not a multiple of 5, fractional or wrong-typed; a
hand-edited value is clamped and rounded to the step when read. `Tokens` gets
`term_line_spacing: f32` (0.75–2.0) filled from prefs next to `term_font_size`, so the terminal never
reads prefs directly. Shown only on Preferences › Terminal as a labelled slider with a percentage.

Below 100 % (added after 0.5.0 at the user's request, for people who want rows tight) a row is
shorter than the glyph, so letters overhang it. The grid is painted in two passes: first every
row's backgrounds, selection, cursor and app-drawn box/block characters, then all text, so a later
row never covers the descenders of the row above. From 100 % up the picture is unchanged.

*Alternative:* a fixed 130 %. Rejected: low-vision users may want more, some want the old density.

### D2. Metrics and baseline

`ch = round_to_pixels(glyph_height × spacing)`, at least the glyph height; `cw` unchanged. Text is
painted at `y + (ch − glyph_height) / 2`, rounded to whole pixels so text stays crisp. Underlines
stay just under the glyphs (relative to the glyph box, not the row bottom). Backgrounds, selection,
cursor and link hover use the full `Rect(cell)` as today. Rows/cols follow from `ch`, so the pty
resize happens through the existing `terminal_resize` path; a spacing change is a normal resize
(reflow rules apply, selection may clear).

### D3. App-drawn box and block characters

Extend `box_arms`/`paint_box` into a table-driven cell painter:

- **Box drawing (U+2500–U+257F)**: per arm a weight — none, light, heavy, double — covering light,
  heavy, double and mixed lines, corners, tees and crosses; rounded corners (`╭╮╯╰`) as light arms
  with a small arc; dashed variants drawn as solid light/heavy lines (joining matters more than
  dashes). Heavy = 2 × light stroke; double = two light strokes with a gap of one stroke, meeting
  correctly at corners and junctions.
- **Block elements (U+2580–U+259F)**: upper/lower eighths, left/right eighths, full block, quadrant
  combinations as filled rectangles of the cell; light/medium/dark shades (`░▒▓`) as the foreground
  at 25/50/75 % over the background (no dither pattern).
- Stroke width scales with the font size (≈ cell width / 8, at least 1 px), pixel-aligned.

Characters not in the table keep using the font. A cell with a combining mark falls back to the
font.

*Alternative:* scale glyphs vertically to fill the row. Rejected: egui can't stretch glyphs, and
fonts differ in how far these glyphs reach.

### D4. Accessibility

The slider carries its name and value; nothing else changes for screen readers. Low-vision users get
more spacing; the default stays modest so density-preferring users are not surprised much, and
100 % restores the old look.

### D5. Windows

- **Pixel rounding:** Windows laptops commonly run at 125/150/175 % (`pixels_per_point` 1.25–1.75).
  Row height and text offset are rounded to *physical* pixels and the cell width is not rounded, as
  today; app-drawn strokes snap to physical pixels so double lines and blocks have no seams. Tests
  run at 1.0, 1.25 and 1.5.
- **ConPTY resizes:** every pty resize makes ConPTY repaint the whole screen (and briefly reflow
  PowerShell's prompt). While the slider is dragged the terminal paints with the new spacing but
  keeps the previous rows; the new size is sent once the value has been stable ~150 ms or the slider
  is released. (Splitter drags have the same issue today; not changed here.)
- **Fonts:** the terminal uses the app's own monospace font on every platform, so metrics match
  across systems; drawing box and block characters in the app also avoids gaps and missing glyphs
  from Windows fonts when a program's output falls back to them.
- **Prompts:** oh-my-posh/Starship prompts in PowerShell use Powerline and block characters; blocks
  join (D3), Powerline arrows come from the font (non-goal) and may show a small gap at > 100 %.

## Risks / Trade-offs

- [Default changes everybody's terminal (≈ 9 % fewer rows)] → modest default, 100 % in Preferences
  restores the old look; called out in the changelog.
- [App-drawn glyphs look different from the font's] → they match the cell exactly and use the
  foreground colour; snapshots in both themes; many terminals do the same.
- [Braille graphs (btop) show slightly larger gaps] → accepted; listed as a non-goal.
- [Blurry text from fractional offsets] → offsets and row height are rounded to physical pixels.

## Open Questions

- Should the editor and Content pane get the same setting later? Not in this change.
