## ADDED Requirements

### Requirement: Servers typed without a scheme
On the Servers and Network pages, committing location-bar text that is not a full path SHALL treat it as a server: `[user@]host[:port][/folder]`, where the host is a name, an IPv4 address or a domain name. The Servers page SHALL use SFTP and the Network page SMB. `servers:///<server>` and `network:///<server>` SHALL mean the same in any Files pane. Text naming a listed server, by its name or its address, SHALL open that server. Any other server without a connection SHALL open the connection window with the typed address filled in. Text that cannot be a server SHALL be an error that does not repeat the text, and SHALL leave the editor open. Completion SHALL NOT connect. In any other folder, relative text SHALL keep meaning a path in that folder.

#### Scenario: IP address on the Servers page
- **WHEN** the user types `192.168.0.50` or `servers:///192.168.0.50/` on the Servers page and presses Enter
- **THEN** the SFTP connection window opens with `192.168.0.50` as the host

#### Scenario: User, port and folder
- **WHEN** the user types `me@files.example.com:2222/srv` on the Servers page
- **THEN** the window opens with that host, user and port, and `/srv` opens once connected

#### Scenario: Saved server
- **WHEN** a server saved as `Office` is listed and the user types `office`
- **THEN** that server opens, with its saved user and port

#### Scenario: Network page
- **WHEN** the user types `10.0.0.7` on the Network page
- **THEN** the SMB sign-in window opens for `10.0.0.7`

#### Scenario: Ordinary folder
- **WHEN** the user types `nas` in a pane showing `/home/me`
- **THEN** the pane goes to `/home/me/nas` and no connection window opens
