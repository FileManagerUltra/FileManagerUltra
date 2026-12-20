## MODIFIED Requirements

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
