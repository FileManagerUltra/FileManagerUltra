## Why

A text or data preview shows only part of a large file: it reads the first 1 MiB (16 MiB for
JSON, YAML, TOML and XML), keeps 20 000 lines and cuts every line at 4 000 characters with
"…". A 12 MiB JSON file that is one long line (an API payload with base64 data) shows a
single cut-off line, and copying it from the preview copied that cut-off text without a word.
The user wants to always be able to see, and copy, the whole file.

## What Changes

Follow the approach of vim and less: keep the file as raw text and do work only for what is on
screen. The editor already works this way (rope buffer, visible-only drawing, background
Find, files up to 1 GiB); the text preview becomes a read-only view on the same engine instead
of a pre-built, capped list of coloured spans.

- Text, source and structured previews load the whole file into a read-only rope buffer, up
  to 1 GiB (the editor's limit), in the background; the view shows the first screen as soon as
  it is read. A bigger file shows its first 1 GiB with a notice.
- Only visible rows are drawn and coloured. Colour comes from the same grammars as now (the
  editor's tree-sitter parse within its size preference, syntect per visible block otherwise);
  past those limits text is plain.
- No line is cut. With Wrap on, lines break by character count at the pane's width, only
  visible rows are laid out; a file with a line over 4 000 characters opens with Wrap on.
  With Wrap off, long lines scroll sideways, laid out as a window around the view.
- Find always covers the whole file: it searches the buffer in the background (cancellable,
  as in the editor); Next/Previous search onward from the current match, so matches past the
  1 000 000 listed are still reached; in a file over 1 GiB it scans the rest from disk, and
  going to a match there moves the 1 GiB window to it.
- Pretty re-indents up to 16 MiB into its own read-only buffer.
- Select All + Copy copies the file itself (re-indented when Pretty is shown), read in the
  background, up to 64 MiB; a bigger file is refused with a message, never copied in part.
- Later (not in this change): scrolling past the 1 GiB window by hand (paging, as less does);
  in this change the window moves through Find and Go to line.

## Capabilities

### Modified Capabilities

- `content-pane`: "Select and copy loaded preview text" (copy the file), "Hostile files are
  bounded" (the new caps).

### Added Requirements

- `content-pane`: "Text previews show the whole file".

## Impact

- `fm-content`: `Limits` (read cap, coloured-line cap, row cap), `highlight` (split instead
  of clip), `TextDoc` (continuation rows), `structured` (read whole up to the cap).
- `fm-engine`: `content_text_copy.rs` (new), `content_text_cmds.rs`, Find over continuation
  rows, auto-Wrap per file.
- `fm-ui`: `content.rs` text/structured views (virtualized wrap, gutter marks, notice).
- Memory: a 16 MiB file is held as spans while shown (measured in tasks).
