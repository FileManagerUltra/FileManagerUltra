## ADDED Requirements

### Requirement: Git writes are credential-free and injection-safe
The app SHALL run git write operations only as argument vectors with user paths after `--`, SHALL reject paths outside the repository root, containing NUL, or beyond length/count caps, SHALL set `GIT_TERMINAL_PROMPT=0`, and SHALL NOT read, store, log or pass credentials (authentication is left to git's own credential helpers and agents). Captured git output shown in the pane or Console SHALL pass through the Console redaction.

#### Scenario: Remote URL with a token
- **WHEN** a push fails and git's stderr contains `https://user:token@host/repo.git`
- **THEN** the pane and the Console show the URL with the secret replaced and the token appears nowhere
