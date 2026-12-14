## ADDED Requirements

### Requirement: iPhones implement the Vfs contract over AFC
The iPhone backend SHALL implement `read_dir`, `stat`, `open_read`, `open_read_at`, `open_write`, `create_dir`, `remove`, `rename` and `space` for `ios://<device>/media/<path>` and `ios://<device>/apps/<bundle-id>/<path>`, with entries carrying kind, size and modified time like the local backend. Anything AFC cannot do SHALL return `FmError::Unsupported` naming it.

#### Scenario: Round trip against a fake device
- **WHEN** a file is written, listed, read back from an offset, renamed and removed in the media area of an in-process fake AFC service
- **THEN** each step returns the expected entries and bytes and the final listing is empty

### Requirement: iPhones appear in Devices with clear states
A connected iPhone SHALL appear in Devices by name with "Media" and "Apps" places. Before trust it SHALL show "Tap Trust on your iPhone"; when locked "Unlock your iPhone"; when the multiplexer service is missing it SHALL name what to install for the platform. Unplugging SHALL close it like other devices.

#### Scenario: First connection
- **WHEN** an iPhone that has never trusted this computer is plugged in
- **THEN** Devices shows it with "Tap Trust on your iPhone" and opens it once the user taps Trust

#### Scenario: No multiplexer on Windows
- **WHEN** an iPhone is plugged into a Windows PC without Apple's device software
- **THEN** Devices says to install "Apple Devices" for file access

### Requirement: iPhone transfers use parallel connections
Copies to and from an iPhone SHALL spread files over several AFC connections, stream large files in large packets with disk I/O overlapped through a bounded buffer pool, and SHALL be measured by `cargo xtask bench ios` against the platform's own tools, never slower on any measure.

#### Scenario: Many small files
- **WHEN** 2 000 small files are copied from an iPhone
- **THEN** several AFC connections carry them at once
