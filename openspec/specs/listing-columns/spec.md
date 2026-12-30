# listing-columns Specification

## Purpose
TBD - created by archiving change add-listing-view-modes. Update Purpose after archive.
## Requirements
### Requirement: Details shows a chosen set of columns
In Details view the listing SHALL show Name first, followed by the pane's chosen columns. A new pane's (and a pre-existing state file's) set SHALL be Size, Modified, Type, Permissions, Owner, Group; on Windows, where files have attributes rather than Unix permissions, Attributes SHALL take Permissions' place, and a saved set equal to the Unix default SHALL load as the Windows one (any other saved set is kept as chosen). The set and each column's preferred width SHALL be saved per pane in the workspace state. Name SHALL always be shown and SHALL NOT be removable. A set SHALL hold at most 24 columns, without duplicates; unknown column ids in a state file SHALL be dropped on load, keeping the rest.

#### Scenario: Default Details columns
- **WHEN** a pane switches to Details for the first time
- **THEN** it shows Name, Size, Modified, Type, Permissions, Owner and Group (Attributes instead of Permissions on Windows)

#### Scenario: A state file names an unknown column
- **WHEN** a restored pane's Details set contains an id this version does not know
- **THEN** that id is dropped, the other columns are shown, and no error is raised

### Requirement: Columns are chosen from a header menu
Right-clicking the Details header SHALL open a column chooser listing every column in the catalogue, grouped (General, Times, Ownership & attributes, Image, Photo (EXIF), Audio, Document), each with a check mark when shown. Toggling one SHALL dispatch `view.details.columns {pane?, columns: [{id, width}]}` with the new set; a newly added column SHALL appear in catalogue order relative to the other shown columns and start content-fitted. The chooser SHALL also offer "Reset to default columns". Malformed params (unknown id, duplicate, a `name` entry (Name is always first and implicit), over 24 entries, a width that is neither 0 nor within 40..=600) SHALL return `Err` and change nothing.

#### Scenario: Add Date taken
- **WHEN** the user right-clicks the Details header and checks Photo (EXIF) › Date taken
- **THEN** a Date taken column appears and the choice survives saving and reopening the workspace

#### Scenario: Reset
- **WHEN** the user chooses Reset to default columns
- **THEN** the set returns to the platform default (Size, Modified, Type, Permissions or on Windows Attributes, Owner, Group), all content-fitted

#### Scenario: Bad column params
- **WHEN** `view.details.columns` is dispatched with an unknown id or 25 columns
- **THEN** it returns `Err` and the pane's columns are unchanged

### Requirement: The column catalogue
The catalogue SHALL contain at least these columns:
- General: Name, Extension, Size, Type, Link target, Items (folders: number of entries)
- Times: Modified, Created, Accessed, Date taken (EXIF, falls back to empty)
- Ownership & attributes: Permissions (`rwxr-xr-x`), Permissions (octal), Owner, Group, Attributes (Windows/SMB flags shown as `RHSA`)
- Image: Dimensions (`W × H`), Width, Height, Bit depth
- Photo (EXIF): Camera make, Camera model, Lens, Exposure time, F-number, ISO, Focal length, Focal length (35 mm), Flash, Orientation, Exposure program, White balance, Metering mode, GPS latitude, GPS longitude, GPS altitude, Software, Artist, Copyright, Image description
- Audio: Title, Artist, Album, Album artist, Track, Disc, Year, Genre, Duration, Bitrate, Sample rate, Channels
- Document (PDF): Pages, Title, Author, Subject, Producer

Values SHALL be formatted with the app's size, date and time settings; numbers SHALL use units (`1/250 s`, `f/2.8`, `35 mm`, `3:42`, `320 kbit/s`, `44.1 kHz`). Coded EXIF fields SHALL read as plain words: Orientation (`Normal`, `Rotated 90° right`, `Mirrored`, …), Flash (`Off`, `Fired`, `Fired, auto`, `No flash`, with `red-eye reduction`), Exposure program (`Manual`, `Program`, `Aperture priority`, …), White balance (`Auto`, `Manual`) and Metering mode (`Average`, `Center-weighted`, `Spot`, `Multi-spot`, `Matrix`, `Partial`, `Other`); an undefined or reserved code SHALL leave the cell empty. Implausible values SHALL leave the cell empty instead of being shown: a date that is not a real calendar date and clock time, a year outside 1000–9999, an exposure outside 1 µs–100 000 s, an f-number below 0.5, ISO 0, a latitude beyond 90° or a longitude beyond 180°.

Bit depth SHALL be the bits per pixel the file stores (a palette PNG, GIF or BMP reports its palette depth, not the expanded colour). Dimensions SHALL be read from the image header for JPEG, PNG, GIF, WebP, BMP, ICO and TIFF, from the largest `ispe` box for HEIC/HEIF/AVIF/CR3, and from EXIF PixelXDimension/PixelYDimension for camera raw files (their first image is a preview, so it is never used).

#### Scenario: Coded EXIF values in words
- **WHEN** a photo with Orientation 6 and Flash 0x19 is shown with those columns
- **THEN** the cells read `Rotated 90° right` and `Fired, auto`

#### Scenario: Impossible values stay empty
- **WHEN** a photo's EXIF holds the date `2024:13:45 25:61:61`, GPS latitude 170° and an f-number of 1/4294967295
- **THEN** the Date taken, GPS latitude and F-number cells are empty

#### Scenario: EXIF values formatted
- **WHEN** a JPEG with exposure 0.004 s, f-number 2.8 and focal length 35 mm is shown with those columns
- **THEN** the cells read `1/250 s`, `f/2.8` and `35 mm`

### Requirement: Which properties come with the listing and which are filled later
Properties the backend already learns while reading the folder SHALL come with the listing at no extra cost: on local Unix (Linux, macOS) created (where the filesystem has it), accessed, uid, gid and owner/group names (names resolved through a per-session cached lookup, never on the UI thread); on local Windows created, accessed and attribute flags; on SFTP accessed, uid, gid and owner/group names when the server's long listing gives them; on SMB created, accessed and attribute flags. Owner and group on local Windows SHALL be filled later. Image, EXIF, audio, PDF and folder item-count columns SHALL be filled later and only for local files; on SMB and SFTP they SHALL stay empty. A property a location cannot provide SHALL show an empty cell whose tooltip says it is not available there; a property still being filled SHALL show a faint placeholder.

#### Scenario: Owner on Linux comes with the listing
- **WHEN** a local Linux folder is shown in Details with Owner and Group
- **THEN** the names are there in the same frame as the rest of the row, without extra jobs

#### Scenario: Owner on SMB
- **WHEN** an SMB folder is shown in Details with Owner
- **THEN** the Owner cells are empty and their tooltip says owner is not available on this location

#### Scenario: Windows owner filled lazily
- **WHEN** a local Windows folder is shown in Details with Owner
- **THEN** the rows appear immediately, Owner cells show a placeholder, and the names appear as they are read

#### Scenario: EXIF on SFTP
- **WHEN** an SFTP folder of JPEGs is shown with Camera model
- **THEN** the cells are empty with a "not available on this location" tooltip and no file is downloaded

### Requirement: Lazy properties are filled for visible rows, off the UI thread, and cached
Lazily filled properties SHALL be requested only for the visible rows plus a small look-ahead, only for columns currently shown, and only while the pane is in Details. Requests SHALL run on a bounded property pool (not the job lanes, not the UI thread), newest view first; requests for rows scrolled away or a folder left SHALL be dropped before they start. Results SHALL be staged and applied in `Session::poll()`. Results SHALL be cached by location, size and modification time, in a bounded cache (entry count and memory capped); a changed file SHALL be read again. Each file's extraction SHALL be bounded (see `security`). A failure SHALL leave the cell empty, never raise a notice per file.

#### Scenario: Scrolling fast through 10 000 photos
- **WHEN** the user scrolls quickly through a folder of 10 000 JPEGs with EXIF columns
- **THEN** only files that stay visible are read, frames do not wait, and the queue never holds more than a bounded number of requests

#### Scenario: A changed file is read again
- **WHEN** a photo's file is replaced while shown
- **THEN** the watcher's refresh brings a new size or time and its EXIF cells are filled again

### Requirement: Any column can be sorted
Clicking any Details header SHALL sort by that column (the four existing `view.sort.*` commands for Name, Size, Modified and Type; `view.sort.column {pane?, id}` for every other catalogue column, which SHALL return `Err` for an unknown id), toggling direction on repeat, with Folders first respected and Name as the tie-breaker. Sorting by a column that comes with the listing SHALL re-sort in memory without a job. Sorting by a lazily filled column SHALL fill that property for the whole folder (local only, at most 20 000 entries, on the property pool) with a progress indicator in the header, and SHALL re-sort once when the fill completes, not continuously; entries without a value SHALL sort last in both directions. The sort key SHALL persist with the pane; in List and Regular a key that is not one of their columns SHALL keep applying and the List sort dropdown SHALL show its name.

#### Scenario: Sort by Owner
- **WHEN** the user clicks the Owner header on a local Linux folder
- **THEN** entries re-sort by owner name immediately, without a job

#### Scenario: Sort by Date taken
- **WHEN** the user clicks Date taken on a local folder of 3 000 photos
- **THEN** the header shows progress, the order does not change while filling, and when all are read the entries re-sort once by date taken, files without one last

#### Scenario: Back to List with an EXIF sort
- **WHEN** the pane is sorted by Date taken and switches to List
- **THEN** the order stays and the sort dropdown reads "Date taken"

### Requirement: Details columns resize and scroll horizontally
Details columns SHALL start content-fitted (measured once per directory revision, column set and font, from a bounded set of values). Columns read from file contents SHALL fit the values read so far (the first 5 000 entries, at most 256 distinct values) and SHALL be re-measured as values arrive, at most every 250 ms; a fitted width SHALL never be narrower than its header nor wider than 360 px. A value cut off in its cell SHALL show in full (`Column: value`) in the row's tooltip when the pointer is over that cell; a cut-off name SHALL show in full in every mode. Dragging the line between two columns SHALL resize as in Regular view: width moves from one side of the line to the other, so Name and the total stay put and the line stays under the pointer whether or not the columns scroll; the column on the side the line moves towards shrinks first, then the columns beyond it share the rest proportionally, each down to its fitted width before going below it, never under 40 px, and the growing column never over 600 px. The line after Name (drawn like the others, and grabbable while the columns are scrolled) SHALL set Name's own width, saved per pane (`view.details.columns` `name_width`, 160..=4000, 0 = automatic): moving it left narrows Name and the first column takes up the room; moving it right widens Name while the columns give way down to their fit, after which they scroll. A set Name width replaces the automatic 35 % floor; double-clicking the line makes it automatic again, as does Reset to default columns. Double-clicking the line after a column SHALL return that column (the one on its left) to content fitting; a click or double-click on a line SHALL never sort. The Permissions, Permissions (octal) and Attributes headers SHALL explain their letters or digits in their tooltip, and hovering one of their cells SHALL spell the value out (`Owner: read, write · Group: read · Others: read`, `Read-only, Archive`). Widths SHALL persist through `view.details.columns`. When the chosen columns do not fit beside a Name column of at least 35 % of the pane's width (at least 160 and at most 420 logical pixels), the columns after Name SHALL scroll horizontally while Name stays pinned on the left; the header SHALL scroll with them.

#### Scenario: A long value is readable
- **WHEN** a Lens value is wider than 360 px and the pointer rests on its cell
- **THEN** the cell ends with an ellipsis and the tooltip begins with `Lens:` and the whole value

#### Scenario: Many columns in a narrow pane
- **WHEN** fifteen columns are chosen in a 700 px wide pane
- **THEN** Name stays visible at the left and the other columns scroll horizontally, header and rows together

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

### Requirement: Searchable Details column chooser
The Details header menu SHALL take the form of a searchable panel reachable by right-click, a keyboard-accessible Columns button, a small arrow after the last heading at the right end of the Details header, or `view.details.choose {pane?, open?}` (View › View mode › Choose Columns), which SHALL return `Err` for a pane that is not in Details view. It SHALL focus search on opening, filter catalogue labels case-insensitively, expose checkbox states and remain open after each immediate toggle. Filtering SHALL NOT change the listing. Escape or Close SHALL dismiss the panel and restore focus to the invoking pane without reverting changes.

#### Scenario: Choose multiple columns
- **WHEN** a user searches for "DATE TAKEN", checks Date taken, clears search and toggles Size
- **THEN** both changes apply to the originating pane, grouped browsing returns and the chooser stays open

#### Scenario: Search matches nothing
- **WHEN** no column label matches
- **THEN** the chooser indicates no matches and the current column set remains intact

#### Scenario: Narrow split
- **WHEN** docking the chooser would leave less than 160 logical pixels for the listing
- **THEN** it overlays the originating pane without changing saved widths or sibling geometry

### Requirement: Scannable Details rows
Details SHALL right-align sizes, align timestamp digits, use monospace permissions and highlight selected rows across the visible table without vertical body grid lines. Header resize handles SHALL remain discoverable.

#### Scenario: Compare permissions while scrolling
- **WHEN** the user selects a file and scrolls horizontally to Permissions
- **THEN** the pinned filename and visible permissions share a continuous selection highlight under aligned headers

### Requirement: Details presets and ordering
The chooser SHALL offer the following ordered built-ins after pinned Name:

- Standard: Size, Modified, Type.
- Developer: Size, Modified, Permissions (Attributes on Windows), Owner, Group.
- Photography: Dimensions, Camera model, ISO, F-number, Date taken.
- Music: Artist, Album, Duration, Bitrate.
- Documents: Author, Pages, Modified, Size.

Applying a preset SHALL replace only this pane's optional set, keep retained widths and fit newly introduced columns. Dragging an optional header or invoking Move left/right SHALL reorder without sorting or resizing. Preserve the relative order of retained columns during toggles. The current set SHALL show Custom when no built-in matches. Name SHALL remain first. Persist ordered IDs and widths via `view.details.columns`, retaining the 24-column limit, validation, grouped catalogue, lazy loading and platform Reset defaults. Reset is not Standard.

#### Scenario: Reorder and reopen
- **WHEN** a user applies Photography, moves ISO before Dimensions and reopens the saved workspace
- **THEN** Name leads, ISO follows and previously chosen widths survive

#### Scenario: Invalid reorder
- **WHEN** a requested order duplicates an ID or tries to move Name
- **THEN** the command rejects it without changing order, sort or widths

