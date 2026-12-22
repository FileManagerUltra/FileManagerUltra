## 1. Type names (engine)

- [ ] 1.1 `ContentType::singular()` and `ContentRules::type_name(&Entry)` with the strict extension fallback; tests: every type, priority order, custom pattern, dot-files, digits-only, long, spaced, control-character and non-ASCII extensions, folder/link/other
- [ ] 1.2 Compiled rules plus a generation counter on `Session`, set when preferences load and by the content filter command (reset included); test that a change raises the generation and a rejected one does not

## 2. Sorting (engine)

- [ ] 2.1 Ordering helper for `SortKey::Type` with type names computed once per entry; used by `view_index`; generation in the `ViewIndex` cache key
- [ ] 2.2 The Content pane's multi-file order uses the same helper
- [ ] 2.3 Tests: groups then names, both directions, folders first on and off, re-sort after a pattern change with the selection kept, same order in the Content pane, in-memory `Vfs` sees no read
- [ ] 2.4 Time a Type sort of 100 000 entries against a Name sort; note the numbers in the dev log and act on the design's risk if a frame would notice

## 3. Files pane (UI)

- [ ] 3.1 Regular and Details cells use `type_name`; `part n of N` stays; `type_label` removed
- [ ] 3.2 Fitted widths from the distinct type names shown, re-measured when the generation changes
- [ ] 3.3 Accessibility: the row exposes the type text shown wherever it exposes the Type column; checked by role and label
- [ ] 3.4 Tests: cells for known, unknown and extensionless files; width refits after a pattern change; review and update the changed snapshots, dark and light

## 4. Wrap-up

- [ ] 4.1 `CHANGELOG.md` `[Unreleased]` → Changed; `docs/architecture.md`: where type names and the Type order come from
- [ ] 4.2 Tests for `fm-engine` and `fm-ui` (one crate and suite at a time), snapshots; clippy `-D warnings` for both and `fm-app`; layers; brand-check; fmt
- [ ] 4.3 By hand: a mixed folder locally and on SFTP or SMB, sort by Type, add a pattern in Preferences; Orca reads the type
- [ ] 4.4 `log/devlog.md` entry; archive (syncs the `listing-columns` delta)
