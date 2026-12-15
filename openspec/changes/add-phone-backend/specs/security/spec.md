## ADDED Requirements

### Requirement: Device data is untrusted
Everything a phone sends (container lengths, object counts, names, sizes, dates, property lists, thumbnails, events) SHALL be bounds-checked before use: container lengths capped before allocation, listings capped like local reads and failing with an error past the cap, names validated with the same rules as remote listings, reported sizes never used to pre-allocate, thumbnails decoded through the existing bounded image path. A malformed or truncated container SHALL end the transaction with an error, never a panic. The container codec SHALL be fuzzed.

#### Scenario: Hostile device
- **WHEN** the fake device answers with a 4 GiB container length, a listing of a million handles, a name containing `/` or `..`, and a truncated response
- **THEN** nothing is allocated from those sizes, the listing fails at the cap, the bad name is skipped, the truncated transaction fails with an error and the session is closed cleanly

### Requirement: Phone access exceptions are scoped
On Windows, phone access through the portable-device API SHALL be confined to one crate whose `unsafe` code (if decision D1b) lives in one module with a `SAFETY:` comment per call, wraps every COM object in an owning type, and exposes only safe functions. An ADB private key SHALL never be written to disk unless stored in the OS keychain (decision D3), and SHALL never appear in errors or logs.

#### Scenario: Unsafe stays in its module
- **WHEN** the workspace lints run
- **THEN** `unsafe` is denied everywhere except the named Windows phone module

#### Scenario: The ADB key lives only in memory
- **WHEN** the app connects to a phone over ADB
- **THEN** it uses a key made in memory for this app session, whose debug output shows nothing of it, and no file anywhere contains the key; the phone asks "Allow USB debugging?" once per app session
