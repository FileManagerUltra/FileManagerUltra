## ADDED Requirements

### Requirement: Names no path can carry are listed, flagged and inert
The local backend SHALL list every directory entry. An entry whose name contains a control character, or is not valid UTF-8, SHALL be listed with `EntryMeta::unusable` set (control character / not UTF-8), its metadata read from the real file, and an escaped display label (`\n`, `\t`, `\r`, `\e`, `\u{…}` for other control and bidi characters, `\xNN` for bytes that are not UTF-8, `\\` for a backslash, at most 300 characters). Its uri SHALL only identify the row and SHALL NOT name the file.

#### Scenario: A line break in a name
- **WHEN** a folder holds `a<LF>b.txt`, `esc<ESC>[31m.txt` and a file whose name has the byte 0xFF
- **THEN** all three are listed, flagged, and shown as `a\nb.txt`, `esc\e[31m.txt` and `…\xFF…`
