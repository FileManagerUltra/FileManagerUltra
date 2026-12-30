# file-op-commands Specification

## Purpose
TBD - created by archiving change dnd-and-file-ops. Update Purpose after archive.
## Requirements
### Requirement: File commands are registered
The registry SHALL contain `file.copy` (F5), `file.move` (F6), `file.mkdir` (F7), `file.delete` (F8, Delete), `file.delete_permanent` (Shift+Delete), `file.rename` (F2), `edit.undo` (Ctrl+Z), `job.cancel`, `job.resolve_conflict` and `dnd.drop`, each with id, label, menu path, shortcut, params doc, `enabled` and `run`, and menu/shortcut wiring checked by brand-check.

#### Scenario: Registry completeness
- **WHEN** brand-check cross-checks command ids against the app tables
- **THEN** every new id literal exists in the registry

### Requirement: Other-pane destination
`file.copy`/`file.move` SHALL use the selection of the focused pane and the directory of the most-recently-focused other pane as destination; with one pane they SHALL ask for a destination in a dialog.

#### Scenario: F5 with two panes
- **WHEN** two panes are open and F5 is pressed with a selection
- **THEN** a copy job targets the other pane's directory

#### Scenario: Nothing selected
- **WHEN** nothing is selected
- **THEN** the command is disabled and dispatch is an `Ok` no-op

### Requirement: Commands validate params
Every file command SHALL reject malformed, oversized or deep params with `Err` before doing any work, and the fuzz suite SHALL cover all of them.

#### Scenario: Bad params
- **WHEN** `file.rename` receives a name containing `/`
- **THEN** it returns `Err(InvalidParams)` and nothing changes

### Requirement: Input dialogs
mkdir and rename SHALL use input dialogs (prefilled name for rename) that validate the name live and dispatch the command only on confirm.

#### Scenario: Rename dialog
- **WHEN** F2 is pressed on one selected item
- **THEN** a dialog opens with its name selected, for a file without the extension, so typing replaces it, and Enter dispatches `file.rename`

### Requirement: File activation is a command
Double-clicking or pressing Enter on an entry SHALL resolve to an activation plan and dispatch engine commands only: a directory runs `nav.open`, a document runs `file.open {uri, mode: "default", confirm: true}`, and a program asks first. `file.open` SHALL validate params (`uri` string, `mode` one of `default`/`run`, `confirm` boolean) before touching the filesystem and SHALL reject special files.

#### Scenario: Open a document
- **WHEN** the user activates `notes.pdf` in a Files pane
- **THEN** `file.open` hands the local path to the system default application and the pane's location and selection are unchanged

#### Scenario: Activate a folder
- **WHEN** the user activates a folder in the listing or the tree
- **THEN** the pane navigates to it (`nav.open`), exactly as before thumbnails and activation landed

#### Scenario: Bad params
- **WHEN** `file.open` receives a missing/invalid `uri`, an unknown `mode`, or a non-boolean `confirm`
- **THEN** it returns `Err(InvalidParams)` and starts nothing

### Requirement: Programs need explicit confirmation
An entry classified as a program SHALL NOT start unless the caller passes `mode: "run", confirm: true`. Activating a program that is not text on a local disk (`.exe`, `.com`, `.msi`, `.scr`, `.lnk`, `.msc`, `.jar`, an AppImage, a macOS `.app`) SHALL start it at once, as the system file manager does. For a script, and for any program on a network or remote location, the UI SHALL first ask *Run* / *Open* (with the default application) / *Edit* / *Cancel* (unless "Ask before running a script" is off), where *Edit* opens the file in the built-in editor (`editor.open`) and is offered only when the editor can open it (a script, not a binary or an oversized file). `confirm: true` with `mode: "default"` hands the file to the OS handler as a document, which can itself start it — so it is refused unless `confirm: true` is also present. Classification uses the executable bit plus a runnable extension on Unix (removable/network drives mark everything executable, so the bit alone is not enough) and a runnable-extension list on Windows; a macOS `.app` bundle counts as a program.

#### Scenario: A script
- **WHEN** the user activates an executable shell script
- **THEN** a dialog appears with *Run*, *Open*, *Edit* and *Cancel*; nothing starts until one is chosen, and *Edit* opens the script in the built-in editor without running it

#### Scenario: A local installer
- **WHEN** the user double-clicks `setup.msi` or `tool.exe` on a local disk
- **THEN** it starts without a dialog

#### Scenario: Unconfirmed run
- **WHEN** `file.open` is dispatched with `mode: "run"` and no `confirm: true`
- **THEN** it returns `Err(InvalidParams)` and the process is not spawned

### Requirement: Activation is local-only and shell-free
`file.open` SHALL refuse non-`file://` uris with an actionable message ("copy it to a local folder first"), require an absolute local path, and never pass the path through a shell: a run uses a direct process spawn with the file as the program (its own process group, stdin/stdout/stderr null, current directory = its parent), a document hand-off uses the OS opener API. Neither waits for the child; quitting the file manager SHALL NOT kill a program it started.

#### Scenario: Remote document
- **WHEN** `file.open` receives an `sftp://` uri
- **THEN** it returns `Err(Unsupported)` with a copy-first hint and starts nothing

#### Scenario: Hostile name
- **WHEN** a program is named `; rm -rf ~` or `-i evil`
- **THEN** it is spawned as a single absolute path argument, no shell and no expansion is involved

### Requirement: Cut, copy and paste
`file.clip_copy` and `file.clip_cut` SHALL remember the focused selection (Files pane or thumbnail grid) and mirror its paths to the OS clipboard as text; `file.clip_paste` SHALL copy (an item already in the destination folder is duplicated as `name (2).ext` via `ops::duplicate`, never skipped; or, after a cut, move and clear the clipboard) the remembered items into the focused folder through the ordinary pipelines with conflict policy `ask`. Paste with `os_text` that differs from what was mirrored SHALL fail with a notice and clear the clipboard. Ctrl/Cmd+X/C/V arrive as egui clipboard events and SHALL be mapped to these commands except while a terminal has focus, text is being edited or a dialog is open. The clipboard belongs to the application, not to a workspace: switching, opening or closing workspace tabs SHALL NOT clear or change it.

#### Scenario: Cut and paste
- **WHEN** a file is cut and pasted into another folder
- **THEN** it exists there, is gone from the source, and the clipboard is empty

#### Scenario: Across workspaces
- **WHEN** a file is copied (or cut) in a pane of one workspace tab, the user switches to another tab and pastes into its focused folder
- **THEN** the result is the same as within one tab: a copy keeps the source and can be pasted again, a cut moves the file once and empties the clipboard, and conflicts ask as usual
- **AND** this holds for local, SMB and SFTP sources and destinations

#### Scenario: Explicit folder-menu destination
- **WHEN** `file.clip_paste` receives an optional `dest` URI from a folder context menu
- **THEN** it pastes into that folder instead of the focused listing's location
- **AND** malformed destination values fail before any work is submitted

### Requirement: Navigation from a preview targets its Files pane
`nav.open` dispatched while a Content pane is focused (e.g. double-clicking a folder thumbnail) SHALL navigate the Files pane the preview shows.

#### Scenario: Folder thumbnail
- **WHEN** a folder thumbnail is double-clicked in a focused grid
- **THEN** the connected Files pane navigates into that folder

### Requirement: Everyday item commands
The context menu and File/Edit menus SHALL offer: `file.open_with.dialog` (Open With…: installed applications, those registered for the file type first and the default marked — XDG desktop entries on Linux, `/Applications` on macOS, the system dialog on Windows; local files only, launched without a shell), `file.duplicate` (Ctrl+Shift+D, a "copy" next to the original), `file.copy_path` / `file.copy_name` (to the clipboard), `bookmark.add` and `file.properties` (Alt+Enter). Properties SHALL show name, location, kind, modified time and a live size/count computed on a background walk that stops when the window closes; for one item on a backend that supports it, permissions are editable (rwx grid plus setuid/setgid/sticky) and applied with `file.chmod {mode, sources?}` (local unix and SFTP; symlinks are refused).

#### Scenario: Bad chmod params
- **WHEN** `file.chmod` is dispatched with mode `"9999"` or no mode
- **THEN** it returns an error and no job is submitted

### Requirement: Properties shows the drive
For a single item that is the root of a local volume (from the cached volume list), Properties SHALL show a Drive section with the volume's name, filesystem, capacity, used and free space and a used-space bar, and SHALL NOT walk the volume to count its contents; Size SHALL show the used space. For any other single item it SHALL show the free space of the drive or server the item is on, when the backend reports it (local volumes, SFTP, SMB), read on the Properties background thread.

#### Scenario: Properties of a drive
- **WHEN** the user opens Properties on `D:\` (labelled Data, NTFS, 2 TB, 1.2 TB free)
- **THEN** the dialog shows Data (D:), NTFS, capacity 2 TB, used 0.8 TB, free 1.2 TB with a bar, immediately, without counting files

#### Scenario: Properties of a file on a share
- **WHEN** the user opens Properties on a file on `smb://nas/media`
- **THEN** the dialog shows how much space is free on the share

### Requirement: Properties counts folders on every backend
Properties SHALL compute the size and item count of folders on local volumes, SFTP servers and SMB shares with the same background walk, which runs to completion and stops when nothing shows it any more. The walk SHALL be the one Content summaries use: links are counted as files but not followed and add no bytes, and other filesystems below the folder are not entered but reported. Locations without folder contents to count (the Network and Servers folders, an SMB server root) SHALL show the cached listing only, with a note saying so.

#### Scenario: Folder on an SMB share
- **WHEN** the user opens Properties on `smb://nas/media/Movies`
- **THEN** the size and the number of files and folders fill in as the walk runs, without the "not counted" note

#### Scenario: Same numbers as Content
- **WHEN** Properties and a Content summary show the same folder with subfolders included
- **THEN** both show the same totals from one walk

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

### Requirement: Properties Advanced panel
The Permissions tab SHALL replace the expanding side panel. It SHALL show, where supported, symbolic and octal modes, the Owner/Group/Others by Read/Write/Execute grid, setuid/setgid/sticky, owner and group selectors, and Windows access entries and inheritance. Unsupported changes SHALL have plain-language reasons. Folder recursion SHALL be off by default. Apply and Revert SHALL be enabled only for pending changes. Switching tabs SHALL retain edits without applying them. Revert SHALL restore saved values; Apply SHALL use existing permission jobs, confirmations and error reporting and refresh affected values after completion. General SHALL show effective access, not draft permissions.

#### Scenario: Linux folder
- **WHEN** the user changes a mode on a folder they own, visits General and returns
- **THEN** the draft is retained, recursive application remains off and nothing has been written

#### Scenario: SMB file
- **WHEN** ownership editing is unavailable for a share
- **THEN** owner and group are read-only with the reason visible

### Requirement: Change owner and group
`file.chown {owner?, group?, sources?, recursive?, elevate?}` SHALL change the owner and/or group of the items as a file job (numeric ids on Unix and SFTP; an account name or SID on Windows), never following symlinks, recursively when asked, reporting per-item failures and stoppable with Cancel. `file.chmod` SHALL accept `recursive`, giving files execute bits only if they were executable before (like `chmod`'s capital `X`). Bad parameters SHALL return `Err`.

#### Scenario: Bad chown params
- **WHEN** `file.chown` is dispatched with no owner and no group, or an owner that is neither a number nor a name
- **THEN** it returns an error and nothing changes

#### Scenario: Recursive group change
- **WHEN** the user sets group `staff` on a folder with "Also apply to everything inside"
- **THEN** every item below gets group `staff`, symlinks themselves are changed but not followed, and progress shows in the jobs panel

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

