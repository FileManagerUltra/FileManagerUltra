## ADDED Requirements

### Requirement: SFTP owner and group changes
The SFTP backend SHALL change uid and gid with `SETSTAT` and offer the user and group names seen in listings as choices; a refusal by the server SHALL be reported as a permission error.

#### Scenario: Server refuses
- **WHEN** a non-root SFTP user tries to give a file to another user
- **THEN** the change fails with a message that the server did not allow it
