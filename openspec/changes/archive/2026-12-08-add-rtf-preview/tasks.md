## 1. Fixtures and groundwork

- [x] 1.1 Synthetic fixtures in `crates/preview/tests/fixtures/rtf/` (nothing copied from the private samples in `tests/test-rtf/`): a Word-style letter (headings, list, `\trhdr` table, link, cp1250 font), code pages (cp1250/1251/1253, Shift_JIS, `\uc` skips), pictures (bitmap WMF, vector-only WMF, `\object` result, `INCLUDEPICTURE`), the non-RTF `Readme.rtf`; PNG/JPEG/EMF/DIB and `\bin` cases built in the tests
- [x] 1.2 `Kind::Rtf` in `fm_preview::sniff` (`{\rtf` after an optional BOM); a `.rtf` name without the header keeps content detection; tests
- [x] 1.3 RTF filename filter group (`*.rtf`, below Markdown) with migration of stored settings (as the SVG group did); Preferences > Preview lists it; tests

## 2. Reader (`fm_preview::rtf`)

- [x] 2.1 Tokenizer: groups, control words with parameters, control symbols, `\'hh`, `\binN`, text; caps on word length, parameter range, nesting depth (64) and source size (64 MiB); fuzz test that random and truncated input never panics
- [x] 2.2 Destinations: skip font/colour/style/info/header/footer/footnote/annotation groups, hidden text and unknown `\*` destinations; read the font table (`\fcharset` per font) and style sheet (heading names, `\outlinelevel`)
- [x] 2.3 Code pages: `\fcharset` and `\ansicpg` to `encoding_rs` (incl. double-byte runs), Symbol mapping, `\uN` with `\ucN` skipping, U+FFFD for the undecodable; tests per code page
- [x] 2.4 Blocks: paragraphs and `\line`, bold/italic/strike runs, headings, lists from `\pntext`/`\listtext`, tables (`\trowd`/`\cell`/`\row`, `\trhdr` header), `HYPERLINK` fields as links, other fields as their result text; Markdown block/inline/cell caps and the truncated flag
- [x] 2.5 Pictures: record kind, goal size and file byte range of each `\pict` (max 200) referenced from `MdImage` as `embedded:{kind}:{hex|bin}:{offset}:{len}` with the goal size; `\object` shows only its `\result`
- [x] 2.6 Source text: RTF with picture data collapsed to `[picture: N KiB]` markers, capped like text

## 3. Engine

- [x] 3.1 Preview worker reads RTF through the backend with the RTF cap and builds the document off the UI thread (local, SMB, SFTP, archive members)
- [x] 3.2 `md_images`: `embedded:` resolves to a range read of the previewed file, bounded hex/`\bin` decode, then PNG/JPEG as is, WMF (`META_STRETCHDIB`/`META_DIBSTRETCHBLT`) and EMF (`EMR_STRETCHDIBITS`/`EMR_BITBLT`) bitmap extraction and DIB → BMP; reasons for placeholders (vector only, unknown, damaged, over limit); `catch_unwind`; tests including lying sizes
- [x] 3.3 Graceful-failure tests: hostile nesting, unclosed groups, broken hex, `\bin` past the end, 100 000 × 100 000 picture header

## 4. UI

- [x] 4.1 RTF previews render through the Markdown view; Source toggle; Find, selection, copy and zoom work; placeholder card for pictures that cannot be shown
- [x] 4.2 Snapshots in dark and light: the Word letter (table, list, link), `lic.rtf` (cp1250 heading), the picture fixture, a placeholder, the Source view

## 5. Security, docs and wrap-up

- [x] 5.1 Tests for the `security` requirement: `INCLUDEPICTURE`/`INCLUDETEXT`/`DDE` cause no file or network access, `\object` is not decoded, links only on click
- [x] 5.2 `docs/architecture.md` (preview kinds, embedded image source), user-facing CHANGELOG line
- [x] 5.3 Manual check (done on Linux; Windows not checked) on Linux and Windows with every file in `tests/test-rtf/` (text, code pages, pictures in the 37 MiB file, Source, opening in the default app)
