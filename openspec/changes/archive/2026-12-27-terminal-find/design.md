## Context

Find in the preview and diffs shares `engine/src/find.rs`. A terminal differs: its text changes
all the time, can hold a million rows, and its rows are renumbered by a resize.

## Decisions

1. **Copy history once.** `fm_term::TextCopy` keeps chunks of 256 history rows, shared with each
   search by `Arc`; history rows never change. It copies for about 4 ms a frame, newest rows
   first. Only new rows and the screen are copied again. Measured in a dev build with 300 000
   rows: 1.5 s in all, 5.6 ms in the worst frame, 0.3 ms to pick up new output.
2. **Row numbers.** A match holds absolute rows and byte offsets in the row; the UI turns bytes
   into cells from the snapshot, so wide characters need no extra bookkeeping. `Numbering`
   changes on a resize, a reset and with the alternate screen; matches of another numbering are
   not drawn.
3. **Refresh.** `Source::continues` keeps the found matches until newer output is searched and
   does not scroll. `Collector::mark` says which match becomes current: the same one, or at first
   the newest in or above the view. At most every 300 ms, or 5 times the last search's duration.
4. **Room.** The bar and the strip take room beside the grid instead of covering it. Both are
   there while Find is open, so the shell is resized once on opening and once on closing.

## Limits

A wide character that does not fit in the last column starts a row that the screen model does
not mark as wrapped, so a match across that spot is not found (copying text splits there too).
