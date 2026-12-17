## 1. Shared widget

- [x] 1.1 Split `diff_overview.rs` into `overview_strip.rs` (spans in content y, view, ticks, click target, AccessKit, tooltip) and the diff adapter; diff behaviour and snapshots unchanged
- [x] 1.2 Unit tests for the widget (tick merging, click → offset clamping)

## 2. Content preview

- [x] 2.1 Text/code/structured: ticks where matches are drawn (exact), others by row pitch when only rows in sight are drawn
- [x] 2.2 Markdown: ticks where each match is drawn (exact)
- [ ] 2.2b PDF: its Find highlights pages on its own path; not on the strip yet
- [x] 2.3 Click/drag scrolls the preview; strip hidden while Find is closed
- [x] 2.4 Tests: ticks at the right fractions; no strip with Find closed; snapshots with Find open

## 3. Editor

- [x] 3.1 Ticks from the editor's matches in visual lines (folds, wrap); click scrolls without moving the caret
- [x] 3.2 Tests: ticks move with edits; click keeps the caret; no strip with Find closed

## 4. Wrap-up

- [x] 4.1 CHANGELOG `[Unreleased]`
- [ ] 4.2 Clippy, fmt, layers, brand-check; Orca check of the strip names; `log/devlog.md` entry
