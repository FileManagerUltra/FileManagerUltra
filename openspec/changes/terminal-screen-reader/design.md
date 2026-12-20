## Context

egui builds an AccessKit tree (`widget_info`, `ctx.accesskit_node_builder`), and `egui_kittest`
tests already query it by role and label. But the workspace enables eframe with
`default-features = false` and without the `accesskit` feature (root `Cargo.toml`), and `Cargo.lock`
has no `accesskit_winit`: no platform adapter exists, so screen readers see an empty window.

The terminal (`crates/ui/src/terminal.rs`) paints a `Snapshot` of the visible grid from `fm-term`
(vendored `vt100`). It adds no accessibility nodes. Output arrives on a reader thread and is applied
in `Session::poll()`.

## Goals / Non-Goals

**Goals:**

- Platform bridge on for Linux (X11, Wayland), Windows and macOS, at no cost without a screen reader.
- An app-wide baseline (`accessibility` capability) that future changes are checked against.
- A terminal that screen-reader users can read, review, select in, and hear new output from.
- Bounded, sanitised text towards assistive technology.

**Non-Goals:**

- Auditing and fixing every existing widget now (the baseline makes it required for new work; an
  audit can follow as its own change).
- Exposing the whole scrollback as text (history is reached by scrolling; `terminal-scrolling`).
- Braille-specific formatting, sounds, or a self-voicing mode (no built-in speech).
- Announcing full-screen programs' redraws.

## Decisions

### D1. Enable eframe's `accesskit` feature

Add `"accesskit"` to the workspace eframe features. This builds `egui-winit` (our vendored copy;
its `accesskit` feature already exists) with `accesskit_winit`, which picks `accesskit_unix`
(AT-SPI over D-Bus via `zbus`, works on X11 and Wayland), `accesskit_windows` (UIA) or
`accesskit_macos`. egui only builds the tree after the adapter reports an active assistive
technology, so the cost without one is nil. FFI lives inside those crates, like `winit`'s own;
workspace code stays `unsafe`-free. The new dependencies were approved by the user on 2026-12-11;
still run `cargo deny check` and add a note in AGENTS.md §7 like the media/souvlaki entries.

*Alternative:* our own AT-SPI/UIA bridge. Rejected: far more code and `unsafe` on Windows/macOS.

### D2. Terminal node and text runs

The terminal's interact `Id` becomes a `Role::Terminal` node (label "Terminal, <folder>"), so egui
focus maps to screen-reader focus. Children: one `Role::TextRun` per visible row, built like egui's
`update_accesskit_for_text_widget`: `value` (row text, wide continuation cells skipped, trailing
blanks trimmed on hard line ends, `"\n"` appended at hard line ends, none for soft wraps),
`character_lengths` (UTF-8 bytes per char), `character_positions`/`character_widths` (column ×
cell width, wide = 2 cells), `word_starts`, bounding box. Node ids: terminal id `.with(row)`.
Caret: `TextSelection` collapsed at the cursor; when a selection lies within the visible rows, the
selection's anchor/focus instead (clamped to the view otherwise). Built only when
`accesskit_node_builder` returns `Some` (tree active), at most rows × cols cells.

*Alternative:* one node whose value is the whole screen. Rejected: no caret/word/line navigation.

### D3. Finding completed output

`fm-term` gains an absolute row number: the vendored grid counts every row scrolled off the top
(`rows_scrolled_total`, `u64`, kept even when history evicts). Absolute row = total + screen row.
Per terminal the engine keeps `announced_through` (absolute row) and, when `term.input` sends a line
ending (`\r`), records the cursor's absolute row as the submitted command line. In `Session::poll()`,
once output has been quiet ~150 ms (or 500 ms passed since the first pending line), rows from
`announced_through` up to (not including) the cursor row are read (screen or retained history),
minus the submitted command line row, sanitised (D6) and joined; the result becomes the terminal's
pending announcement, and the same text (capped) is kept as "last output" for `term.read_output`.
Lines updated in place with `\r` (progress bars) are only read once they complete. Rows lost to
eviction before reading are summarised ("and N more lines"). Alternate screen: nothing is queued.

*Alternative:* capture the raw byte stream. Rejected: cursor movement and redraws make raw text
wrong; the grid already has the final text.

### D4. Announcing

An announcement is published as a live region: a child node of the terminal (`Role::Status`,
`Live::Polite`) whose label is set to the announcement text; the platform adapters turn the label
change into an announcement. Only the focused terminal publishes. Two such children take turns: a new
announcement goes into the one not used last and the other is emptied, so each announcement is a
change from empty and the same text can be announced again (`term.read_output`). The text stays
until the next announcement: Narrator and NVDA read the name after the UIA event arrives, so a text
shown for one frame (the first version) was gone before they looked; Orca gets it in the event. The exit
banner uses the same mechanism with "Process exited (code N)".

**Spike first** (task 1.3): confirm with Orca, Narrator and VoiceOver that AccessKit 0.25 live-region
label changes are spoken; if a platform does not speak them, fall back for that platform to setting
the terminal's own description/value change, and record the result in `docs/development.md`.

### D5. Preference and command

`terminal_announce_output: bool` (default true, `#[serde(default)]`), validated by `prefs.set`,
shown only on Preferences › Terminal. `term.read_output {pane?}` in a new
`engine/src/term_a11y_cmds.rs` (per AGENTS §5), enabled when a terminal is focused; it re-queues the
last output or "No output". Listed in the Terminal menu and command list, no default shortcut (all
free `Ctrl+Shift+…` chords are global app shortcuts; can be bound in Preferences › Shortcuts).

### D6. Sanitising (security)

Before anything reaches the tree: drop C0/C1 controls (except the `\n` we add), U+202A–U+202E,
U+2066–U+2069, U+200E/U+200F; cap each run at the terminal's column bound, each announcement at
1 000 chars, the pending buffer at 64 KiB, and the rate at two announcements per second per
terminal. Output cannot reach the node's name, role or actions: the label is built by the app,
output only appears in run values and the live region's text.

### D7. Windows

- **Adapter:** `accesskit_windows` serves UI Automation: text runs become a UIA TextPattern (NVDA and
  Narrator review by character/word/line), live-region label changes raise `LiveRegionChanged`,
  which NVDA and Narrator speak (JAWS support varies; best effort). The spike (task 1.3) covers NVDA
  and Narrator explicitly; if live regions prove unreliable, fall back to UIA notification events if
  AccessKit offers them, otherwise to the terminal's value change.
- **Renderer:** Windows builds use wgpu (change `windows-wgpu`) and the vendored `egui-winit`; the
  adapter is created by eframe with the window, independent of the renderer. Re-check that the
  vendored move-repaint patch does not interfere (the tree updates on the next frame anyway).
- **ConPTY repaints:** ConPTY does not stream the program's bytes; it renders its own buffer and
  re-sends whole screens after resizes, clears and on start-up, and may move rows into scrollback
  while doing so. Because announcements are taken from the grid (D3), only rows past
  `announced_through` count; additionally, for ~300 ms after a resize the engine re-arms
  `announced_through` to the cursor's absolute row so repainted rows are not read again, and a row
  whose sanitised text equals the last announced text at that absolute row is skipped.
- **Echo:** PSReadLine redraws the input line with colours and cursor moves; the submitted line is
  still the cursor row at Enter, so the skip rule holds. Tests use recorded ConPTY output of
  PowerShell, cmd and `wsl` sessions (fixtures), plus a live `cfg(windows)` smoke test.
- **Line ends:** ConPTY ends lines with CRLF and sometimes wraps itself; soft-wrap flags from the
  grid decide joins, never raw bytes.

## Risks / Trade-offs

- [New dependencies with platform FFI and a D-Bus connection on Linux] → user approval, deny check;
  the adapter only connects when the session bus/AT-SPI is present and fails quietly otherwise.
- [Vendored egui-winit with `accesskit` behaves differently from upstream] → our diff only touches
  repaint on `Moved` and counters; re-diff and test with the feature on.
- [Echo detection is heuristic] (readline redraws, multi-line commands, prompts without newline) →
  only the submitted cursor row is skipped; the worst case is hearing the command once; covered by
  tests for bash/zsh/PowerShell-like output.
- [Chatty programs] → completed lines only, debounce, rate and size caps, setting to turn it off,
  `term.read_output` to catch up.
- [Live regions differ per platform] → spike before building on them (D4).
- [Tree cost while a screen reader runs] → rows × cols per frame for the focused terminal; other
  terminals expose their runs too but only the focused one announces; measure with 400 × 120.

## Migration Plan

Land in this order: bridge (D1) with a quick Orca/Narrator check, then the terminal nodes, then
announcements. Rolling back the bridge is removing one feature flag.

## Open Questions

- Should `term.read_output` get a default shortcut? Proposed: none; users bind one.
- Should unfocused terminals announce when they finish a long command ("Command finished in
  Terminal 2")? Proposed: not in this change.
