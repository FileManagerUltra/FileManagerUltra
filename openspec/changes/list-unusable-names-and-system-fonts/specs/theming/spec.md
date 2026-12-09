## ADDED Requirements

### Requirement: System fallback fonts
At startup the app SHALL read, off the UI thread, at most one installed font per group (broad coverage, CJK, symbols) from well-known locations of the operating system (at most 64 MiB each, TrueType/OpenType/collection files only) and add them after every font family's own faces, so text in those scripts renders instead of boxes. No font SHALL be bundled for this; colour-only emoji fonts SHALL be skipped; a machine without such fonts SHALL keep working with boxes for missing glyphs. UI tests SHALL NOT load system fonts.

#### Scenario: A CJK title
- **WHEN** Noto Sans CJK is installed and a PDF titled `日本語` is listed with the Title column
- **THEN** the title renders in CJK glyphs

#### Scenario: No fallback fonts installed
- **WHEN** none of the candidate files exist
- **THEN** the app starts normally and missing glyphs show as boxes
