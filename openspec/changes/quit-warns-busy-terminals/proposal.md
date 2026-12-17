## Why

Quitting asks first while a copy or a live sync is running, but a program running in a terminal
(a build, a server, an editor, an SSH session) is ended without a word. Quitting by accident
loses that work.

## What Changes

- The quit prompt's "Still running" list SHALL include every terminal that runs a program
  besides its idle shell, named by the program where the system shows it ("“cargo” in a
  terminal"), otherwise "A program in a terminal". With only running work, the prompt offers
  Keep running and Quit anyway, as for copies and syncs.
- The prompt's note says that quitting ends programs running in terminals.
- Closing a pane or a workspace tab whose terminal runs a program asks through the same
  prompt, worded for closing: Keep running or Close anyway. Only the terminals that close are
  listed.
- An idle shell never holds up quitting or closing.

Detection uses the terminal's foreground process group (Linux and macOS); the program name is
read on Linux. Windows cannot tell without FFI, so there terminals do not add to the prompt.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `terminal-pane`: adds a requirement that terminals running a program hold up quitting.

## Impact

- `crates/term/src/session.rs`: `TermSession::foreground_name()` (Linux `/proc/<group>/comm`,
  sanitized and capped).
- `crates/engine/src/app_cmds.rs`: `Session::background_work()` lists busy terminals, so the
  existing quit prompt (`close_guard`) shows them.
- `crates/ui/src/dialogs.rs`: the "Still running" note.
- Tests: foreground job detection and name in `fm-term`; quit asks with a terminal running
  `sleep` and not with an idle shell in `fm-engine`.
