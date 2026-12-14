## ADDED Requirements

### Requirement: iPhone pairing records are secrets
A pairing record SHALL be read from the platform's own store or kept in the OS keychain, never written to the application's own files, and SHALL never appear in errors, logs or the UI. Device data from iPhones (packet lengths, names, sizes, plists) SHALL be bounds-checked like other device data, and the packet codec SHALL be fuzzed.

#### Scenario: No pairing secret on disk
- **WHEN** the app pairs with or connects to an iPhone and then exits
- **THEN** no file written by the app contains key or certificate material
