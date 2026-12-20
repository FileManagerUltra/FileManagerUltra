## Why

The Windows firewall notice blames the firewall whenever a host answers direct mDNS questions
but its announcements never reach the listener. On the user's Windows PC that verdict was
wrong: the app's firewall rules allow it on Public and Private networks, the network is
Private, and the banner still appeared on every start. Packet captures (2026-12-20) showed the
NAS's multicast announcements never reach the Wi-Fi adapter at all (Killer 1535 driver or the
router), while broadcasts and unicast arrive; Windows drops nothing. The app already finds the
NAS through direct questions and WS-Discovery, so the banner only alarms without helping.

The user asked to move the notice out of the Network pane into the Activity panel as a
suggestion, shown only when the app's own firewall rules do not cover the connected network.

## What Changes

- Detection reads, without administrator rights, both the connected network's profile and the
  Windows Firewall state for it: whether the firewall is on for that profile, whether it blocks
  all inbound traffic, and this program's inbound rules (enabled, allow/block, UDP or any
  protocol, local port 5353 or any, profiles).
- A fix is suggested only when the firewall can be the cause: the firewall is on for the
  profile and no enabled allow rule of this program covers it, or a block rule of this program
  does. When the rules already cover the network, nothing is shown and the Console says that
  announcements are missing for another reason (the Wi-Fi adapter, its driver or the router).
- The banner above the Network listing goes away. The suggestion is a card in the Activity
  panel ("Suggestion"), with the same actions: **Make this network private…** (with its
  confirmation), **Allow on private networks**, and **Not now**. It opens the Activity panel
  once when it first appears and stays reachable from the status-bar icon until acted on or
  dismissed.
- When the rules cannot be read, the suggestion is still offered, worded as "may be blocking".

## Capabilities

### Modified Capabilities
- `network-browsing`: "Firewall notice (Windows)" becomes a rule-aware suggestion in the
  Activity panel.
- `job-progress`: the Activity panel shows the firewall suggestion card.
- `security`: the non-elevated rule read gets the program path through the environment, never
  inserted into script text; the elevated changes are offered from the suggestion card.

## Impact

- `fm-engine` `firewall.rs`: `FirewallRunner::check` returns profile plus rule coverage;
  new `Coverage` verdict; Console lines for each verdict. Commands unchanged
  (`network.firewall.make_private/allow_private/cancel/dismiss`).
- `fm-ui`: `firewall_banner.rs` becomes the Activity card (`firewall_card`), the confirmation
  dialog stays; `jobs.rs` shows the card and counts it in the indicator; `pane.rs` loses the
  banner. Snapshots for the Network pane and the Activity panel re-recorded.
