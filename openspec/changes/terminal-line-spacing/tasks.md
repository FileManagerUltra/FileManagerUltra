## 1. Preference

- [x] 1.1 `terminal_line_spacing_pct` in `Prefs` (serde default 130), getter clamped to 100–200 and rounded to 5 % steps
- [x] 1.2 `prefs.set` validation; tests: 100/110/130/200 persist; 95, 205, 112, 1.1, "wide" → `Err`, value unchanged; hand-edited 300/7 bounded
- [x] 1.3 `Tokens::term_line_spacing` filled from prefs next to `term_font_size`; theme test for the range
- [x] 1.4 Preferences › Terminal: labelled "Line spacing" slider (100–200 %, step 5) with percentage; nothing in pane header, context menu or shortcuts; kittest: found by label with its value, keyboard changes it

## 2. Metrics and painting

- [x] 2.1 `metrics()`: row height = glyph height × spacing, rounded to physical pixels; keep glyph height for the text offset
- [x] 2.2 Paint text centred in the row (pixel-rounded offset); underline relative to the glyph box; backgrounds, selection, cursor and link highlight fill the full row
- [x] 2.3 Check hit-testing, double/triple click, links and the rows/cols sent to `terminal_resize` use the spaced height; spacing change behaves as a normal resize
- [x] 2.4 Unit tests: rows reported for a given pane height at 100/130/200 %; `cell_at` at row boundaries with spacing

## 3. App-drawn box and block characters

- [x] 3.1 Replace `box_arms` with a table for U+2500–U+257F: per-arm weight (none/light/heavy/double), rounded corners, dashed forms as solid
- [x] 3.2 Painter: light/heavy/double strokes scaled to the font (≈ cell width / 8, ≥ 1 px, pixel-aligned); double lines meet correctly at corners and junctions; arcs for rounded corners
- [x] 3.3 Block elements U+2580–U+259F: eighths, halves, quadrants as filled rects; shades at 25/50/75 % foreground over background
- [x] 3.4 Fallback to the font for anything else and for cells with combining marks
- [x] 3.5 Unit tests: table coverage (every code point in both ranges handled or deliberately font-drawn), arm weights of samples (`╔`, `┿`, `╭`), block rects (`▄`, `▐`, `▚`)

## 4. Snapshots and checks

- [x] 4.1 `egui_kittest` snapshots, dark and light: prompt + output at 130 %, selection across rows at 130 %, box/double/heavy/block test pattern at 200 % (no gaps); update existing terminal snapshots for the new default
- [x] 4.2 Manual check: mc, dialog, htop/btop, a Powerline prompt at 100/130/200 % and with terminal zoom; note results in `docs/development.md`

## 5. Windows

- [x] 5.1 Settle-then-resize: preview the spacing while the slider moves, send the pty resize once stable ~150 ms or on release; test that intermediate values do not resize the session
- [x] 5.2 Geometry/snapshot tests at `pixels_per_point` 1.25 and 1.5: whole-pixel rows, seam-free double box and blocks
- [x] 5.3 Clippy and tests on Windows (Windows desktop session when reachable, otherwise CI) Checked manually by the user on Windows, 2026-12-20.
- [x] 5.4 Manual check on Windows 11 at 100/125/150 % scaling: PowerShell with oh-my-posh, cmd, WSL with mc and btop, slider drag with PowerShell open; add the steps to `docs/development.md` Checked 2026-12-20 on Windows 10 22H2 at 200 % display scaling (terminal zoom up to 400 % also fine), build 4: all passed; not on Windows 11 or at 100/125/150 %, no oh-my-posh, WSL mc/btop not installed (user accepted).

## 6a. Tighter than the font (user request, 2026-12-17)

- [x] 6a.1 Range 75–200 % (`TERMINAL_LINE_SPACING_RANGE`, params doc, theme bound); `prefs.set` refuses 70; hand-edited 7/0 read as 75 %
- [x] 6a.2 `row_height` may go below the glyph only under 100 %; whole pixels; monotone in the spacing
- [x] 6a.3 Two-pass grid paint (backgrounds, selection, cursor, box/block glyphs, then text); snapshots at 100 %+ unchanged
- [x] 6a.4 Snapshot `terminal_tight_spacing` (descenders over a coloured row, reverse video, blocks, selection) dark and light; preference hint updated

## 6. Wrap-up

- [x] 6.1 `CHANGELOG.md` `[Unreleased]`: Added: Line spacing setting for terminals (default 130 %); Changed: terminal rows are slightly roomier; box and block characters join at any spacing
- [x] 6.2 `cargo test -p fm-engine -p fm-ui --lib --tests`, snapshots; clippy `-D warnings`; `cargo xtask layers`; `cargo xtask brand-check`; `cargo fmt --all -- --check`
- [ ] 6.3 Append to `log/devlog.md`; archive (syncs the `terminal-pane` delta)
