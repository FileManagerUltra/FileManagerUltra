# file-operations Specification

## Purpose
TBD - created by archiving change dnd-and-file-ops. Update Purpose after archive.
## Requirements
### Requirement: Copy pipeline
`ops` SHALL copy files and directory trees between any two `Vfs` locations by streaming `open_read`/`open_write` with a bounded buffer, preserving directory structure and reporting progress; it SHALL never hold a whole file in memory.

#### Scenario: Copy a tree
- **WHEN** a directory with nested files is copied to an empty destination
- **THEN** the destination contains an identical tree and the report lists every item as ok

#### Scenario: Copy across backends
- **WHEN** the source is the in-memory testkit backend and the destination is `fs-local` on a tempdir
- **THEN** content and sizes match byte for byte

#### Scenario: Source vanishes mid-copy
- **WHEN** a source file disappears after planning
- **THEN** that item is reported failed with `NotFound`, other items continue, and no partial destination file remains

### Requirement: Move pipeline
Move SHALL use `Vfs::rename` when source and destination share an authority and device; otherwise it SHALL copy, verify the destination (kind and size), and only then delete the source.

#### Scenario: Same-device move is a rename
- **WHEN** a file is moved within one local directory tree
- **THEN** no bytes are copied and the source no longer exists

#### Scenario: New destination on the same filesystem
- **WHEN** a file or directory is moved to a name that does not yet exist
- **THEN** device eligibility is checked against the existing destination parent, not the nonexistent item
- **AND** an eligible directory is renamed without listing its descendants or reading file contents
- **AND** local inodes and symlink target text remain unchanged
- **AND** progress and the report count a renamed directory as one top-level item without inventing descendant totals

#### Scenario: Directory rename fails
- **WHEN** an eligible directory cannot be renamed
- **THEN** its contents are planned with the existing depth/item caps before copying that tree
- **AND** progress totals expand to include the planned descendants
- **AND** copy verification, conflict decisions, cancellation and source preservation on failure still apply
- **AND** a planning failure is reported for that source without copying or deleting its contents

#### Scenario: Failed cross-device move keeps the source
- **WHEN** the destination write fails midway during a cross-backend move
- **THEN** the source is untouched and the item is reported failed

### Requirement: Mkdir and rename
`ops` SHALL create directories and rename entries in place, refusing names that are empty, contain a separator or NUL, are `.`/`..`, or exceed `MAX_COMPONENT_BYTES`.

#### Scenario: Invalid name rejected
- **WHEN** rename receives the name `a/b` or `..`
- **THEN** it returns `Err(InvalidParams)` and nothing changes

#### Scenario: Existing target
- **WHEN** mkdir or rename targets an existing name
- **THEN** it returns `AlreadyExists` and nothing is overwritten

### Requirement: Planning pass and caps
Every operation SHALL validate selected sources and containment guards before any
write. Copy and non-rename move paths SHALL walk sources (bounded by
`MAX_DIR_ENTRIES` per directory, a depth cap and a total item cap) and compute
item/byte totals. Eligible directory renames SHALL instead use a bounded
top-level plan without enumerating descendants; if a rename fails, that tree's
copy plan SHALL be expanded and validated before copying it. Earlier completed
renames are retained if a later fallback plan fails.

#### Scenario: Totals known before the first byte
- **WHEN** a copy job starts
- **THEN** its first progress event carries total items and bytes

#### Scenario: Over-cap selection
- **WHEN** the plan would exceed the item cap
- **THEN** the plan fails with an actionable error before writing any items covered by that plan
- **AND** a deferred move fallback failure does not roll back earlier completed renames

### Requirement: Containment guards
`ops` SHALL refuse to copy or move a directory into itself or any descendant, SHALL treat copying an item onto its own uri as a silent no-op, and SHALL never follow symlinks: a source symlink is recreated as a link (`Vfs::create_symlink`) and its target is never read. When the destination cannot create links (`Unsupported`: an SMB share, Windows without Developer Mode or administrator rights), the link SHALL be left out with the reason in the job summary (counted as skipped, not failed), and a move SHALL keep that link at the source.

#### Scenario: Into itself
- **WHEN** `/a` is dropped onto `/a/b`
- **THEN** the operation is rejected during planning and the tree is unchanged

#### Scenario: Symlink escape
- **WHEN** a source tree contains a symlink pointing outside it
- **THEN** the link is recreated as a link with the same target text and its target is not read or copied

#### Scenario: Destination without links
- **WHEN** a tree containing symlinks is moved to a destination whose `create_symlink` returns `Unsupported`
- **THEN** every other item is written, each link is listed as left out with the reason, nothing is reported as failed, and the links remain at the source

### Requirement: Link re-targeting preference
When the `retarget_links` preference is on (default), copying a tree SHALL point **absolute** symlinks whose target lies inside the copied tree at the same place under the copy. Relative links, links to other places, dangling links and targets that would escape through `..` SHALL be copied verbatim. The rewrite is a lexical path-prefix swap (never resolves or follows), only between local volumes, and never yields a target containing `..`. With the preference off every link is copied verbatim. Same-device moves are a rename and keep links untouched.

#### Scenario: Inside link follows the copy
- **WHEN** `/src/p` containing `bin/x -> /src/p/lib/a` is copied to `/dst` with the preference on
- **THEN** `/dst/p/bin/x` points at `/dst/p/lib/a`

#### Scenario: Preference off
- **WHEN** the same copy runs with the preference off
- **THEN** `/dst/p/bin/x` still points at `/src/p/lib/a`

### Requirement: Editable location bar
Clicking a pane's path or running `nav.goto` (Ctrl+L) SHALL turn the path into a text editor with directory completion and a session history. Completion MUST be non-blocking (cached or queued reads only), Tab completes, Up/Down select, Enter navigates via `nav.open`, Esc or focus loss cancels. A failing path SHALL leave the editor open with an error notice.

#### Scenario: Complete and go
- **WHEN** the user presses Ctrl+L, types a prefix, presses Tab and Enter
- **THEN** the pane opens the completed directory and it is added to the history

### Requirement: Operations work across backends
Copy and move SHALL work for local ↔ SFTP and SFTP ↔ SFTP by streaming `open_read`/`open_write` with the usual progress, cancel and conflict handling. A move within one authority SHALL use `Vfs::rename`; a move across backends SHALL copy and then remove the source only after the copy fully succeeded. A failed or cancelled transfer SHALL NOT leave a partial destination file behind.

#### Scenario: Cancel mid-upload
- **WHEN** a local-to-SFTP copy of a large file is cancelled
- **THEN** the partial remote file is removed and the source is untouched

#### Scenario: Cross-backend move failure
- **WHEN** the copy half of a move fails
- **THEN** the source is not removed and the failure is reported

#### Scenario: Same-authority move
- **WHEN** files are moved between two directories on one server
- **THEN** a rename is used and no bytes are transferred

### Requirement: What a copy cannot write is left out and listed
A copy or move SHALL leave out, not abort on, items inside the selected folders that cannot be written: special files (devices, FIFOs, sockets, hard links an archive cannot resolve) and names no folder can hold (control characters, separators, over-long names). Each left-out item SHALL count as skipped and be listed with its reason in the job's report (up to 1 000 by name). When the destination is a local folder on Windows, names Windows cannot store (`<>:"|?*`, trailing dots or spaces, device names such as `CON` or `nul.txt`) SHALL be written under a safe spelling (`a_b`, `CON_`, `nul_.txt`) instead of creating an alternate data stream or opening a device.

#### Scenario: FIFO inside a copied folder
- **WHEN** a copied folder contains a FIFO next to regular files
- **THEN** the files are copied, the FIFO is not opened, and the job report lists it as left out

#### Scenario: Colon in a name on Windows
- **WHEN** a file named `report:v2.txt` from an SFTP server or an archive is copied to a local folder on Windows
- **THEN** it is written as `report_v2.txt`, not as a stream of a file named `report`

### Requirement: A full destination stops the job
When a write fails because the destination is out of space (or over quota), the job SHALL stop instead of trying every remaining item, remove the partial temporary file, and fail with an actionable message naming the folder ("not enough free space for … free some space or choose another folder").

#### Scenario: Disk fills during a copy
- **WHEN** the destination fills up while the second of three files is written
- **THEN** the first file stays, no partial or temporary file is left, the third is not attempted, and the job fails with the free-space message

### Requirement: Partial files are named after the file
While a copy, a cross-device move or a file write is running, the unfinished file SHALL be named after the destination file with `.part` added, on every backend that can rename. A file that already has that name SHALL NOT be opened, changed or removed; the next free name (`name.2.part`, `name.3.part`, …) SHALL be used. Long names SHALL be shortened so that the partial name is accepted wherever the final name is. Folder synchronization SHALL skip the partial files of running copies and SHALL treat other `.part` files as ordinary files.

#### Scenario: Copy to an SFTP server
- **WHEN** `video.mkv` is being copied to an SFTP folder
- **THEN** the folder shows `video.mkv.part` until the copy is complete, and then `video.mkv`

#### Scenario: The name is taken
- **WHEN** `video.mkv` is copied to a folder that holds the user's own `video.mkv.part`
- **THEN** the copy succeeds and the user's file is unchanged

