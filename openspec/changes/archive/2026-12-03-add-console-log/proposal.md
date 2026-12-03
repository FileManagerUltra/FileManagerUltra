## Why

The app does a lot on the user's behalf: file jobs, folder sync (including live "keep
in sync"), SFTP/SMB transfers, and soon Git commands. Today the only trace is the
Activity panel, which shows recent failures, warnings and hints, and the opt-in
diagnostic log, which deliberately records no paths. Advanced users cannot answer
"what exactly did it just do?": which files a sync copied or deleted, which transfer
failed and why, which git command ran with what output. A browser-style developer
console answers that, and it is the foundation the planned Git commit panel
(`add-git-commit-panel`) needs to show the git commands it runs.

## What Changes

- **A Console**: a bottom panel with one chronological, read-only list of what the
  app did, one line per event with time, source (`git`, `sync`, `sftp`, `smb`,
  `local`, `job`, …), level (info, warn, error) and text. Expanding a line shows
  detail (full command line, stdout/stderr, per-file results, error chain).
- **Out of the way.** The panel is closed by default. A small, unobtrusive status-bar
  button always opens it (no preference); `console.toggle` also has a View menu entry.
- **Filters and tools**: filter by source and level, text search, follow the tail,
  copy selected lines, copy all, save to a text file, clear.
- **Sources feeding it** in this change: file jobs (what was copied/moved/deleted/
  trashed, skipped, conflicts and their resolution, failures), Synchronize Folders
  (plan applied, per-item results, live-sync triggers and runs), and remote
  backends (connect, disconnect, per-file transfer results and errors on SFTP/SMB).
  Git commands will use the same API from `add-git-commit-panel`.
- **Bounded and private**: in memory only (nothing written unless the user saves),
  ring buffer of the most recent 5 000 entries, long text and detail truncated,
  secrets redacted before an entry exists. Unlike the diagnostic log, the Console
  does show paths: it is the user's own view of their own actions.
- Everything is a command (`console.*`) with bad-parameter tests.
- **Out of scope**: persisting the log across sessions, remote/telemetry export,
  replacing the Activity panel (it stays the place for notices and hints), logging
  of read-only browsing (listings, previews).

## Capabilities

### New Capabilities
- `console-log`: the entry model, bounded buffer, sources, redaction, panel, filters, commands and the status-bar button

### Modified Capabilities
- `job-progress`: finished jobs SHALL also write their per-item outcome to the Console
- `security`: Console entries are redacted and never persisted automatically

## Impact

- `fm-engine`: new `console.rs` (buffer, API) and `console_cmds.rs`; hooks in `fileops`, `sync_hub`, remote connect paths.
- `fm-ui`: Console panel widget and status-bar button; `fm-app`: View menu entry, shortcut.
- No new dependencies, no new crates, no layering change: lower layers return reports and the engine records them.
