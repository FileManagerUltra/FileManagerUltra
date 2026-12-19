## MODIFIED Requirements

### Requirement: Saved servers in the SFTP pane
An SFTP pane without a connection SHALL show `servers:///`, named "Servers", as its tree root, listing the saved SFTP profiles as folders; it SHALL NOT show a full-page form. After the saved servers, sorted by name, it SHALL list the SFTP hosts found on the local network (mDNS `_sftp-ssh._tcp`) that no saved server already points at (same host name or address, same port), as `<host> (found on network)`. Showing the folder SHALL start discovery in the background, as the Network folder does; names from the network are sanitised and capped as there. Opening a saved server SHALL connect (silently with a remembered password, otherwise through the credentials popup); opening a found host SHALL ask for credentials through the same popup. The context menu of a found host SHALL offer only Connect. The pane header SHALL have a Connect… button that opens a popup to connect to a new server and optionally save it under a name.

#### Scenario: Open a saved server
- **WHEN** the user switches a pane to SFTP and opens `nas` in the tree
- **THEN** the credentials popup appears (or it connects silently) and the pane then lists the server

#### Scenario: Add a server
- **WHEN** the user presses Connect…, fills the popup with a "Save as" name and connects
- **THEN** the pane connects and the server appears under Servers on the next visit

#### Scenario: A server found on the network
- **WHEN** a NAS advertises `_sftp-ssh._tcp` and no saved server points at it
- **THEN** the SFTP pane's server list shows `nas (found on network)` after the saved servers, and opening it asks for credentials

#### Scenario: A found server that is already saved
- **WHEN** a saved server points at the same host and port as a found one
- **THEN** only the saved server is listed
