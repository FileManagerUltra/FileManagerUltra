## ADDED Requirements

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
On Windows, when a host answers the direct mDNS questions but the mDNS listener has not reported it after two rounds, the app SHALL treat announcements as blocked, read the connected network's profile without administrator rights, and show a warning banner above the Network listing. On a Public network the banner SHALL name the network and offer **Make this network private…** (`network.firewall.make_private`), which first asks for confirmation with a warning to do this only for one's own home or work network (confirming dispatches the same command again; Cancel dispatches `network.firewall.cancel` and returns to the banner), then asks Windows for administrator approval and changes that network's profile to Private. On a Private network it SHALL offer **Allow on private networks** (`network.firewall.allow_private`), which after administrator approval makes this program's inbound rules on the Private profile allow it. On a Domain network it SHALL only explain that the organisation manages the firewall. Every banner SHALL offer **Not now** (`network.firewall.dismiss`), hiding it for the rest of the session, and SHALL say that the app still asks for devices every 30 seconds. After a successful change the app SHALL check again and re-query discovery; a cancelled administrator prompt SHALL change nothing and say so; other failures SHALL give the manual steps. On macOS and Linux there SHALL be no banner and the four commands SHALL be disabled. The banner SHALL be a named group and a polite live region for screen readers, its buttons named, busy while waiting for Windows, and it SHALL render correctly in dark and light themes.

#### Scenario: Public home network
- **WHEN** announcements are blocked and the network "SecuDrome 2" is marked Public
- **THEN** the banner names "SecuDrome 2" and offers "Make this network private…" and "Not now"

#### Scenario: Make private, confirmed and approved
- **WHEN** the user presses "Make this network private…", confirms, and approves the Windows administrator prompt
- **THEN** the network becomes Private, the banner disappears once announcements arrive, and nothing else is changed

#### Scenario: Confirmation declined
- **WHEN** the user presses Cancel in the confirmation
- **THEN** no administrator prompt appears and nothing changes

#### Scenario: Private network, app blocked
- **WHEN** announcements are blocked on a network marked Private
- **THEN** the banner offers "Allow on private networks", and after approval the app's private-network rules allow it

#### Scenario: Administrator prompt cancelled
- **WHEN** the user cancels the Windows administrator prompt
- **THEN** nothing changes and the banner says Windows did not get administrator approval

#### Scenario: Nothing blocked
- **WHEN** the mDNS listener reports the hosts the direct questions find, or no host answers at all
- **THEN** no banner is shown

#### Scenario: Other platforms
- **WHEN** the app runs on macOS or Linux
- **THEN** no banner is shown and the firewall commands return an error that they are only available on Windows
