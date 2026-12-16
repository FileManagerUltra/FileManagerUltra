## 0. Decisions (user)

- [x] 0.1 D1 Windows access: own WPD crate (`fm-winmtp`) with a scoped `unsafe` module (user-approved 2026-12-14)
- [x] 0.2 D2 Protocol engine: own, on nusb (user-approved 2026-12-14)
- [x] 0.3 D3 ADB fast path: in-memory key per app session, never stored (user-approved 2026-12-14)

## 1. Protocol core

- [ ] 1.1 Container codec (pure): command, data, response, event; PTP datasets (DeviceInfo, StorageInfo, ObjectInfo, property lists); fuzz targets
- [ ] 1.2 Session engine: open/close, transaction ids, operation probe, quirk table, cancel and drain (done except the quirk table, which waits for real phones)
- [x] 1.3 In-process fake device (responder over a channel transport) with fault injection; used by every test
- [ ] 1.4 USB transport on nusb: interface discovery by class, queued bulk transfers, interrupt events, busy/held detection (done except interrupt events; needs a run against a real phone)

## 2. Vfs

- [x] 2.1 `mtp://` URIs, device keys, path → handle cache with event invalidation
- [x] 2.2 read_dir (prop list / bulk, fallback), stat, space
- [x] 2.3 open_read / open_read_at (single data phase; partial ranges), streaming with the buffer pool and writer thread
- [x] 2.4 open_write (SendObjectInfo + SendObject, handle from response), create_dir, remove, rename/move; no partial files on cancel
- [x] 2.5 Thumbnails via GetThumb into the existing thumbnail pipeline (new `Vfs::thumbnail`, used by `fm_content::thumbs::make_as` for remote photos and videos)

## 3. Platforms

- [ ] 3.1 Linux: GVFS-held detection and take-over action
- [ ] 3.2 macOS: discovery and transport checks
- [ ] 3.3 Windows transport per D1, with bulk-property listings and optimal buffer sizes (`fm-winmtp` with `unsafe` only in `com.rs`, the `wpd` adapter behind the new `device::Device` trait, device-suggested buffer sizes; compiles and passes clippy for Windows. listings read every child's properties in one queued bulk request, falling back to one read per object when the phone lacks bulk support; a reader or unfinished writer dropped mid-transfer interrupts the phone's pending call (`IPortableDevice::Cancel`), aimed only at its own transfer; a watchdog stops transfers whose phone moves no data for a minute (time waiting on our side excluded), and a per-phone watchdog does the same for listings, small reads, spooled writes and every other call, fed by progress reported from inside WPD calls. Still open: a run against the Pixel 7)

## 4. Engine and UI

- [ ] 4.1 Device discovery and hot-plug for phones; Devices entries per storage (phones listed by the Devices scan, every 2 s while focused; storages are the phone's folders; unplug drops the session. Native hot-plug events not yet)
- [ ] 4.2 `mtp` lane per phone; listings between long-read parts (lanes `Mtp`/`BulkMtp` added and long reads split into 256 MiB parts; one lane for all phones so far)
- [ ] 4.3 Messages: locked, held by another program, disconnected, read-only storage, Windows "waiting for the phone"
- [ ] 4.4 AccessKit names for phone entries; Orca check

## 5. ADB fast path (per D3)

- [ ] 5.1 ADB transport over nusb (auth, streams), sync v2 with compression (done: messages, in-memory session key with Android's public-key format, handshake with sign/offer/prompt, streams with flow control, sync stat/list in v1 and v2, recv/send in v1 with packed writes and no partial files on failure or cancel, ADB interface discovery on nusb, fake phone. Still open: sync v2 send/recv with compression, which needs codecs (brotli is in the tree; lz4/zstd encoders are not), and a run against a real phone)
- [ ] 5.2 Tar streaming for many small files; parallel streams for large ones; per-phone switch (done: per-phone switch remembered by device key, background connect after the switch and on every Devices scan that lists the phone, the main storage served over ADB for listings, stat, whole-file reads, writes with replace through a temporary name, folders, moves and removals, MTP for thumbnails, space, mid-file reads and other storages, read-only fallback to MTP, Devices switch with state for screen readers. Windows real-phone run 2026-12-15 on a Pixel 7: listings, 1 GB and 4.6 GB reads at about 38 MB/s with matching hashes, writes, safe replace, hostile names, unplug and reconnect all pass; fixed after it: a composite phone keyed by its real serial, files over 4 GiB refused over WPD and read over ADB, also from the middle (retest 2077436: all pass, no driver crash; the listing wait did not reproduce with the real connector); a USB hiccup while connecting is tried again on the next scan. Streams share the connection (2026-12-15): each request opens its own stream and holds the connection for one message at a time, so listings, stat and small reads go between the payloads of a long transfer and transfers run side by side; sessions close their stream when dropped. Windows run of 568be06 (2026-12-16): listings during a 4.6 GB read under 1 s, drops clean; fixed after it: callers take the connection in FIFO turns (a plain lock let a read starve an upload and delay listings), a second connect waits for the first one's outcome instead of reporting On, a lost connection names its cause; a phone's answer left from an earlier program is discarded before the handshake (it faked a connection after a late Allow tap); ADB reads ask USB for exactly the message length (a message ending on a 512-byte packet boundary stalled the photo copy, file 69 of 250, payload 205 × 512). Real-phone numbers: two reads at once 39.7 MB/s total (one alone 37.4): one copy over several streams is not worth it; read plus upload 20 + 23.5 MB/s; MTP photos 10.8 files/s, 33 MB/s, 4 threads over WPD much worse (4 files/s). Windows run of 0eb040d: 250 photos over ADB 11 files/s (34 MB/s, level with MTP: the link is the limit), upload 9.4 files/s, no stall; unplug fails in under 0.1 s, replug reconnects. After it: a failed transfer of an unplugged phone reads as disconnected; a permanently deleted folder goes in one step where the backend offers it (Vfs::remove_tree; ADB `rm -rf`, never the storage). Linux own-MTP timing (Pixel 7, USB 2): listings asked every property, so Android looked each file up in its media database: now one GetObjectPropList per needed property (Camera 1889 entries 11.5 s → 5–7 s); the folder cache is kept up to date by our own changes and a listing is trusted for 10 s, so a copy no longer lists the growing folder twice per file (250 photos to the phone 3.1 → 6.1 files/s); a folder deletes in one DeleteObject where the session offers it (250 photos 50.7 s → 4.6 s); on Windows WPD deletes the folder with PORTABLE_DEVICE_DELETE_WITH_RECURSION (item by item took 26 s). A phone held by another program names it (Linux: the process holding its /dev/bus/usb node; GNOME Files, KDE, adb by name) and, while fast transfers are off, says to turn them on; with them on, the main storage is served over ADB beside gvfs (root shows it alone, as "Internal shared storage" when MTP cannot name it); checked on the Pixel 7 with gvfsd-mtp holding it. Opening a phone gvfsd-mtp holds now asks GNOME to unmount it (`gio mount -u` on the mount whose URI ends in the serial, no shell, 10 s limit) and claims it as soon as it comes back from the reset that follows (polled every 25 ms for 5 s; the app wins in 0.6–0.9 s, 3 of 3 on the Pixel 7; GNOME does not remount while the app holds it). Phones are keyed by vendor + serial (the product id changes with the USB mode), so charge-only + debug phones are listed (from their ADB interface) and served by the fast path, with a message naming the two ways in while it is off (checked on the Pixel 7). A phone that stopped responding is USB-reset at its next use (nusb Device::reset; not on Windows), and a phone preview that times out says the phone did not send the file. Phones get Release instead of a dead Dismount (`devices.release`, Go › Devices › Release Phone): refused while a copy uses the phone; panes leave it; MTP session and ADB link close (fast path Released until the phone is used again); a phone taken from GNOME is `gio mount`ed again. Still open: tar streaming, splitting one copy job over several streams and copying several photos at once (photos, many 2–5 MB files, are the priority; measure a real photo folder), an Orca check)

## 6. Speed and wrap-up

- [ ] 6.1 `cargo xtask bench mtp`; baselines with Explorer and GVFS on the Pixel 7; tune transfer sizes and queue depth
- [ ] 6.2 Security tests (hostile device), fuzz run, layers/brand/deny, `docs/architecture.md` dependency table
- [ ] 6.3 CHANGELOG, devlog with per-phone numbers
