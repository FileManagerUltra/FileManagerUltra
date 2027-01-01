## ADDED Requirements

### Requirement: P-256 certificates carry a note
After signing, and in the signatures panel, the app SHALL say when a certificate uses the P-256 curve, which is being phased out. The note SHALL be separate from the flag for weak algorithms, SHALL NOT change a signature's status and SHALL NOT prevent signing.

#### Scenario: Sign with a P-256 certificate
- **WHEN** the user signs with a P-256 certificate and the signed copy is saved
- **THEN** the confirmation advises a P-384 or RSA certificate (3072 bits or more) for documents that must stay verifiable for years

#### Scenario: Check a P-256 signature
- **WHEN** an intact document was signed with P-256
- **THEN** its status is Valid, with the note and without the weak flag
