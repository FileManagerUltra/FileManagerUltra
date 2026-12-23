## Why

A copy or move stops at the first file that already exists and does nothing more until the user
answers. Someone who starts a large copy and walks away comes back to find it stopped near the
start. The stopped job also keeps the only worker for large file jobs of its kind of location, so
other copies there do not start either. With `dialog-keyboard-ownership` a question can wait
longer, which makes both worse.

## What Changes

- A copy, move or duplicate **sets aside** files that already exist and goes on with the rest. The
  status shows how many need an answer.
- When the rest is done, the job **frees its worker** and asks about the set-aside files together,
  with a count ("1 of 3"). "Apply to all" covers the files that are left.
- The answers run as a short second pass. A file that changed since it was set aside is asked
  about again, never overwritten on an old answer.
- **Cancel** in "File exists" now means: leave this file and the ones after it alone. Everything
  else is already copied. Cancel in the Activity panel still stops a running copy.
- **Later** (also Esc and ×) closes the question without an answer, so the panes have the keyboard
  again. "Waiting for your answer" brings it back.
- A move keeps the original of each set-aside file until it is answered.
- Quitting with answers open lists them in the quit prompt.

Unchanged: trash and delete already go on past items that fail and never ask halfway. Adding to
an archive, extracting, joining parts and saving a PDF still ask on the spot: an archive is
saved as a whole, so it needs every answer first.

Builds on `dialog-keyboard-ownership`, which lands first.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `conflict-resolution`: set aside and ask at the end; what Cancel means; checking again.
- `job-progress`: a job that waits for answers.
- `app-shell`: quitting with answers open.

## Impact

- `crates/ops`: `transfer.rs`, `ctx.rs` (set-aside files in the report, second pass).
- `crates/engine`: `fileops.rs`, `job_cmds.rs`, `close_guard.rs`, `app_cmds.rs`, `console_feed.rs`.
- `crates/ui`: `dialogs.rs` ("File exists"), `jobs.rs`.
