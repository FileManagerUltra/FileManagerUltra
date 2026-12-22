## 1. Spike and shared foundations

- [ ] 1.1 Spike with Orca (X11, Wayland), NVDA and Narrator: a `ListBox` with `active_descendant` and rows; a live region; a modal `Dialog`; record what each speaks in `docs/development.md` and settle open question 1 (fallback: announce the cursor row)
- [ ] 1.2 Test helper `a11y_dump` (role, name, description, state, position) in `fm-ui` tests; record the audit of the Files pane, tree, Places and ten dialogs as the baseline
- [ ] 1.3 Split the terminal `Announcer` core into `fm-engine/announce.rs`; `Session::announce(text, Politeness)`, quiet-period merge, cap, dedupe, `a11y_active` flag; terminal behaviour unchanged (existing tests green)
- [ ] 1.4 Pref `announce_file_changes` (default on) in `prefs.set` with validation tests; Preferences › General › Screen reader checkbox (labelled, keyboard operable) with a `dialog_interaction` test and updated snapshots
- [ ] 1.5 `fm-ui/a11y.rs`: app live region (polite status + assertive alert, one frame then empty), `dialog`, `field_error` helpers; call the live region once per frame from `fm-app`

## 2. Listing

- [ ] 2.1 Pure `row_description` and `row_label` (kind, size, modified, type, Git, unusable reason, Details columns; no trailing slash; control characters replaced) with unit tests including hostile names
- [ ] 2.2 List container node, per-row `position_in_set`/`size_of_set`/description, path moved to tooltip only; built only when the tree is active
- [ ] 2.3 Cursor row as the list's active descendant while the pane has keyboard focus; the list takes AccessKit focus without changing Tab order or key handling
- [ ] 2.4 Column headers as `ColumnHeader` with sort direction (Regular, List sort button, Details); current-folder and parent rows named and described
- [ ] 2.5 `egui_kittest` tests: list role/name; row name, kind, size, position, selected state; folder without slash; cursor follows arrows; Details columns in the description; sort direction; hostile names absent from the tree

## 3. Announcements

- [ ] 3.1 Folder opened / empty / read error for the focused pane (with active quick filter count), from `Session::poll`
- [ ] 3.2 Selection changes ("N selected", or the name for one), merged while keys repeat
- [ ] 3.3 File-job completion and failure summaries; every `notice` and `info` message through setters that also announce
- [ ] 3.4 Engine tests: each source announces once, bursts merge, caps hold, pref off is silent, no formatting without `a11y_active`; kittest test that the live region carries the text for one frame and a repeat is spoken again

## 4. Tree, Places, chrome

- [ ] 4.1 Tree: `Role::Tree` container, `TreeItem` rows with level, expanded, selected, loading/error; names without leading blanks; cursor as active descendant
- [ ] 4.2 Places as a list with labels and path descriptions; breadcrumbs as a navigation group of named buttons; status bar counts as one named group
- [ ] 4.3 Context menus (file, tree, header): items are `MenuItem`s with their shortcut in the description; fix any that are not
- [ ] 4.4 kittest tests for tree walk (expand, level, selected), Places names, status bar text, context-menu items

## 5. Dialogs

- [ ] 5.1 `dialog_style::window` marks every dialog (not panels, `panel_at`) a modal `Dialog` named by its title; a body-text description hook for confirmations (delete, overwrite, unmount, close archive)
- [ ] 5.2 Focus: first field or default button on open, previous focus restored on close, fallback to the pane's list; Tab stays inside (existing `focus_nav` tests green)
- [ ] 5.3 Audit and fix unnamed fields in New folder, New file, Rename, Select pattern, Destination, Playlist, Compress, Open with, SFTP, archive password, sync wizard, Preferences, Properties
- [ ] 5.4 Validation and operation errors via `field_error`: invalid state, linked text, assertive announcement once per change
- [ ] 5.5 kittest tests per dialog family: Dialog role and name, every field and button named, error announced and linked, focus in and out

## 6. Wrap-up

- [ ] 6.1 `docs/development.md`: manual checks (Orca, NVDA, Narrator, VoiceOver) for the file panel and dialogs: open folder, arrow through rows, select, open, copy with completion, rename with an invalid name, delete confirmation, tree, Places
- [ ] 6.2 `docs/architecture.md`: generic announcer, listing/tree nodes, dialog helper
- [ ] 6.3 `CHANGELOG.md` `[Unreleased]`: Added: screen readers can browse files, folders and dialogs and hear folder, selection and file operation updates
- [ ] 6.4 `cargo test -p fm-engine -p fm-ui --lib --tests`, snapshots; clippy `-D warnings` on those crates and `fm-app`; `cargo xtask layers`; `cargo xtask brand-check`; `cargo fmt --all -- --check`; `cargo deny check`
- [ ] 6.5 Manual run with Orca on Linux, and NVDA and Narrator on Windows
- [ ] 6.6 Append to `log/devlog.md`; archive after `terminal-screen-reader` (syncs the deltas)

Note (from `listing-content-types`): when a row exposes its Type column, take the text from `Session::type_name`.
