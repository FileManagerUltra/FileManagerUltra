## MODIFIED Requirements

### Requirement: Console entries
The engine SHALL keep a Console log of entries, each with a monotonically increasing id, a timestamp, a source (`job`, `sync`, `sftp`, `smb`, `local`, `git`, `phone`, `network`, `app`), a level (`info`, `warn`, `error`), a one-line text and optional detail text. Entries SHALL be appended only by the engine (from job events, sync reports, backend results and commands), never by the UI, and appending SHALL never block.

#### Scenario: A copy job is logged
- **WHEN** a copy of three files finishes with one skipped on conflict
- **THEN** the Console has one `job` entry summarising it and its detail lists each file with copied or skipped

#### Scenario: A failure is logged with its cause
- **WHEN** an SFTP upload fails on a full remote disk
- **THEN** an `error` entry from `sftp` names the file and the actionable error text
