## ADDED Requirements

### Requirement: SFTP prefers post-quantum key exchange
SFTP connections SHALL offer post-quantum hybrid key exchanges before all others, including ML-KEM-768 with X25519 and sntrup761 with X25519. Of the remaining methods, P-384, P-521 and Diffie-Hellman groups of at least 3072 bits SHALL come before Curve25519. DSA SHALL NOT be offered. Strict key exchange SHALL stay enabled.

#### Scenario: Current server
- **WHEN** the server supports `mlkem768x25519-sha256` and `curve25519-sha256`
- **THEN** the connection uses `mlkem768x25519-sha256`

#### Scenario: OpenSSH 9.0 to 9.8
- **WHEN** the server supports sntrup761 with X25519 but no ML-KEM
- **THEN** the connection uses sntrup761 with X25519

#### Scenario: Older server
- **WHEN** the server supports only `curve25519-sha256` and the preference to require post-quantum encryption is off
- **THEN** the connection succeeds and is reported as not post-quantum

### Requirement: Host key types are chosen without false alarms
For a server without a trusted key, the app SHALL ask for post-quantum hybrid host keys first. For a server with a trusted key, it SHALL ask for the type of that key first. SHA-1 signatures SHALL be used only when the server offers nothing else. A key that differs from the trusted one SHALL still be refused.

#### Scenario: Trusted server gets an extra key
- **WHEN** a server trusted by its Ed25519 key also offers an ML-DSA host key
- **THEN** the app connects with the Ed25519 key and asks nothing

#### Scenario: Changed key
- **WHEN** a trusted server presents another key of the same type
- **THEN** the connection is refused as a changed host key

### Requirement: HTTPS prefers post-quantum key exchange
Every HTTPS request of the app SHALL offer X25519 with ML-KEM-768 as its first key exchange, and SHALL still work with servers that do not support it.

#### Scenario: Library update
- **WHEN** a dependency update would make another key exchange the first choice
- **THEN** a test fails
