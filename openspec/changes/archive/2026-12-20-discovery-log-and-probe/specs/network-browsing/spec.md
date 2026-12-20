## ADDED Requirements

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
