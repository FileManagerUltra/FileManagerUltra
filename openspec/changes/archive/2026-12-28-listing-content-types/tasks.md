## 1. Type names (engine)

- [x] 1.1 `ContentType::singular()` and `ContentRules::type_name(&Entry)` with the strict extension fallback; tests: every type, priority order, custom pattern, dot-files, digits-only, long, spaced, control-character and non-ASCII extensions, folder/link/other
- [x] 1.2 Compiled rules plus a generation counter on `Session`, set when preferences load and by the content filter command (reset included); test that a change raises the generation and a rejected one does not

## 2. Sorting (engine)

- [x] 2.1 Ordering helper for `SortKey::Type` with type names computed once per entry; used by `view_index`; generation in the `ViewIndex` cache key
- [x] 2.2 The Content pane's multi-file order is the pane's order (it reads `view_index`; no code needed)
- [x] 2.3 Tests: groups then names, both directions, folders first on and off, re-sort after a pattern change with the selection kept, same order in the Content pane, in-memory `Vfs` sees no read
- [x] 2.4 Time a Type sort of 100 000 entries against a Name sort; note the numbers in the dev log and act on the design's risk if a frame would notice

## 3. Files pane (UI)

- [x] 3.1 Regular and Details cells use `type_name`; `part n of N` stays; `type_label` removed
- [x] 3.2 Fitted widths from the distinct type names shown, re-measured when the generation changes
- [x] 3.3 Accessibility: rows expose only their name today, not the columns; `files-screen-reader` must use `Session::type_name` when it adds them (noted there)
- [x] 3.4 Tests: cells for known, unknown and extensionless files; width refits after a pattern change; review and update the changed snapshots, dark and light

## 4. Wrap-up

- [x] 4.1 `CHANGELOG.md` `[Unreleased]` → Changed; `docs/architecture.md`: where type names and the Type order come from
- [x] 4.2 Tests for `fm-engine` and `fm-ui` (one crate and suite at a time), snapshots; clippy `-D warnings` for both and `fm-app`; layers; brand-check; fmt
- [x] 4.3 By hand: the Type column works (user, 2026-12-28). Orca reading the type is not part of this change: rows expose only their name until `files-screen-reader`, which has the note
- [x] 4.4 `log/devlog.md` entry; archive (syncs the `listing-columns` delta)
