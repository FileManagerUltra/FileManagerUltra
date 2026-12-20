# network-browsing Specification

## Purpose
TBD - created by archiving change network-discovery. Update Purpose after archive.
## Requirements
### Requirement: Network location
`network:///` SHALL be a read-only virtual folder listing the SMB hosts discovered on the local network by mDNS/DNS-SD and WS-Discovery, each as a folder named `<host> (File Sharing)`. SFTP hosts SHALL NOT be listed there: they belong to the SFTP pane (`pane-types`, "Saved servers in the SFTP pane"). Discovery SHALL run in the background and never block the UI; names from the network SHALL be length-capped and stripped of control characters, and the list SHALL be capped.

#### Scenario: Hosts appear
- **WHEN** a NAS advertises `_smb._tcp` and the user opens Network
- **THEN** `nas (File Sharing)` is listed and opening it browses `smb://nas/`

#### Scenario: SFTP stays out of the Network folder
- **WHEN** a NAS advertises both `_smb._tcp` and `_sftp-ssh._tcp`
- **THEN** the Network folder lists only `nas (File Sharing)`

#### Scenario: NAS answers WS-Discovery without an address
- **WHEN** a NAS running Samba's wsdd answers the WS-Discovery probe with a ProbeMatch that has no `XAddrs`
- **THEN** the probe asks for type `wsdp:Device` only (wsdd ignores other type lists), and the host is listed at the address the reply came from, so it shows even where mDNS answers are blocked (Windows firewall on a Public network)

#### Scenario: Nothing found
- **WHEN** multicast is blocked
- **THEN** the Network folder is empty and Connect… still opens the manual SMB popup

### Requirement: Server share listing
`smb://host/` on a connected server SHALL list the server's disk shares, hiding administrative (`$`) shares; when the server refuses enumeration it SHALL list the shares connected so far.

#### Scenario: Browse shares
- **WHEN** the user opens a connected server
- **THEN** its disk shares appear as folders and opening one connects it on demand

### Requirement: Authentication popup
Opening an unconnected `smb://` host SHALL show a modal Authentication Required dialog (username, domain, password, remember choice) instead of an error. Remember choices SHALL be "Forget password immediately" and "Remember password until quit"; passwords SHALL never be written to disk. Cancel SHALL leave the pane unchanged; a refused login SHALL show the dialog again with the error.

#### Scenario: Expand a host in the tree
- **WHEN** the user expands `nas` under Network
- **THEN** the dialog asks for the login and, on success, the tree shows the shares

#### Scenario: Remembered login
- **WHEN** the user chose "Remember password until quit" and opens the same host again
- **THEN** it connects without asking

#### Scenario: No forever option
- **WHEN** the dialog is shown
- **THEN** no choice persists the password across restarts

### Requirement: Connect to a server by name
The Network pane header SHALL have a "Connect…" button, and File ▸ Connect to SMB Server… SHALL exist (`network.connect.dialog`). Both open the popup with extra Host, Port, Share and "Require encryption" fields; a bad host, share or port SHALL be reported without losing the popup.

#### Scenario: Server not discovered
- **WHEN** the user presses Connect…, enters `nas.example` and credentials
- **THEN** the pane connects and lists the server's shares

#### Scenario: Windows UNC server name
- **WHEN** Host contains `\\192.168.0.50` or `\\nas` (with an optional trailing backslash)
- **THEN** connection commands and saved SMB profiles normalize it to the bare server name before validation and use that identity for connection state and credentials
- **AND** a full UNC path such as `\\nas\share` is rejected with guidance to enter the share in Share, without discarding the authentication prompt
- **AND** the host field shows that bare and UNC server names are accepted

### Requirement: Live refresh and connection indicator
While a Network pane is visible, the app SHALL re-read `network:///` periodically and repaint without user input so newly discovered hosts appear on their own. Hosts with a ready connection SHALL show a success-coloured dot after their name in the tree.

#### Scenario: Host appears later
- **WHEN** a host is discovered after the folder was first listed
- **THEN** it appears without any mouse or keyboard input

### Requirement: Discovery survives multiple networks
WS-Discovery probes SHALL be sent from every local IPv4 interface (at most 16) and repeated each second during the 4 s listen window, so a VPN default route does not hide LAN hosts. A host that answers with only an address SHALL be named by a NetBIOS node-status lookup (UDP 137, 400 ms timeout, reply accepted only from the queried address); without an answer it keeps its address.

#### Scenario: Windows PC behind a VPN default route
- **WHEN** the default route is a VPN and a Windows PC answers WS-Discovery
- **THEN** it appears in Network, under its machine name when NetBIOS answers

### Requirement: Local panes refresh in the background
Every visible local Files pane SHALL re-read its folder about every 2 seconds, focused or not, until a file watcher replaces the poll.

#### Scenario: File added behind the app's back
- **WHEN** another program creates a file in a folder shown in an unfocused pane
- **THEN** the file appears within a few seconds

### Requirement: Discovery behind a firewall
Besides listening for mDNS announcements, the app SHALL ask for `_smb._tcp` and `_sftp-ssh._tcp` with mDNS questions sent from an ordinary (non-5353) port on each local IPv4 interface (RFC 6762 §6.7 legacy unicast), when a Network pane or an SFTP pane's Servers list becomes visible and then every 30 seconds while one is visible, and SHALL list the hosts named in the direct answers with their instance names and ports: SMB hosts in the Network folder, SFTP hosts in the SFTP pane's Servers list (`pane-types`). A host seen by both the listener and the direct questions SHALL be listed once. This SHALL work the same on Windows, macOS and Linux and SHALL never block the UI.

#### Scenario: Home network marked Public on Windows
- **WHEN** the Wi-Fi is marked Public, the app is not allowed on Public networks, and a NAS advertises `_smb._tcp` and `_sftp-ssh._tcp` over mDNS
- **THEN** the NAS appears by its mDNS name in the Network folder (File Sharing) and in the SFTP pane's Servers list (found on network)

#### Scenario: Listed once
- **WHEN** the same NAS is reported by the mDNS listener and by a direct answer
- **THEN** it is listed once per service

#### Scenario: New device while the pane is open
- **WHEN** a device starts advertising while a Network pane or the Servers list is visible and announcements are blocked
- **THEN** it appears within about 30 seconds without any input

### Requirement: Firewall notice (Windows)
On Windows, when a host answers the direct mDNS questions but the mDNS listener has not reported it after two rounds, the app SHALL treat announcements as blocked and read, without administrator rights, the connected network's profile, whether Windows Firewall is on for that profile and blocks all inbound traffic, and this program's inbound firewall rules. It SHALL suggest a fix only when the firewall can be the cause: the firewall is on for the profile and no enabled rule of this program allows inbound UDP (any port or 5353) on it, or an enabled block rule of this program or "block all incoming" applies. When the rules already allow it, or the firewall is off for the profile, the app SHALL show nothing and SHALL log in the Console that announcements are missing for another reason, such as the network adapter, its driver or the router. When the rules cannot be read, the suggestion SHALL still be offered, saying the firewall may be blocking. The suggestion SHALL be a card headed "Suggestion" in the Activity panel, not a banner in the Network pane; it SHALL open the Activity panel once when it first appears and stay reachable from the status-bar icon. On a Public network the card SHALL name the network and offer **Make this network private…** (`network.firewall.make_private`), which first asks for confirmation with a warning to do this only for one's own home or work network (confirming dispatches the same command again; Cancel dispatches `network.firewall.cancel` and returns to the card), then asks Windows for administrator approval and changes that network's profile to Private. On a Private network it SHALL offer **Allow on private networks** (`network.firewall.allow_private`), which after administrator approval makes this program's inbound rules on the Private profile allow it. On a Domain network it SHALL only explain that the organisation manages the firewall. Every card SHALL offer **Not now** (`network.firewall.dismiss`), hiding it for the rest of the session, and SHALL say that the app still asks for devices every 30 seconds. After a successful change the app SHALL check again and re-query discovery; a cancelled administrator prompt SHALL change nothing and say so; other failures SHALL give the manual steps. On macOS and Linux there SHALL be no suggestion and the four commands SHALL be disabled. The card SHALL be a named group and a polite live region for screen readers, its buttons named, busy while waiting for Windows, and it SHALL render correctly in dark and light themes.

#### Scenario: Public home network, app not allowed on Public
- **WHEN** announcements are blocked, the network "SecuDrome 2" is marked Public and no rule of this program allows it on Public networks
- **THEN** the Activity panel opens with a Suggestion card that names "SecuDrome 2" and offers "Make this network private…" and "Not now", and the Network pane shows no banner

#### Scenario: Rules already allow the app
- **WHEN** announcements are blocked on a Private network and an enabled rule of this program allows inbound UDP on Private networks, with no block rule
- **THEN** no suggestion appears, and the Console says announcements are missing for another reason, such as the network adapter, its driver or the router

#### Scenario: Firewall off
- **WHEN** announcements are blocked and Windows Firewall is off for the network's profile
- **THEN** no suggestion appears and the Console says so

#### Scenario: Rules unreadable
- **WHEN** announcements are blocked and the firewall rules cannot be read
- **THEN** the suggestion appears, saying the firewall may be blocking

#### Scenario: Make private, confirmed and approved
- **WHEN** the user presses "Make this network private…", confirms, and approves the Windows administrator prompt
- **THEN** the network becomes Private, the suggestion disappears, and nothing else is changed

#### Scenario: Confirmation declined
- **WHEN** the user presses Cancel in the confirmation
- **THEN** no administrator prompt appears and nothing changes

#### Scenario: Private network, app blocked
- **WHEN** announcements are blocked on a network marked Private and no rule of this program allows it there
- **THEN** the card offers "Allow on private networks", and after approval the app's private-network rules allow it

#### Scenario: Administrator prompt cancelled
- **WHEN** the user cancels the Windows administrator prompt
- **THEN** nothing changes and the card says Windows did not get administrator approval

#### Scenario: Nothing blocked
- **WHEN** the mDNS listener reports the hosts the direct questions find, or no host answers at all
- **THEN** no suggestion is shown

#### Scenario: Other platforms
- **WHEN** the app runs on macOS or Linux
- **THEN** no suggestion is shown and the firewall commands return an error that they are only available on Windows

### Requirement: Discovery log and probe
Discovery SHALL record what it does in the Console under the `network` source: the interfaces the mDNS listener uses, the first time each host is found by each path (mDNS announcement, direct mDNS question, WS-Discovery) with its services, and the result of each round of direct questions and WS-Discovery (interfaces asked, who answered, replies ignored from outside the local subnets). A round SHALL be logged only when its result differs from the previous round's, and nothing SHALL be formatted while no Console sink is set, so logging costs nothing on a quiet network. Text from the network SHALL be stripped of control characters and length-capped.

The command `network.probe` (View › Probe Network, and an icon button in the Console header) SHALL open the Console, ask every discovery path at once and, within 12 seconds, log one entry whose detail lists the interfaces, each host with the paths that found it, the mDNS listener's counters and a verdict on whether announcements arrive. On Windows it SHALL also log the connected networks' profiles. For 15 seconds the probe SHALL also pass the mDNS library's own debug records into the Console (at most 300 lines, then a count of the rest), never into the diagnostics file, so it shows which packets reach the listener's socket and why any are dropped. Only one probe SHALL run at a time, and a probe SHALL change no settings.

#### Scenario: Which path found the NAS
- **WHEN** the NAS answers direct questions but its announcements never reach the listener, and the user runs Probe Network
- **THEN** the Console shows a `network` entry listing `nas at 192.168.0.50: File Sharing 445; announcement no, direct question yes, …` and a verdict that announcements do not arrive

#### Scenario: A quiet network adds nothing
- **WHEN** rounds of direct questions keep getting the same answers
- **THEN** only the first round is logged until the result changes or a probe runs

#### Scenario: One probe at a time
- **WHEN** the user runs Probe Network twice in quick succession
- **THEN** the second says a probe is already running and starts nothing

