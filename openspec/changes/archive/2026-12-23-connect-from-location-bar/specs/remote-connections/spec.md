## ADDED Requirements

### Requirement: Servers typed without a scheme
On the Servers and Network pages, committing location-bar text that is not a full path SHALL treat it as a server: `[user@]host[:port][/folder]`, where the host is a name, an IPv4 address or a domain name. The Servers page SHALL use SFTP and the Network page SMB. `sftp://<server>` and `servers:///<server>`, and `smb://<server>` and `network:///<server>`, SHALL mean the same in any Files pane; `sftp://` alone SHALL be the Servers page and `smb://` alone the Network page. The address of a listed server, or its name typed alone, SHALL open that server. Text after a prefix SHALL always be an address, never the name a user gave a saved server; the name a device announces on the network SHALL count as its address, with or without `.local`. Suggestions for listed servers SHALL be their addresses, with the name shown beside them. Any other server without a connection SHALL open the connection window with the typed address filled in. Text that cannot be a server SHALL be an error that does not repeat the text, and SHALL leave the editor open. Completion SHALL NOT connect. In any other folder, relative text SHALL keep meaning a path in that folder.

#### Scenario: IP address on the Servers page
- **WHEN** the user types `192.168.0.50` or `servers:///192.168.0.50/` on the Servers page and presses Enter
- **THEN** the SFTP connection window opens with `192.168.0.50` as the host

#### Scenario: User, port and folder
- **WHEN** the user types `me@files.example.com:2222/srv` on the Servers page
- **THEN** the window opens with that host, user and port, and `/srv` opens once connected

#### Scenario: Saved server
- **WHEN** a server saved as `Office` is listed and the user types `office`
- **THEN** that server opens, with its saved user and port

#### Scenario: Address after the prefix
- **WHEN** the user presses Ctrl+L on the Servers page and types `192.168.0.50` after the `sftp://` that is there
- **THEN** the SFTP connection window opens with `192.168.0.50` as the host

#### Scenario: Saved name after the prefix
- **WHEN** a server saved as `Office` has the address `10.1.1.1` and the user types `sftp://office`
- **THEN** the connection window opens for a host named `office`

#### Scenario: Name of a device on the network
- **WHEN** the Network page lists `nas` at `192.168.0.50` and the user types `smb://nas`
- **THEN** the sign-in window opens for `192.168.0.50`

#### Scenario: Suggestion for a saved server
- **WHEN** the user types `off` after `sftp://` with that server listed
- **THEN** its address `sftp://me@10.1.1.1/` is suggested, with `Office` beside it

#### Scenario: Network page
- **WHEN** the user types `10.0.0.7` on the Network page
- **THEN** the SMB sign-in window opens for `10.0.0.7`

#### Scenario: Ordinary folder
- **WHEN** the user types `nas` in a pane showing `/home/me`
- **THEN** the pane goes to `/home/me/nas` and no connection window opens

### Requirement: A typed server is looked for before signing in
A name without a dot that is not found SHALL also be looked for as `<name>.local`, and that name used when it answers. Before a sign-in window opens for a typed address, the app SHALL check in the background that the server's name has an address and its port accepts a connection, without sending anything, for at most 8 s. The pane SHALL stay where it is and the address SHALL stay open meanwhile, with "Looking for <server>…" and a spinner right under it; Esc or editing it SHALL end the check. Only when the server answers SHALL the pane go there and the window open. Otherwise an error SHALL say whether the name is unknown, the service is not available on the port, or nothing answers, in the same place until the address changes, announced to screen readers but not added to Activity, and the address SHALL stay open for correction. The Console SHALL log the start of the check with server and port, and its outcome (found, under which name, or why not, or stopped) with the time it took; it SHALL NOT log the user of the address.

#### Scenario: Unknown name
- **WHEN** the user types `smb://unknown123` and no such server exists
- **THEN** no sign-in window opens, the pane stays where it was and the error says no server named `unknown123` was found

#### Scenario: Stopped by the user
- **WHEN** the user presses Esc while the server is looked for
- **THEN** no window opens, whatever the answer turns out to be
