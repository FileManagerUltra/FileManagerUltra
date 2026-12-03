## ADDED Requirements

### Requirement: Pasted paths are cleaned up
Before a typed or pasted location is resolved, the location bar SHALL use only the first non-empty line, trim surrounding whitespace, remove one pair of matching surrounding single or double quotes and strip a leading `file://`. Text that is empty afterwards, or beyond the length cap, SHALL be an error and change nothing.

#### Scenario: Copy as path
- **WHEN** the user pastes `"/home/me/My Docs/notes.txt"` (with the quotes and a trailing newline) and presses Enter
- **THEN** the text resolves to `/home/me/My Docs/notes.txt`

### Requirement: A path to a file reveals the file
Committing a location that names a file SHALL open the file's containing folder in the pane and select and scroll to that file; the file SHALL NOT be opened or launched. The decision SHALL NOT block the UI thread: the pane first follows the typed location and, when reading it fails with "not a directory", moves to the parent folder with the file selected. A location that does not exist SHALL keep reporting its error, and a folder SHALL open as before.

#### Scenario: Paste a file path
- **WHEN** the user pastes `/home/me/Docs/report.pdf` into the location bar and presses Enter
- **THEN** the pane shows `/home/me/Docs` with `report.pdf` selected and scrolled into view, and history gains the folder (one entry)

#### Scenario: Path that does not exist
- **WHEN** the user pastes `/home/me/Docs/missing.pdf`
- **THEN** the usual "not found" error is shown and the pane does not move to the parent

#### Scenario: Folder unchanged
- **WHEN** the user pastes `/home/me/Docs`
- **THEN** the pane opens that folder with no selection change

#### Scenario: File inside an archive
- **WHEN** the user pastes `/home/me/site.zip/www/index.html`
- **THEN** the pane shows the archive's `www` folder with `index.html` selected
