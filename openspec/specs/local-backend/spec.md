# local-backend Specification

## Purpose
TBD - created by archiving change multi-pane-ui. Update Purpose after archive.
## Requirements
### Requirement: The local backend implements the full Vfs trait
`fs-local` SHALL implement `read_dir`, `stat`, `open_read`, `open_write`, `create_dir`, `remove`, `rename`, `same_device` and `space` for `file://` URIs, mapping operating-system failures to the matching `FmError` variants.

#### Scenario: Round-trip on a tempdir
- **WHEN** a test creates a temp tree (nested dirs, files of several sizes) and drives every trait method through `LocalFs`
- **THEN** the resulting tree matches what a direct `std::fs` inspection would show, and every call returns `Ok`

#### Scenario: Errors are typed, not strings
- **WHEN** `stat`/`read_dir`/`remove`/`rename`/`open_write` target a missing path, a permission-denied path, a file where a directory is required, or a non-empty directory removed without recursion
- **THEN** each returns the corresponding `FmError` variant (`NotFound`, `PermissionDenied`, `NotADirectory`, `NotEmpty`, `AlreadyExists`)

#### Scenario: A file vanishing mid-operation
- **WHEN** an entry disappears between `read_dir` and `stat` (simulated by removing it in the test)
- **THEN** the second call returns `Err(NotFound)` and no panic occurs

#### Scenario: Volumes are compared correctly
- **WHEN** `same_device` is asked about two paths on the same filesystem and two paths on different filesystems (when the environment offers one)
- **THEN** it answers true and false respectively, and never panics when the answer is undecidable (returns false)
- **AND** this holds on Linux, macOS and Windows (there by volume serial number, read without access rights to the file)

### Requirement: Reads are bounded and never execute on the UI thread
Directory reads SHALL be capped at a configured maximum entry count, and the UI SHALL reach the backend only through the engine's job lanes.

#### Scenario: A directory over the cap
- **WHEN** a directory contains more than the configured maximum entries
- **THEN** `read_dir` returns an actionable `FmError` naming the cap rather than allocating an unbounded vector

#### Scenario: No direct I/O from UI code
- **WHEN** `fm-ui` and `fm-app` sources are inspected (review + layering: only `fm-engine` above L0 performs filesystem work)
- **THEN** no widget or app module calls `std::fs` or a `Vfs` method directly — reads arrive as job events applied in `Session::poll`

### Requirement: Windows drives
On Windows the local root `file:///` SHALL be a virtual **This PC** folder listing every existing drive root (A:–Z:) as a folder; it is the default tree root, it appears in Places, `This PC` and a bare `D:` are accepted in the location bar, and Up from a drive root returns to it. It has no OS path, so writes to it fail with an error. Uris map to OS paths only through `VfsUri::local_path` (`/C:/x` → `C:\x`, `/C:` → `C:\`, `/server/share` → `\\server\share`), and paths are shown, copied and passed to child processes in that native form.

#### Scenario: Switch drives
- **WHEN** a Windows user opens This PC in the tree or Places
- **THEN** the available drives are listed and clicking `D:` shows `D:\`

#### Scenario: Drive labels
- **WHEN** a drive has a volume label
- **THEN** it is shown as `Label (C:)` in the tree and listing (sanitized, at most 64 characters) while its name, selection key and path stay `C:`

#### Scenario: Windows cannot recognize a volume
- **WHEN** a local operation returns Windows error 1005 (unrecognized volume)
- **THEN** the error names the affected path and explains that the drive may be unformatted, encrypted/locked, unsupported or damaged
- **AND** it suggests unlocking/mounting encrypted volumes with the appropriate software, or checking Windows Disk Management
- **AND** it warns against formatting a drive containing needed data, retains the error code for diagnostics, and never starts formatting

### Requirement: Local backend reads and writes full attributes
`fm-fs-local` SHALL implement `stat_full`, `set_attrs` and `attr_caps` with safe APIs only: mtime/atime (and creation time where the platform allows) through `std::fs::FileTimes`, mode, uid/gid and xattrs (including `system.posix_acl_*` as opaque blobs) through `rustix` on Unix. Symlinks SHALL be handled without following them. On Windows, owner, group and DACL SHALL be read and written through `fm-winsec` as an opaque, size-capped security descriptor, with failures from missing privileges reported per attribute. Platform gaps (Linux creation time; ACL/owner between Windows and Unix pairs) SHALL be reported in `attr_caps`, not as errors.

#### Scenario: Round trip on a temp tree
- **WHEN** a file's times, mode and an xattr are read with `stat_full` and applied to another file
- **THEN** the second file reports the same values, or the report lists the attribute as unsupported on a filesystem without it

#### Scenario: Symlink attributes
- **WHEN** `set_attrs` targets a symlink
- **THEN** the link's own times are set and its target is untouched

### Requirement: Windows security descriptors are isolated
`fm-winsec` SHALL be the only crate besides the approved exceptions that contains `unsafe` for security descriptors; it SHALL deny `unsafe_code` crate-wide and allow it only in one module, validate inputs in safe code and cap descriptor size.

#### Scenario: Oversized descriptor
- **WHEN** a descriptor larger than the cap is passed to `set_attrs`
- **THEN** it is rejected with an error before any API call

#### Scenario: Missing privilege
- **WHEN** setting the owner requires a privilege the process lacks
- **THEN** the report lists owner as `PermissionDenied` and the other attributes are applied

### Requirement: Local backend reports the user's access
`Vfs::access` SHALL report, for one local item, whether the current user may read it, change it, delete or rename it and (Windows) change its permissions, by asking the operating system (Unix `access(2)`; Windows opening a handle with only the right in question), and on Windows the item's DACL entries with account names and whether the DACL is protected from inheritance. Other backends SHALL return `None`.

#### Scenario: Read-only temp file on Unix
- **WHEN** a temp file has mode `0444` and the user is not root
- **THEN** access reports read allowed and change not allowed

### Requirement: Local users, groups and owner changes
The local backend SHALL list users and groups (Linux: the passwd and group files; macOS: the local directory service), the current user's groups and whether the user is root, capped in size. On Windows it SHALL resolve an account name to an account before changing an owner and SHALL set only the owner. When a change is refused on Linux or macOS, it SHALL be possible to retry it elevated (see security).

#### Scenario: Group the user belongs to
- **WHEN** a non-root user sets one of their own groups on a file they own
- **THEN** it is changed without asking for a password

### Requirement: Names no path can carry are listed, flagged and inert
The local backend SHALL list every directory entry. An entry whose name contains a control character, or is not valid UTF-8, SHALL be listed with `EntryMeta::unusable` set (control character / not UTF-8), its metadata read from the real file, and an escaped display label (`\n`, `\t`, `\r`, `\e`, `\u{…}` for other control and bidi characters, `\xNN` for bytes that are not UTF-8, `\\` for a backslash, at most 300 characters). Its uri SHALL only identify the row and SHALL NOT name the file.

#### Scenario: A line break in a name
- **WHEN** a folder holds `a<LF>b.txt`, `esc<ESC>[31m.txt` and a file whose name has the byte 0xFF
- **THEN** all three are listed, flagged, and shown as `a\nb.txt`, `esc\e[31m.txt` and `…\xFF…`

