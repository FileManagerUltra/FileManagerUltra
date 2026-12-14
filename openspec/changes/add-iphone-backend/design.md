## Context

An iPhone on USB offers two views:

- **PTP camera**: `DCIM` only, read-only. Windows shows this without Apple software. Not enough
  for a file manager; not used by this change except as a hint ("install Apple Devices for full
  access") when it is the only thing present.
- **usbmux**: a multiplexed channel to services on the phone. The host talks to `usbmuxd`
  (a daemon on Linux, part of macOS, "Apple Mobile Device Service" on Windows, reached on
  `127.0.0.1:27015`). Through it: **lockdownd** (pairing, TLS session, service start), then
  **AFC** (Apple File Conduit: file operations in the media area) and **house_arrest**
  (vends an AFC connection into one app's Documents folder).

Pairing: the first time, the phone asks "Trust This Computer?"; the host keeps a **pairing
record** (host certificate and private key, phone certificate, host id). Every later session
uses it to start TLS with lockdownd. The record is a secret.

## Goals / Non-Goals

Goals: browse, copy both ways, delete, rename and create folders in the media area and in apps'
shared Documents; parallel transfers; clear messages for trust, lock and missing usbmuxd.

Non-goals: importing into the Photos library (files copied into `DCIM` do not appear in Photos),
iCloud Drive, other apps' private data, backups, jailbroken file systems, Wi-Fi sync.

## Decisions

### D1. Protocol stack: `idevice` or our own (user decision)

`idevice` is a pure-Rust implementation of usbmuxd, lockdown (TLS) and AFC. Using it is fast to
start; check its AFC completeness and that its TLS stack is acceptable (rustls preferred).
Writing our own (usbmux framing, lockdown plists over TLS, AFC packets: each small) gives the
same control over the transfer pipeline as the Android engine. Recommendation: start with
`idevice` behind our own `Transport`/`Vfs` layer and replace pieces only where the benchmark
shows a need.

### D2. HEIC previews and thumbnails (user decision)

AFC returns original files; most photos are HEIC (HEVC inside). There is no mature pure-Rust
HEVC decoder. Options: a C decoder (libheif + libde265) behind a feature, as an approved
exception like tree-sitter; the OS decoder (Windows Imaging Component with the HEVC extension,
macOS ImageIO, needs FFI); or no HEIC previews (copies work, previews show "HEIC preview not
supported"). The iPhone's own thumbnails in `PhotoData` are an internal format and not a
dependable alternative. Recommendation: decide together with any HEIC support for local files,
since the need is the same.

### D3. Pairing record (user decision)

Options: reuse the record the platform already keeps (macOS and Apple's Windows software store
one per device; Linux `usbmuxd` stores them in `/var/lib/lockdown`), reading it only when the
user allows it; or pair ourselves and keep our record in the OS keychain. Never on disk in our
own files, never in logs or errors. Recommendation: reuse the platform record where readable,
keychain otherwise.

### 4. Speed

- **Parallel connections**: one AFC connection per transfer worker (start with 4, tuned by the
  benchmark); small files spread across them, large files one per connection.
- **Large reads/writes**: AFC read/write packets of 1 MiB or more, a bounded buffer pool, disk
  I/O on its own thread so TLS, USB and disk overlap.
- **Listings**: one directory read per folder, then file info per entry in parallel across
  connections (AFC has no bulk-attributes call).
- **Benchmark**: `cargo xtask bench ios` (manual, real iPhone): large file each way, 2 000 small
  files, 10 000-photo listing, thumbnail grid; compared with Explorer's camera view (Windows,
  read only) and `ifuse` (Linux). Release gate as for Android.

### 5. Paths

`ios://<device-key>/media/<path>` and `ios://<device-key>/apps/<bundle-id>/<path>`, where
`device-key` is a hash of the device's UDID (not shown, not a secret but kept out of logs).

## Risks / Trade-offs

- Windows needs Apple's software; without it only a hint is possible.
- iOS updates change lockdown details; a maintained crate (D1) absorbs some of that.
- HEIC (D2) may need a non-Rust dependency.
- Pairing (D3) touches secrets: the most sensitive part of the change.

## Open Questions

- D1, D2, D3.
- Whether to offer a read-only PTP fallback for photos when usbmuxd is missing.
