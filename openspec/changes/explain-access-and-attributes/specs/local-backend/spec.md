## ADDED Requirements

### Requirement: Local backend reports the user's access
`Vfs::access` SHALL report, for one local item, whether the current user may read it, change it, delete or rename it and (Windows) change its permissions, by asking the operating system (Unix `access(2)`; Windows opening a handle with only the right in question), and on Windows the item's DACL entries with account names and whether the DACL is protected from inheritance. Other backends SHALL return `None`.

#### Scenario: Read-only temp file on Unix
- **WHEN** a temp file has mode `0444` and the user is not root
- **THEN** access reports read allowed and change not allowed
