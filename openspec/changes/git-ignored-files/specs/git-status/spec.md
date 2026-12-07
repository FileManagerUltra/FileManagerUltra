## ADDED Requirements

### Requirement: Ignored entries match the user's git
Ignored entries SHALL be those `git status --ignored` reports for the user: the repository's `.gitignore` files and `info/exclude`, plus the user's global ignore file, taken from `core.excludesFile` in the repository config, else in the user's global git config (`~` expanded), else git's default `$XDG_CONFIG_HOME/git/ignore` (`~/.config/git/ignore`). Only that file's patterns SHALL be read from outside the repository; no other user or system configuration applies to status. A missing or unreadable global ignore file SHALL count as empty, without error.

#### Scenario: Globally ignored file
- **WHEN** `~/.config/git/ignore` contains `**/.claude/settings.local.json` and that file exists in a repository
- **THEN** the listing shows it with the Ignored marker and the Git pane does not list it under *Unversioned Files*

#### Scenario: No global ignore file
- **WHEN** the user has no global ignore file
- **THEN** status works as before and reports no error

### Requirement: Ignored entries and their rules
Status SHALL keep the ignored entries of a repository, an ignored folder as one entry, sorted by path and capped at 10 000 with a truncation flag, and for each the rule that ignores it: the pattern as written, the file it comes from and its line number.

#### Scenario: Rule of an ignored file
- **WHEN** `.gitignore` line 3 is `*.log` and `debug.log` exists
- **THEN** status lists `debug.log` as ignored with rule `*.log`, source `.gitignore`, line 3

#### Scenario: Ignored folder
- **WHEN** `target/` is ignored and holds 100 000 files
- **THEN** status lists `target` once, as a folder
