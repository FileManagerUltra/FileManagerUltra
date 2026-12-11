## ADDED Requirements

### Requirement: Local users, groups and owner changes
The local backend SHALL list users and groups (Linux: the passwd and group files; macOS: the local directory service), the current user's groups and whether the user is root, capped in size. On Windows it SHALL resolve an account name to an account before changing an owner and SHALL set only the owner. When a change is refused on Linux or macOS, it SHALL be possible to retry it elevated (see security).

#### Scenario: Group the user belongs to
- **WHEN** a non-root user sets one of their own groups on a file they own
- **THEN** it is changed without asking for a password
