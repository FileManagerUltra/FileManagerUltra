## ADDED Requirements

### Requirement: Partial files are named after the file
While a copy, a cross-device move or a file write is running, the unfinished file SHALL be named after the destination file with `.part` added, on every backend that can rename. A file that already has that name SHALL NOT be opened, changed or removed; the next free name (`name.2.part`, `name.3.part`, …) SHALL be used. Long names SHALL be shortened so that the partial name is accepted wherever the final name is. Folder synchronization SHALL skip the partial files of running copies and SHALL treat other `.part` files as ordinary files.

#### Scenario: Copy to an SFTP server
- **WHEN** `video.mkv` is being copied to an SFTP folder
- **THEN** the folder shows `video.mkv.part` until the copy is complete, and then `video.mkv`

#### Scenario: The name is taken
- **WHEN** `video.mkv` is copied to a folder that holds the user's own `video.mkv.part`
- **THEN** the copy succeeds and the user's file is unchanged
