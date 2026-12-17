## 1. Strip

- [x] 1.1 `diff_overview::marks`: one mark per change block (rows and unified lines, kind), cached per document
- [x] 1.2 Draw the strip right of the headers and rows: marks (merged when they meet), current change outline, shaded view
- [x] 1.3 Click or drag scrolls the diff so the spot is centred
- [x] 1.4 AccessKit name with the change count; tooltip

- [x] 1.5 The current change follows a hand scroll: `content.diff.current` (no jump), chosen by `diff_overview::follow`
- [x] 1.6 Find matches as ticks (current one in accent), count in the strip's name; unified lines from cached row starts

## 2. Tests

- [x] 2.1 Unit: marks per block, kinds, unified line ranges; no changes → no marks
- [x] 2.2 UI: clicking the strip near its bottom scrolls down; identical files show no strip
- [x] 2.4 Unit `follow`; UI: wheel scroll makes change 2 current with no jump, Next goes on; engine: `content.diff.current` sets it, rejects bad indexes
- [x] 2.5 Unit `hit_line`; UI: three matches give three ticks at their places and "3 Find matches" in the name
- [x] 2.3 Snapshots updated (diff snapshots get the strip)

## 3. Wrap-up

- [x] 3.1 CHANGELOG `[Unreleased]` → Added
- [ ] 3.2 Clippy, fmt, layers, brand-check; Orca check of the strip's name; `log/devlog.md` entry
