## MODIFIED Requirements

### Requirement: Elevated Windows network changes are fixed and scoped
The Windows firewall and network-profile changes SHALL run only after the user presses the suggestion card's button (and, for making a network private, confirms) and approves the Windows administrator prompt; nothing SHALL be elevated by detection, a refresh or start-up. Each elevated script SHALL be fixed text with exactly one inserted value: the interface index as a number, or the program's own path from the operating system as a single-quoted literal, passed encoded. The non-elevated read of profiles and firewall rules SHALL be fixed text that receives the program's path only through an environment variable, and its output SHALL be size- and count-capped and parsed as untrusted. Network names, rule names, command parameters and anything from the network SHALL never be inserted into a script. Making a network private SHALL change only that interface's profile, and only if it is still Public and not managed by the organisation. Allowing on private networks SHALL change only this program's inbound local-store rules, and only their Private profile. Error messages SHALL NOT include script text.

#### Scenario: Hostile network name
- **WHEN** the Wi-Fi network is named `x'; Remove-Item -Recurse C:\ #` or contains control or bidi characters
- **THEN** the card shows a sanitised name and the elevated script receives only the interface index

#### Scenario: Hostile install path
- **WHEN** the program runs from a path containing `'`, `;`, `$(…)` or backticks
- **THEN** the elevated script receives the path as one literal string and runs nothing else, and the rule read receives it only through its environment

#### Scenario: Hostile rule output
- **WHEN** the rule read returns oversized output, hundreds of rules, wrong types or rule names with control characters
- **THEN** it is capped or skipped, nothing is shown from rule names, and the verdict falls back to "may be blocking"

#### Scenario: Command parameters
- **WHEN** a firewall command is dispatched with parameters such as an interface index, a path or a rule name
- **THEN** it returns an error and changes nothing
