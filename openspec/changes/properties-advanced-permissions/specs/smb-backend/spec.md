## ADDED Requirements

### Requirement: SMB owner, group and access rules
For one item on an SMB share, the backend SHALL read the owner, group and access rules from the share's security descriptor (bounded, parsed by the safe DACL parser) for Properties, resolving names where possible and showing the account id otherwise. It SHALL NOT change them.

#### Scenario: File on a Samba share
- **WHEN** the user opens Properties on a file on a Samba share
- **THEN** its owner and who has access are shown, read-only
