## Context

The preview builds `TextDoc { lines: Vec<Vec<Span>> }` for the whole file on the worker:
highlighted up to 20 000 lines, every line clipped at 4 000 characters, read up to 1 MiB.
The unwrapped view draws visible rows only; the wrapped view lays out every line every frame.
The editor (`fm-editor` + `fm-ui/src/editor.rs`) already shows files up to 1 GiB: a `ropey`
buffer, tree-sitter parsed within a size preference and a time budget, colours requested for
visible lines only, char-count wrap with only visible rows laid out, windowed long lines,
background Find with cancel and a 1 000 000-match cap.

## Decisions

### D1. The preview holds raw text and a row index (the vim model)
`fm_content::TextDoc` keeps the decoded text once (`Arc<str>`), the byte offset of every row
(`Arc<[u32]>`), the sorted indices of continuation rows, and compact colour runs
(`(u16 offset, Class)`) for the first coloured lines only. Spans are made only for rows that
are drawn (`TextDoc::spans`). A line longer than 4 000 characters becomes several rows;
`line_of`/`row_of` map rows to file lines (Edit mode, Go to line, gutter numbers).

Chosen over factoring the editor's view for read-only use: the editor's drawing is tied to
its caret, folds and edit state, and the preview has its own chrome, Find and selection. The
preview keeps its views and gets the same principles: raw text, visible-only layout, colour
for what is shown, background Find.

### D2. Loading
Read on the file's backend lane in chunks; the first chunk shows at once, the rest appends
(`Buffer::append`) with a progress note. Cap 1 GiB (`MAX_EDIT_BYTES`); a bigger file shows its
first 1 GiB and a notice. Decoding (UTF-8, UTF-16, cp1252) as now.

### D3. Colour
Same grammars as today: tree-sitter through the editor's `Syntax` within the editor's
syntax-size preference; syntect for languages without a grammar, run on the visible block
plus a margin (cached per block), like vim's syntax sync. Past the limits: plain.

### D4. Wrap
Char-count wrap as in the editor. A buffer containing a line over 4 000 characters opens with
Wrap on (per file; the user's toggle sticks for that file).

### D5. Pretty
Re-indent up to 16 MiB on the worker into a second read-only buffer; switching Raw/Pretty
swaps buffers. Over 16 MiB Pretty is disabled with "larger than 16 MiB".

### D6. Find covers the whole file
Find runs `fm_editor::Finder` on the buffer in the background (as the editor's Find); the
Find bar and overview strip read its matches (up to the 1 000 000 cap). Next/Previous do not
depend on that list: past the cap they search onward from the current match in the buffer,
like vim's `n`, so every match is reachable.

For a file larger than the buffer (1 GiB), the buffer is a window `[offset, offset + 1 GiB)`
of the file. Find scans the part outside the window from disk on the backend lane
(streaming, bounded memory, cancellable), counting matches and recording the byte offset and
line number of each (up to the cap). Going to such a match reloads the window around it
(`offset` = start of a line ~half a window before the match); the gutter shows real line
numbers from the scan's line count. The view says which part of the file it shows.

### D6a. Overview strip
The strip's coordinate is the position in the whole file as the scroll bar measures it: the
wrapped visual row when Wrap is on (via the view's prefix sums of rows per line), the line
otherwise; for the part outside the window, the byte offset scaled over the file. Ticks come
from a per-bucket histogram (e.g. 4 096 buckets over the file) that the search fills for every
match, in the buffer and from the disk scan, independent of the 1 000 000-match list, so the
strip shows every match at bounded memory. The histogram is rebuilt when the strip's mapping
changes (wrap toggled, width changed: buffer part only, from the listed matches plus a
re-count when past the cap). Clicking outside the window moves it (as D6).

### D6b. Copy Select All + Copy copies the file
(`content_text_copy.rs`, 64 MiB), not the buffer, so a file cut at 1 GiB still copies
correctly or is refused.

### D7. What stays
Markdown, logs (Follow), tables, SVG, RTF keep their own views. Multi-file preview keeps small
per-file caps.

## Risks

- Factoring the editor view for read-only use touches a large file (`editor.rs`); keep the
  editing paths unchanged and covered by the existing editor tests.
- Memory: a 1 GiB file costs about its size in the rope; the cap matches the editor's.
- Snapshot churn: text/structured previews change look slightly (editor gutter/rows); review
  every changed snapshot.
