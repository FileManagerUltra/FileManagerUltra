## ADDED Requirements

### Requirement: SFTP owner and group changes
The SFTP backend SHALL change uid and gid with `SETSTAT` and offer as choices the users and groups of the server's `/etc/passwd` and `/etc/group` (read size-capped, when readable) and the names seen in listings, and accept a typed number the server does not name; a refusal by the server SHALL be reported as a permission error.

#### Scenario: Server refuses
- **WHEN** a non-root SFTP user tries to give a file to another user
- **THEN** the change fails with a message that the server did not allow it
