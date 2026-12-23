## MODIFIED Requirements

### Requirement: One display form per location, chosen by the OS
Every location SHALL have exactly one display form, decided by the OS the app runs on:

| Location | Windows | Linux and macOS |
|---|---|---|
| Local folder | `C:\Users\alice`; a native share `\\server\share\dir` | `/home/alice` |
| Local root | `This PC` | `/` |
| SMB through the app's connection | `\\host\share\dir`, server root `\\host` | `smb://host/share/dir` |
| SMB with a user or non-default port | `smb://alice@host:1445/share/dir` | same |
| SFTP | `sftp://user@host/dir` (`:port` when not 22) | same |
| Network | `smb://` | same |
| Servers | `sftp://` | same |

#### Scenario: Local path on Windows
- **WHEN** the app runs on Windows and a pane shows `file:///C:/Users/alice`
- **THEN** its display form is `C:\Users\alice`

#### Scenario: SMB share on Windows
- **WHEN** the app runs on Windows and a pane shows `smb://192.168.0.50/media/Movies`
- **THEN** its display form is `\\192.168.0.50\media\Movies`

#### Scenario: SMB share on Linux
- **WHEN** the app runs on Linux and a pane shows `smb://192.168.0.50/media/Movies`
- **THEN** its display form is `smb://192.168.0.50/media/Movies`

#### Scenario: SMB address UNC cannot express
- **WHEN** the app runs on Windows and a pane shows `smb://alice@nas/media`
- **THEN** its display form is `smb://alice@nas/media`

#### Scenario: The Servers and Network pages
- **WHEN** a pane shows the list of saved servers or the Network page
- **THEN** its location reads `sftp://` or `smb://`, and an address can be typed right after it
