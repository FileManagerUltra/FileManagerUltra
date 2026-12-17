## 1. Copy the whole file

- [x] 1.1 `content.text.copy` copies the previewed file's text (raw, or re-indented when Pretty is shown) read on the file's lane, up to 64 MiB; bigger files are refused with a notice; rendered Markdown keeps copying the model
- [x] 1.2 Tests: 6 MB one-line JSON raw and Pretty copy whole; >64 MiB refused; existing copy tests unchanged

## 2. Raw-text model (stage 1)

- [x] 2.1 `TextDoc`: raw text + row offsets + continuation rows + compact colour runs for the first coloured lines; spans made per drawn row
- [x] 2.2 Long lines split into rows of at most 4 000 characters, never cut; gutter numbers the first row, "·" (accessible name "continued") on the others; Edit mode/Go to line map rows to lines
- [x] 2.3 All users moved (text, structured, Markdown source, SVG source, RTF source, Find, copy, multi-file); tests: model unit tests, long-line rows snapshot dark/light
- [x] 2.4 Caps stay at 1 MiB / 20 000 rows until the wrapped view is virtualized (stage 3; raised there)

## 3. Find over the whole file (stage 2)

- [x] 3.1 Find searches the raw text per line (matches across row splits found), off the UI thread; hits mapped to rows
- [x] 3.2 Next/Previous search onward from the current match past the match cap (every match reachable)
- [x] 3.3 Overview strip: per-bucket match histogram of every match (used when not all are listed); wrapped-row coordinate follows in 3b.1
- [x] 3.4 Tests: match across a row split; more matches than the cap all reachable; strip histogram

## 3b. Virtualized wrap and whole files (stage 3)

- [x] 3b.1 Wrapped text/structured views virtualized by character count (prefix sums per document and columns); toggling Wrap keeps the middle line
- [x] 3b.2 Auto-Wrap per file when a line exceeds 4 000 characters
- [x] 3b.3 Caps: read up to 1 GiB on the file's lane (new `text_view_bytes`/`text_rows` limits, the others unchanged), no second copy while loading; colour the first 20 000 lines within 1 MiB; Pretty up to 16 MiB; the existing notice past 1 GiB
- [x] 3b.3a First screen first: a text or data file over 1 MiB shows its first 1 MiB (raw, marked loading, Pretty refused until done) while the rest is read; the pane counts as busy meanwhile; once the start is shown the whole is delivered even past the preview time budget; rows carry their cell widths so a wrapped view of the whole never scans the text on the UI thread
- [x] 3b.4 Tests: only the rows in sight laid out (50 000 lines wrapped); auto-wrap; 12 MB one-line file kept whole

## 3c. Past 1 GiB (stage 4)

- [ ] 3c.1 The held text is a 1 GiB window; Find scans the rest from disk on the lane (streaming, cancellable, offsets and line numbers); going to such a match (and Go to line) moves the window; strip ticks for the whole file
- [ ] 3c.2 Tests with a shrunk window on MemFs

## 4. Wrap-up

- [ ] 4.1 CHANGELOG, devlog, `docs/architecture.md` (preview text model)
- [ ] 4.2 Gate: fm-content, fm-engine, fm-ui tests; clippy content/engine/ui/app; fmt, layers, brand-check
- [ ] 4.3 Manual check (user): put_small.json and a multi-hundred-MB log/JSON open fast, show whole, Find works, copy is whole
