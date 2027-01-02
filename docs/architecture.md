# Architecture

**FileManagerUltra** is a cross-platform (Linux, macOS, Windows), multi-pane file manager written in **Rust only**: native `eframe`/egui UI, no webview, no Electron, no Tauri. Panes split arbitrarily; every pane owns a file tree and a file listing; files drag between panes (and onto tree nodes). Local volumes, mounted network shares, in-app SMB and SSH/SFTP all sit behind one virtual filesystem trait.

This document is the source of truth for the crate map, layering, data model, concurrency model and the drag-and-drop contract. Design decisions that change any of those get a section here in the same change.

---

## 1. Goals and non-goals

**Goals (v1)**

- Unlimited split panes (horizontal/vertical, recursive), each with a file tree + listing.
- **Any pane can browse a remote.** Local drives, mounted shares, in-app SMB and an **SFTP client**: point a pane at `sftp://user@host/...` (or `smb://server/share`) and its file tree and listing fill from that backend, exactly as for local files. One `Vfs` trait underneath — the pane never knows the difference.
- Drag & drop between panes: drop targets are *tree nodes*, *tree background*, *listing rows* and *listing background*; modifier semantics Ctrl = copy, Shift = move.
- File operations (copy/move/rename/mkdir/delete) as background jobs with progress and cancel.
- Delete goes to the platform trash, with undo.
- Live directory updates via filesystem notifications.
- Commander-style shortcuts (F5 copy, F6 move, F7 mkdir, F8 delete, Shift+F7 new file, Ctrl+, preferences, Ctrl+L edit path, Tab = swap panes; symlinks are recreated, never followed, with optional re-targeting).

**Non-goals (v1)**

- Archive browse/extract, dual-pane-only mode, plugins. (Image preview, workspace tabs and Find Files with content search have since landed.)
- CLI, JSON control channel and MCP — *the command registry exists from day one* (the UI dispatches through it), but the automation crates are a later change. Nothing else may bypass the registry.

---

## 2. Golden rules

These apply to every crate. They are checked in review and by CI (`cargo xtask layers`, `cargo clippy`).

1. **Never crash.** Non-test code contains no `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!`, `unreachable!` — errors propagate as `FmError` with `?`. A malformed filename, a vanished file mid-copy, an unreachable SMB server, a full disk or a 0-byte write must produce a user-visible error, never a panic. Unimplemented backends return `FmError::Unsupported`.
2. **No `unsafe` in our code.** `unsafe_code = "forbid"` workspace-wide. No FFI: the SMB backend is the pure-Rust `smb` crate. Exceptions: `fm-wayland` (two `unsafe` calls adopting winit's Wayland display; roadmap priority 1 to remove) `fm-winout` (the Windows OLE drag source and the pointer position of a drop, `unsafe` confined to `ole.rs` and `ole/remote.rs`) `fm-macout` (the macOS drag source, `unsafe` confined to `appkit.rs`) and `fm-winsec` (Windows owner/group/DACL read and write for file attributes, `unsafe` confined to `sd.rs`; descriptors are size-capped, validated in safe code first and treated as opaque blobs).
3. **Everything user-visible is a command.** New behaviour = a `CommandSpec` in `crates/engine/src/*_cmds.rs`, registered in `commands.rs`, with id, label, menu path, shortcut, params doc, `enabled` and `run`, plus tests. The UI never performs file operations directly.
4. **The UI is thin.** `crates/ui` holds widgets and view state only. It reads `Session` state and dispatches commands; no `std::fs` calls, no job spawning.
5. **The UI thread never blocks on I/O.** Every filesystem call runs on a worker (see §7). A 40 GiB copy across a slow SMB link must not drop a frame.
6. **Tests are the gate.** Every change ships tests. Backends get tempdir integration tests; `engine` gets adversarial-input tests over every command; `ui` gets `egui_kittest` snapshots for pane/tree/listing states.
7. **Input is hostile.** Filenames, remote directory listings, drop payloads and command params are attacker-controlled: bounds-check, cap allocation sizes, never index without `get()`.

---

## 3. Workspace and layers

```text
crates/
  brand        L0  the single place where the product name/ids live (rename story, §5)
  vfs          L0  VfsUri, Entry, Vfs trait, VfsError, VfsRegistry (pure data, no I/O impl)
  fs-local     L0  local + mounted-volume backend (std::fs, notify hooks)
  fs-smb       L0  in-app SMB backend (pure-Rust `smb` crate)
  discovery    L0  LAN discovery (mDNS, WS-Discovery) + the virtual `network:///` folder
  fs-sftp      L0  SSH/SFTP backend (russh + russh-sftp, owns its tokio runtime)
  git          L0  read-only git status, blobs and the line/word diff model (gix + similar, no git binary)
  ops          L1  copy/move/delete/mkdir/rename pipelines: streaming, conflicts, progress
  media        L1  shared audio decode, bounded PCM pipeline, clock and native output
  editor       L1  text editor core: rope buffer, undo, encodings, find, tree-sitter colouring
  layout       L2  pane tree (recursive splits), per-pane history/bookmarks/selection
  engine       L3  Session, command registry, job scheduler, watchers, dir cache
  ui           L4  egui widgets: file tree, virtualized listing, pane chrome, dialogs
  testkit      L0  in-memory Vfs, temp-tree builders, command fuzzing helpers
apps/
  fm-app       L5  eframe shell: window, menus, shortcut routing, theming
xtask/                layers | brand-check | ci | hooks | mess | bench
docs/  AGENTS.md  openspec/  log/devlog.md
```

**Layering is enforced by `cargo xtask layers`.** A crate may depend only on equal-or-lower layers, and only through the workspace path dependencies declared in the root `Cargo.toml`. New crates must be registered in `xtask/src/layers.rs`. Nothing above L3 may contain filesystem logic; nothing below L4 may name an egui type.

Dependency direction in one line: **`vfs` knows nothing, backends know `vfs`, `ops` knows backends only through `Vfs`, `engine` orchestrates, `ui` observes `engine`, `fm-app` wires them.**

### Shared audio foundation (`add-media-pane`, archived 2026-11-15)

`fm-media` (L1) decodes local audio with Symphonia on a dedicated worker and
outputs through cpal's safe API. Native FFI inside cpal and ALSA development
headers on Linux are an approved dependency exception; workspace code still
forbids unsafe code. File probing and device initialization never run in a frame.
The worker maps channels and resamples once with Rubato, then writes interleaved
f32 PCM to a lock-free, bounded single-producer/single-consumer ring. Device
callbacks neither allocate nor take locks: they apply preamp/volume/mute and a
soft limiter, emit silence on underrun, and update a sample-driven clock.

Content-pane audio metadata and bounded cover art are read on its existing job lane.
Its `AudioState` owns a non-blocking `AudioPlayer` handle: selection changes,
pane closure and workspace changes cancel playback. Audio is quiet by default;
`content.audio.*` commands and `prefs.set`'s `content_audio_autoplay` setting drive
the controls. Starting audio or video in a Content pane pauses the other Content players.
Video autoplay remains on by default and can be disabled in Preferences.
The Media and Content panes share their transport widgets (icon buttons, seek bar,
volume) in `fm-ui`'s `player_controls`; the Content pane shows them as a framed card above
the cover art. The Media equalizer is a persistent window (not a menu) so choosing
a preset never dismisses it.

The Content video coordinator owns both ffmpeg children off-thread: fixed-cadence
RGBA frames and native-rate s16le PCM (converted to f32 before the same Rubato
pipeline). Only two blocks per pipe, one pending block and one displayed frame
are retained. It holds future frames and replaces late ones against the sink's
sample clock, independently of UI polling; silent videos use a monotonic clock.
Delayed soundtracks retain their leading silence, including after seeks. A
missing output device produces a silent-video hint; failed or stalled decoders
produce errors (10 s no-progress budget). Pause/seek/selection cancellation and
child reaping run on the coordinator, never a rendering frame. Normal app exit
cancels and awaits all current/replaced video workers with a bounded shutdown
wait.

Media audio extras live in `fm-media` (`eq.rs`, gapless hand-over in `player.rs`)
and `engine/src/media_audio_cmds.rs`. The equalizer and fade run in the output
callback through the shared `Gain` (so video soundtracks get them too); the player
worker pre-opens the armed next item and continues on the same sink, reporting the
change with `PlaybackStatus.token`, which the session turns into a queue advance.
A-B loop and sleep timer are tick-driven session state.

The session-owned `MediaSession` now plays local audio independently of Files
selection, with a bounded `fm-media::Queue`, transport/queue commands, metadata,
background cover-art decoding and a virtualized queue view. `AudioOwner` pauses
Media when Content audio/video starts and vice versa; a late completion from a
paused owner cannot restart it. Finished items auto-advance through shuffle/repeat;
failed items bypass repeat-one and stop after one wholly failed queue cycle.
Closing the pane retains the queue and, by default, audio playback, with a
status-bar Stop control. `media_background_audio` disables that behavior.
The local audio queue, current index, volume, shuffle and repeat are restored
paused from bounded owner-only state. File validation and atomic saves use the
local job lane; startup edits take precedence over a delayed restore, and missing
items are skipped with a notice. Unsupported remote entries are not persisted.
`media_spool` downloads remote (SFTP/SMB) items through their job lane into the
owner-only temp folder (at most 3 kept, size cap, progress, cancel, cleanup) before
playback; remote items are never persisted. `media_track_cmds` selects audio and
subtitle tracks; `media_fullscreen_cmds` owns pane fullscreen (layout untouched) and
the independent `window.fullscreen` flag, which `fm-app` forwards to the viewport
without overwriting saved geometry. `fm-ui::media_keys` maps bare keys to commands.
`media_playlist_cmds` loads bounded local M3U/M3U8/PLS on the local lane, reporting
skipped URLs, missing items and unsupported media without exposing credentials.
Imports append without starting playback; export snapshots the queue to a new
owner-only M3U8 through an atomic no-clobber temporary file.
`media_source_cmds` expands local folder children in natural name order without
recursion. Media drops never copy/move files: a drop on the player area uses Play
semantics (`media.drop` with `play: true`), a drop on the playlist inserts at the
hovered slot without starting playback (unless `media_autoplay_on_add`). `fm-ui`
publishes the player and playlist rects as temp data so `dnd::finish_media` and
`fm-app`'s OS drops pick the zone from the pointer position. Delayed imports refuse to replace concurrent queue
edits; command and input caps also bound folder scans and queue growth.
`media_entry_cmds` resolves Files selections or explicit Content panes for local
audio/video actions. Add appends; Play next inserts after current with priority over
shuffle/history/repeat-one; Play inserts there and starts immediately. Queue
edits remap playback/history/pending and UI selection indices, retaining all
existing items until explicit removal. Content Play transfers its position and
stops its decoder; Add/Play next leave playback unchanged. Folder context actions
retain their explicit target; Content Play folder uses the media file's parent.
Media video reuses `VideoState` and the shared ffmpeg player/clock. Cancellable
ffprobe jobs on the local lane load metadata without decoding a poster; dropping
a pending request cancels its probe and discards stale results. A shared texture
helper retains just the latest displayed frame per view. Fit commands bucket
decode sizes; paused frame steps decode one still without opening audio output.
The existing transport, gain, ownership and bounded error/auto-advance paths
serve both media types. Closing/switching the pane or changing to a workspace
without Media cancels video regardless of the background-audio preference.
`media.speed` adjusts video playback from 0.5× to 3× in 0.05× steps. The shared
player applies ffmpeg's pitch-preserving `atempo` chain to the soundtrack and
scales frame deadlines and reported position against its output clock; silent
video uses the same speed-scaled monotonic clock. Audio items stretch in-process:
`fm-media::stretch` (WSOLA: 30 ms Hann frames at 50% overlap, a ±12 ms coarse-to-fine
similarity search on a mono mix) runs after the resampler at the device rate. The
worker keeps one speed per segment; `AudioPlayer::set_speed` makes it restart the
segment at the current position, like a seek, and the reported position is
`start + played × speed`, so everything above it stays in media time. At 1× no
stretcher runs. `MediaSession::speed_for_current` picks an audiobook's remembered
speed (`ItemState::speed`) or the session speed.

Formats Symphonia cannot read fall back to `fm-media::ffmpeg_decoder`: `ffprobe`
for format and tags (10 s deadline), then an `ffmpeg` child piping f32 PCM through a
bounded channel (20 s without data counts as hung). Both run with an absolute
path, `-protocol_whitelist file`, no shell and no stdin, and the child is killed and
reaped on seek, stop and drop. Tools are located through `set_tool_locator`, which
the app registers so the managed Windows download (`ffmpeg_install`) is found too.

The queue groups items into playlist folders (`Queue::item_group`, always
contiguous runs). A locked folder (the default for folders added from disk) never
gains, loses or reorders items; Play/Play next while inside one inserts after it.
`media_group_cmds` edits folders; `media_book`/`media_resume` detect audiobooks and
keep bounded resume points, bookmarks and finished marks per book or folder in
owner-only state. Subtitles are parsed in `fm-media::subtitle` (SRT, WebVTT,
ASS/SSA as styled text, capped size and cue count); embedded tracks are extracted
by a capped, cancellable ffmpeg subprocess (`fm-content::subtitles`). DVD `.iso`
images are read in place by `fm-content::dvd_iso` (bounded directory reads, range
checks) and fed to ffmpeg through `subfile` over the `file` protocol.

`media_open_cmds` applies the per-kind "open audio/video with" preference on
activation and offers the one-time Activity hint. Every insert path sets
`MediaState::reveal { start, len, seq }`; each Media pane consumes a new `seq` once to
select and scroll to the added rows. The player's right-click menu (`fm-ui::media`)
only dispatches existing `media.*` commands. `fm-ui::media_keys` takes only keys it
acts on and none while a popup is open, so menus keep Esc and the arrows.

`fm-app::media_controls` connects the session to the OS media controls through
`souvlaki` (MPRIS over zbus, SMTC with the main window handle, Now Playing). A
backend registers while an item plays or is paused mid-item and is dropped when
playback ends; a failed registration is logged once per playback. OS events arrive on
souvlaki's thread, wake the UI and are dispatched from the frame loop as `media.*`
commands only (Play resumes through `media.toggle`, so it never plays a Files
selection); open-URI, raise and quit requests are ignored. Metadata is sent on
change and the position once a second while playing. Cover art goes out as a
`file://` URL to `media_cover_file`'s re-encoded PNG.

---

## 4. Core data model

### 4.1 `VfsUri`

One path type for every backend, so a drop payload never cares where a file lives.

```rust
pub enum Scheme { File, Smb, Sftp }

pub struct VfsUri {           // serializable, hashable, ordered
    scheme: Scheme,
    authority: Authority,      // host[:port], share, user — empty for File
    path: UriPath,             // always absolute, `/`-normalized, no `.`/`..`
}
```

- `VfsUri::join`, `.parent()`, `.file_name()`, `.is_ancestor_of()` — all pure and total (return `Option`/`Result`, never panic).
- Display form doubles as the address bar: `file:///home/x`, `smb://server/share/dir`, `sftp://user@host:22/abs/path`.
- Windows drive letters normalize to `file:///C:/...` internally and display as `C:\` in the UI; UNC paths are `file:///server/share/...`. `VfsUri::local_path()` (`fm_vfs::native_path`) is the only uri → OS-path conversion. On Windows `file:///` is **This PC**: `fs-local` lists the existing drive roots there (A:–Z:), it has no OS path, and Up from a drive root returns to it.

### 4.2 `Entry`

```rust
pub struct Entry {
    pub uri: VfsUri,
    pub name: String,
    pub kind: EntryKind,        // File | Dir | Symlink { target } | Other
    pub size: Option<u64>,      // None when the backend cannot answer cheaply
    pub modified: Option<SystemTime>,
    pub permissions: Option<Permissions>,
    pub meta: EntryMeta,        // created, accessed, uid/gid, owner/group, attributes
}
```

`EntryMeta` carries what a backend learns for free while listing (local Unix: times, uid/gid and
names from a cached `/etc/passwd`/`/etc/group`; Windows and SMB: times and attribute bits; SFTP:
accessed, ids and names from the long listing). Names pass `fm_vfs::display_text` (control and
bidi characters dropped, capped).

Names come from the filesystem verbatim when a `VfsUri` can carry them. A local name with a
control character, or one that is not valid UTF-8, cannot: `fs-local` still lists it (nothing
may hide from the listing) with `EntryMeta::unusable` set and an escaped label
(`fm_vfs::escaped_name`: `\n`, `\e`, `\u{…}`, `\xNN`). Such a row's uri only identifies it:
`file_cmds::selection_uris` leaves it out of every command and drag, property reads and the
Content preview skip it, and the listing gives it no context menu, drag, drop or open.

Fonts: egui's faces plus the document reading faces are built in `fm_ui::markdown_fonts`.
`fm_engine::system_fonts` reads at most one installed broad, CJK and symbol face on a
background thread at startup; `fm-app` hands them to `set_system_fallbacks`, which appends
them to every family. Widget tests never load them.

### 4.3 The `Vfs` trait

Blocking by contract: implementations are called **only** from engine workers.

```rust
pub trait Vfs: Send + Sync {
    fn scheme(&self) -> Scheme;
    fn read_dir(&self, uri: &VfsUri) -> Result<Vec<Entry>, FmError>;
    fn stat(&self, uri: &VfsUri) -> Result<Entry, FmError>;
    fn open_read(&self, uri: &VfsUri) -> Result<Box<dyn Read + Send>, FmError>;
    fn open_write(&self, uri: &VfsUri, opts: WriteOpts) -> Result<Box<dyn Write + Send>, FmError>;
    fn create_dir(&self, uri: &VfsUri) -> Result<(), FmError>;
    fn remove(&self, uri: &VfsUri) -> Result<(), FmError>;
    fn rename(&self, from: &VfsUri, to: &VfsUri) -> Result<(), FmError>;   // same-backend move
    fn same_device(&self, a: &VfsUri, b: &VfsUri) -> bool;                  // drives move-vs-copy default
    fn space(&self, uri: &VfsUri) -> Result<Option<SpaceInfo>, FmError>;
    fn writable(&self, uri: &VfsUri) -> Option<bool>;   // default: mode bits from stat
    // … plus defaulted extras: open_read_at, create_symlink, set_permissions, stat_full, set_attrs, attr_caps
}
```

- **`writable`** says whether this user may change an existing file. `fs-local` asks the platform (opens a regular file for writing without creating or truncating it, so ownership, ACLs, the Windows read-only attribute and read-only mounts count); other backends use the mode bits. The editor opens a non-writable file read-only, and `ops::replace_contents` refuses it, since its temp-file-and-rename save would otherwise replace a file the user may not write.

- **Copy across backends** lives in `ops`: stream `open_read` → `open_write` in chunks with progress ticks. Same-scheme moves call `rename` (fast path); cross-scheme moves stream then delete.

  Move eligibility compares the source device with the existing destination
  parent, since the destination name may not exist yet. Eligible directory
  moves use a shallow plan and rename without scanning descendants. If rename
  fails, the bounded recursive copy plan is expanded before copying that tree;
  progress totals grow accordingly. A renamed tree counts as one item and keeps
  its symlink targets unchanged. Existing destinations retain conflict/merge
  handling, and cross-device moves retain copy/verify/delete behavior.
- `VfsRegistry` maps `Scheme -> Arc<dyn Vfs>`; a connect (SMB/SFTP) creates a session-backed instance and registers it.
- Backends are dumb: no caching, no sorting, no watching. That is `engine`'s job.

### 4.4 Backend choices

| Backend | Implementation | Notes |
|---|---|---|
| `fs-local` | `std::fs` + `notify` | Linux `/`, `/media/$USER`, `/mnt`; macOS `/`, `/Volumes`; Windows `A:`–`Z:` + UNC |
| `discovery` | `mdns-sd` (pure Rust, no async runtime); WS-Discovery is a hand-written UDP probe; direct mDNS questions (`mdns_unicast`, RFC 6762 §6.7 legacy unicast) are a hand-written bounded query/parser | Three paths fill one `HostList` (one row per address, `Host::seen` records which path saw it): the `mdns-sd` listener on 5353, WS-Discovery probes, and direct mDNS questions for `_smb._tcp`/`_sftp-ssh._tcp` sent from an ephemeral port per IPv4 interface (thread `fm-mdns-ask`, when a pane starts showing the folder and every 30 s while one does, paced by the folder's listings). Their unicast answers pass firewalls that drop multicast announcements (Windows on a Public network), so hosts keep their mDNS names there; `announcements_blocked()` reports a host only the direct questions found after two rounds. On Windows `engine::firewall` checks whether the firewall can be the cause: one non-elevated read (`Get-NetConnectionProfile` plus `HNetCfg.FwPolicy2`, which needs no admin rights unlike the NetSecurity cmdlets; this program's path arrives in `$env:FMU_PROGRAM`) gives the profile, the firewall's state per profile and this program's inbound rules, and `firewall::coverage` rates it Off / Allowed / Blocked / Unknown. Only Blocked or Unknown becomes a Suggestion card in the Activity panel (`fm_ui::firewall_card`); Off/Allowed log a Console line that something else drops multicast. The fixes (`network.firewall.make_private`, `network.firewall.allow_private`) run fixed PowerShell scripts through `Start-Process -Verb RunAs` with `-EncodedCommand`, inserting only the interface index or this program's own path as a quoted literal; the runner is a trait so tests use a fake. `NetworkFs` lists SMB hosts as `<name> (File Sharing)` → `smb://addr/`; SFTP hosts it finds go to the SFTP pane instead (`NetworkFs::sftp_hosts`, merged by `engine::servers` into `servers:///` as `<name> (found on network)` while a pane shows that list, skipping hosts a saved profile already points at); discovery starts on the first listing of either and stops when the folder is dropped. An unconnected `smb://host/` raises the sign-in popup (`network.login`); logins live in memory only |
| `fs-smb` | `smb` 0.12 (pure Rust, blocking mode, NTLM; signed always, encryption optional or required) | one `SmbFs` per host+user serves every share (tree-connect on demand); `smb://host/` lists the shares connected so far |
| `fs-sftp` | `russh` + `russh-sftp` | one tokio runtime inside the crate; `Handle::block_on` satisfies the blocking `Vfs` contract. `Vfs::access` is computed (`access.rs`) from mode, owner and group for the signed-in user (server `/etc/passwd` + `/etc/group`, else the login folder's owner unless root); never by trial opens, which count as uploads on some servers |

SMB jobs get their own scheduler lane (§7) — a slow share can never starve local work.

### 4.5 Remote backends in a pane: the SFTP client

**Requirement:** an SFTP location is a first-class pane. Connecting fills the focused pane's file tree and listing from the remote host, and every pane feature (split, drag & drop, copy/move, shortcuts, selection, history) works across the local↔remote boundary without special cases.

**Connect flow** (all steps are commands; nothing blocks the UI thread):

1. An `Sftp` pane without a connection shows the **Servers** folder (`servers:///`, `ServersFs` over the SFTP profiles). `remote.connect.dialog` (File ▸ Connect to Server…, the pane's Connect… button) or opening a saved server / typed `sftp://` address raises the connect popup (host, port, user, *password* | *key file*, start folder, save-as, remember); `servers.edit` prefills it from a profile. `PaneKind::Sftp` is a Files pane on a server (`PaneKind::is_files`).
2. `engine` opens the connection on the **`sftp` lane** (`russh` handshake + `sftp` subsystem, host-key check), emitting `JobEvent`s; the dialog shows a spinner and stays responsive.
3. On success the backend is registered in `VfsRegistry` under its authority (`user@host:port`) and the focused pane's `location` becomes `sftp://user@host/<start-dir>`; tree root and listing fill through the normal `ReadDir` → `DirCache` path. On failure: `FmError::Backend` → dialog shows the reason + Retry; the pane is untouched.

Silent saved-server attempts using remembered passwords retain a non-secret
retry prompt. If unreachable or refused, they open that prompt with the error
instead of reporting only in the status bar. Network failures suggest checking
the address, VPN/network and firewall; cancelling an explicit popup does not
reopen it when its in-flight attempt fails. Form errors also stay in the popup.

**Pane behaviour while remote — identical to local, with three differences:**

| Aspect | Behaviour |
|---|---|
| Reads | `read_dir`/`stat` go to the `sftp` lane; results land in the same `DirCache`, so panes/tabs sharing a directory share the cache. |
| Watching | No `notify` for SFTP — a pane refreshes on focus regain, on a manual `F5`, and on a 5 s poll while visible (§7). |
| Connection state | Per-authority state machine `Disconnected → Connecting → Ready → Failed(err)`, shown as a badge in the pane chrome. On disconnect/error the last listing stays visible with a *stale* badge and all mutating actions are disabled for that pane (retry via `remote.reconnect`), never a blank window and never a panic. |

**Credentials (v1):** passwords and passphrases live **in memory only** for the lifetime of the connection (prompted on connect, zeroed/dropped on disconnect, never written to disk). Connection *profiles* — host, port, user, key file path, start directory — persist in `prefs.toml`. Known-hosts is trust-on-first-use with an explicit fingerprint confirm dialog; a changed key refuses the connection with an actionable error.

**Operations across the boundary:** `ops` streams `open_read`/`open_write` for every local↔SFTP pair (progress + cancel work the same); same-authority moves use `Vfs::rename`. Dragging files from a local pane onto the SFTP pane's tree or listing is exactly the §8 flow — the payload carries `VfsUri`s, so nothing in the UI knows which side is remote.

**Implementation notes (change 4):** connections are keyed by authority (`user@host[:port]`) in `RemoteHub` (`engine/src/remote.rs`); `VfsRegistry` registers one `fm-fs-sftp` backend per authority, so two servers coexist. Host keys live in owner-only `known_hosts.json` (TOFU: an unknown key parks in a pending confirm dialog, a changed key is a hard refusal plus a `host_key_alert` card; there is no in-app replace path yet). Algorithms (`fs-sftp/src/algorithms.rs`): post-quantum hybrids first, then P-384/P-521 and large DH groups, Curve25519 last; a new server is asked for an ML-DSA host key first, a trusted one for the key type on file, so it never looks changed. A server that can only sign with SHA-1 parks a second question (`remote.outdated.answer`) in `kex_done`, before any login; the choice is kept in its known-hosts record. Time spent on either question does not count toward the connect limits (`waits.rs`). `SftpFs::protection` holds the negotiated method; `sftp_require_post_quantum` offers nothing else. HTTPS gets the same preference from the `prefer-post-quantum` feature of `rustls`. Profiles are `Prefs.profiles` (no secrets). Transport loss flips the connection to `Failed`, panes keep their last listing (stale banner, mutating commands disabled), and `remote.reconnect` reuses the in-memory credentials. A 5 s poll (`DirCache::refresh`, no blanking) and window-focus regain refresh visible remote panes; free space is cached 30 s per location.

**Sequencing:** `fs-sftp` lands in change 4 (`sftp-backend`), but pane code is written against the `Vfs` trait from change 2 on — tests use `fm-testkit`'s in-memory remote backend, so "remote fills a pane" is provable before the real SSH code exists.

---

## 5. Branding / rename story

The product name must be changeable in one commit. Therefore:

- All user-visible identity lives in **`crates/brand`**: `APP_NAME`, `APP_SLUG`, `APP_ID`, `ORG_NAME`, `EXECUTABLE`, `DESKTOP_ID`. Nothing else hard-codes the name — window title, About, installers, desktop entry, file associations read these constants.
- Crate and directory names use the neutral `fm-*` prefix (`fm-vfs`, `fm-app`), so a product rename never touches crate names.
- `cargo xtask rename "NewName"` rewrites `crates/brand`, the `[[bin]]` name, desktop/NSIS/DMG identifiers, and runs `cargo xtask brand-check`.
- `cargo xtask brand-check` fails if the previous name appears anywhere outside `openspec/` and `log/`.

The application mark is a yellow folder with a shallow gold tab and an inset blue
right panel enclosed by a continuous yellow frame. `fm-brand::ICON_PNG` selects the platform's 256 px artwork: flat
silhouette on Linux, shaded silhouette on Windows, rounded light tile on macOS.
SVG masters and the regeneration script live in `crates/brand/assets`; generated
packaging assets use those same treatments (Linux PNG/SVG, Windows ICO, macOS ICNS).

---

## 6. Engine: session, commands, state

### Dialog presentation

`fm-ui::dialog_style` owns common floating-window chrome and locally scoped
typography; the app's About dialog uses it too. Windows start centered (Jobs starts
bottom-right), are draggable rather than anchored, and always expose a title-bar
close button. Each caller maps closing to its existing cancel/dismiss command,
never to an affirmative action. See [the dialog style guide](style-guide.md).
The main interface retains its existing typography.

A floating window is a **dialog** (`window`, `sign_in_window`) or a **panel** (`panel_at`:
Activity; the Equalizer builds its own). Building a dialog registers its id for the frame,
so nothing has to list which dialogs exist. Panes and `menu.rs` run before dialogs are drawn
and ask `dialog_style::dialog_open(ctx)`, which answers for the last finished frame: while it
is true, no key reaches a pane or starts a pane command. Dialogs are kept in opening order;
only the last one gets Esc (`escape`, which consumes the key) and Enter (`enter`), and none in
the frame it appears. A job's conflict, yes/no or password question waits until no dialog is
open; `job.question.show` (the "Waiting for your answer" button) sets
`Session::question_wanted` and shows it at once. `job.question.later` hides the question about
set-aside files (`FileOps::conflict_to_show` skips it) until `job.question.show`. A test in `ui/tests/dialog_keyboard.rs` fails
when a window is built outside `dialog_style`.

### Release checks

`engine::Updates` owns one bounded-result worker for startup/manual GitHub release
checks. It is separate from the filesystem lanes so an offline update server
cannot delay directory reads. Requests use verified HTTPS, no redirects, a 15 s
timeout and a 1 MiB metadata limit. `Session::poll` drains results without waiting.
Startup checks default on (`Prefs.check_updates`); only available updates open
the Activity panel, with a dismissible download CTA alongside any file operations.
Checks in progress and no-update results never open the panel. Errors use the
status bar; manual checks also report no newer release there.
The download command opens the official release page on a worker; no code is
downloaded or installed by the app. Signed in-app installation is a later change.

Windows executables embed the branded ICO via the app's build script. This is
separate from the runtime window icon and supplies Explorer/shortcut branding;
the packager also uses that ICO for its NSIS installer.

On Linux, the runtime application ID uses `WINDOW_CLASS` (the slug), matching
the packaged `<slug>.desktop` filename and `StartupWMClass`. Development runs
can register the same identity and a per-user icon with
`cargo xtask desktop-install`; the standalone tool reads identity from the
brand source, like the packager config generator.

`fm-engine` owns all mutable application state; the UI borrows it per frame.

```rust
pub struct Session {
    pub registry: Registry,         // command id -> CommandSpec
    pub prefs: Prefs,
    pub jobs: JobQueue,
    pub layout: Layout,             // pane tree + per-pane state (from fm-layout)
    pub running: bool,              // app.quit flips it; the shell closes the window
    pub about_open: bool,           // app.about raises it; the shell shows the dialog
    pub dirs: DirCache,             // uri -> DirState (Absent|Loading|Ready|Failed), revisioned
    pub backends: VfsRegistry,      // scheme -> Arc<dyn Vfs>; LocalFs registered by default
    // private: inbox (staged reads), reads/inflight (dedup), indexes (per-pane sort views)
}

pub struct CommandSpec {
    pub id: &'static str,           // e.g. "pane.swap", "nav.open", "view.sort.size"
    pub label: &'static str,
    pub menu: &'static [&'static str],  // non-empty; drives the app menu catalogue
    pub shortcut: Option<&'static str>, // display form ("Ctrl+R"); the egui binding table must agree
    pub params: &'static str,       // "none" | human doc; UI tests dispatch Null only when "none"
    pub enabled: fn(&Session) -> bool,
    pub run: fn(&mut Session, &Params) -> Result<(), FmError>,  // Params = serde_json::Value
}
```

- `Session::dispatch(id, params)` is the **only** entry point for behaviour — menus, shortcuts and (later) the control channel all call it. Dispatch caps params (size/depth) before a command sees them and does **not** check `enabled` — a command must defensively no-op with `Ok(())` when disabled.
- Directory reads never block the UI: `Session::ensure_read/submit_read` enqueue on the scheme's lane (in-flight dedup), workers only *stage* results into an inbox, and `Session::poll()` applies them into `DirCache` (loading → ready | failed, strictly monotonic per-uri revision), prunes vanished selections and rebuilds per-pane sort indexes.
- Per-pane sorted views are engine-side: `Session::view_index/pane_view` return an `Arc` of entry indices ordered by the pane's `SortSpec`, cached per (pane, revision, sort) and invalidated on sort changes — sorting never re-reads the disk.
- Pane/tree/listing view state (scroll, expansion, sort, selection by **name**, history, tree width) lives in `fm-layout`'s per-pane state so it survives pane splits and can be serialized later.
- New commands live in their own module (`engine/src/<area>_cmds.rs`) and are appended to `commands::specs()`; the UI's id catalogue is cross-checked by `cargo xtask brand-check`.

### Layout model

```rust
pub enum PaneNode {
    Leaf(PaneId),
    Split { axis: Axis, ratio: f32, a: Box<PaneNode>, b: Box<PaneNode> },
}

pub struct PaneState {
    pub location: VfsUri,          // current directory of the listing
    pub tree: TreeState,           // root (always expanded), expanded set, scroll
    pub listing: ListingState,     // SortSpec, selection (names), focused row, scroll
    pub history: History,          // back/forward stacks (current() -> Option)
    pub tree_width: f32,           // drag-resized tree column
}
```

Splits are pure data: `Layout::split(pane, axis)` / `close(pane)` / `swap(a, b)` / `set_ratio(handle, r)` (handle = left/top leaf id), plus focus bookkeeping (`focus_pane`, `swap_focused_with_previous` for Tab, `focus_next`) — unit-tested for ratio clamping, single-pane degenerate cases and dangling-focus regressions. Arrangement (change `pane-arrange`): `Layout::move_pane(pane, target, edge)` detaches a leaf and re-inserts it beside the target (state and terminals are keyed by `PaneId`, so they travel along); `equalize` (weighted by leaf count), `rotate`, `resize(pane, axis, delta)` and `toggle_maximize` (`Layout.maximized`, serde alias `zoomed`; view state dropped by `fix_maximize` when focus changes or the pane closes; every pane header has a maximize/restore button). Engine commands live in `arrange_cmds.rs` (`pane.move/equalize/maximize/rotate/resize.*`). Dragging a pane by its outer border (a 5 px band inside the frame; it highlights on hover) carries `fm_ui::arrange::PaneDrag` (separate from the file `DragPayload`); `slot_for` maps the pointer to an edge band or centre (swap) and the drop dispatches `pane.move`. Dividers (`fm-app`) highlight on hover and reset to the equal split on double-click.

`PaneState::up_target()` returns `None` at the pane's tree root so `nav.up` is a no-op there.

---

## 7. Concurrency model

```text
UI thread (eframe)                 engine workers                backends
┌────────────────────┐   commands   ┌──────────────────┐
│ read Session state │─────────────▶│ local lane (1 t) │──▶ std::fs
│ dispatch(command)  │              │ smb   lane (1 t) │──▶ smb (blocking, pure Rust)
│ poll JobQueue ─────│◀── events ───│ sftp  lane (1 t) │──▶ russh (tokio inside)
│ request_repaint()  │              └──────────────────┘
└────────────────────┘
```

- **Lanes, not a shared pool:** `local`, `smb`, `sftp` and `mtp` have one thread each, `archive` has three, and file jobs run on `Bulk*` lanes of their own (one thread each), so a long copy never delays a listing. A hung share blocks only its own lanes.
- **Walks off the lanes:** Find Files, folder summaries and the Thumbnails view's subfolder search walk on a thread of their own (one thread for SFTP and SMB, up to 8 for native local), never on a job lane, so a long walk never delays directory reads or file jobs, and a hung server blocks only that walk. SMB shares are walked this way too: the SMB backend opens and closes a handle per call, so one extra sequential reader next to the two lane workers is safe.
- **Channels:** `crossbeam-channel` for job submission/events. The UI drains job events once per frame (`Session::poll()`), applies them to `Session`, then repaints if anything changed. Workers never touch egui.
- **Read lane in use today:** directory reads (`ensure_read/submit_read/refresh_read`) run on the scheme's lane; the worker calls `Vfs::read_dir` and *stages* a `ReadOutcome` (entries or error) into the session inbox — only `poll()` writes the `DirCache`. One in-flight read per uri (dedup), `refresh_read` invalidates then re-reads.
- **File jobs (landed, change 3):** `engine::fileops` holds a jobs table (`OpJob { id, label, state, progress, conflict, summary }`). `Session::submit_op(OpRequest)` queues a copy/move/trash/delete/mkdir/rename/undo job on the source's lane; the worker throttles progress (30 ms) into shared state and `poll()` copies it into the table — the UI never waits. Cancel is an `Arc<AtomicBool>` checked between chunks.
- **Existing files** (`copy-asks-at-end`): a copy, move or duplicate sets them aside (`fm_ops::Aside` in the report) and goes on. When the rest is done the job becomes `OpState::Waiting`: no worker is held, and `engine::fileops::answers` collects one `job.resolve_conflict` per file. The last answer queues `fm_ops::transfer::run_answers` as a second pass on the same lane; it reads both sides again and sets a file that changed aside once more instead of overwriting it. The `OpJob` keeps its id, Console entry, summary and single undo step over both passes; `OpJob::pass` is the worker run it follows. `is_running()` means a worker is busy; `is_finished()` is false while answers are open (dismissing, archives in use, device removal, quitting).
- **Conflicts asked on the spot** (adding to an archive, extracting, saving one file): the worker parks on a decision channel and the UI shows the dialog from `FileOps::pending_conflict()` (once no other dialog is open), answering with `job.resolve_conflict {job, choice, apply_to_all?}`. Cancel (or a dropped channel) resolves as Cancel, so a parked worker is never leaked.
- **Undo/trash:** delete (F8) moves local entries to the platform trash and records an `UndoRecord` (created / moved / trashed / renamed); `edit.undo` replays it with an actionable error when stale. Remote URIs never fall back to a permanent delete; `file.delete_permanent` needs `confirm: true`. macOS cannot restore from trash (documented). A move into something that exists already records each file and folder (`OpReport::merged` → `UndoRecord::Moved::merged`, at most 200 000 items over the stack), so undo returns only those and leaves the rest of the folder; overwritten files are reported as lost.
- **UI contract:** dialogs and the Activity panel (`fm-ui::dialogs`, `fm-ui::jobs`) only dispatch command ids; dispatch failures set `Session::notice`, which `fm-ui::jobs::show` moves into the bounded `Session::messages` log (`engine::messages`, command `messages.clear`). A new message opens the Activity panel for 5 seconds (kept open while hovered); the status-bar icon (`jobs::icon_button`) reopens it. Short confirmations still use `Session::info` in the status bar.
- **Thumbnails (`thumbnails-and-open`):** `engine::thumbs::ThumbService` owns its own pool (≤ 4 workers, *not* a job lane — a folder of images must not queue behind file copies) and a per-pane generation counter. The grid reports the visible window (`content.thumbs.visible`); the engine queues visible entries, then one screenful after and one before, and drops results whose generation is stale. Decoded RGBA lives in a 128 MiB LRU (configurable, `thumb_memory_mib`); PNGs go to `<cache>/thumbs` (cache parent configurable via `thumb_cache_dir`; 256 MiB default cap, configurable; `0600`/`0700`, temp + rename). Only `file://` entries are decoded; for a phone (`mtp://`) the pool asks `Vfs::thumbnail` for the preview the phone itself has and never reads the file.
- **Details column properties (`listing-columns`):** `engine::props::PropStore` (field `Session::props`) reads what a Details column needs from file contents: image size and EXIF (`fm_content::props`, first 512 KiB, `kamadak-exif`), audio tags and stream facts (`fm_media::probe`, Symphonia probe only, no decoding, no ffmpeg), PDF info (`fm-pdf`, files ≤ 32 MiB), folder item counts (capped at 100 000) and, on Windows, owner/group via `stat_full`. Two `fm-columns-*` threads (not job lanes) take requests from a queue of ≤ 256, newest first; painting a visible cell queues what is missing, and each `poll()` drops requests for folders no pane shows and applies results into a cache keyed by (uri, size, mtime), ≤ 50 000 files. Only `file://` entries are read. Sorting by a content column (`view_index` → `props::sort_by_content`) queues the whole folder (≤ 20 000), keeps the current order while values arrive (the header shows progress) and re-sorts once.
- **Markdown images (`markdown-images`):** `engine::md_images::MdImageService` has two small pools (local, net; 2 workers each, not job lanes) and a 256 MiB / 256-entry LRU keyed by (document, mtime, url). The Markdown preview reports the image URLs it needs (`content.md_images.want`); relative paths resolve like `content.open_link` and load through the document's `Vfs`. Remote http(s) loads only with `content_remote_images` and uses a DNS guard that refuses non-public addresses, ≤ 3 revalidated redirects, a 10 s timeout and an 8 MiB cap. SVG is rasterized by `fm-content::svg` (resvg, no text, no external resources). The view asks for an image only when its place comes near the visible area.
- **RTF (`rtf-preview`):** `fm_content::rtf` reads RTF (≤ 64 MiB, depth 64, `encoding_rs` code pages per font) into the Markdown document model, so the RTF view is the Markdown view; the source is the RTF with picture data collapsed. Pictures are not decoded while reading: each `\pict` becomes an image with url `embedded:{kind}:{hex|bin}:{offset}:{len}` and its goal size. `md_images` reads that byte range from the document through its own `Vfs` (`open_read_at`), decodes hex/`\bin` within 8 MiB and turns it into an image with `fm_content::rtf::pict` (PNG/JPEG as stored, the bitmap out of a WMF/EMF, DIB → BMP); vector-only and unknown pictures fail with a reason the view shows in place. Field codes other than `HYPERLINK`, linked pictures and OLE objects are never loaded.
- **Mermaid diagrams (`markdown-mermaid`):** `engine::md_diagrams::MdDiagramService` has one worker thread (not a job lane), at most 32 queued jobs and a 64 MiB / 256-entry LRU keyed by (source hash, palette hash, scale step of 0.25). The Markdown preview reports the Mermaid code blocks it shows (`content.md_diagrams.want {blocks, palette, scale}`); a pane that moves to another document drops its queued jobs and cancels a running one. `fm_content::mermaid::render` runs `merman` (resvg-safe SVG, palette as Mermaid `base` theme variables, document theme keys locked, 64 KiB source, 2 s deadline, 8 MiB SVG, panics caught) and rasterizes through `svg::rasterize_scaled`; labels are measured and drawn with the bundled Atkinson Hyperlegible, whose files live in `crates/content/assets/fonts`. The palette comes from `fm-ui` `Tokens` as validated `#rrggbb` strings. A finished diagram wakes the UI through the service's waker.
- **Markdown HTML subset (`markdown-html-subset`):** `fm-content::markdown::html` is a tolerant tokenizer/builder (allow-listed tags and attributes, 256 KiB per block, depth 32, `script`/`style` dropped) that lowers HTML blocks and inline HTML into the normal model: `MdBlock::Centered`, `MdImage.dark_url`/`width`, headerless `Table`s. `<picture>` keeps both URLs; the UI picks `url_for(tokens.dark)`, so only the visible image is requested.

- **Console:** `engine::console` keeps the append-only record of what the app did in `Session::console` (20 000 entries in memory, text 1 000 chars, detail 64 KiB, per-run detail capped at 200 lines; a running file job's entry grows line by line up to 512 KiB; never written to disk unless `console.save`, which writes owner-only on the local lane). It is separate from `messages` (the Activity panel). Only the engine appends, always (panel open or not), through `ConsoleLog::push`, which redacts credentials; hooks sit where results already arrive: `fileops::finish_op`, `sync_hub::pump_sync` / `sync_watch`, `remote::finish_connect` / `disconnect` / `pump_remote_lost` (feed helpers in `console_feed`). A file job owns one entry from submit to finish: `fm_ops::OpCtx::with_item_log` reports every item (`ItemEvent`: copied, replaced, skipped, trashed, deleted, failed…) through `Shared.items`, `sync_ops` appends them to the entry (`ConsoleLog::append_detail`, bumping `rev`, which the UI row cache keys on) and `finish_op` sets the outcome (`finish_entry`). Technical detail is level `debug`: `fm_fs_sftp::Trace` (passed to `connect_traced`, kept by the connection) reports the SSH handshake (key exchange, host key, auth, SFTP version/extensions) and one line per SFTP request with timing and byte totals; worker threads send lines through `ConsoleLog::trace_sink`, `Session::poll` turns them into entries (stamped when sent). Commands `console.toggle/clear/copy/save/filter.set` live in `console_cmds`; `fm_ui::console` draws the virtualized bottom panel and the status-bar button.
- **Walkers outside the lanes:** folder summaries (`engine::summary`, threads `fm-dirscan`), the subfolder search of Thumbnails view (`engine::gallery`, thread `fm-gallery`), Find Files (`search_cmds`, `fm-search`), the Open With application scan (`openwith_cmds`, `fm-apps`) and Media subtitle discovery/extraction (`media_subtitle_cmds`, `fm-subtitles`; extracting an embedded track reads the whole container) run on their own short-lived threads so a long walk never queues behind file jobs. Each publishes into a `Mutex` the UI reads every frame and stops on an `AtomicBool` set by its owner's `Drop` (closing the window cancels the walk; minimising a search to the Activity panel keeps it running). On a native local filesystem Find Files walks with up to 8 threads over `std::fs::read_dir`, reads file types from the directory entry and stats only matches; content search uses `memchr::memmem`. Other backends keep the single-threaded `Vfs` walker. A search of `/` skips pseudo-filesystems (`/proc`, `/sys`, `/dev`, `/run`; macOS system volumes). Walks never follow symlinks, are capped for search (10 k results, depth 64 and 64 MiB read per file, 1000 matches counted per file); the file view of Find Files (`engine::search_preview`, `fm-search-view`) reads the selected result on one thread at a time, 80 ms after the selection, and only shows the latest; a folder summary runs to completion, on one filesystem.
- **Phone panes (`engine::phone_refresh`):** visible phone folders are checked on the `mtp` lane at the remote refresh interval. `MtpFs::check` asks for the folder's object ids (one request), then about the few files that are new or that the phone reported as changed; it lists the folder when there are many or the last listing is old. `fm-fs-mtp::events` collects the phone's own reports (USB interrupt endpoint, WPD `Advise`): they wake the UI and bring the next check forward, never change a listing themselves. A check is skipped while a file job uses the phone, and the pause after it is at least ten times the time it took.
- **Phones in Content (`engine::phone_content`):** a single-item preview reads a phone through `PhoneContent`, which takes a folder from the listing on show (or `MtpFs::listed_just_now`) and fails every read once the slot moved on, so the next listing does not wait for it. A file closed after a look at its start stays open for the render that follows; any other request ends it first, because an open transfer holds the phone. Previews that are not wanted any more when their turn on a lane comes are skipped for every backend.
- **Servers are shared politely (`engine::server_traffic`):** file jobs (on their own thread, not while they wait for an answer) and the short reads a user waits for hold a guard on their SFTP, SMB or phone server. A folder count reads such a server through `Traffic::polite`, whose `read_dir` waits until no guard is held and no other count is reading there; it lets go at once when the count is not wanted any more. Polls, Find Files and sync runs neither wait nor hold. Never wait for a turn on a job lane. A phone answers one request at a time and a large folder takes it over a minute, so there a count also gives way inside a folder: `Vfs::read_dir_aside` lists 16 objects at a time, stops when a guard is taken, and later goes on with what it knows (`fm-fs-mtp` `Part`). `MtpFs::check` lists the same way. Inside `MtpFs`, calls for the user (`For::User`) go before background ones (counts, checks, thumbnails), and `Session::leave_phone_folders` stops the listing of a folder no pane is in while a later one waits.

### Mounted devices and volumes

`Session::volumes` (`engine::devices`) caches mounted removable and user volumes,
separately from `Session::devices` (the drag/drop same-device cache). The shell
calls `devices_tick(focused)` and schedules repaint without input. A single-flight
`devices-scan` worker polls every 2 s focused / 10 s unfocused and on focus regain;
`poll()` applies snapshots and connection notices. Pending/failed scans retain the
last list; successful scans are applied even when slow. A scan still pending after
10 s reports one warning. A hung worker is not replaced until it exits, so it cannot
starve the local job lane or accumulate threads. Automatic polling waits its
interval after completion, avoiding continuous rescans on slower systems.

Linux reads bounded mountinfo plus sysinfo capacity and volume labels; macOS uses
sysinfo and diskutil plist metadata; Windows uses fixed PowerShell/CIM queries.
Windows fixed drives are filtered through logical-disk/partition/physical-disk
associations: internal physical disks are hidden, USB-backed disks and virtual
drive letters without a partition association remain eligible. Removable drives
and network mappings remain eligible independently of physical backing.
Windows eject revalidates the selected drive's serial-backed identity inside an
STA PowerShell process and keeps Shell COM references alive until the drive
disappears or the wait fails. Only the selected row shows pending removal;
other removal actions are temporarily disabled with an explanatory tooltip.
System/pseudo mounts are excluded, but virtual/encrypted mounts are not excluded
solely for being non-removable. Unavailable capacity is explicit.

Files panes and Go show Devices only when nonempty. `devices.refresh`,
`devices.eject {uri}` and `devices.dismount {uri}` own behaviour. Removal runs on
the local lane, validates the mount identity again, refuses active file transfers,
moves affected open/parked workspace panes Home, and confirms disappearance.
Linux only powers off a verified external disk when no sibling mount uses it;
macOS uses volume-scoped unmount, and Windows eject is limited to identified
removable drives. Unknown encrypted/virtual volumes remain browseable with a
disabled Dismount action directing users to VeraCrypt/OS tools. No unlocking,
force removal, passwords or generic hardware eject of encrypted mappings.

Disappearance invalidates stale/in-flight listings and blocks new file operations
below the old mount point until reconnection, rather than copying into its now
unmounted backing directory.

### Watching

Oversized OS events (more than four paths) request a debounced rescan of all
active watches rather than dropping uninspected paths. Failed watcher startup
and individual watches retry with exponential backoff from 1 second to a
60-second cap while polling continues. Successful retries clear backoff;
leaving a folder drops its retry. Known network folders remain polling-only,
and folders over the watch cap are reconsidered when capacity is freed.

`DirCache::invalidate(uri)` (revision bump) is the only mutation path — the cache is invalidated, never patched. `engine::watch::Watcher` (the `notify` crate: inotify / FSEvents / `ReadDirectoryChangesW`) holds one non-recursive watch per *visible* local folder (reconciled every `Session::poll` from the active tab's Files panes and their expanded tree nodes, pane folders first so the cap never starves a listing; shared folders share one watch and hidden tabs hold none). The OS callback queues nothing: it only marks an already-watched folder dirty in a set bounded by `MAX_WATCHES` (64) and wakes the UI, so event floods cost no memory. `drain` debounces (100 ms) and the session re-reads through `poll_location` on the `local` lane, swapping entries in without a loading blank; selection prunes by name. Backend errors/overflow mark every watch dirty. A vanished folder shows the read error. Folders on network filesystems/UNC paths, over the watch cap, or whose watch fails fall back to a 2 s poll; remotes keep focus-regain + the 5 s poll. The OS watcher is created lazily on first use.

---

## 8. Drag & drop contract

**Payload** (`fm_ui::dnd::DragPayload { sources: Vec<VfsUri>, origin: PaneId }`, set with `Response::dnd_set_drag_payload`): the whole selection when the dragged row is selected, otherwise just that row; tree nodes drag one uri. Rows, tree nodes, the `..` row and each pane register *drop zones* per frame; `dnd::finish` picks the most specific zone under the pointer, asks `Session::preview_drop` (engine `resolve_drop`) for the action, paints outline + badge, and on release dispatches `dnd.drop`. The UI never decides Copy vs Move.

**Resolution at release** (modifiers read from `ctx.input(|i| i.modifiers)` on the release frame):

| Modifier | Action |
|---|---|
| none | move if `same_device(src, dst)`, else copy |
| Ctrl | always copy |
| Shift | always move |
| Ctrl+Shift | link (symlink) — later change, rejected in v1 |
| Escape / drop on self / drop on ancestor of self | cancel |

**Drop targets and computed destination:**

| Target | Destination |
|---|---|
| tree node (directory) | that directory |
| tree node (file) | the file's parent |
| tree background / tree root label | the tree's current root |
| listing row (directory) | that directory (highlight the row) |
| listing row (file) | the current directory (i.e. beside the file) |
| listing background / `..` row | the pane's current directory (the `.` row is not a drop target) |
| another pane's border/chrome | rejected (no drop) |

Guards enforced by `ops` regardless of UI: never drop a directory into itself or a descendant; never overwrite without an explicit conflict decision; never copy a file onto itself (same uri) — silently ignored.

**Drag out** (files to other apps): `fm-dragout` (L0) is a pure-Rust XDND v5 source over `x11rb`. `fm-app/src/dragout.rs` watches an in-app drag; when the pointer leaves the window it starts an OS drag carrying the payload as `text/uri-list` (RFC 2483, capped). The source polls the real pointer, finds the `XdndAware` window under it, and drops on release. Under Xwayland, owning `XdndSelection` while the button is held makes the compositor take over the drag (button state then reads "up"), so the selection is claimed only just before the drop and the target is re-entered so it reads the offered types. Wayland-native sessions use `fm-wayland`; its `wl_data_source` has its own event queue, dispatched by an `fm-wayland-source` thread for the life of the drag, so a receiver asking for the data while the window draws no frames is served at once. On Windows `fm-winout` (L0, `windows` crate) runs `DoDragDrop` on the UI thread (OLE reads the button state and takes the mouse capture from the calling thread; a helper thread saw the button as released and ended the drag at once) with a minimal data object offering only `CF_HDROP` (a shell data object also advertised other formats and Chrome's image-search drop then lost the files' types) and an `IDropSource` that ends on button release or Escape; the call blocks until then and the capture is released afterwards. Paths are validated in safe code (`paths.rs`: absolute, no NUL, count cap, `\\?\` prefixes stripped); only `ole.rs` uses `unsafe`. The source never reads, copies or deletes the files; a receiver that moves them does so itself. Only Copy is offered (`DROPEFFECT_COPY`, Wayland `DndAction::Copy`; XDND is copy-only anyway) unless Shift is held as the drag leaves the window, so a receiving file manager cannot make Move its default. Files on a phone or server have no path to give: `Session::promise_files` (engine `drag_out`) describes them with a way to open them, `fm_dragout::remote` makes their names safe, and on Windows `fm_winout::drag_remote` offers `FileGroupDescriptorW` and `FileContents` (Copy only). Nothing is read before the receiver asks. Its data object and `IStream`s are made on a thread in the multithreaded apartment and are not agile, so COM runs listing and reading there and never on the UI thread; folders are listed after the drop (`Session::promise_tree`), and `IDataObjectAsyncCapability` lets Explorer read after `DoDragDrop` has returned. Reads hold the server like a file job, so folder counts wait. On Linux a receiver needs files with a path: the sources (`fm-wayland`, XDND) offer a `fm_dragout::later::Answer`, which may be given after the drop, and keep every receiver that asks earlier waiting. The app sees the drop and calls `Session::hand_over`, a job that copies the files to a private folder in `/var/tmp` (`/tmp` is often kept in memory) and answers with the list, or with nothing when one file fails or the job is cancelled. It is cancelled when no receiver waits any more. A later drag does not disturb a drop that is still being served. The copies are removed on quit. On macOS `fm-macout` (L0, `objc2`) starts an `NSDraggingSession` from the window in use: local items as file URLs, items of a phone or server as `NSFilePromiseProvider`s. The receiver names a place per item, on a background queue; `dragout/mac.rs` gathers the requests of one drop into one `Session::place` job, which writes them there (never over an existing file, nothing left of one that fails) and reports back per item. Drags back into the own window are refused there, as the in-app drag covers those.

**External drops** (files from the OS): `ViewportBuilder::with_drag_and_drop(true)`, `ctx.input(|i| i.raw.dropped_files)`; the drop zone under the pointer in the last complete frame (`dnd::os_drop_dest`: rows, tree nodes and places register zones every frame, not only during an in-app drag) is the destination, else the folder of the pane under the pointer (`dnd::pane_at`, focused pane as fallback; on Windows winit leaves the position out of a drop and no pointer moves in the window during the drag, so `fm_winout::pointer_on_screen` asks the system) and the paths go through `dnd.drop` with `origin: external` (always copy; bad paths are rejected individually and counted); payloads are native paths → imported through `ops` (copy in v1; move when the source is an app that reports a move intent).

**Media drops:** internal and external paths dropped onto Media dispatch
`media.drop` instead of `dnd.drop`; modifiers never copy, move or delete files.
The hover badge says "Add to media queue"; validation and folder expansion run
off-thread. Remote media remains unsupported until the spool slice.

**Visual feedback:** hovered target gets an accent outline + badge (`Copy 12 items` / `Move 3 items`) with the resolved action from the modifier table; invalid targets use `CursorIcon::NoDrop`.

---

## 9. UI architecture (`fm-ui` + `fm-app`)

- **Pane chrome (`fm-ui::pane`):** location bar with focus marker, focus ring (accent stroke on the focused pane), tree/listing split with a drag handle that writes `PaneState::tree_width`; a click inside the pane focuses it. Zoom, maximize and close are drawn only while the pane is focused or the pointer or keyboard is in its header, left of the controls that always show, over the free end of the path; `more_menu` lists them all. In a narrow Files pane extras give way so the path and target keep `PATH_ROOM`. Returns an "open" request; the shell dispatches `nav.open`.
- **Type column (`listing-columns`):** `Session::type_name(entry)` is the one source of its text: the singular name of the first file type of Preferences › Content whose pattern matches the name, else the extension, else `File`. The compiled patterns (`content_types::TypeRules`) follow `Prefs::content_filters` in `poll()` and `view_index`; `Session::type_generation` goes up when they change and is part of the listing order's and column widths' cache keys. `fm-layout` sorts by Type on entry kind and name only; `view_index` then groups the files by type name, matching each name once. No file is read.
- **View modes (`listing-view-modes`):** `PaneState::view` (`fm_layout::ListingView`: List, Regular, Details; `None` follows `Prefs::default_view`, filled in by `poll()`) and `PaneState::details` (the chosen Details columns with widths). `fm-ui::listing` draws the header and rows for all three: Regular as before, `listing_flow` the List view (names flowing top to bottom, then into columns scrolled sideways, its own key handling and a sort dropdown), `listing_details` the Details table (column catalogue `fm_layout::ColumnId`, the searchable chooser of `column_chooser` beside or over the listing, opened by `view.details.choose` from the header button or a right-click, resize grips, sort by any column through `SortKey::Column`). Commands live in `engine::view_mode_cmds`.
- **Listing (`fm-ui::listing`):** fixed row height + `ScrollArea::show_rows` (virtualized) so 200 000 rows cost one screenful of widgets; columns name/size/mtime/type with header-click sort (dispatched into the engine's per-pane view index, never a re-read); `.` (the pane's own folder) and `..` rows, with navigation leaving the cursor on `.`; click/ctrl/shift selection; keyboard (arrows/Home/End/Ctrl+A/Enter) on the focused pane; loading / empty / failed (+Ctrl+R hint) states.
- **Tree (`fm-ui::tree`):** lazy — rows are flattened from `DirCache` for expanded nodes only (row cap 10 000); expand on click/Right, collapse Left, Enter opens; loading/error affordances inline; long names ellipsize with a full-path tooltip.
- **Shell (`fm-app`):** recursive `render_pane_node` walks `PaneNode`; splits lay out two children with a drag handle writing `Layout::set_ratio` (clamped); each Files pane draws its own item count, selection and free space (`fm-ui::pane_status`), the status bar has the tool dock buttons, branch, theme and hidden-files switch; `Session::poll()` runs once per frame and the startup read is submitted before the first paint.
- **Shortcut routing:** `fm-app`'s catalogue maps keys → command ids (`Ctrl+Q` quit, `Ctrl+Shift+T` theme toggle, `Tab` pane.swap, `Backspace` nav.up, `Alt+Left/Right` nav.back/forward, `Ctrl+R` nav.refresh, `Ctrl+H` view.hidden.toggle (dot-files hidden by default, session-wide)); every entry must exist in the registry or the crate tests + `brand-check` fail it.
- **Dialogs:** conflict resolution, connect (SMB/SFTP), progress/Activity panel, error toasts — later changes, all `fm-ui` components driven by `Session`.

Terminal mouse input stays on the command path: `fm-term` exposes the parser's mouse
mode/encoding in `Snapshot.mouse`, `fm-ui::terminal` tracks pointer capture and cell
changes, and `engine::term_mouse_cmds` dispatches structured `term.mouse` events to the
running terminal. Protocol encoding happens in `fm-term` so legacy raw bytes are never
UTF-8 converted by `term.input`; the existing bounded writer queue keeps pty I/O off the
UI thread. Shift bypasses application mouse tracking for selection and scrollback.

Terminal resizing uses a focused vendored `vt100` patch (see `vendor/FM-VENDORED.md`):
normal-screen soft wraps and retained history reflow at the new column count,
preserving attributes, hard breaks and cursor positions. The packer streams rows
within the configured history plus screen bound, preserving the scrolled logical-line
anchor where retained. Alternate-screen applications keep the upstream grid resize
and redraw themselves after the pty resize. Grid-size changes still clear selection.
`prefs.set` validates `terminal_scrollback_rows` from 5 000 to 1 000 000 visual rows
(default 10 000); new/restarted `TermSession`s capture that capacity, and selection
eviction checks use each session's limit. History allocation remains lazy.

Terminal scrolling is smooth below one line: the scroll position is vt100's whole-line
`scrollback_offset` plus a per-pane fraction kept by `fm-ui` (`terminal_scroll.rs`).
`Snapshot.lead` carries the history row just above the view so a shifted grid has no gap;
hit-testing, selection and links see it as an ordinary first row. The wheel, the scroll
bar and the edge-scroll while selecting all feed `scroll_by_px`; the thumb and edge-speed
helpers are shared with the editor and previews (`scrollkit.rs`).

Screen readers: `eframe` runs with its `accesskit` feature, so egui builds an AccessKit
tree only while an assistive technology is connected (no cost otherwise). The terminal
(`fm-ui/src/terminal_a11y.rs`) exposes a `Role::Terminal` node whose children are one
`TextRun` per visible row (wrapped rows are joined into one line, wide characters count as
one character of width two, runs are chunked at 255 characters), the caret at the cursor
and the visible selection as the text selection. Cell text is sanitised, so control
characters never reach the tree. New output is announced through a `Role::Status` live
region. The engine's `Announcer` (`term_a11y_cmds.rs`, one per terminal) decides what to
say: it waits for a quiet period, reads the rows between `announced_through` and the cursor
row via `fm-term`'s absolute row numbers (`a11y.rs`), skips the lines the user typed,
rows it already announced (ConPTY repaints) and anything on the alternate screen, and caps
the text. `Session::poll` pumps it; the UI takes the text with `take_announcement` and
publishes it in one of two live regions that take turns (the text stays until the next
announcement, as Narrator and NVDA read it after the change event). `term.read_output` repeats the last announcement on demand and
`prefs.terminal_announce_output` turns announcing off. The shell's exit is always announced.

Both themes start from one built-in accent, `theme::DEFAULT_ACCENT` (`#5cb2ff`), applied through `Tokens::with_accent` exactly like a user-chosen accent, so every accent-derived token (readable accent text, selection tint, terminal cursor) is computed one way. Text drawn on an accent fill (the Activity cards' main button, PDF Fill & Sign tiles) takes `Tokens::ink_on(fill)`, which keeps the theme's action text when it reaches 4.5:1 on that fill and otherwise takes whichever of text, background, black or white contrasts most.

Accent text uses a separate `Tokens::accent_text` colour: custom accents are blended
toward the theme foreground only as needed for WCAG 4.5:1 contrast against normal,
panel and hover surfaces. Sidebar headings instead retain the original accent and
use a small horizontal overstrike for visibly heavier lettering with the bundled
monospace font (which has no bold face), without darkening the chosen colour.
Accent-labelled paths, directory text
and links use it; focus strokes, selection tints and decorative accents retain the
user's original `accent` colour.

Listing column widths are preferred widths in `PaneState.col_widths` (zero means
content-fit), changed through `view.columns.resize`. The UI caches bounded content
measurements by directory revision and font/scale, leaves Name flexible, and fits the
preferred widths continuously to the available space without persisting compression.
Divider drags use their original geometry and redistribute adjacent space; double-click
restores content fitting. Headers and rows share the geometry and clip truncated text
to each cell. Legacy fixed defaults migrate to content fitting during layout validation.

Log time presets and custom date/time fields dispatch the existing
`content.log.time_range` command. Presets calculate From relative to current UTC time
on Apply and leave To open, so Live tail can include newly appended records. From stays
fixed after Apply; this is not a sliding-window filter. Custom bounds retain calendar
selection, typed dates/times, optional endpoints and inline validation. Filtering affects
only loaded records and selecting a preset performs no additional log scanning or I/O.

### 9.1 Theming and dark mode

#### File timestamp presentation

File timestamps share `listing::format_mtime` across listings, Properties and
conflict dialogs. `Session::new` resolves the operating system timezone with Jiff
before the UI starts; the shell supplies this already-loaded zone through
`listing::set_time_zone`. Rendering performs only in-memory conversions, using
the offset/DST rules at each file's timestamp rather than today's offset.
Detection failure is reported in the status bar and stderr with an explicit UTC
fallback. `Session::default` and standalone widget tests use UTC for deterministic
fixtures. OS timezone changes require restarting the app; the standard `TZ`
environment override is supported. UTC log filtering is independent.

#### Theme presentation

Dark mode is a v1 feature, not a later polish pass: **every widget is built against semantic tokens from day one, so both themes are always renderable.**

- **Tokens, not colours.** `fm-ui/src/theme.rs` defines one `Tokens` struct of *semantic* roles — `bg`, `panel`, `text`, `text_muted`, `accent`, `border`, `selection_bg/selection_text`, `hover_bg`, `error`, `warning`, `success` — plus non-colour metrics (row height, padding, corner radius, border width, font size, terminal font size). `Tokens::resolve_with(&Prefs, dark)` layers the user's accent, density and text sizes on the palette; `apply_to` scales text styles from egui's defaults so repeated changes never compound. The height of a line of text comes from one function, `Tokens::text_row(ui, font)`: the font's own line height times `prefs.line_spacing()`, in whole physical pixels. Previews, Markdown, diffs and the Console use it; the terminal and the editor call the same `theme::spaced_row` with their own or the application's percentage (`Prefs::term_line_spacing`, `Prefs::editor_line_spacing`). Rows of lists, trees and tables use `Tokens::row_height`: the density's height scaled by the line spacing relative to 130 %; what stands in a row is sized by `Tokens::row_unit`, which does not grow with it. When the spacing changes, `scrollkit::keep_top_row` (views of equal rows), the diff's anchor and Markdown's top block keep the text at the top of the view there. Size and date formats reach the UI through a thread-local set each frame (`listing::set_display`). Single-value settings go through `prefs.set` (`display_prefs_cmds.rs`). Widgets take `&Tokens`; a widget that asks egui for `Color32::GRAY` is a bug and fails CI grep.
- **Two token sets.** `Tokens::dark()` and `Tokens::light()` are exhaustive siblings with the same field list, so adding a token forces both palettes to be defined (a compile-time guarantee — no `..Default::default()` escapes).
- **Preference model.** `Session::prefs.theme: egui::ThemePreference` = `System` (default) | `Light` | `Dark`. At startup and on change, `fm-app` calls `ctx.set_theme(pref)`; `ctx.system_theme()` supplies the resolved theme when `System` is selected. egui's `Theme`/`ThemePreference` types are used directly rather than a home-grown enum, so system-following works for free on all three platforms.
- **Commands** (so the switch is scriptable later): `view.theme.dark`, `view.theme.light`, `view.theme.system`, `view.theme.toggle` — registered in the engine like every other behaviour, menu path `View ▸ Theme`, shortcut `Ctrl+Shift+T` for toggle. They mutate `Prefs` only; the next frame re-renders.
- **Persistence:** `engine::prefs` reads/writes `prefs.toml` under the platform config dir (`prefs::project_dirs()`, named `fm_brand::APP_DIR_NAME`: `$XDG_CONFIG_HOME/<slug>`, `~/Library/Application Support/<slug>`, `%APPDATA%\FileManagerUltra\config`) — written on change, loaded before the first frame. Session/pane persistence is a separate (later) concern; only prefs live here in v1.
- **Native window geometry:** the shell captures the last non-minimized normal size (native logical pixels), outer position (physical desktop pixels) and native scale in `Prefs`, alongside maximized state. The existing atomic, owner-only preferences writer saves these once they have been stable for a second and again on exit, so killed processes keep the geometry. A window manager that places the new window itself is corrected by re-sending the position for 1.5 s after launch (saving is suspended meanwhile). Startup restores them during native window creation, rejects invalid geometry, bounds size to available monitors and avoids positioning on a disconnected monitor. Native Wayland retains compositor-controlled placement.
- **Derived egui visuals:** `fm-app` maps the resolved theme to `Theme::default_visuals()` and then overrides only the tokens egui needs (panel fill, selection, hyperlink, faint grid), so egui's built-in widgets (scrollbars, tooltips, menus) match without hand-tuning 40 fields.
- **Testing:** `egui_kittest` snapshots run **twice** (dark and light) for the pane/tree/listing/dialog states; a token-coverage test asserts `Tokens::dark()` and `Tokens::light()` have identical field sets (struct-of-fields, destructured exhaustively in both constructors), and a CI grep forbids literal `Color32::` outside `theme.rs`.

---

## 10. Errors, safety, testing

- `FmError` (workspace error type in `fm-vfs`, hand-rolled `Display` that **redacts credential shapes** on every string it carries) with variants: `NotFound`, `PermissionDenied`, `AlreadyExists`, `NotADirectory`, `NotEmpty`, `Cancelled`, `Unsupported`, `Backend { scheme, message }`, `InvalidUri`, `Io`, `UnknownCommand`, `InvalidParams`, `DuplicateCommand`. UI maps each to a toast with a retry where meaningful.
- Workspace lints: `unsafe_code = "forbid"`; clippy `unwrap_used`/`expect_used`/`panic`/`todo` denied outside tests.
- **Test layers:** `vfs` (uri parsing/property tests), backends (tempdir round-trips; `testkit` in-memory backend for everything else), `ops` (progress/cancel/conflict on synthetic trees), `layout` (split/merge invariants), `engine` (command fuzz: every command × malformed params → `Err`, not panic), `ui` (`egui_kittest` snapshots for 1-pane, 2-pane, drag-hover states — each captured in dark **and** light, see §9.1).
- CI (`cargo xtask ci`): `cargo fmt --check`, `cargo clippy --all-targets -D warnings`, `cargo test --workspace`, `cargo xtask layers`, `cargo xtask brand-check` (stale-name scan, `Color32::` literal scan outside `theme.rs`, menu/shortcut-vs-registry id check).

---

## 11. Platform notes

| Concern | Linux | macOS | Windows |
|---|---|---|---|
| Roots | `/` + `/media/$USER`, `/mnt`, `/run/user/$USER/gvfs` | `/`, `/Volumes` | `C:`–`Z:` (mounted only) |
| Network discovery | none in v1 (type the path); gvfs mounts appear as local | none in v1 | none in v1 |
| SMB | `smb` crate | `smb` crate | `smb` crate |
| Trash | XDG (`trash` crate) | `~/.Trash` (`trash`) | Recycle Bin (`trash`) |
| Watch | inotify | FSEvents | ReadDirectoryChangesW |
| Packaging | `.deb`, AppImage | `.dmg` (signed/notarized) | `.msi` / portable zip |
| Renderer | OpenGL (glow) | OpenGL (glow) | Direct3D 12 via wgpu, OpenGL by preference or as fallback |

**Renderer (`windows-wgpu`).** Linux and macOS draw with egui's glow renderer. Windows draws with wgpu limited to Direct3D 12 (an adapter selector prefers the dedicated GPU and never takes WARP; Vulkan stuttered on window moves and cost ~300 MB more), because NVIDIA's threaded OpenGL driver kept memory for every drawn frame. `fm-app/src/renderer.rs` picks the renderer from `Prefs::windows_renderer`; if wgpu fails to start, `main` runs the same `Session` again with glow and sets a notice (eframe permits a second `run_native`). The renderer in use (`renderer::describe`) is shown in Preferences and written to the diagnostic log header.

**Frame-driven video.** Decoder threads call the waker set with `video_cmds::set_frame_waker` after publishing a frame; the app's waker requests a repaint only when `fm_ui::media::video_on_screen` says a playing player was drawn in the previous frame. Playing players otherwise redraw every 250 ms.

Winit/egui have no Wayland-native **window-wide** file drop in some setups; external drops fall back to "paste from clipboard" (documented in `docs/development.md`), internal pane-to-pane DnD is unaffected (it never leaves the app).

---

### Managed tools (`managed-ffmpeg`)

`fm-engine::ffmpeg_install` can download ffmpeg/ffprobe on Windows (command
`tools.ffmpeg.install`, Preferences > Media). Lookup order in `fm-content` is
`$PATH`/known locations first, then `<local data dir>/tools (`%LOCALAPPDATA%` on Windows)` (`set_managed_tools_dir`),
so a system install always wins. Rules: a compiled-in `Pin` (https URL, exact
size, SHA-256 cross-checked against the publisher); https-only with a redirect
policy and size cap; the hash is verified before anything is unpacked; only the
two named `bin/` members are extracted, to fixed names (no paths, symlinks or
duplicates); temp files are persisted atomically and `manifest.json` is written
last; the folder is owner-only on Unix. Updates arrive only with a new app
release carrying a new pin. Linux and macOS have no pin (package manager hints).

## 12. Security and threat model

Security is scaffold work (OpenSpec capability `security`), not a later pass. Three attacker classes, each with named defences:

| Attacker class | Examples | Defences (all test-backed) |
|---|---|---|
| **Hostile files & names** on any volume | 4 KiB filenames, non-UTF-8 names, symlink farms, a "directory" that is a fifo/device, junctions on Windows | `VfsUri` parsing is total and rejects `..`/NUL/overlong (property tests); `ops` never follows a symlink that resolves outside the destination root (`SymlinkPolicy`, enforced from change 3); entries are data, never interpreted as paths by the UI |
| **Hostile remote servers** (SMB/SFTP) | fake listings, absurd entry counts, error strings containing credentials, changed host keys | size/count caps on listings before allocation; `FmError::Display` redacts `user:password@` and `password=` shapes (test over every variant); trust-on-first-use host keys with explicit fingerprint confirm, changed key = hard refuse (change 4); secrets held in `secrecy`/`zeroize` types, never `Debug`-printed |
| **Hostile local input** | drop payloads, command params, `prefs.toml` overwritten with junk | param size/depth caps enforced in `dispatch` before any command runs; command fuzz suite (no panic, bounded allocation); prefs parsing capped at 10 MiB, corrupt → defaults, atomic temp-file+rename writes, mode `0600`/dir `0700` |

Standing rules (checked in review and by the `security` spec's tests):

- **No secrets on disk in v1.** `Prefs` is a closed schema with no slot that could hold a password; credentials are memory-only until a later change introduces an explicit, audited store.
- **State files are owner-only** (`0600`/`0700`; Windows restrictive ACL when that path is implemented).
- **No `unsafe` in our crates** — the workspace forbids it; FFI exists only inside vetted dependencies, isolated in L0 backends and listed in the dependency table (§4.4).
- **Bounded everything.** Any allocation sized by input (params, listings, path length, prefs file) has an explicit cap with a test at the cap and above it.
- **Errors are data.** Messages shown to the user or written to logs go through `FmError`, whose formatting redacts credential shapes — a panic-free app that leaks a password in a toast is still a security bug.

**Administrator rights (`properties-advanced-permissions`).** The app itself never runs
elevated. When a local Linux/macOS owner or permission change needs root, the engine's
file job runs one fixed program per item through `fm_fs_local::elevate`: on Linux
`/usr/bin/pkexec /usr/bin/chown -h [-R] -- UID:GID PATH` (or `chmod -- MODE PATH`), on
macOS `osascript` with a constant script that receives the path and numbers as arguments
and quotes them with `quoted form of`. No shell ever sees a file name; ids are numeric;
the path is made absolute and canonical (its last part not followed); root and links are
refused for `chmod`. A dismissed password dialog cancels the job. Recursive changes as
administrator exist only for owner/group (`chown -R` changes links, never follows them).
Windows only changes the owner, with the privileges the app's own token already holds
(`fm_winsec::set_owner`); it never asks for elevation.

Change 3 extends `security` with drag & drop and `ops` rules (destination containment, overwrite policy); change 4 extends it with credential storage, host-key handling and remote listing caps.

---

## 12a. Git status and diff view (`git-status-and-diff`)

`fm-git` (L0, `gix`, read-only, isolated config) computes a per-repo status map (folders aggregate their strongest mark; capped at 200 000 entries) and loads blobs (HEAD/rev/index, 64 MiB cap). `fm-git::diff` aligns two texts with `similar` (binary detection, 32 MiB, 1 000 000-line and 2 s caps, word marks); two sides over 4 MiB together are compared on a thread of their own, one at a time (`diff_cmds/large.rs`), so the local lane stays free. The engine's `git.rs` keeps an LRU of at most 8 repos, refreshed on the local lane after watcher events or a `.git/index`/`HEAD` stamp change; `fm-git::refs` lists branches, tags and recent checkouts (capped) for the revision picker. The diff is a view of the Content pane, not a pane kind: `diff_cmds.rs` derives a `PaneDiff` per Content pane from its subject (one local file inside a repo), defaults to Diff only for a row selected in the Git pane (a Files selection opens in the preview), keeps a sticky per-pane choice (view, revision within the repo, mode, EOL) across selections, loads both sides on the local lane keyed by the file's mtime+size, and drops results when the pane goes away (`content.diff.toggle/picker/rev/next/prev/mode/eol/reload`; F7/Shift+F7 map to next/prev while a diff is shown). Hostile repos are inert: the repository is opened with isolated config (no user/system git config), repo-local `filter.*` drivers are stripped, and no hook, fsmonitor or textconv ever runs. The one thing taken from outside the repository is the user's global ignore file (`core.excludesFile` from the global config, else `~/.config/git/ignore`), set in memory as an absolute path, so what status calls ignored matches `git status`; status also lists ignored entries (matching mode: a folder only when a pattern names it; capped at 10 000) with the rule that ignores each. `core.autocrlf` is honoured by re-checking modified files modulo CRLF (≤1000 per scan); on Windows `true` is the default. Measured: 50 000 files / 500 modified → 78 ms, 21 MB RSS. The UI draws marks in the icon gutter and name tint (`git_marks.rs`) and the Diff view inside the Content pane (`diff.rs`: revision bar, picker, aligned/unified rows).

Split diffs share one horizontal scrollbar and pixel offset for both text
columns; horizontal gestures over either side stay linked. Gutters, row
backgrounds, divider and change markers stay fixed. A two-axis viewport paints
only visible rows with independent text clips per column. Measured line widths
are cached as rows are visited, keyed by document/font/mode; widths never feed
back into pane sizing. Unified diffs use the same virtualized scrolling.

### Git pane (`add-git-commit-panel`)

`PaneKind::Git` is a pane kind (unlike the diff). Writes go through the user's `git` executable (`fm-git::exec`: `add`, `restore`, `rm --cached`, `commit`, `push`; rollback restores from HEAD and moves only the files it removes to the trash), never `gix`, so hooks, signing, templates, attributes and credential helpers behave as in a terminal; `GIT_TERMINAL_PROMPT=0` keeps it from ever prompting, and a missing `git` leaves the pane read-only. The engine's `git_panel.rs` keeps one `RepoPanel` per repository root (checked rows, message, amend, outcome, confirmation; at most 16, shared by panes) and runs each operation on the local lane, one at a time per repo; `git_write_cmds.rs` holds the 14 `git.*` commands. The pane follows the latest Files pane's repository unless pinned (`GitPaneState.pinned`; folded groups persist, the Ignored group starts folded via `ignored_open`, the rest is runtime). Staging ignored paths stops at `Confirm::StageIgnored` (rule per path, also offered when `git add` refuses paths as ignored) until `git.stage {force: true}` runs `git add -f`. `Focus.last_git` lets a `Follow` Content pane show the selected Git row's diff (staged = HEAD vs index, unstaged = index vs file; `PaneDiff.git_staged`) until a Files pane is focused again. Commits, pushes and rollbacks log their command lines and output to the Console. `fm_ui::git_panel` renders the grouped, tri-state checkbox tree with virtualized rows and the commit box; it only dispatches commands.

**Branch switching (`add-git-branch-switch`).** The branch name in the pane's toolbar opens `fm_ui::ref_picker` (shared with the Diff view's revision picker); `git.branches` lists refs on the local lane into `RepoPanel.refs`, `git.switch {branch, create?, stash?}` (`git_branch_cmds.rs`, `git_switch.rs`) validates the name (`fm_git::branch::check_name`), maps `origin/x` to the local `x` or `switch --track`, and runs `git switch --no-guess` plainly first. A refusal is recognised by the tab-indented path list git prints in every language (`fm_git::branch::overwritten`) and becomes `Confirm::SwitchStash`; *Stash and switch* runs `stash push --include-untracked` → `switch` → `stash pop` (stash commands with `--no-literal-pathspecs`: git 2.53's stash breaks on untracked files under `GIT_LITERAL_PATHSPECS`), only pops a stash it made itself, and pops it back on the old branch, ignoring Cancel, when the switch did not happen. Unmerged paths form `Group::Conflicts` (index 3, so the three persisted fold flags keep their meaning) and block Commit.

## 12b. Folder synchronization (`add-file-sync`)

The path picker (`add-path-picker`) is a shared in-app chooser: `Session::picker` (`engine/src/picker_cmds.rs`, `picker.open/navigate/select/accept/cancel`) lists folders through `DirCache` like any pane; `fm_ui::picker` only dispatches. A purpose string routes the result: `sync.left`/`sync.right` are applied to the sync profile by the engine, any other purpose lands in `Session::picked` for the dialog that asked (`dialog.subtitle`, `dialog.playlist`, `dialog.destination`).

`fm-sync` (L1) is a pure library: `compare()` validates a `Profile`, scans both sides (bounded, cancellable), loads the two-way snapshot and builds a `Plan` (one `Item` per path with a `Status` and an overridable `Action`); `run()` executes it through the `fm-ops` copy pipeline, applies attributes (`Vfs::set_attrs`, see the attribute layer in `fm-vfs`), honours the `DeletePolicy` and the deletion `Guards`, and records the snapshot only for verified paths.

`engine::sync_hub` owns the profiles (`sync-profiles.json`, owner-only, no secrets), per-profile `SyncState` and one scan/run thread each (at most four at once). Only `Session::poll()` → `pump_sync()` applies results. The watcher marks a profile dirty from debounced `notify` events (local sides) or a poll interval (remote sides, at least 10 s); it starts a single follow-up compare and auto-applies only a plan without conflicts, permanent deletes or tripped safeguards. `sync_cmds.rs` exposes `sync.open/close/minimize/restore/compare/run/cancel/set_action/filter/sort/confirm.dismiss/watch.start/watch.confirm/watch.cancel/watch.stop`, `sync.profile.*` and `sync.watch.*`; `sync_wizard_cmds.rs` adds `sync.view` (wizard/advanced) and `sync.wizard.go` (steps 0–6, the review compares), rendered by `fm_ui::sync_wizard`; `fm_ui::sync` renders the window and dispatches those ids only; `fm_ui::sync::activity` feeds the Activity panel cards and the status-bar text for minimized, running and watching syncs, and `SyncHub::wake` keeps frames flowing while one is watching.

## 12c. PDF preview, forms and signatures (`add-pdf-preview`)

`fm-pdf` (L1, no I/O, no egui) wraps two pure-Rust parsers: **hayro** renders pages (page or 1024 px tile to RGBA, 16 MP cap, Original/Dark/High-contrast colour modes applied to pixels) and extracts per-page text through its `Device` trait; **lopdf** is the editing graph for AcroForm filling, visual signatures and digital signing. All coordinates handed out are *page space* (points, top-left origin, rotation applied). Every entry point runs behind `fm_pdf::guard` (`catch_unwind`) and is capped: 256 MiB to view, 64 MiB to edit, 100 000 pages, 10 000 fields, depth 32. Module map: `doc` (open, labels, outline, links, permissions, form summary), `render`, `text`, `forms` (field tree, validation, appearance streams from `/DA`/`/Q`), `visual` (drawn strokes, typed names via the bundled OFL Dancing Script outlines, PNG/JPEG images), `write` (one incremental update over the untouched original bytes; encrypted documents are re-encrypted by lopdf, RC4/AES-128/AES-256 tested), `cert` (own PKCS#12 reader: PBES2/AES and legacy 3DES/RC2, key in `Zeroizing`), `sign` (PAdES B-B: `ETSI.CAdES.detached`, 16 KiB `/Contents` placeholder, fixed-width `/ByteRange` patching), `verify` (ByteRange checks, CMS ≤ 64 KiB, RSA/ECDSA, weak-algorithm flags, "changed after signing" by object diff), `secret` (`Secret`, redacted `Debug`, no `Display`).

`fm-content::pdf_prev` reads the file once on the pane's lane and opens it into `Content::Pdf(PdfDoc)` (bytes kept, a locked state for password files, a per-document text/link cache). The engine's `pdf_service::PdfService` has its own two workers (not job lanes), a 192 MiB LRU keyed by (document id, page, scale step of 0.25, colour mode, tile), visible-pages-first queueing per pane (stale requests dropped on every `content.pdf.visible`), a 10 s deadline per page with worker replacement and a two-abandon "too complex" limit, text extraction and a 5 s verification budget. `pdf_view.rs` keeps per-slot `PdfView` state (fit, colours, page, goto requests, selection, password `Secret`); `pdf_view_cmds.rs` exposes `content.pdf.*`. Fill & Sign (`pdf_form_cmds.rs`, `pdf_sign_cmds.rs`) opens two `FormDoc`s on the pool (one validates on the UI thread, the other builds previews and saves); the pane draws the built preview, so what is shown is what will be saved. A dirty session holds the Content pane on its document. Saving builds (and signs, digital last, as its own incremental update) off the UI thread and writes through a file job (`OpRequest::WriteBytes` → `fm_ops::write_bytes`: temp file + rename, conflict prompt, numbered copy names, overwrite refused unless the target still holds the loaded bytes). Quit and pane close ask Save / Don't save / Cancel. Remembered visual signatures live in `<data>/signatures` (`0700`/`0600`, ≤ 8, 8 MiB). The UI (`fm-ui::content::pdf`, `pdf_sign`) only dispatches commands. The renderer's bundled Foxit fonts and Adobe CMaps (BSD-3-Clause) and the Dancing Script font (OFL) are listed in `fm_content::notices`, shown in Help ▸ Third-party Licences (`app.licenses`).

## 12d. Table preview of delimited text (`add-table-preview`)

`fm-content::table` (L1, no threads) holds the model: `scan::scan_record` is the one quote-aware state machine that decides where a record ends (a quote opens a field only at its start, `""` escapes, a quote mid-field is text, `\n` ends a record outside quotes, trailing `\r` trimmed; a quoted field past 1 MiB or a record past 4 MiB without a line break is cut and counted as malformed) and optionally collects fields into a reusable `Fields` buffer (≤ 16 384 fields, ≤ 64 KiB kept per field). Because the indexer, the row reader and the view jobs all call it from a record start, they agree on boundaries whether the bytes come from memory or blocks. `source` has `ByteSource` (`MemSource` for files ≤ 256 MiB, UTF-16 transcoded there; `VfsSource` reading 1 MiB blocks through `Vfs::open_read_at` with a 16-block LRU) and a `Reader` over either. `index` builds the sparse index (offset of every 32nd record). `query` holds the `Filter` (quick filter, ≤ 16 conditions), `SortKey`s (≤ 3), numeric/text keys and `run_view`, which returns `(offset, row number)` pairs within a 512 MiB key budget and 20 M rows. `table::render` returns `Content::Table(TableDoc)`: detected dialect and header, column kinds and widths, the first 2 000 rows and the raw text for the Source toggle.

The engine turns it into `Body::Table(TableView)` (`content_table.rs`). A view owns three threads (`fm-table-index`, `fm-table-rows`, `fm-table-view`; not job lanes, like the other long walks): load + index, row requests (the UI's `TableView::rows` returns cached rows and replaces one "wanted" request), and filter/sort jobs that a newer job supersedes. All stop when the view drops (an `AtomicBool` checked between batches and while idle); results wake the UI through `Session::tables` (`TableHub` waker). `content_table_cmds.rs` exposes `content.table.*`. `fm-ui::content::table` draws the grid with its own `u64` first-row scroll (egui `f32` positions would lose rows beyond ~800 k), lays out only visible rows and columns, and keeps column widths and scroll in egui memory.

## 12d2. Text editor: Edit mode of the Content pane (`add-text-editor`)

No pane kind is added: a Content pane's state gains `edit: Option<EditViewState>` (file, caret, top line, wrap; never the text), and `Session.editors` (`engine::editor_hub::EditorHub`) holds one `EditorDoc` per edited pane. `fm-editor` (L1, no egui, no I/O) owns the text model: `Buffer` over a `ropey` rope with a bounds-checked `(line, column)` API, a coalescing `UndoLog` (user-set step count, 64 MiB cap), encodings and line endings (`sniff`, chunked `Decoder`, `encode_into`), `Finder` (literal/word/case/regex with size limit, deadline and cancel), edit helpers (indent, comment, move/duplicate lines, bracket matching) and `Syntax`, which parses with tree-sitter (approved exception, grammars behind `lang-*` features; SQL uses a small built-in lexer) on a worker and highlights only the requested lines.

Data flow: `editor.open`/`editor.toggle` pick the Content pane (one following the origin Files pane, else any Content pane, else a new split) and submit a load job on the file's lane (`editor_io::load`): symlinks are followed (≤ 8 hops), files over 1 GiB, folders and content with NUL bytes are refused with an "open externally" card, text streams into the inbox in ≤ 1 MiB pieces (the first piece at once, so the first screen shows while the rest loads) and invalid UTF-8 past the sniffed head restarts as Latin-1. `pump_editors()` (from `poll()`) applies results, starts parses (at most two `fm-parse` threads; 8 MiB size cap, 5 s full / 500 ms incremental budget, then plain text) and disk checks after `dir_changed`, and follows the source Files pane while the buffer is clean. A save (`editor_io::save`) encodes a rope clone off the UI thread, compares size and mtime with the baseline from load (a mismatch is a conflict: Reload / Overwrite / Save as, never a silent write) and writes through `fm_ops::replace_contents` (owner-only temp sibling, original permissions, rename over the target, in place when the backend cannot rename, temp removed on failure). Autosave runs on pane focus loss, window blur (`editor.window_blur` from `fm-app`), leaving Edit mode, opening another file and pane close/quit (the close guard saves first, or lists the files in its one prompt when autosave is off); a failed autosave keeps the text dirty and is not retried until it changes. While a buffer is dirty, `advance_slot` keeps the Content pane on its file and raises the warning (autosave off) once per target. `fm_ui::editor` draws only visible lines with a line-anchored scroll (no `f32` pixel heights, so a 1 GiB file scrolls like a small one), lays out lines over 4096 characters as a window around the view, maps syntax kinds to `Tokens::editor_syntax`, and turns keys, IME, clipboard and pointer input into `editor.*` commands; while it has focus the app treats keys as typing.

**Folding, rainbow brackets, live preview (`add-editor-folding-live-preview`).** Folds are view state only: `fm_editor::FoldIndex` holds sorted, disjoint folded ranges (shifted through every `EditRecord`, opened by an edit inside them or by the caret entering), `FoldRanges` says where blocks can fold (tree ranges computed on the parse worker and shipped with `EdMsg::Parsed`, else indentation per line). The widget lays out only visible lines, stepping over hidden ones, and `EditViewState.folds` keeps start lines for the workspace. Rainbow depth comes from the tree for the visible lines and merges into the syntax colours (`Tokens.rainbow`, six colours, 4.5:1 on `bg` and `hover_bg`). A live preview is an ordinary Content pane with `ContentSource::Editor(pane)`: `engine::editor_live` tells the pane's Content slot which text of which editor to show; the slot (see "Content slot" under "Content pane" below) asks for a render after a typing pause (250 ms + 100 ms/MiB, first render at once; over 64 MiB the file on disk is shown while nothing is unsaved). The buffer is cloned only then (a rope, so at no cost) and written out by the first read, on the render thread, in `fm_content::snapshot::SnapshotVfs`, a read-only one-file `Vfs` under the file's own uri, and rendered on a thread through the same path as a file on disk. Copying, reading a table again and a table's rows use that snapshot too. Sources are checked at every poll (no self, no chains, an editor pane never follows), and closing or relabelling panes maps or drops them in `fm-layout`. Code colours come from `Tokens.code` (`theme::CodePalette`), resolved from `prefs.editor.scheme` (App, Warm, High contrast; dark and light each) and shared by the editor and the code preview; `editor_icons` paints the editor's toolbar icons.

## 12e. Archives as folders (`add-archive-vfs`, in progress)

`fm-archive` (L1, no egui, I/O only through a `Source`) reads zip (`zip`), tar plain or
gz/bz2/xz/zst (`tar` + `flate2`/`bzip2`/`lzma-rust2`/`ruzstd`), 7z (`sevenz-rust2`) and
single compressed files. A `Source` is positional and thread-safe: `VfsSource` reads the
archive file through any `Vfs` in 1 MiB blocks with a 32-block LRU, so a zip on SFTP is
listed from its central directory; `SliceSource` and `ConcatSource` cover offsets and
split parts. Each format builds an `Index` (normalised names, implicit folders,
duplicates shadowed, hard links resolved inside the archive, limits from `limits.rs`) and
opens members on demand: small members are read in one go behind a declared-size guard,
big ones and every compressed-tar or 7z member stream through `format::pipe`, a bounded
chunk channel fed by one thread. Every decoder call runs under `catch_unwind`.
`ArchiveFs` serves the index through `Vfs`; `LazyArchive` is the backend registered per
handle and opens the archive on its first use, which is a directory read on the
`archive` job lane.

Locations inside archives are `archive://<handle>/<path>` (`Scheme::Archive`); the handle
is 16 hex digits of SHA-256 over the archive file's uri, so nested archives are just
archives whose file is itself an `archive://` uri. `engine::archive_cmds` keeps the mount
table, a process-wide handle → archive-file table (for `display_path`, which shows
`…/site.zip/www`, and for re-registering restored locations), `archive.enter`,
`archive.open_app`, `archive.unmount`, `archive.password[.forget]`, and
`enter_typed`, which turns a typed path back into an archive location by reading it
from the left (address bar commit and completion); `file.open` routes
archive files to `archive.enter` unless `prefs.archives_browse` is off, and `nav.up` from
an archive root returns to the archive's folder. Passwords are `Secret`s held by the
mount (at most 8, zeroised, never persisted).

Editing: `ArchiveFs` is writable for zip, tar and 7z. Changes live in an in-memory
overlay (added, removed and renamed nodes over the read-only `Index`); nothing touches
the archive file until `archive.save`, which streams the merged tree into a temp file next
to the archive (`.name.fmtmp-<pid>`), checks it, refuses when the archive's size or
modification time changed since it was opened, and swaps it in with a rename that keeps
the old file as a backup until the swap succeeded. Split sets write new parts at the
original size and swap them in the same way (`archive_parts`, with Restore / Delete
Backup Parts after an interruption); `archive.join` writes a numbered set as one file
through the same swap. Spanned zips, RAR, ISO and sets with backup parts are read-only
(`LazyArchive::writable` says why; `file.move` and move-drops out of them are refused,
copy works; `archive_cmds::focused_read_only` disables `WRITE_COMMANDS` there and the
menus show the reason as tooltip). `archive.add`/`archive.add_to`, Extract and Compress run on the `archive`
lane as `fileops` jobs; a job that needs a password parks and the pane asks for it.
Selecting an archive file in a Content pane builds its card (`engine::archive_preview`)
from a private, unregistered `LazyArchive`, so previewing mounts nothing.

Progressive listing: builders that read from the start (tar*, RAR through the tool) add
entries to the mount's `LiveIndex` (`Progress::live`) while the opening job runs;
`LazyArchive::partial_read_dir` copies a folder from it and never waits for the open.
`engine::archive_fill::tick` (from `Session::poll`, paced 250 ms up to 10 s with the
entry count) puts that into `DirCache` as `Slot::Filling`, which readers see as `Ready`
and which the job's own result replaces (Ok or Failed). The RAR tool's stdout is cut
into per-entry blocks (`format/blocks.rs`) as it arrives (`rar::run_stream`); 7-Zip
prints nothing until it has read every volume, so only unrar fills live. The pane's
"Still reading…" note comes from `archive_fill::reading`.
`archive_cmds::cancel_tick` (every poll, only while an archive is opening) calls
`LazyArchive::cancel` when a pane was inside the archive during the open and none is
now; opens for the tree only, running file jobs and an open address bar are left
alone.

Pane states: a failed listing inside an archive is classified by
`archive_cmds::problem` (no RAR tool, nesting limit, signature mismatch) and drawn by
`fm-ui` `archive_state` with its way out instead of a red line. An archive nested deeper
than `MAX_NESTING` is still registered, as a `LazyArchive::refusing` whose every open
fails with the reason, so the pane, history and Up behave as for any archive. Added name
patterns and the spool cap are process-wide settings in `fm-archive`
(`format::set_extra_patterns`, `limits::set_spool_cap_gib`) pushed from `Prefs` by
`display_prefs_cmds::apply_runtime`, like the RAR tool path.

## 13. Change history

| Date | Change |
|---|---|
| 2026-10-22 | Initial architecture (project bootstrap, before change 1). |
| 2026-10-22 | Added §9.1 theming/dark mode as a v1 requirement; added §4.5 SFTP-client-in-a-pane as an explicit requirement (connect flow, lane, credentials, TOFU host keys). |
| 2026-10-22 | Added §12 security threat model; `security` is a first-class capability of change 1 with test-backed requirements. |

### Content pane (`pane-preview`)

`engine::content_types` compiles persisted filename filters into a fixed-priority rule set for single/multi-file render workers and thumbnail candidacy. `prefs.content.filters` validates an atomic replacement of the ordered `{type, patterns}` groups (array order is priority) or a reset, invalidates thumbnail associations and marks preview slots stale. `fm-content::render_configured` accepts an optional renderer association, protects text renderers from binary input and uses content-only fallback when unmatched; the standalone legacy renderer retains its built-in classifier. HTML/CSV associations use text previews.

`fm-content` (L1) turns a `Vfs` entry into a pure `Content` model (text/structured/markdown/image/hex/dir/log/meta/error): magic-byte sniffing, highlighting mapped to semantic `Class`es (tree-sitter through `fm-editor` for languages with a grammar, the same colours as Edit mode; syntect for the rest), capped reads, `catch_unwind` containment. `engine::content_cmds` owns a `ContentHub` of per-pane `ContentSlot`s: the target is the Files pane's selected entries in display order, falling back to its cursor (or a pinned pane). Renders run on the pane's lane with a 15 s budget and come back through an inbox; when to render and which results count is up to the slot (below). Single log files become a `LogView` over `Arc<RwLock<LogDoc>>`: tail-first 8 MiB window, "Load earlier" chunks (64 MiB cap), filters run as jobs and are accepted only for the matching `rev`, Follow polls every 500 ms and survives truncate/rotation. `fm-ui::preview` only draws; colours come from `Tokens::{syntax, level, status}`. Commands: `view.content.toggle`, `pane.content.source`, `content.{zoom,toggle_wrap,toggle_pretty}`, `content.log.*`.

**Content slot (`content-slot`).** `engine::content_slot` owns what one Content pane shows; the terms are in `GLOSSARY.md`. Its shown source is either disk entries (uri, modification time, size, and the recursive and hidden-files settings) or an editor snapshot (uri, opening of the editor, buffer version), so a file and unsaved text of it are never taken for each other. `content_slot::render` holds the rules and does no I/O: `ContentSlot::follow` is told what the pane should show and the time, and answers with nothing or one `Request`, which `Session::run_render` carries out for both kinds. A selection settles for 120 ms; a change inside the shown folder or of a preference renders at once; the same file keeps its view until the new one is there, another file shows the loading state; several files only say that updates are available. Every request has its own token, and a result with any other token is dropped. `Session::shown_file` is the one lookup of the `Vfs`, entry and lane behind what is on screen: whatever reads for the shown item uses it instead of the pane's backend. The slot's fields are private: other modules read through accessors (`content_slot::access`) and change it only through named operations. Tests outside the module fill a slot with `Session::slot_fixture`, which exists only under `cfg(test)` or the `slot-fixture` feature that `fm-ui` enables as a dev-dependency.

View settings come in two groups. Pane settings (`PaneSettings`: zoom mode, magnification, thumbnails) stay when another file is shown. File settings (`FileSettings`: Pretty, source view, Wrap set by hand) are kept with the uri they are for and dropped for another file. A workspace stores both except magnification; restored file settings wait for the first file the pane shows, and count as no unsaved change.

`engine::content_multi` combines up to 64 selected text/log sources into one
document with source-record ranges; images and mixed formats become a grid of
labelled preview cards. The total initial log read window is 8 MiB, expanded by
Load earlier up to 32 MiB, shared across sources; gzip decompression and record
counts are separately bounded (100,000 records across the selection). Source
failures and truncation remain visible. `content.log.order` switches concatenation
to a stable chronological index (unknown timestamps last) on the filter worker,
so search/severity/time filters span all loaded sources without duplicating
their contents. Live tail is single-file only. Source filenames and fold controls
are excluded from text selection; log bodies use selectable labels and a
virtualized cumulative row index for multiline expansion.

Text, structured raw/pretty and Markdown/SVG/RTF source previews share one model,
`fm-content::textdoc::TextDoc` (`preview-whole-text`): the raw text as read
(`Arc<String>`, no second copy), the byte offset of every row, the rows that continue
a split line (a line over 4 000 characters becomes several rows, never cut; the
gutter numbers the first and shows "·", named "continued", on the rest), the cell
width of every row and compact colour runs for the first 20 000 lines within 1 MiB;
spans are made per drawn row. Text and data files are read whole up to
`Limits::text_view_bytes` (1 GiB); Pretty re-indents up to 16 MiB. A file over 1 MiB
is rendered progressively: the first 1 MiB is delivered at once (`loading`, the
slot counts as busy, Pretty waits) and the whole follows even past the time budget.
A file over 1 GiB holds a 1 GiB part starting on a line start (`start_byte`,
`first_line`, gutter numbers are the file's). The wrapped view is virtualized by
character count: per pane, document and column count a prefix-sum cache of wrapped
row starts places only the rows in sight; a file with a line over 4 000 characters
wraps by itself.

Whole-document preview selection is model-backed in `engine::content_text_cmds`,
not egui's visible-label selection: `content.text.select_all` captures the loaded
document identity and raw/pretty mode; `content.text.copy` reads the shown file
itself on its lane, or the editor snapshot of a live preview
(`engine::content_text_copy`, re-indented when Pretty is shown, refused over 64 MiB
with a notice), so the copy is whole, excluding gutters; rendered
Markdown copies the model without formatting. The UI highlights loaded text
and routes Ctrl/Cmd+A and copy only while the preview owns the keyboard.
Document replacement or mode changes make stale selections unavailable.

`content.open {uri}` (`engine::content_open_cmds`) is the explicit, non-toggle
item-context action. It validates the pointed URI against the loaded listing or
Thumbnails view, selects it in its source Files pane, and reuses an existing
Content pane before creating a right split. The Content pane is connected to that Files
pane; maximized-pane mode is cleared so it is visible. Reads and rendering use
the existing asynchronous preview pipeline. The separate `view.content.toggle`
command (Ctrl+Shift+P, "New Content Pane"; the id predates the change) always splits
the focused pane into a new Content pane and never closes one: from an Edit-mode
Content pane the new pane follows that editor live, otherwise it follows focus.

**Find.** `engine::find` holds what every Find has in common: options and their checks, the
compiled pattern, one search thread per view, dropping outdated results, counting and
stepping. A view implements `find::Source`: when two texts are the same one (compared by
the `Arc` it holds, never by a bare address) and a walk over its text that reports each
match at a place of the view's own type. `content_find_cmds` (documents) and
`diff_find_cmds` (comparisons) are two sources, driven by the `content.find.*` commands.
`term_find_cmds` (`term.find.*`) is the third: `fm_term::TextCopy` copies the history once, a
slice per frame, matches hold absolute rows, and new output is searched again without scrolling
or losing the current match (`Source::continues`, `Collector::mark`). The editor's find and replace stays apart in `fm-editor`: it
searches from the caret in text that changes.

Queries cap at 1024 characters, compiled regex/DFA caches at 1 MiB each, and listed matches
at 10 000. A search that is no longer wanted is told to stop, and the next one starts when it
has. Matching runs per line on the raw text (so a match across a row split is found); every
match is counted into a 1 024-bucket histogram for the overview strip, and Next/Previous past
the listed window fetch the next 10 000 onward, so every match is reachable. For a
part of a file over 1 GiB, `engine::content_find_far` scans the rest of the file from
disk on its own thread (4 MiB chunks, lines over 16 MiB in overlapping pieces,
cancelled when the search is replaced), keeping up to 1 000 000 far matches;
going to one loads the part around it (`Session::load_text_part`). The strip marks
the shown part only. Text-line and
Markdown render-segment indices let the UI highlight syntax sections without
changing copyable text, retain text virtualization, and reveal matches
through nested scroll areas. Apart from the far scan, Find performs no filesystem I/O. Ctrl+F is
context-routed before the Files filter shortcut; in logs it opens/focuses the
existing record filter instead. Non-text/card-grid previews disable Find.
Find, zoom and content-specific controls share the source/title toolbar row,
using measured sizing and a truncated title to keep the overflow menu visible
in narrow panes. Logs keep their Filter toggle next to the source selector and
omit the redundant Find button.

Markdown uses `pulldown-cmark` to build a bounded recursive document tree in
`fm-content::markdown`: nested lists/items/quotes, aligned table cells, hard breaks,
task state and inline strong/emphasis/strike/link/code runs. Code syntax spans
reuse `fm-content::highlight` on the worker. Source/line, node, inline, depth and
table budgets set an explicit truncation flag. `fm-ui::content_markdown` lays out
readable proportional documents, top-aligned fixed-column tables with shared row
heights, read-only task boxes, inset quotes and code panels. Tables scroll when
their minimum column widths exceed the pane. No HTML execution, URL activation or
image fetching is introduced. Clipboard export traverses the same tree; table
cells are separated with tabs and task markers retain their checked state.
Code panels reserve a header with a non-selectable language label and a painted
copy icon (50% idle opacity, full on hover/focus). The widget reports a code-block
ordinal to `content.code.copy`; the engine resolves it in the loaded document,
including nested blocks and explicitly targeted multi-file cards, and publishes
only the code through the clipboard outbox. UI labels/tooltips are never part of
the Markdown export or selectable text.
Document-only Atkinson Hyperlegible regular/bold faces are bundled under the SIL
Open Font License in `crates/content/assets/fonts/OFL.txt`; named font families keep
them apart from the interface, whose labels use the bundled Noto Sans, and from the
fixed-width face of code and terminals.

`PaneSettings::scale` holds pane-local 50%-400% content magnification (not stored in
a workspace), independent of image Fit/Actual mode and `Prefs::zoom`. `content.scale.{in,out,reset}` commands
drive common toolbar controls and focused-preview keyboard chords. Content uses
scaled tokens and a temporarily scoped egui style (restored before returning);
image/video sizes, thumbnail cells and multi-file cards also use the pane scale.
Source reads and decoded-image limits do not change. Existing Shift zoom chords
are routed to preview magnification only while a Content pane owns the keyboard;
application-wide zoom remains available through the normal View menu.

### Thumbnails and file activation (`thumbnails-and-open`)

Thumbnails is a view of a Files pane (`ListingView::Thumbnails`, drawn by `fm-ui::gallery`; the command ids stay `content.thumbs.*`). Without subfolders its tiles are the pane's own listing, selected by name. With them `engine::gallery` keeps a gallery per pane: a cancellable scan (at most 20 000 files) on the `fm-gallery` thread, with files selected by their whole uri. File commands get their targets from `Session::gallery_targets`, which answers only with selected files that are on show: not filtered out, hidden or in a folded group. Old Content grids are turned into Files panes when a layout is restored (`gallery::legacy`). `fm-content::thumbs` classifies entries (images, video posters, name tiles), decodes with the existing caps and resizes with `fast_image_resize`; `engine::thumbs` schedules only the visible window on its own worker pool (see §7) and caches results in memory (128 MiB LRU) and on disk (`<cache>/thumbs`, 256 MiB, owner-only). Remote folders show name tiles, phones their own previews, and only local folders can include subfolders.

**Activation** is a command path, not a UI shortcut: double-click/Enter calls `open_cmds::plan` (pure, from the cached listing) → `Navigate` / `Launch` / `ConfirmRun`. `file.open {uri, mode?, confirm?}` re-stats the entry, refuses special files and non-local uris, and starts documents via `opener` or programs via a direct detached spawn — never a shell, and never without `confirm: true` (the UI shows the *Run* / *Open as document* / *Cancel* dialog for programs). Listing paging (`PageUp`/`PageDown`) rides the existing move/extend machinery.

Dependencies added: `opener 0.9` (no default features; `xdg-open`-class hand-off on Linux, `ShellExecuteW`, `NSWorkspace`) and `fast_image_resize 6` (pure Rust, runtime SIMD). Neither needs system libraries or a C toolchain at build time. `fm-content` is pinned to `opt-level = 3` in dev profiles because decode/resize generics are inlined into it.

### Folder summaries and Properties

`engine::summary::SummaryHub` runs every full folder count. A scan is named by folder, scope and hidden-files setting; whoever wants it subscribes, a matching scan is joined, and it stops when nobody is left. Content summaries (of local, SFTP and SMB folders; phones and archives get a bounded look), the Information view and Properties all use it, so they show the same numbers and count once: links add no bytes and other filesystems are not entered. `engine::inspection::Inspection` is one fixed selection being looked at. Properties holds one and never follows the Files pane, so a permission change always goes to the items it was opened on.

### Workspace tabs (`workspaces`)

`Session::layout` is the active tab's layout; inactive tabs park theirs in `Tab.layout` (`engine::workspace`). Each tab gets a disjoint pane-id range so terminals, previews and view indexes of background tabs stay valid. Up to 10 workspaces persist in `workspaces.json` (owner-only, atomic, no secrets); the engine does no I/O: `workspace_tick()` returns the JSON and `fm-app` writes it (~1 s, and on exit). Commands: `workspace.*`.

The **tool dock** (`fm_layout::Dock`, `dock.*`) shows Git, Terminal or Jobs below the panes. Its Git and Terminal panes have a `PaneState` in `Layout::states` but are not in the pane tree, so `Layout::panes()` leaves them out: use `visible_panes()` or `all_panes()` where they count. They are never saved; only the tool, whether it is open and its height are. Collapsing the dock keeps its shell running. At startup every dock is collapsed (`workspace_startup`, `dock_startup`), and its terminal starts in the home folder, not in the folder of a pane.
