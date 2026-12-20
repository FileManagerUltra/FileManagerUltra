## Why

The visual test of the listing (2026-12-09, `tests/exif-hostile`) found two old problems:

- A local file whose name contains a control character (a line break, an escape) never appeared in the listing: `VfsUri` refuses such names, so the backend dropped the entry. A planted file could hide from the file manager. A name that is not valid UTF-8 was listed under a lossy name whose path pointed at no file (or at a different file), so every action on it failed or acted on the wrong path.
- The bundled fonts have no CJK, symbol or many other glyphs, so such names and values showed as boxes.

## What Changes

- The local backend lists every entry. A name no path can carry is flagged (`EntryMeta::unusable`) and shown escaped (`\n`, `\e`, `\u{…}`, `\xNN`, `\\`). Its row has no context menu, cannot be dragged or dropped onto, is never previewed and never becomes a command target; opening it explains why in the message log, and its tooltip says to rename it from a terminal. Nothing else changes: `VfsUri` still refuses control characters.
- At startup a background thread reads at most one installed font per group (broad coverage, CJK, symbols) from well-known OS locations; they are added after every family's own faces. Nothing is bundled; colour-only emoji fonts are skipped (they would draw nothing). UI tests never load them, so snapshots do not depend on the machine.
- Right-to-left text with digits is left to egui (no bidi support yet): the user chose not to work around it.

## Capabilities

### Modified Capabilities
- `local-backend`: unusable names are listed and flagged, never dropped.
- `security`: nothing hides from the listing, and no action runs on a path that is not the listed file.
- `theming`: system fallback fonts.

## Impact

- `fm-vfs`: `EntryMeta::unusable` (serde-defaulted), `Unusable`, `escaped_name`.
- `fm-fs-local`: `read_dir` lists unusable names.
- `fm-engine`: `file_cmds::selection_uris` (used by every selection-based command and drag), property reads and the Content preview skip unusable rows; new `system_fonts` loader.
- `fm-ui`: row handling for unusable entries; `markdown_fonts::set_system_fallbacks`.
- `fm-app`: starts the font loader and hands the fonts to egui.
- No new dependencies.
