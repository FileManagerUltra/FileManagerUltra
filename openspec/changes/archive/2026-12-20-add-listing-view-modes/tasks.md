## 1. Refactor the listing (no behaviour change)

- [x] 1.1 Shared row painter (`RowLayout`: Regular / Details / List) used by every mode; new modules `listing_flow.rs` (List) and `listing_details.rs` (Details) instead of a full split of `listing.rs`
- [x] 1.2 Regular keeps its elastic sizing unchanged (tests pass); Details has its own N-column sizing (content fit, drag a left edge, double-click to fit)
- [x] 1.3 List navigation is pure (`Flow::target`), Regular/Details keep the existing row navigation
- [x] 1.4 All `fm-ui` tests green; listing snapshots updated only for the new header toggle

## 2. State and data model

- [x] 2.1 `fm-layout`: `ListingView` enum, `PaneState::view: Option<ListingView>`, `DetailsColumns`/`ColumnPref`/`ColumnId` (unknown-tolerant), `ListingState::scroll_x`, all serde-defaulted; `Layout::validate` drops unknown/duplicate ids and caps at 24
- [x] 2.2 `fm-layout`: `SortKey::Column(ColumnId)` keeping the existing serde names; round-trip and old-state-file tests
- [x] 2.3 `fm-vfs`: `Entry` gains `created`, `accessed`, `uid`, `gid`, `owner`, `group`, `attributes` (serde-defaulted); update `Entry::new` and testkit's in-memory `Vfs`

- [x] 2.4 `fm-engine` prefs: `default_view` (clamped on read, unknown → Regular) and `prefs.listing.view {mode}` with bad-params tests
- [x] 2.5 Engine sets the default view on every new Files pane (split, new workspace, kind change) and resolves `None` on layout load; tests that the preference never changes open or saved panes

## 3. Backends fill cheap metadata

- [x] 3.1 `fm-fs-local` Unix: times, uid/gid and cached owner/group names from the existing metadata (bounded id cache); tempdir tests
- [x] 3.2 `fm-fs-local` Windows: created, accessed, attribute flags (compiled for Unix only here; needs a Windows build check)
- [x] 3.3 `fm-fs-sftp`: uid/gid/atime and names from `longname`; hostile `longname` test (overlong, control chars)
- [x] 3.4 `fm-fs-smb`: created, accessed and attribute flags from the directory query; owner stays `None`

## 4. Property extraction

- [x] 4.1 Add `kamadak-exif` to the workspace; `cargo deny check` green
- [x] 4.2 `fm-content::props`: image dimensions/bit depth (header-only) and EXIF fields with formatting helpers (`1/250 s`, `f/2.8`, …), reading through a 512 KiB `Take`
- [x] 4.3 `fm-media::probe`: audio tags, duration, bitrate, sample rate, channels without decoding (headers and tags only, tags capped at 64 KiB, no cover art, no ffmpeg)
- [x] 4.4 PDF page count and Info dictionary through `fm-pdf` (files up to 32 MiB; `fm-pdf` parses the whole file)
- [x] 4.5 Shared string sanitizer (`fm_vfs::display_text`): 256-char cap, strip control and bidi-override characters
- [x] 4.6 Hostile-input tests: truncated/looping IFDs, huge tag counts, bogus audio headers, broken PDF trailers, overlong/bidi strings → empty values, no panic

## 5. Engine

- [x] 5.1 `engine/src/props.rs`: bounded property pool (2 workers, queue cap 256, newest-first; requests for folders no pane shows are dropped), cache keyed by (uri, size, mtime) capped at 50 000 files (oldest out first), results applied in `Session::poll()`
- [x] 5.2 Visible-row requests dedupe; requests for left folders are dropped (scrolled-away rows fall off the bounded queue); local-only rule for content columns; Windows owner via `stat_full`; folder item count capped at 100 000
- [x] 5.3 Sorting: in-memory comparators for listing-provided columns; whole-folder fill (cap 20 000) with progress and a single re-sort for lazy columns; missing values last
- [x] 5.4 `engine/src/view_mode_cmds.rs`: `view.mode.list|regular|details|cycle` (cycle List → Regular → Details), `view.details.columns`, `view.sort.column`; register in `commands.rs`
- [x] 5.5 Command tests: mode switch keeps selection/focus/sort and submits no job; non-Files pane → notice; malformed params → `Err` (registry fuzz covers all new ids)
- [x] 5.6 Property pool tests (on real temp files: content reads are local-only, so the testkit `Vfs` does not apply): bounded queue under fast scrolling, cache invalidation on changed mtime, failures leave values empty without notices

## 6. List view

- [x] 6.1 `listing/flow.rs` pure geometry: rows per column, shared column width (measured per revision/scale, 120..=360, ≤ pane width), index ↔ cell, visible column range; unit tests incl. 200 000 entries
- [x] 6.2 Paint visible columns only through the cell layer; `.`/`..` as first cells; truncation with ellipsis and tooltip
- [x] 6.3 Horizontal scrolling (wheel maps to horizontal), `scroll_x` persisted, refresh keeps position, reflow on resize keeps the cursor visible
- [x] 6.4 Keyboard: Up/Down wrap columns, Left/Right jump a column (clamped to first/last), Page keys by visible columns − 1, Home/End, Shift-extend
- [x] 6.5 Mouse: click/Ctrl/Shift/double-click, context menus (cell and empty space), drag out, drop on folder cell, position bar (rubber band and inline rename do not exist in the listing; dropped from the spec)
- [x] 6.6 Sort dropdown button in the header (Name, Size, Modified, Type, direction, Folders first; shows a Details-only key's name); keyboard operable

## 7. Details view

- [x] 7.1 Table layout over the pane's chosen columns; cell formatters per column; pending placeholder vs "not available on this location" tooltip
- [x] 7.2 Pinned Name (≥ 160 px) with horizontally scrolled column area; header scrolls with rows
- [x] 7.3 Column chooser on header right-click: grouped catalogue with check marks, Reset to default columns; dispatches `view.details.columns`
- [x] 7.4 Resizing and double-click fit persist through `view.details.columns`; any header click sorts, with a progress indicator for lazy fills

## 8. Header, menu and shortcuts

- [x] 8.1 Header toggle button (List/Regular/Details icons in `tool_icons.rs`, theme tokens only) at the right end of the header in all modes: shows the current mode, click/Enter/Space dispatch `view.mode.cycle`, tooltip names current and next mode and the shortcuts
- [x] 8.2 `fm-app`: View › View mode flyout (List/Regular/Details radio items with shortcuts, separator, Next view mode), disabled for non-Files panes; shortcuts Ctrl+F1/F2/F3 in the shortcut table and the shortcut reference
- [x] 8.3 Verified: Ctrl+F1–F3 fire as app shortcuts outside a terminal; a focused terminal keeps Ctrl chords for the shell (existing rule), and view modes do not apply to terminals
- [x] 8.4 Preferences › Files: Default view choice row (radio-group behaviour, keyboard operable) dispatching `prefs.listing.view`

## 9. Tests, docs and finish

- [x] 9.1 `egui_kittest` snapshots: List, Regular (unchanged), Details with default and EXIF columns, sort dropdown open, column chooser open, Preferences › Files with Default view — dark and light
- [x] 9.2 Kittest interaction tests: List keyboard navigation, header toggle cycling through all three modes, all modes rendering in both palettes
- [x] 9.3 Update `docs/architecture.md` (listing layout split, property pool) and the user docs for view modes and columns
- [x] 9.4 `CHANGELOG.md` `[Unreleased]` → Added: List and Details views, column chooser with photo/audio/PDF properties
- [x] 9.5 `cargo test` for touched crates, `cargo clippy --all-targets --all-features -- -D warnings`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo fmt --all -- --check`, `cargo deny check`
- [x] 9.6 Append the `log/devlog.md` entry (what landed, test counts, frame cost at 200 000 entries in List view, open items)

## 10. Fixes from the visual test (2026-12-09)

- [x] 10.1 Content columns fit their values (re-measured as values arrive, ≤ 250 ms, header ≤ width ≤ 360 px); Name keeps 35 % of the pane (160–420 px)
- [x] 10.2 Cut-off Details cells show `Column: value` in the row tooltip; cut names show in full in every mode
- [x] 10.3 Orientation, Flash, Exposure program, White balance, Metering mode in plain words; reserved codes empty
- [x] 10.4 Ranges: latitude ≤ 90°, real calendar dates, exposure ≥ 1 µs, f-number ≥ 0.5, ISO ≥ 1, audio year 1000–9999
- [x] 10.5 TIFF dimensions (`image` `tiff` feature), HEIC/HEIF/AVIF/CR3 from `ispe`, raws from EXIF pixel size
- [x] 10.6 Stored bit depth for PNG, GIF and BMP
- [x] 10.7 A symlink to a folder gets an Items count
- [x] 10.8 List view scrolls by whole columns; End leaves no half column at the left
- [x] 10.9 Listing rows carry their name for screen readers (all modes)
- [x] 10.10 Re-run the visual harness on `tests/listing-columns` and `tests/exif-hostile`
