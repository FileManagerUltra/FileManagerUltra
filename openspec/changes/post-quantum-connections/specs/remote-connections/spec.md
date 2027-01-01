## ADDED Requirements

### Requirement: SFTP connections show their key exchange
For every open SFTP connection the app SHALL show whether its key exchange is post-quantum, with the method's name, as text that screen readers announce. A connection that is not post-quantum SHALL be described neutrally, with the advice to update the server, and SHALL NOT interrupt the user.

#### Scenario: Server without post-quantum support
- **WHEN** the user looks at the details of a connection that uses `curve25519-sha256`
- **THEN** it says the connection is encrypted but not post-quantum, and names the method

### Requirement: Post-quantum encryption can be required
A preference "Require post-quantum encryption" for SFTP SHALL be available, off by default. When it is on, new SFTP connections, reconnects included, SHALL offer only post-quantum key exchanges, and SHALL fail before any password or key is used when the server supports none. The message SHALL name the cause and the preference.

#### Scenario: Required but not supported
- **WHEN** the preference is on and the server supports only classical key exchange
- **THEN** the connection fails, no login is attempted, and the message says the server has no post-quantum encryption and where to change the preference

#### Scenario: Malformed value
- **WHEN** the preference command gets a value that is not true or false
- **THEN** it returns an error and the preference keeps its value

### Requirement: Outdated servers give a plain-language warning
When a server can prove its identity only with a SHA-1 signature, the app SHALL warn the user before any password or key is used. The warning SHALL say in everyday words what could happen, what usually fixes it and when continuing is reasonable; algorithm names SHALL appear only under technical details. Cancel SHALL be the default. Continuing SHALL be remembered for that server until the host is forgotten, and the connection details SHALL keep saying that the server uses outdated security. Screen readers SHALL announce the whole warning.

#### Scenario: Old NAS
- **WHEN** the user connects for the first time to a server that offers only SHA-1 signatures
- **THEN** the warning appears before the login, and Connect anyway continues

#### Scenario: Cancel
- **WHEN** the user presses Esc, chooses Cancel or does not answer in time
- **THEN** the connection ends, no password or key was used, and nothing is remembered

#### Scenario: Second visit
- **WHEN** the user connects again to a server for which they chose Connect anyway
- **THEN** no warning appears, and the connection details still mention the outdated security

#### Scenario: Same key with a modern signature
- **WHEN** a server with an RSA key supports SHA-256 or SHA-512 signatures
- **THEN** one of those is used and no warning appears

### Requirement: Questions while connecting leave time to answer
The host key question and the warning for outdated servers SHALL each wait up to 120 seconds for an answer, and that time SHALL NOT count toward the connection time limits.

#### Scenario: Slow reader
- **WHEN** the user answers the host key question after 60 seconds
- **THEN** the connection continues

#### Scenario: Silent server
- **WHEN** no question is open and the server stops responding during the handshake
- **THEN** the connection still fails at the normal time limit
