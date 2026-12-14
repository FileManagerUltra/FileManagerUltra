## Decisions taken (2026-12-14)

D1b (own `fm-winmtp` crate, `unsafe` in one module), D2b (own protocol engine on nusb),
D3b (ADB key generated in memory per app session, never stored). Sections below keep the
options for the record.

## Context

MTP (Media Transfer Protocol) is PTP with extensions. The host sends one operation at a time
over a USB bulk-out endpoint (command container, optional data phase), the phone answers on
bulk-in (optional data phase, then a response container); events arrive on an interrupt
endpoint. Objects are addressed by 32-bit handles, not paths. One session per device; one
transaction at a time in that session. Android's MTP server (MtpServer in AOSP) adds 64-bit
partial reads (`GetPartialObject64`, 0x95C1), partial writes (`SendPartialObject` 0x95C2,
`TruncateObject` 0x95C3, `BeginEditObject`/`EndEditObject` 0x95C4/5).

How each OS exposes the phone:

- **Linux**: no kernel driver binds the MTP interface; user space claims it through usbfs
  (libmtp and GVFS do this). Only one program can hold it: if GVFS has mounted the phone, the
  interface is busy.
- **macOS**: no system driver claims it either (Android File Transfer did, when running).
- **Windows**: the class driver (`WpdMtp`, user mode, with WinUSB as lower filter) owns the
  interface and exposes it through the Windows Portable Devices (WPD) COM API, which Explorer
  uses. A WinUSB-only library (nusb) cannot open it without replacing the driver (Zadig),
  which we will not ask users to do. The ADB interface, by contrast, is bound to WinUSB and is
  reachable from nusb without any FFI in our code.

Existing work: `mtp-rs` (pure-Rust MTP on nusb; Linux/macOS over USB, Windows through a WPD
COM backend in the crate; used in production by a macOS file manager). `mtpkit` (pure Rust,
macOS/Linux only).

## Goals / Non-Goals

Goals: every `Vfs` operation on phones on all three OSes; copy speed at the limit of what the
phone can serve, measurably faster than Explorer and GVFS; listings of 10 000-file DCIM folders
in seconds; never block the UI; cancel without unplugging; hostile or buggy device data never
crashes or escapes.

Non-goals: MTPZ (DRM players), playlists and media-library metadata editing, camera control
over PTP, Wi-Fi MTP, iPhones (they do not speak MTP for files; a separate change).

## Decisions

### 1. One crate, a protocol engine with transports

`fm-fs-mtp` holds: the container codec (pure, fuzzed), the session/transaction engine, an
object tree cache, the `Vfs` impl, and transports behind one trait:

```text
trait Transport { send(command, data stream) ; receive(response, data sink) ; cancel ; events }
  UsbTransport      nusb bulk/interrupt endpoints      Linux, macOS
  PortableDevices   Windows WPD                        Windows (D1)
  Adb               ADB over nusb (WinUSB on Windows)  all, optional fast path (D3)
```

The `Vfs` and everything above it never see which transport is used.

### 2. Windows access (decision D1, needs the user)

Phones on Windows are only reachable through WPD (COM). Options:

- **D1a** Use `mtp-rs`'s WPD backend: the FFI lives in a dependency, our code stays
  `unsafe`-free (like `cpal`, `accesskit`, `souvlaki`). Needs approval as a dependency-FFI
  exception. Its speed is bounded by what it exposes.
- **D1b** Our own `fm-winmtp` crate with `unsafe` allowed in one module, like `fm-winsec`:
  full control of buffer sizes (`WPD_RESOURCE_ATTRIBUTE_OPTIMAL_READ_BUFFER_SIZE`), bulk
  property reads (`IPortableDevicePropertiesBulk`) for fast listings, stream reuse. Needs an
  `unsafe` exception (no safe alternative exists).

Recommendation: **D1b**. Listing speed on Windows depends on the bulk-properties API and the
transfer buffer size, and both need direct control; the surface is small (open device,
enumerate, properties in bulk, read/write streams, delete, rename) and fits one module.

### 3. Speed (the core of this change)

Where MTP time goes, and what we do about each:

1. **Bus idle between USB transfers.** A data phase is split into USB transfers; if the host
   submits one, waits, then submits the next, the bus idles for a round trip each time.
   → Keep **several large transfers in flight** (nusb transfer queues): e.g. 4 × 1 MiB reads
   queued, refilled as each completes, sized to multiples of the endpoint's max packet size so
   the device never short-packets mid-stream. Tune per phone with the benchmark (§8).
2. **Host disk I/O in series with USB I/O.** → A **double-buffered pipeline**: USB completions
   hand filled buffers to a writer thread (and a reader thread prefetches the next buffers for
   uploads), so disk and bus run at the same time. Buffers come from a fixed pool: no
   allocation per chunk, memory bounded.
3. **Per-object round trips in listings.** Listing a folder the naive way costs
   1 + N transactions (`GetObjectHandles`, then `GetObjectInfo` per file); for 10 000 photos
   that is 10 001 round trips. → Use **`GetObjectPropList`** (0x9805) with all properties for
   the folder's children in **one transaction** where the phone supports it (Android does for
   depth 0 per object; probe supported operations at session open and pick the fastest
   available form), falling back to the per-object path only when it is missing. On Windows,
   `IPortableDevicePropertiesBulk` does the same.
4. **Per-file overhead in copies.** Each upload is `SendObjectInfo` + `SendObject`; each
   download `GetObject`. → Never add extra transactions: take the new handle from the
   `SendObjectInfo` response instead of re-listing; answer conflict checks from the cached
   listing of the target folder (one listing per folder, not one stat per file); create folders
   once; **prefetch** the next file's first buffers from disk while the current one is still on
   the bus.
5. **Large files.** → One `GetObject`/`SendObject` per file (a single data phase streams the
   whole file at full rate). Ranged access (`GetPartialObject64`) is used only where needed:
   previews, media seeking, resume after an interrupted copy.
6. **Thumbnail grid.** Downloading whole photos to make thumbnails is the slowest possible
   path. → **`GetThumb`** (0x100A) returns the phone's own small JPEG; full reads only when the
   user opens the file. Thumbnails queue behind user-started copies, never in front.
7. **Many small files.** MTP cannot overlap transactions, so per-file latency adds up. → With
   the ADB fast path (D3), a folder of many small files goes as **one tar stream**
   (`tar` on the phone, unpacked as it arrives) and large files go over **parallel sync
   streams**; ADB sync v2 compression is used when the phone supports it and the data
   compresses. Without ADB: order small files to keep the single pipe busy and report the rate
   honestly.
8. **Measured, not assumed.** `cargo xtask bench mtp` (manual, real phone) measures: MB/s
   for one 2 GiB file each way, files/s for 2 000 × 50 KiB, listing time for a 10 000-file
   folder, thumbnail-grid time for 500 photos; the same set is timed with Explorer (Windows)
   and GVFS (`gio copy`, Linux). Release gate: never slower than those on any measure, and the
   large-file rate within 10 % of the phone's best observed MTP rate. Results go in the dev log
   per phone model.

### 4. Protocol engine: own or `mtp-rs` (decision D2)

- **D2a** Use `mtp-rs` for the USB transport and protocol. Fast to start; tuning queued
  transfers, buffer pools and the prop-list listing depends on what it exposes or accepts
  upstream.
- **D2b** Our own engine on nusb (the codec, session, transaction state machine: a few
  thousand lines), written for the pipeline in §3 from the start.

Recommendation: **D2b**, because speed is the main requirement and the hot paths (queued
transfers, buffer pool, overlapped disk I/O, prop-list listings, cancel) are exactly the parts
we need to own. `mtp-rs` stays useful as a reference and a second implementation to compare
against in tests.

### 5. ADB fast path (decision D3)

ADB needs USB debugging turned on and a per-computer RSA key that the phone has approved. The
key is a private key, and **"secrets never touch disk"** applies. Options:

- **D3a** Store the key in the OS keychain (Secret Service, Windows Credential Manager, macOS
  Keychain) through a pure-Rust keyring client; the phone remembers the computer.
- **D3b** Generate a key per app session in memory only; the phone asks "Allow USB debugging?"
  each time the app starts.
- **D3c** Leave ADB out of this change.

Recommendation: **D3b** first (no new secret storage; a tap per session), D3a later if people
use it. ADB is never used unless the user turned debugging on and switches the fast path on
per phone.

### 6. Paths, handles and caching

`mtp://<device-key>/<storage-name>/<path>` where `device-key` is a stable, non-secret id
(USB vendor/product + serial, hashed). The backend keeps a path → handle cache per session,
filled by listings, invalidated by MTP events (`ObjectAdded`, `ObjectRemoved`,
`ObjectInfoChanged`) and by our own operations. Names that cannot be represented locally go
through the existing `validate_name`/`windows_safe_name` rules.

### 7. Concurrency and cancel

One `mtp` job lane per phone with one worker (MTP is one transaction at a time). Listings are
not starved by a long copy: very large `GetObject`s are cut into 256 MiB `GetPartialObject64`
ranges so a folder listing can go between them (one extra round trip per 256 MiB: under 0.1 %
cost). Cancel uses the PTP class request `Cancel` (0x64) and then drains the endpoint, so the
session stays usable; an interrupted upload leaves no partial file on the phone (deleted, or
truncated and removed).

### 8. Device quirks

Locked screen (storage list empty or `DeviceBusy`): "Unlock your phone to allow access", retried
when the phone reports storage added. Interface held by another program: name it where
possible ("GVFS has this phone open: close it in Files, or let FileManagerUltra take it")
with an action to release the GVFS mount on Linux. Phones that reject writes in the storage
root: report it and suggest a folder. Known stall on Windows after the phone's media scan:
show progress as "waiting for the phone" instead of looking hung.

## Risks / Trade-offs

- Own protocol engine is more code to maintain → mitigated by a pure codec with fuzz tests, an
  in-process fake device used by every test, and `mtp-rs` as a cross-check.
- Windows `unsafe` module (D1b) → kept to one module with `SAFETY:` comments, like
  `fm-winsec`; COM objects wrapped in owning types; no raw pointers leave the module.
- Phone MTP servers differ (Samsung, Xiaomi, older Android) → quirk table keyed by vendor,
  real-device test matrix in the dev log.
- ADB key choice (D3) affects how often the phone asks; D3b is the cautious start.

## Open Questions

- D1, D2, D3 above (user decisions).
- Whether to show the phone's thumbnails in the Files listing too (the same `GetThumb`).
