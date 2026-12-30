## MODIFIED Requirements

### Requirement: Properties counts folders on every backend
Properties SHALL compute the size and item count of folders on local volumes, SFTP servers and SMB shares with the same background walk, which runs to completion and stops when nothing shows it any more. The walk SHALL be the one Content summaries use: links are counted as files but not followed and add no bytes, and other filesystems below the folder are not entered but reported. Locations without folder contents to count (the Network and Servers folders, an SMB server root) SHALL show the cached listing only, with a note saying so.

#### Scenario: Folder on an SMB share
- **WHEN** the user opens Properties on `smb://nas/media/Movies`
- **THEN** the size and the number of files and folders fill in as the walk runs, without the "not counted" note

#### Scenario: Same numbers as Content
- **WHEN** Properties and a Content summary show the same folder with subfolders included
- **THEN** both show the same totals from one walk

### Requirement: Properties Advanced panel
The Permissions tab SHALL replace the expanding side panel. It SHALL show, where supported, symbolic and octal modes, the Owner/Group/Others by Read/Write/Execute grid, setuid/setgid/sticky, owner and group selectors, and Windows access entries and inheritance. Unsupported changes SHALL have plain-language reasons. Folder recursion SHALL be off by default. Apply and Revert SHALL be enabled only for pending changes. Switching tabs SHALL retain edits without applying them. Revert SHALL restore saved values; Apply SHALL use existing permission jobs, confirmations and error reporting and refresh affected values after completion. General SHALL show effective access, not draft permissions.

#### Scenario: Linux folder
- **WHEN** the user changes a mode on a folder they own, visits General and returns
- **THEN** the draft is retained, recursive application remains off and nothing has been written

#### Scenario: SMB file
- **WHEN** ownership editing is unavailable for a share
- **THEN** owner and group are read-only with the reason visible

### Requirement: Properties explains attributes and access in plain words
For one item with Windows attributes, Properties SHALL show an Attributes section that states whether it is Read-only and Hidden, and System and Archive when set, each with a short explanation. For a folder the read-only flag SHALL be explained as a customized-folder mark that does not stop anyone from changing the folder's contents. For one local item, Properties SHALL show an Access section listing what the user running the app can do (open, change, delete or rename, and on Windows change who has access), as asked from the operating system off the UI thread, with the reason when changing is not allowed (the read-only mark, or the item's permissions or security settings). For one SFTP item it SHALL show the same section, worked out from the item's and its folder's mode, owner and group for the signed-in user, without opening or changing anything. Who that user is SHALL come from the server's account files, else from the owner of the folder the server signs in to, never taking a folder owned by root as proof of being root. Where the user's groups are not known and matter, the answer SHALL be "could not check". On Windows it SHALL also list who has access, each user or group with a level in words (Full control, Modify, Read & run, Read, Write, Special), whether it is allowed or not allowed, whether it comes from the folder above, and what it applies to, and note when the item does not take its access from the folder above.

#### Scenario: Customized folder
- **WHEN** the user opens Properties on `C:\Users\me\Pictures\Screenshots` (read-only flag set, `desktop.ini` inside, Full control for the user)
- **THEN** Attributes says it is not read-only and that Windows uses the mark for a custom name or icon, and Access shows the user can open, change and delete it

#### Scenario: Read-only file
- **WHEN** the user opens Properties on a file whose read-only flag is set
- **THEN** Access shows it cannot be changed because the Read-only mark is on

#### Scenario: File on a server
- **WHEN** the user selects their own file with mode `rw-rw----` on an SFTP server and opens Properties or Information
- **THEN** Access says they can open, change and delete it and change its permissions

#### Scenario: Unknown groups
- **WHEN** a file of someone else has mode `rw-rw----` and the server does not reveal the user's groups
- **THEN** opening and changing say "could not check" and changing its permissions is not allowed

## ADDED Requirements

### Requirement: Properties inspects a fixed selection
`file.properties` and Alt+Enter SHALL open General for the invoking selection. The dialog SHALL keep its original targets and outer dimensions across tabs, scroll long content internally and keep Close reachable. General SHALL show name, copyable location, kind, modification time, size, applicable counts, volume use and free space when known. Preserve platform attributes. Below Volume retain the existing plain-language Access section for a supported single item: read or list, modify or add, delete and change permissions as applicable. The Access section SHALL stay in view at the bottom of General without scrolling while the lines above it scroll, unless the screen is too small for both. Unknown access SHALL NOT be shown as granted or denied. Only Permissions SHALL edit rights.

#### Scenario: Selection changes behind the dialog
- **WHEN** Properties opens on folder A and the Files selection moves to B
- **THEN** tabs, pending metadata and permission actions still refer to A; if A disappears, show the failure without retargeting

### Requirement: Contextual inspector tabs
Folders and multi-selections SHALL offer Storage with Include subfolders, Refresh, progress, totals, sortable subfolders, proportional bars and initially collapsed File statistics and File types using the shared summary. Drives SHALL show available capacity and usage. Single-file tabs SHALL reflect applicable data: Image and EXIF, Media for video or audio, Tags for audio, Document for supported documents. Omit irrelevant tabs; never launch a preview player in Properties. Retain Permissions where applicable.

#### Scenario: Comparing directories
- **WHEN** the user sorts subfolders by size for a 46.4 GiB folder containing a 40.1 GiB subtree
- **THEN** the subtree displays approximately 86% and the volume usage on General is unaffected

#### Scenario: Ordinary file
- **WHEN** a text file without specialized metadata is inspected
- **THEN** General and applicable Permissions remain available without empty media or folder-analysis tabs
