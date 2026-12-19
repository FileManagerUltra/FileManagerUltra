## MODIFIED Requirements

### Requirement: Places sidebar
The picker SHALL show a sidebar with Places, Bookmarks, Devices, Computer (File system / This PC; on Windows followed by each drive, named with its label as in the file list, such as "Backup (D:)") and Network (Network, Servers, each saved SFTP server). Empty sections are hidden. The folder list SHALL show an entry's label where it has one, so drives read "Backup (D:)" rather than "D:".

#### Scenario: Drives under This PC
- **WHEN** the picker opens on Windows
- **THEN** Computer lists This PC followed by each drive with its label, and the drive list of This PC shows the same names

#### Scenario: Network is browsable but not choosable
- **WHEN** the user opens Network or Servers
- **THEN** the entries are listed and "Choose folder" is disabled there

#### Scenario: Unconnected server
- **WHEN** the user opens a saved SFTP/SMB server that is not connected
- **THEN** the sign-in popup opens over the picker and, once connected, the picker lists the server
