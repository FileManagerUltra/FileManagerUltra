## ADDED Requirements

### Requirement: Elevated owner and permission changes
Elevation SHALL happen only after the user chooses it for one apply, only on local Linux and macOS, and SHALL run exactly one fixed program (`/usr/bin/pkexec` with `/usr/bin/chown` or `/usr/bin/chmod`; on macOS `/usr/bin/osascript` with a fixed script) with numeric ids, an absolute canonical path and `--` before it, never through a shell string built from input. The app SHALL NOT see, store or cache the administrator password or the elevated session. Changing the owner away from the current user SHALL ask for confirmation.

#### Scenario: Hostile file name
- **WHEN** an elevated change is prepared for a file named `x; rm -rf ~ $(id) "quote` or starting with `-`
- **THEN** the program receives the name as one argument after `--` and nothing else is run
