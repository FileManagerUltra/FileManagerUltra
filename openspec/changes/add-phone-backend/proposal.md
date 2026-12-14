## Why

A phone plugged in over USB ("File transfer" mode) is invisible to the app on Windows and only
reachable on Linux when the desktop happens to mount it through GVFS. It speaks MTP, not a
filesystem, so it never gets a drive letter. Phones are the most common device people copy
photos and videos from, and the tools they have today are slow: Explorer and GVFS read and
write in small pieces, list folders one file at a time and stall between files. A file manager
whose purpose is fast, reliable copying should handle phones first-class and faster than those
tools.

## What Changes

- A new **phone backend** (`fm-fs-mtp`, L0) implements the whole `Vfs` contract over MTP for
  `mtp://<device>/<storage>/<path>`: list, stat, read (streamed, with ranges), write, create
  folder, delete, rename, move within the phone. It works the same in every pane, job, preview
  and Find as the local, SMB and SFTP backends.
- Connected phones show in **Devices** by name ("Pixel 7"), with each storage ("Internal shared
  storage", "SD card") as a place, on Windows, Linux and macOS. Unplugging closes them cleanly.
- **Speed is the main requirement** (design §3): the backend talks MTP itself over USB, with
  large queued bulk transfers so the bus never idles, whole-folder listings in one request where
  the phone supports it, device thumbnails instead of full downloads for the thumbnail grid,
  range reads for previews and media seeking, disk I/O overlapped with USB I/O, and no temp
  files. Throughput is measured against Explorer and GVFS on real phones and is a release gate.
- An optional **fast path over ADB**, used only when the user has turned on USB debugging and
  allowed this computer: parallel streams, compression where the phone offers it, and folders
  with many small files sent as one stream instead of file by file. MTP stays the default and
  needs nothing on the phone but "File transfer".
- Phone-specific behaviour is explicit: the screen-locked phone ("unlock your phone to allow
  access"), another program holding the phone (GVFS, Explorer, Android File Transfer), storage
  that is read-only, files the phone hides, and unplugging mid-copy all give actionable
  messages; copies can be cancelled without unplugging.

## Capabilities

### New Capabilities

- `phone-backend`: MTP (and optional ADB) access to phones and other MTP devices.

### Modified Capabilities

- `security`: bounds and validation for device-supplied data; the Windows portable-device
  access exception; ADB key handling.

## Impact

- New crates: `fm-fs-mtp` (L0, the `Vfs`, protocol engine and transports), and on Windows the
  portable-device transport (design §2, decision D1). Registered in `xtask/src/layers.rs`.
- New dependency: `nusb` (pure-Rust USB, no libusb). Decisions needed: D1 (Windows access),
  D2 (own protocol engine or `mtp-rs`), D3 (ADB fast path and its key). See design.
- `engine`: an `mtp` job lane (one session per phone), device discovery for USB phones,
  hot-plug events; `ui`: Devices entries, phone-specific messages and progress.
- `docs/architecture.md` (dependency table, lanes), `deny.toml` if licences require it,
  `CHANGELOG.md`.
- Tests need a fake MTP device (in-process responder) for CI; real-phone benchmarks are manual.
