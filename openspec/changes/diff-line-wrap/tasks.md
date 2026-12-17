## 1. Wrap layout

- [x] 1.1 Add `crates/ui/src/diff_wrap.rs`: per-character display widths (ASCII/tab fast path, cached glyph widths, zero-width combining marks), break offsets per line with the "space or punctuation in the last third, else between characters" rule, one visual line for a character wider than the column
- [x] 1.2 `WrapLayout`: per-row counts (side-by-side = max of both sides), prefix sums, `y → row` and `row → y` lookups, identity layout when wrapping is off
- [x] 1.3 Cache keyed by the diff, column width, font size and layout; recompute only on key change (no resize debounce: the pass is linear, see design 4)
- [x] 1.4 Unit tests: break points, tabs, CJK and emoji widths, combining marks, an over-wide character, empty lines, prefix sums and lookups at the ends, identity layout, hostile input (a 2 MiB single line)

## 2. Diff view

- [x] 2.1 Enable the Wrap button for text diffs in `content.rs`; keep it disabled with its tooltip for pictures and binary/size notices
- [x] 2.2 Read `slot.wraps(prefs.content_wrap)` in the diff view; hide the shared horizontal scrollbar and ignore horizontal scroll while wrapping
- [x] 2.3 Virtualize by visual lines: visible range, total height and row rectangles from `WrapLayout`
- [x] 2.4 Paint wrapped rows in both layouts: slices per visual line, word highlights split across slices, row backgrounds and change markers over the full height, padding on the shorter side
- [x] 2.5 Gutter: number on the first visual line only, a muted wrap mark on continuation lines
- [x] 2.6 Hit testing, drag selection, word double-click and copy through `WrapLayout`; copy returns the original text
- [x] 2.7 F7/Shift+F7, Find centring and the current-match/current-change outlines use visual positions
- [x] 2.8 Keep the top row in place when wrap is toggled or the width changes

## 3. Tests

- [x] 3.1 kittest snapshots: wrapped side-by-side and unified diffs, dark and light, including a padded shorter side and a Find match on a continuation line
- [x] 3.2 Interaction tests: copy across a wrap point, F7 on a change below a tall wrapped row centres it, toggling wrap keeps the top row
- [x] 3.3 The Wrap toggle in a diff exposes its pressed state and name to AccessKit; disabled Wrap shows its tooltip on hover (pictures)
- [x] 3.4 Performance check: a generated 2 MiB pair computes its wrap layout within budget, and a frame lays out only visible rows

## 4. Docs and wrap-up

- [x] 4.1 Mention diffs in the `content.toggle_wrap` label/help and the Preferences › Content wrap text
- [x] 4.2 CHANGELOG `[Unreleased]` → Added: long lines in diffs can wrap
- [ ] 4.3 `cargo clippy -p fm-ui -p fm-engine --all-targets --all-features -- -D warnings`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo fmt --all -- --check`
- [ ] 4.4 Orca check of the Wrap toggle in a diff; `log/devlog.md` entry
