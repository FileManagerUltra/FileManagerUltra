## Context

The diff view (`crates/ui/src/diff.rs`) draws a `DiffModel`'s rows on a fixed grid: one row is
`row_h` pixels tall, so the visible range is `viewport / row_h`, the scroll offset for a change
is `index * row_h`, and pointer hit testing (`locate`), selection (`Caret { line, col }`), Find
outlines and the current-change block all turn a row index into a y coordinate with the same
multiplication. Long lines scroll sideways through one shared `HorizontalExtent`. Text is
monospace (`FontId::monospace(tokens.font_size)`). Each side is capped at 2 MiB, so a model can
hold well over 50 000 rows.

The Content pane already has per-pane wrap state: `ContentSlot::wrap: Option<bool>` toggled by
`content.toggle_wrap`, falling back to `Prefs::content_wrap`. `content.rs` disables the Wrap
button whenever `diff_active`.

## Goals / Non-Goals

**Goals:**
- Wrap both layouts with the existing per-pane toggle, keeping virtualization and every
  interaction (navigation, Find, selection, copy, word highlights) correct.
- Same frame cost as today for the visible rows; no per-frame work proportional to the file.

**Non-Goals:**
- Wrapping in the image comparison or in the patch export.
- Screen-reader access to diff text itself (the diff body has no AccessKit tree today; that
  belongs with the content-pane screen-reader work, not here). The Wrap toggle is covered.
- A separate diff-only wrap preference.

## Decisions

1. **Reuse `content.toggle_wrap`, not a new `content.diff.wrap`.** The button sits in the
   common bar at a fixed spot; one state per pane means switching between the file preview and
   its diff keeps the reader's choice. Alternative (diff-only flag in `DiffState`) was rejected:
   two toggles for one button would disagree.

2. **Wrap by columns, computed by us, not by egui's galley wrapping.** For each line we compute
   break offsets from per-character display widths (ASCII and tabs at the font's fixed advance,
   other characters measured once through `Fonts::glyph_width` and cached per character), with
   the break-point rule from the spec. Painting then lays out each visual line as its own
   no-wrap galley slice. Because the same offsets drive painting, hit testing and selection, a
   caret column maps to exactly one visual line. Alternative (galley `wrap.max_width` and read
   back `rows`) needs every row laid out to know its height, which breaks virtualization.

3. **`WrapLayout`: a per-row visual-line count plus prefix sums**, in a new
   `crates/ui/src/diff_wrap.rs`. `starts[i]` is the first visual line of row `i`; side-by-side
   rows take `max(left, right)`. Lookups are `y → row` by binary search and `row → y` by
   index. With wrapping off the layout is the identity (`count = 1`), so the existing code
   paths become the `count = 1` case of one implementation rather than two branches.
   Break offsets are recomputed each frame for the rows in view only, and only their visible
   visual lines are laid out and painted; counts are kept for all rows.

4. **Cache key and recompute.** Stored in egui temp data keyed by pane, layout and
   `(diff, column width in px, font size, unified)`. The full count pass runs only when the
   key changes, so during a live resize it runs once per distinct width. The pass is linear
   with ASCII advances from a lookup table, so a 2 MiB side stays in the low milliseconds in
   release builds; a debounce was left out until profiling shows a need.

5. **Anchor on the top row.** Every frame the view records the shown line at the top edge and
   the fraction scrolled into it; when the wrap width changes (wrap toggled or resized) the
   offset is set from the new prefix sums. On that first frame egui still holds the old content
   height, and an offset past it springs back (rubber banding) and keeps a velocity, so the
   first frame clamps to both heights and the exact offset is set on the next frame.

6. **Positions stay logical.** `Caret`, `Sel`, Find matches and change blocks keep row index
   and character column; only conversion to and from pixels goes through `WrapLayout`. Copy
   therefore needs no change and cannot pick up inserted breaks.

7. **Gutter.** Continuation lines draw no number and a small wrap mark painted in
   `tokens.text_muted` (a theme token; no new colour). Row backgrounds and change markers cover
   the whole wrapped height.

## Risks / Trade-offs

- [Measured widths drift from egui's shaping for combining marks or ligatures] → widths come
  from the same font and glyph cache that paints the slice, combining marks count as zero
  width, and a unit test compares our break offsets with laid-out galley widths for mixed
  scripts.
- [Count pass on every width change during resize] → debounce to a stable width, ASCII fast
  path, reuse of the previous layout meanwhile; tested on a generated 2 MiB pair for a time
  budget.
- [More code paths for selection/hit testing] → the `count = 1` identity layout means the
  unwrapped view runs the same code, so existing diff tests and snapshots guard it.
- [Find centring of a match in a long wrapped line] → centre on the visual line holding the
  match, not the row's first line.

## Open Questions

- Should the wrap mark also appear at the right edge of the broken line (like some editors)?
  Proposed: gutter only, to keep the text area clean.
