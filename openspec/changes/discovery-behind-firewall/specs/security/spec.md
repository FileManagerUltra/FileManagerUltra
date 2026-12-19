## ADDED Requirements

### Requirement: Direct mDNS answers are bounded and on-link
The parser for direct mDNS answers SHALL be safe code that reads every field with bounds checks, accepts at most 9000 bytes and 64 records, limits names to 255 bytes and 128 labels, follows at most 32 compression pointers and only backwards, and skips unknown record types by their length. It SHALL ignore replies whose id does not match the query, that are not responses, that do not come from port 5353, or whose sender is outside the receiving interface's subnet. Names from answers SHALL be sanitised and capped like other discovered names.

#### Scenario: Hostile reply
- **WHEN** a reply has a compression loop, a forward pointer, an over-long name, a record length past the end, or 10 000 records
- **THEN** the parser returns an error or a capped list and never panics or loops

#### Scenario: Off-link or spoofed sender
- **WHEN** a reply arrives from an address outside the interface's subnet, from a port other than 5353, or with another query id
- **THEN** it is ignored

### Requirement: Elevated Windows network changes are fixed and scoped
The Windows firewall and network-profile changes SHALL run only after the user presses the banner's button (and, for making a network private, confirms) and approves the Windows administrator prompt; nothing SHALL be elevated by detection, a refresh or start-up. Each elevated script SHALL be fixed text with exactly one inserted value: the interface index as a number, or the program's own path from the operating system as a single-quoted literal, passed encoded. Network names, command parameters and anything from the network SHALL never be inserted into a script. Making a network private SHALL change only that interface's profile, and only if it is still Public and not managed by the organisation. Allowing on private networks SHALL change only this program's inbound local-store rules, and only their Private profile. Error messages SHALL NOT include script text.

#### Scenario: Hostile network name
- **WHEN** the Wi-Fi network is named `x'; Remove-Item -Recurse C:\ #` or contains control or bidi characters
- **THEN** the banner shows a sanitised name and the elevated script receives only the interface index

#### Scenario: Hostile install path
- **WHEN** the program runs from a path containing `'`, `;`, `$(…)` or backticks
- **THEN** the elevated script receives the path as one literal string and runs nothing else

#### Scenario: Command parameters
- **WHEN** a firewall command is dispatched with parameters such as an interface index, a path or a rule name
- **THEN** it returns an error and changes nothing
