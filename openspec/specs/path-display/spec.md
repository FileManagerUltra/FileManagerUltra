# path-display Specification

## Purpose
How locations are shown to the user: one display form per location, in the way the operating system writes paths (`C:\Users\you`, `\\server\share`, This PC on Windows; POSIX paths and `smb://` elsewhere; `sftp://` everywhere), used everywhere a location is shown and accepted back when typed, while stored addresses stay canonical.
## Requirements
### Requirement: One display form per location, chosen by the OS
Every location SHALL have exactly one display form, decided by the OS the app runs on:

| Location | Windows | Linux and macOS |
|---|---|---|
| Local folder | `C:\Users\alice`; a native share `\\server\share\dir` | `/home/alice` |
| Local root | `This PC` | `/` |
| SMB through the app's connection | `\\host\share\dir`, server root `\\host` | `smb://host/share/dir` |
| SMB with a user or non-default port | `smb://alice@host:1445/share/dir` | same |
| SFTP | `sftp://user@host/dir` (`:port` when not 22) | same |
| Network | `smb://` | same |
| Servers | `sftp://` | same |

#### Scenario: Local path on Windows
- **WHEN** the app runs on Windows and a pane shows `file:///C:/Users/alice`
- **THEN** its display form is `C:\Users\alice`

#### Scenario: SMB share on Windows
- **WHEN** the app runs on Windows and a pane shows `smb://192.168.0.50/media/Movies`
- **THEN** its display form is `\\192.168.0.50\media\Movies`

#### Scenario: SMB share on Linux
- **WHEN** the app runs on Linux and a pane shows `smb://192.168.0.50/media/Movies`
- **THEN** its display form is `smb://192.168.0.50/media/Movies`

#### Scenario: SMB address UNC cannot express
- **WHEN** the app runs on Windows and a pane shows `smb://alice@nas/media`
- **THEN** its display form is `smb://alice@nas/media`

#### Scenario: The Servers and Network pages
- **WHEN** a pane shows the list of saved servers or the Network page
- **THEN** its location reads `sftp://` or `smb://`, and an address can be typed right after it

### Requirement: Every shown location uses the display form
The location bar, the location editor's starting text and suggestions, recent locations, the Find Files folder field, result folders, status line and recent searches, bookmark default names and Places/tree/listing/preview hover texts, Properties, Copy Path and device labels SHALL show locations in their display form. Canonical uris (`file://`, `smb://` on Windows) SHALL NOT appear in these places except where the table above says so.

#### Scenario: Copy Path of an SMB file on Windows
- **WHEN** the user copies the path of `smb://nas/media/a.mkv` on Windows
- **THEN** the clipboard holds `\\nas\media\a.mkv`

### Requirement: Display forms can be typed back
Wherever an address is typed (location bar, Find Files folder field) every display form SHALL be accepted and SHALL lead to the location it was shown for. On Windows a typed `\\host\share\...` SHALL open through the app's own SMB connection when one to that host is open (or the pane is an SMB or Network pane), and through Windows' own access otherwise. A recent location picked unchanged from the suggestions SHALL return to the location it was recorded from, whatever is connected now.

#### Scenario: Paste a copied SMB path on Windows
- **WHEN** the app is connected to `nas` and the user types `\\nas\media\Movies` in the location bar on Windows
- **THEN** the pane opens `smb://nas/media/Movies` through that connection

#### Scenario: UNC path without an app connection on Windows
- **WHEN** the app has no connection to `fileserver` and the user types `\\fileserver\public` on Windows
- **THEN** the pane opens the share through Windows' own access, as before

#### Scenario: Recent SMB location while disconnected
- **WHEN** the user picks a recent location recorded from `smb://nas/media` after disconnecting
- **THEN** the app signs in to `nas` and opens `smb://nas/media`

### Requirement: Stored addresses stay canonical
Bookmarks, workspaces, recent searches and recent locations SHALL store canonical uris, never display forms, so the same settings files work on every OS.

#### Scenario: Bookmark saved on Windows
- **WHEN** the user bookmarks the folder shown as `\\nas\media` on Windows
- **THEN** the prefs file stores `smb://nas/media`

### Requirement: Locations inside archives have a display form
The display form of a location inside an archive SHALL be the display form of the archive file followed by the inner path with the platform's separator (for example `/home/me/site.zip/www` or `C:\Users\me\site.zip\www`). Typed into the address bar, such a form SHALL be resolved from the left, entering each component that is an archive file, up to the nesting limit. Stored addresses SHALL stay canonical (`archive://` with the archive's own address stored beside it).

#### Scenario: Typing a path into a zip
- **WHEN** the user types `/home/me/site.zip/www` into the address bar
- **THEN** the pane shows the `www` folder inside `site.zip`

#### Scenario: Display on Windows
- **WHEN** a pane on Windows shows `www` inside `C:\Users\me\site.zip`
- **THEN** the address bar shows `C:\Users\me\site.zip\www`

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

