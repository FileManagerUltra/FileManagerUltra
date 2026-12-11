## 1. Data and backends

- [x] 1.1 `fm-vfs`: `Principals`, `Vfs::principals`, owner/group on `AccessInfo`; tests
- [x] 1.2 Local Unix: principals (Linux files, macOS `dscl`), lchown path, recursive walk
- [x] 1.3 Elevation runner (Linux `pkexec`, macOS `osascript`): fixed argv, hostile-name tests
- [x] 1.4 `fm-winsec`: `lookup_account`, `set_owner`; Windows tests
- [x] 1.5 SFTP: chown by id; testserver round trip
- [x] 1.7 SFTP: principals (names from the long listing), so the pickers offer names
- [x] 1.6 SMB: read owner/group/DACL into `AccessInfo`; Samba integration test (skips without Docker)

## 2. Engine

- [x] 2.1 `OpRequest::Chown`, recursive chmod (keep file x bits), progress/cancel/failures
- [x] 2.2 `file.chown` command, `file.chmod recursive`; fuzz + bad-params tests

## 3. UI

- [x] 3.1 Properties side panel toggle; window grows right; snapshots
- [x] 3.2 Panel: rwx grid, owner/group pickers, recursive checkbox, Apply/Revert/dot
- [x] 3.3 Windows owner (take ownership / Administrators / by name), confirm on giving away
- [x] 3.4 Elevation prompt flow and explanations; SMB read-only display

## 4. Wrap-up

- [x] 4.1 Docs (architecture: elevation), CHANGELOG, devlog; Windows check (macOS not yet tried: dscl, osascript)
