## 1. Find Files

- [x] 1.1 Read `design.md` and `specs/file-search/spec.md`. Confirm `search.rs` already uses Show in Files. Keep unrelated edits intact.
- [x] 1.2 Reflow form, status and filter. Check narrow layout, Stop, Recent, folder completion and minimize/restore.
- [x] 1.3 Replace row buttons with one footer. Keep double-click and context menus. Verify header alignment and keyboard access.
- [x] 1.4 Test duplicate filenames, sorting during search, hidden selection, new search and right-click on another row. Assert command target, not only highlight.

## 2. Synchronize Folders

- [x] 2.1 Read `specs/sync-ui/spec.md`. Restyle mode controls in `sync.rs` without changing handlers.
- [x] 2.2 In `sync_wizard.rs` implement numbered steps, compact fallback and scrollable body with stable footer.
- [x] 2.3 Stack path controls, label Swap folders and Next destination. Verify all seven steps and preserved Review confirmations.
- [x] 2.4 Test blank paths, swap, Back, saved setup and mode switching. Assert no sync starts from navigation.

## 3. Acceptance

- [x] 3.1 In `crates/ui/tests/snapshots.rs` cover search results and Folders in both themes; inspect Goal and Review. Check narrow widths, enlarged text, keyboard order and accessible names. Update only intended baselines.
- [x] 3.2 Run `cargo test -p fm-ui`, `cargo clippy -p fm-ui --all-targets --all-features -- -D warnings`, `cargo fmt --all -- --check`, `cargo xtask layers` and `cargo xtask brand-check`. Report skipped checks.
- [x] 3.3 Update affected help, `CHANGELOG.md` and `log/devlog.md`. Mark only verified tasks complete. Report remaining issues; do not archive automatically.

## 4. After the first try-out

- [x] 4.1 Find Files: labels beside their fields; the window can be made smaller and larger.
- [x] 4.2 Keeping in sync: say why changes wait, and Apply changes in Review; Review in Jobs.
- [x] 4.3 Ask about deletes only when everything in a folder would go, or when they are permanent; not for a percentage.
- [x] 4.4 Turning arrows for syncs that are kept going.
