## MODIFIED Requirements

### Requirement: Network location
`network:///` SHALL be a read-only virtual folder listing the SMB hosts discovered on the local network by mDNS/DNS-SD and WS-Discovery, each as a folder named `<host> (File Sharing)`. SFTP hosts SHALL NOT be listed there: they belong to the SFTP pane (`pane-types`, "Saved servers in the SFTP pane"). Discovery SHALL run in the background and never block the UI; names from the network SHALL be length-capped and stripped of control characters, and the list SHALL be capped.

#### Scenario: Hosts appear
- **WHEN** a NAS advertises `_smb._tcp` and the user opens Network
- **THEN** `nas (File Sharing)` is listed and opening it browses `smb://nas/`

#### Scenario: SFTP stays out of the Network folder
- **WHEN** a NAS advertises both `_smb._tcp` and `_sftp-ssh._tcp`
- **THEN** the Network folder lists only `nas (File Sharing)`

#### Scenario: Nothing found
- **WHEN** multicast is blocked
- **THEN** the Network folder is empty and Connect… still opens the manual SMB popup

## REMOVED Requirements

### Requirement: Remote Login hosts
**Reason**: SFTP hosts are no longer listed in the Network folder; the SFTP pane lists them.
**Migration**: open the SFTP pane: SFTP hosts found on the network appear in its server list.
