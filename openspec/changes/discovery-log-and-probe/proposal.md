## Why

On a Windows PC the firewall notice appears even though the app's firewall rules allow
incoming traffic on Public and Private networks and no Block rule overrides them. It stays
when the network is switched to Private, and comes back after a restart. So announcements are
missing for some other reason, and nothing in the app shows which discovery path heard which
host. To find the cause, and to diagnose discovery problems on users' networks later, the
Console should show what discovery does, and the user should be able to probe the network on
demand (user request, 2026-12-19).

## What Changes

- A new Console source, `network`, records what discovery does:
  - which interfaces the mDNS listener uses;
  - the first time each host is found by each path (announcement, direct question,
    WS-Discovery), with its services;
  - each round of direct mDNS questions and of WS-Discovery: the interfaces asked, who
    answered, and replies ignored from outside the local subnets. A round is logged only when
    its result differs from the round before, so a quiet network adds nothing;
  - listener errors, goodbyes, and when the firewall check runs, the Windows network profile
    it read.
- New command `network.probe` ("Probe Network", View menu beside the Console items, and an
  icon button in the Console header). It opens the Console, asks every discovery path at once
  and logs one report: interfaces, each host with the paths that found it, the listener's
  counters, and a verdict on whether announcements arrive. On Windows it also logs the network
  profiles. One probe runs at a time; it changes nothing.
- The logging stays on in release builds: nothing is formatted unless the Console sink is set,
  and repeating rounds are deduplicated.

## Capabilities

### Modified Capabilities
- `network-browsing`: discovery log and probe.
- `console-log`: the `network` source (and the existing `phone` source, which the spec did not
  list yet).

## Impact

- `fm-discovery`: `Trace` (sink + dedup), hooks in the host list, listener, direct questions
  and WS-Discovery; `NetworkFs::probe`.
- `fm-engine`: `Source::Network`, `discovery_cmds.rs`, Console detail lines from worker
  threads, profile logging in `firewall.rs`.
- `fm-ui` Console header button; `fm-app` View menu item.
