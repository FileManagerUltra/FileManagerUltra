## 1. Rename

- [x] 1.1 `Layout.maximized` (serde alias `zoomed`), `toggle_maximize`, `fix_maximize`
- [x] 1.2 `pane.maximize {pane?}` in `arrange_cmds.rs`; menu/shortcut tables in `fm-app`
- [x] 1.3 Specs, architecture doc

## 2. Header button

- [x] 2.1 `Icon::Maximize` / `Icon::Restore`; `maximize_button` in the pane header, hidden with one pane
- [x] 2.2 Tests: command with/without `pane`, bad params, old saved field, header toggle state
- [x] 2.3 Changelog
