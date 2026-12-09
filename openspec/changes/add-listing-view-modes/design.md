## Context

`crates/ui/src/listing.rs` (~2 000 lines) draws one layout: a virtualized table with Name plus three elastic detail columns (`ColumnSizing`, `columns()`, `ColumnDrag`), widths stored in `PaneState::col_widths: [f32; 3]`. Sorting is `SortSpec { key: SortKey { Name, Size, Mtime, Type }, … }` in `ListingState`, driven by `view.sort.*` commands. `Entry` carries `size`, `modified`, `permissions` and `hidden`; the richer `Attrs` (btime, atime, uid/gid, owner/group names, DOS flags) only exists through `Vfs::stat_full`, used by Properties and sync. Thumbnails (`content-thumbnails`) already prove the pattern for lazy, visible-rows-only, bounded work with an inbox applied in `Session::poll()`.

Constraints: UI thread never blocks; `Color32` only in `theme.rs`; shortcuts are global; features work on local, SMB and SFTP (an honest "not available here" is allowed, as with local-only thumbnails); hostile input is capped.

## Goals / Non-Goals

**Goals:**
- Three modes (List, Regular, Details) per pane, switchable by command, a View menu flyout, shortcuts and a header toggle button; new panes start in the default mode from Preferences.
- List view: column-major, horizontal scroll, virtualized, full keyboard/mouse parity.
- Details: user-chosen columns from a large catalogue (Total Commander–style), default Permissions/Owner/Group, any column sortable.
- No regression to Regular: it stays pixel-identical (existing snapshots unchanged).

**Non-Goals:**
- A thumbnail/icon grid mode (decided: three modes only).
- Dragging headers to reorder Details columns; named column sets per file type (Total Commander's custom column sets). Order follows the catalogue.
- Content-derived columns on SMB/SFTP; video metadata (would need ffmpeg); editing properties from the listing.
- Global (cross-pane) column sets: the set is per pane.

## Decisions

**1. Mode and column state live in `fm-layout`.** `PaneState` gains `view: Option<ListingView>` (`None` in state files from before; `Layout::validate` resolves it to the preference default, so the resolved value is what gets saved) and `details: DetailsColumns { columns: Vec<ColumnPref { id: ColumnId, width: f32 }> }`, defaulting to Size, Modified, Type, Permissions, Owner, Group. `ColumnId` is a `#[serde(other)]`-tolerant enum so unknown ids from newer versions deserialize to `Unknown` and are dropped in `Layout::validate`. `ListingState` gains `scroll_x: f32` (List and Details horizontal offset). `col_widths` stays for Regular, so Regular is untouched. *Alternative:* one generic column list for Regular too; rejected because it would re-open the tuned Regular resizing behaviour and its snapshots.

**2. `SortKey` grows to cover every column.** `SortKey` becomes `Name | Size | Mtime | Type | Column(ColumnId)`; the existing four keep their serde names. Listing-provided columns compare in memory. Lazy columns compare from the property cache, missing values last. *Alternative:* restrict sorting to cheap columns; rejected because sorting photos by date taken is a main use case.

**3. `Entry` carries cheap metadata; everything else is lazy.** Add `created`, `accessed: Option<SystemTime>`, `uid`, `gid: Option<u32>`, `owner`, `group: Option<Arc<str>>`, `attributes: Option<u32>` (DOS flags), all serde-defaulted. Backends fill them only from data they already have in `read_dir`:
- fs-local Unix: the `Metadata` it already stats; names through `names::user/group` behind a per-backend `Mutex<HashMap<u32, Arc<str>>>` (bounded, e.g. 4 096 ids) so a 200 000-entry folder resolves each id once. `Arc<str>` keeps memory flat (most rows share one owner).
- fs-local Windows: `created`/`accessed`/`file_attributes()` from `Metadata`; owner stays `None` and is lazily filled via `stat_full` (fm-winsec).
- fs-sftp: `attrs.uid/gid/atime`, names from `longname` parsing (already partly present at `fs.rs:222`).
- fs-smb: the directory query already returns times and attributes.
*Alternative:* fill everything lazily through `stat_full`; rejected because it would make Owner on Linux cost one syscall batch per visible row and break "sort by owner without a job".

**4. A property pool in `fm-engine`, modelled on thumbnails.** New `engine/src/props.rs`: one request per (file, kind of read: image, audio, PDF, folder count, Windows owner), a bounded queue (cap 256, newest-first; requests for folders no pane shows are dropped each `poll()`), 2 worker threads, results applied in `poll()` into a cache keyed by `(uri, size, mtime)` and capped at 50 000 files (oldest out first; strings are capped at 256 characters). Extractors are pure functions in lower crates, called by the workers:
- `fm_content::props::image_props(reader) -> Option<ImageProps>` (dimensions/bit depth via `image`'s header-only decoders; EXIF via `kamadak-exif` on a bounded `Take` reader).
- `fm_media::probe::audio_props(path) -> Option<AudioProps>` (symphonia probe + metadata + duration from the track's duration or frame count; average bitrate from file size; no decoding, no ffmpeg).
- PDF: the existing `fm_pdf::Document::open` + `info()`/`page_count()`; it parses the whole file, so only files up to 32 MiB are read.
- Item count: bounded `read_dir` on the local backend.
- Windows owner: `Vfs::stat_full`.
The UI asks for the visible rows' missing properties each frame (cheap: a cache lookup per visible cell); the request is deduplicated in the engine. Whole-folder fill for sorting (decision 2) uses the same pool with a cap of 20 000 and a progress counter. *Alternative:* reuse the job lanes; rejected (lanes are for file ops and listings, and long property fills would starve them).

**5. EXIF crate: `kamadak-exif`.** Pure Rust, BSD-2-Clause (already allowed in `deny.toml`), no unsafe, supports JPEG, TIFF, HEIF, PNG, WebP containers, mature. *Alternative:* `nom-exif` (MIT, also video containers) — bigger dependency tree (nom, tokio-optional); revisit if video metadata is wanted later.

**6. UI: one cell layer, three layouts.** `listing.rs` is split:
- `listing/cell.rs`: paints one entry (icon, name, git mark, selection, focus, dimming) into a rect. Shared by all modes.
- `listing/table.rs`: today's Regular code, generalized over a column list for Details (Regular passes its fixed three). Elastic resizing extends from 3 to N columns; Details adds a pinned Name and a horizontally scrolled column area when the sum exceeds the room.
- `listing/flow.rs`: List view. Geometry is pure: `rows = max(1, floor(h / row_h))`, `col_w = clamp(widest_name + icon + pad, 120, min(360, pane_w))`, index ↔ (col, row) math, visible column range from `scroll_x`. Unit-tested without egui.
- `listing/header.rs`: column headers (Regular/Details) or the sort dropdown (List), plus the mode switch icons (new icons in `tool_icons.rs`) at the right end.
- `listing/keys.rs`: navigation maps keys to a target index through a `Layout` trait (`step`, `row_jump`, `page`) so List and table modes share selection/anchor logic.
Widest-name measurement reuses the content-fitting cache (per directory revision and font scale).

**7. Commands in `engine/src/view_mode_cmds.rs`.** `view.mode.list|regular|details|cycle {pane?}`, `view.details.columns {pane?, columns}`, plus a `view.sort.column {pane?, id}` for sorting by catalogue columns (the four existing sort commands remain). All validated before touching state, covered by the registry fuzz tests.

**8. Default view is a preference, the actual mode is workspace state.** `Prefs` gains `default_view: ListingView` (Regular, clamped on read) set by `prefs.listing.view`. `PaneState::new*` cannot see prefs (fm-layout is below engine), so the engine sets `view` when it creates a Files pane (split, new workspace, pane-kind change) and when it validates a loaded layout. Changing the preference never touches open panes. *Alternative:* store only a workspace-wide mode; rejected because panes side by side often want different modes (List for a photo dump, Details for the target).

**9. Switching UI: a flyout and one toggle.** The View menu gets a `View mode` submenu (egui `menu_button` inside the View menu) with three radio items and Next view mode, driven by the command registry like other menu entries. The header gets one icon button showing the current mode; a click dispatches `view.mode.cycle`. *Alternative:* three header icons; rejected per user preference for one compact control, the flyout covers direct choice.

**10. Shortcuts Ctrl+F1 / Ctrl+F2 / Ctrl+F3.** Ctrl+digit and Ctrl+Shift+digit are workspace tabs; Ctrl+F-keys are free in the shortcut table. Ctrl+F1/F2 match Total Commander's Brief/Full. The terminal maps bare F1–F4 to escape sequences; the app shortcut must be taken before the terminal sees Ctrl+F1–F3 (shortcuts are global), which needs a check in `terminal.rs`.

## Risks / Trade-offs

- [Total Commander users expect Ctrl+F3 to sort by name] → document the chord in the shortcut editor; it is rebindable.
- [`Entry` grows ~56 bytes per row; 200 000 rows ≈ 11 MiB more] → names are shared `Arc<str>`; acceptable, measured in the virtualization benchmark.
- [Owner name lookups on Linux hit NSS (LDAP/SSSD) and can be slow] → resolved on the listing lane with the id cache, never on the UI thread; a slow lookup delays one listing once.
- [Sorting by a lazy column on a big folder takes time] → capped at 20 000, progress shown, single re-sort at the end; above the cap the header explains why and keeps the old order.
- [Details with many columns looks cramped on small screens] → pinned Name plus horizontal scroll; widths persist.
- [Splitting `listing.rs` risks Regular regressions] → do the split first as a pure refactor with the existing snapshots and tests green before adding modes.
- [EXIF GPS shown in the listing] → it is only displayed from the user's own files and never sent anywhere; no change to privacy posture.

## Migration Plan

All new state fields are `#[serde(default)]`; old workspaces open in the preferred default view (Regular unless changed) with default Details columns. Downgrading drops the unknown fields (serde ignores them). No data migration.

## Open Questions

- Should the column chooser later support reordering by drag (non-goal now)?
- Should a new pane copy the Details set of the pane it was split from, instead of the default?
