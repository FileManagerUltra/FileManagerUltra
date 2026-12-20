# console-log Specification

## Purpose
TBD - created by archiving change add-console-log. Update Purpose after archive.
## Requirements
### Requirement: Console entries
The engine SHALL keep a Console log of entries, each with a monotonically increasing id, a timestamp, a source (`job`, `sync`, `sftp`, `smb`, `local`, `git`, `phone`, `network`, `app`), a level (`info`, `warn`, `error`), a one-line text and optional detail text. Entries SHALL be appended only by the engine (from job events, sync reports, backend results and commands), never by the UI, and appending SHALL never block.

#### Scenario: A copy job is logged
- **WHEN** a copy of three files finishes with one skipped on conflict
- **THEN** the Console has one `job` entry summarising it and its detail lists each file with copied or skipped

#### Scenario: A failure is logged with its cause
- **WHEN** an SFTP upload fails on a full remote disk
- **THEN** an `error` entry from `sftp` names the file and the actionable error text

### Requirement: Bounded in-memory log
The Console SHALL keep at most the 5 000 most recent entries, dropping the oldest. Text SHALL be cut at 1 000 characters and detail at 64 KiB, with a visible truncation marker. Entries SHALL NOT be written to disk unless the user saves them.

#### Scenario: Storm of events
- **WHEN** a sync applies 50 000 items
- **THEN** the buffer holds at most 5 000 entries, memory stays bounded, and the UI frame rate is unaffected because large runs are summarised with per-item detail capped

#### Scenario: Nothing persisted
- **WHEN** the app exits normally or abruptly
- **THEN** no Console file exists unless the user used Save

### Requirement: Logging is always on and cheap
The Console SHALL record entries whether or not its panel is open, so opening it shows what already happened. Recording SHALL cost no more than building one short entry per finished operation: progress ticks, directory reads and previews SHALL NOT be logged, per-item detail for a run SHALL be capped (first 200 items plus a count), and nothing SHALL be formatted per frame.

#### Scenario: Panel closed
- **WHEN** a copy finishes while the Console is closed and the user opens it afterwards
- **THEN** the entry for that copy is already listed

#### Scenario: Huge run stays cheap
- **WHEN** a sync applies 50 000 items with the Console closed
- **THEN** it adds one summary entry with capped detail, and the run's duration and memory are not measurably different from before this change

### Requirement: Sync is reported
Synchronize Folders SHALL log the start of a plan application, one summary entry at its end (copied, replaced, deleted, skipped, failed counts), and per-item results in detail. "Keep in sync" SHALL log each triggered run with what changed and any failures, and the watcher starting and stopping.

#### Scenario: Live sync run
- **WHEN** live sync copies two new files after a change event
- **THEN** a `sync` entry records the run and lists both files

### Requirement: Remote backends are reported
Connecting, disconnecting and failing to connect to an SFTP or SMB location SHALL be logged, as SHALL each file transfer's outcome (copied bytes or the error). Credentials SHALL never appear.

#### Scenario: Wrong host key
- **WHEN** an SFTP connect is refused for a changed host key
- **THEN** an `error` entry from `sftp` says so without any password or key material

### Requirement: Opt-in console panel
The Console panel SHALL be closed by default. `console.toggle` shows or hides it as a bottom panel and is listed under the View menu. A small, unobtrusive status-bar button SHALL always be present and toggle it; there is no preference for it. The panel SHALL render correctly in dark and light themes using semantic tokens.

#### Scenario: Default
- **WHEN** a fresh install starts
- **THEN** the panel is closed and only the small status-bar button is visible

#### Scenario: Open
- **WHEN** the user clicks the button
- **THEN** the panel opens with the log and follows new entries

### Requirement: Filter, search and export
The panel SHALL filter by source and minimum level and by case-insensitive text, keep following the newest entry until the user scrolls up, and offer `console.copy` (selected or all visible lines as text), `console.save` (to a user-chosen file, through a job lane) and `console.clear`. Rows SHALL be virtualized.

#### Scenario: Only git errors
- **WHEN** the filter is source `git`, level `error`
- **THEN** only matching entries are listed and Copy copies exactly those

### Requirement: Console commands
`console.toggle`, `console.clear`, `console.copy {scope}`, `console.save {path}` and `console.filter.set {source?, level?, text?}` SHALL be registered commands. Malformed params (unknown source or level, non-string text, oversized text, non-object params) SHALL return an error and change nothing.

#### Scenario: Bad filter
- **WHEN** `console.filter.set {"level":"loud"}` runs
- **THEN** it returns an error and the filter is unchanged

