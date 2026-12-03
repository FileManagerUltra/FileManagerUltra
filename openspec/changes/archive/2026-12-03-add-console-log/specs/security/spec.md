## ADDED Requirements

### Requirement: Console entries never carry secrets
Console text and detail SHALL be redacted before storage: passwords, passphrases, tokens, private-key material and credentials inside URLs (`scheme://user:secret@host`) SHALL NOT appear, whatever the source. The Console SHALL NOT be persisted automatically and a saved file SHALL be created owner-only (`0600`).

#### Scenario: URL with credentials
- **WHEN** a failing connection's error text contains `sftp://me:hunter2@host/`
- **THEN** the entry shows `sftp://me:*******@host/` (the password masked) and `hunter2` appears nowhere in the Console or in a saved export
