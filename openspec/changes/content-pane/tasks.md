## 1. Mechanical rename (no behaviour change; tree green after each step)

- [x] 1.1 `crates/preview` → `crates/content` (`fm-content`): `git mv`, package and dependency names, `xtask/src/layers.rs`, notices paths, `deny.toml`, `THIRD-PARTY-NOTICES.md`, AGENTS.md/CLAUDE.md crate lists
- [x] 1.2 `fm-layout`: `PaneKind::Content` (deserialise `"Preview"` too), `preview_source` → `content_source` with alias, related types; tests for old workspaces
- [x] 1.3 `fm-engine`: `preview_*` modules and types → `content_*`, `preview.*` ids → `content.*`, `Prefs` `preview_*` fields → `content_*` with serde aliases, `pane.kind.set` alias `preview`; registry/fuzz tests; test loading 0.4.5 preferences
- [x] 1.4 `fm-ui` and `fm-app`: modules (`preview*.rs` → `content*.rs`), menus, shortcut tables, test and snapshot names (`git mv` the PNGs, never delete)
- [x] 1.5 Grep for `preview` in code: only the Preview mode, serde aliases and third-party names remain

## 2. Name and letter (user-visible)

- [x] 2.1 `PaneKind::label` → "Content", `switcher_key` → `C`; layout tests
- [x] 2.2 Texts that name the pane: command labels, tooltips, errors, Preferences, shortcut list, menus; texts naming the read-only mode keep "Preview"
- [x] 2.3 `view.content.toggle` keeps `Ctrl+Shift+P`, menu entry View ▸ Content; test the shortcut table and that no other command uses it

## 3. Mode label

- [x] 3.1 Engine: `ContentMode` and `content_mode(pane)` in the order of the spec table; tests for each mode, for precedence (Editing over Compare, N files over Folder) and for no subject
- [x] 3.2 UI: mode chip with icon in the Content header, replacing the editor's Editing/Viewing badge; Editing filled in the editing colour, others muted; subject truncates first
- [x] 3.3 Snapshots: each mode chip in dark and light, plus a narrow pane

## 4. Header titles

- [x] 4.1 Terminal current folder, Git repository name, Media current title, Trash empty; no kind label on the left
- [x] 4.2 Snapshots of Terminal, Git and Trash headers; re-render baselines with old wording and check them

## 5. Docs, specs and wrap-up

- [x] 5.1 README, `docs/` (architecture crate map), help texts
- [x] 5.2 CHANGELOG entry (Changed), clippy per crate, `cargo xtask layers`, `cargo xtask brand-check`, fmt, `cargo deny check`, devlog entry
- [x] 5.3 Sync the deltas and `git mv` spec folders `preview-pane` → `content-pane`, `preview-thumbnails` → `content-thumbnails`, `table-preview` → `content-table`, and update their text
