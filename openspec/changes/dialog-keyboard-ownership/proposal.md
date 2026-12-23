## Why

A dialog has the keyboard only if someone added it to a separate list
(`dialogs::window_owns_keyboard`). Several never were: "File exists", a job's "Continue?",
"Password needed", the pane-type switch, the host-key windows and Synchronize Folders. While one
of those is open, keys still reach the pane behind it: Enter opens the focused row and Delete
starts a delete there (found by reading the code, not yet reproduced). The same kind of bug was
fixed once before (`78854da`).

Esc has a related problem: most dialogs look at the key without consuming it, so one press can
answer two dialogs, for example cancel a waiting copy and close Preferences.

## What Changes

- Every floating window is a **dialog** or a **panel** (see `GLOSSARY.md`). An open dialog has the
  keyboard; a panel (Activity, Equalizer) leaves it to the panes unless one of its fields is
  being typed in.
- Drawing a dialog is what gives it the keyboard, so a new one cannot be forgotten.
- The dialog opened last is on top and is the only one that gets Esc and Enter.
- **Synchronize Folders** is a dialog. To use pane shortcuts during a sync, minimize it.
- A running job's question ("File exists", "Continue?", "Password needed") **waits** until no
  other dialog is open, so a key meant for one dialog never answers another. Meanwhile the status
  bar and the Activity panel say "Waiting for your answer"; clicking that shows the question.

Not in this change: copying the other files while a question waits (`copy-asks-at-end`).

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `app-shell`: dialogs and panels, keyboard ownership, Esc and Enter order.
- `job-progress`: job questions wait for open dialogs, with a visible status.

## Impact

- `crates/ui`: `dialog_style.rs`, every caller of `dialog_style::window`, `dialogs.rs`, `jobs.rs`,
  `media_audio.rs`, `pane_switcher.rs`; the key guards in the panes.
- `apps/fm-app`: `menu.rs` (shortcut routing), `main.rs`.
- `crates/engine`: one command that shows a waiting question.
- Overlaps `files-screen-reader` task 5.1, which marks every shared window as a modal dialog for
  screen readers. It should do so for dialogs only, not panels.
