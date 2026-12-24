## Context

Present formulas: preview `font_size × 1.45`, Markdown `size × 1.55` (code blocks `× 1.5`), diff
and hex `font line height + 2`, Console `font line height + 4`, editor and terminal
`font line height × percentage`. Size-based and height-based numbers are not comparable: the
bundled monospace font's own line height is 1.164 × its size.

## Goals / Non-Goals

**Goals:** one setting, one meaning of the percentage, the same look in every text view, and no
loss of the terminal's and editor's own choice.

**Non-Goals:** letter or paragraph spacing, dialogs, PDF, subtitles.

## Decisions

1. **The percentage is of the font's own line height**, as in the terminal and editor today, so a
   value means the same everywhere and existing values keep their meaning.
2. **One function** on `Tokens` turns a font's line height into a row height, in whole physical
   pixels so text stays sharp at fractional display scaling. Every view uses it; no view keeps a
   factor of its own. `Tokens` gets the spacing from the preferences as `term_line_spacing` does.
3. **Following is stored beside the own value**, not instead of it, so switching it off restores
   what the user had. Terminal: `terminal_line_spacing_same`, default off. Editor: absent in
   an older file means "on if the stored value is the old default of 145 %, else off". An editor
   that was never changed therefore goes from 145 % to the application's 130 % on update (user
   decision on the default, 2026-12-24); switching following off brings 145 % back.
   *Alternative:* a special value (0 = follow). Rejected: it loses the own value.
4. **Setting an own value stops following.** `prefs.set terminal_line_spacing_pct` and
   `prefs.editor_line_spacing {percent}` say what the user wants for that view.
5. **100 % is the least for the application.** The terminal's 75 % exists for box drawing and
   dense output, and needs its special painting order; reading views do not gain from it.
6. **The view keeps its place.** Views scroll in pixels, so a new row height would move the text.
   The line at the top of the view stays there when the spacing changes.
7. **Terminals resize once.** Dragging the Appearance slider goes through the same settling as the
   terminal's own slider: a preview while dragging, one resize of the shell after it.
8. **Rows of lists scale from Density.** `row_height` is the density's height × spacing / 130 %,
   at least the text's own height, set in one place (`Tokens::resolve_with`), so every list
   follows and nothing changes at the default. What stands in a row (indents, buttons, marks) is
   sized by `Tokens::row_unit`, which does not grow with it. The folder tree now takes its rows
   from `row_height` as well; they were a few pixels lower than those of the file list.

## Risks / Trade-offs

- [Diffs show fewer lines and the untouched editor gets tighter] → said in the changelog, with
  how to get the old look back.
- [Rows in a preview, its Find highlights, the overview strip and line numbers must agree on the
  height] → all use the one function; a test checks a match far down a long file at 100 % and 200 %.
- [Wrapped Markdown and diffs are laid out again on every step of the slider] → layouts are cached
  per height where a cache exists; a very large wrapped diff is already on the roadmap.
