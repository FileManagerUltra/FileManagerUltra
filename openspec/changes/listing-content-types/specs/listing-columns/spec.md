## ADDED Requirements

### Requirement: The Type column names the content type
The Type column SHALL show `Dir` for a folder, `Link` for a symbolic link and `Other` for any other non-file entry. For a file it SHALL show the singular name of the first file type in Preferences › Content, in its priority order, with a pattern matching the filename: Log, Image, Video, Audio, PDF, Markdown, RTF, SVG, JSON, YAML, TOML, XML, HTML, CSV or Text. A file that matches none SHALL show its extension in capitals when that is 1 to 10 ASCII letters or digits with at least one letter, and `File` otherwise; a leading dot SHALL NOT start an extension. A later part of a split archive SHALL keep showing which part it is where it does so today.

The type SHALL be decided from the filename alone, without reading the file, and SHALL be the same on every location. Column fitting and the text exposed to assistive technology SHALL use the text shown. Changing the patterns or their order SHALL update every open listing without re-reading a folder.

#### Scenario: Known and unknown files
- **WHEN** a folder holds `photo.jpg`, `server.log.1`, `main.rs`, `Makefile`, `.bashrc` and a folder `src`
- **THEN** their types read `Image`, `Log`, `RS`, `File`, `File` and `Dir`

#### Scenario: Own pattern
- **WHEN** the user adds `*.heic` to Images in Preferences › Content while a folder with `a.heic` is shown
- **THEN** its type changes from `HEIC` to `Image` without the folder being read again

#### Scenario: Priority order decides
- **WHEN** a filename matches patterns of two types
- **THEN** the type listed first in Preferences › Content is shown

#### Scenario: Remote folder
- **WHEN** an SFTP or SMB folder is shown
- **THEN** the types read as they would for the same names locally, and no file is opened

#### Scenario: Hostile extension
- **WHEN** a filename ends in a dot followed by hundreds of characters, spaces or control characters
- **THEN** its type reads `File`

### Requirement: Sorting by Type groups content types
Sorting by Type SHALL order entries by entry kind (folders, files, links, other), then by the content type or extension shown for files, ignoring case, then by name. Folders first and the sort direction SHALL apply as for other columns. The order SHALL be computed in memory without a job, matching each name at most once per sort, and SHALL be updated when the patterns or their order change. A Content pane showing several selected files SHALL use the same order as the pane they come from.

#### Scenario: Images together
- **WHEN** a folder with `b.png`, `a.txt`, `c.jpg` and `d.rs` is sorted by Type ascending
- **THEN** the order is `b.png`, `c.jpg`, `d.rs`, `a.txt` (Image, Image, RS, Text)

#### Scenario: Patterns change while sorted by Type
- **WHEN** a pane is sorted by Type and the user moves a pattern to another type
- **THEN** the affected files move to their new group and the selection stays on the same files
