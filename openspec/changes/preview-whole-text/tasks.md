## 1. Copy the whole file

- [x] 1.1 `content.text.copy` copies the previewed file's text (raw, or re-indented when Pretty is shown) read on the file's lane, up to 64 MiB; bigger files are refused with a notice; rendered Markdown keeps copying the model
- [x] 1.2 Tests: 6 MB one-line JSON raw and Pretty copy whole; >64 MiB refused; existing copy tests unchanged

## 2. Read-only buffer in the content slot (engine)

- [ ] 2.1 Text/source/structured previews load into an `fm_editor::Buffer` on the backend lane in chunks (first screen at once), cap 1 GiB, notice past it; decoding as today
- [ ] 2.2 Pretty: re-indent up to 16 MiB into a second buffer; Raw/Pretty swaps
- [ ] 2.3 Colour: tree-sitter within the editor's syntax-size preference; syntect per visible block (cached); plain past limits
- [ ] 2.4 Find over the buffer in the background (editor `Finder`, cancel, match cap); preview Find commands and overview strip use it
- [ ] 2.4a Next/Previous search onward from the current match past the match cap (every match reachable)
- [ ] 2.4c Overview strip: whole-file coordinate (wrapped visual row / line / byte offset outside the window), per-bucket match histogram filled by every search (past the cap and from the disk scan); click outside the window moves it
- [ ] 2.4b Files over 1 GiB: the buffer is a window; Find scans the rest from disk on the lane (streaming, cancellable, offsets + line numbers); going to such a match (and Go to line) moves the window; tests with a MemFs file larger than a shrunk window
- [ ] 2.5 Auto-Wrap per file when a line exceeds 4 000 characters
- [ ] 2.6 Tests: 12 MiB one-line JSON loads whole; >1 GiB notice (sparse/MemFs); Find inside a 6 MB line; Pretty swap; auto-wrap; fuzz of changed commands

## 3. UI

- [ ] 3.1 Factor `editor.rs` view drawing so a read-only preview uses it (no caret, preview selection/copy, preview toolbar)
- [ ] 3.2 Text and structured previews draw through it; Find highlights and overview strip; zoom, code schemes
- [ ] 3.3 Accessibility unchanged or better (text rows readable, gutter not read as text)
- [ ] 3.4 Snapshots dark/light: long-line JSON wrapped and unwrapped with Find ticks spread over the strip; review all changed preview snapshots; frame-time test for a 100 MB file scrolled with Wrap on

## 4. Wrap-up

- [ ] 4.1 CHANGELOG, devlog, `docs/architecture.md` (preview text model)
- [ ] 4.2 Gate: fm-content, fm-engine, fm-ui tests; clippy content/engine/ui/app; fmt, layers, brand-check
- [ ] 4.3 Manual check (user): put_small.json and a multi-hundred-MB log/JSON open fast, show whole, Find works, copy is whole
