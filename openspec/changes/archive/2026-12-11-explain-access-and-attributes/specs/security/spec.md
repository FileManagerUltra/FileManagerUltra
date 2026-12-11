## ADDED Requirements

### Requirement: Access checks never modify and parse bounded
Access probes SHALL NOT create, truncate, write or change the times of any item. The Windows DACL parser SHALL be safe code that bounds-checks every offset and size, keeps at most 64 entries and rejects malformed descriptors with an error instead of a panic.

#### Scenario: Hostile descriptor
- **WHEN** the parser is given truncated, oversized or self-overlapping descriptors and ACEs
- **THEN** it returns an error or a capped list and never panics
