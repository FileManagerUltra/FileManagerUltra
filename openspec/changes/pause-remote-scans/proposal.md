## Why

Copying from or to an SFTP server is very slow while the app also counts a folder on that server
(found while testing on Windows, 2026-12-31). Properties and Content's Information view count a
server folder completely, up to four folders at once, and Thumbnails with subfolders walks it too.
They share the connection and the server's disk with the copy, and nothing makes them wait. What
the user asked for should go first; a background count can finish later.

## What Changes

- Background scans of a server **pause** while the app does something the user asked for on the
  same server: copy, move, delete, rename, new folder, opening a folder or opening a file. They
  continue by themselves afterwards, from where they were.
- A server has **one** background scan at a time instead of up to four.
- A paused count says so ("Paused while files are copied") and keeps the numbers it has.
- This applies to SFTP, SMB and phones. Other servers and local folders are not affected.
- Searches (Find Files) and Synchronize Folders do not pause: the user started those and waits for
  them. The automatic refresh of a visible folder neither pauses nor causes a pause.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `remote-connections`: a new requirement that background scans give way on their server.

## Impact

- `crates/engine`: a new `server_traffic` module; `summary.rs`, `gallery/scan.rs`, `fileops.rs`,
  `session.rs` and the content jobs use it. No new command, preference or dependency.
- `crates/ui`: the paused text in Properties, Information and Thumbnails.
