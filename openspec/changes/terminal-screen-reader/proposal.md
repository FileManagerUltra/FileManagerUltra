## Why

Screen-reader users cannot use the terminal at all: its grid is painted, so nothing of its text, cursor
or new output reaches the accessibility tree. Research for this change also found a bigger gap: the
app is built without eframe's `accesskit` feature, so no platform bridge (AT-SPI on Linux, UI
Automation on Windows, NSAccessibility on macOS) is compiled in. The roles and names many widgets
already set (`widget_info`) are only visible to `egui_kittest` tests, never to Orca, Narrator or
VoiceOver, and the screen-reader checks described in `docs/development.md` cannot pass today.

## What Changes

- **Turn on the platform accessibility bridge** (eframe `accesskit`), so the whole app is visible to
  screen readers on Linux (X11 and Wayland), Windows and macOS. The tree is only built while an
  assistive technology is connected, so others pay nothing. **Approved 2026-12-11:** new dependencies
  (`accesskit_winit` with its per-platform adapters; MIT/Apache-2.0) that contain platform FFI, like
  `winit` and `cpal` already do.
- **New `accessibility` capability**: the app-wide baseline (bridge on, every control has a role, name
  and state, painted widgets add their own nodes, keyboard operable, tested by role/name, checked by
  hand with a screen reader).
- **Terminal text for screen readers**: the terminal is exposed as a terminal with one text run per
  visible row, the cursor as the caret and the selection as the text selection, so screen readers can
  read, review and navigate it by character, word and line.
- **New output is announced**: completed output lines are announced politely, debounced and capped;
  the line being typed is not (screen readers already echo typed keys); full-screen programs (vim,
  htop) are not announced automatically. Preferences › Terminal gets an "Announce new output" setting
  (on by default), shown only in Preferences.
- **Read again**: a new `term.read_output` command announces the last command's output again (no
  default shortcut; in the Terminal menu and command list).
- **Exit is announced**: "Process exited (code N)" is announced, and the Restart button is reachable.
- **Bounded**: text and announcements given to assistive technology are capped and stripped of
  control characters (security).

## Capabilities

### New Capabilities

- `accessibility`: the platform bridge, the app-wide screen-reader baseline and how it is verified.

### Modified Capabilities

- `terminal-pane`: terminal text, caret, selection and announcements for screen readers; the
  announce preference; `term.read_output`; the exit announcement; `Terminal commands` lists the new
  command.
- `security`: text from terminal output passed to assistive technology is bounded and inert.

## Impact

- Root `Cargo.toml`: eframe feature `accesskit`; `Cargo.lock` grows (`accesskit_winit`,
  `accesskit_unix` with `atspi`/`zbus` — `zbus` is already in the tree via `souvlaki` —,
  `accesskit_windows`, `accesskit_macos`); `cargo deny check`; `vendor/egui-winit` is built with its
  `accesskit` feature (re-check the vendored diff).
- `crates/term`: an absolute "rows scrolled" counter (vendored `vt100` grid, recorded in
  `vendor/FM-VENDORED.md`) so completed output can be found even when history is full.
- `crates/engine`: `term.read_output` command, announce preference with `prefs.set` validation,
  bounded announcement queue per terminal.
- `crates/ui/src/terminal.rs`: accessibility nodes (terminal, text runs, caret/selection, live
  region), exit announcement. `crates/ui/src/preferences.rs`: the setting.
- `docs/development.md`: screen-reader manual checks per platform; existing claims re-verified.
- Depends on nothing; `terminal-scrolling`'s screen-reader requirements need the bridge from this
  change to reach real screen readers, so land the bridge first.
