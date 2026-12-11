## ADDED Requirements

### Requirement: Properties explains attributes and access in plain words
For one item with Windows attributes, Properties SHALL show an Attributes section that states whether it is Read-only and Hidden, and System and Archive when set, each with a short explanation. For a folder the read-only flag SHALL be explained as a customized-folder mark that does not stop anyone from changing the folder's contents. For one local item, Properties SHALL show an Access section listing what the user running the app can do (open, change, delete or rename, and on Windows change who has access), as asked from the operating system off the UI thread, with the reason when changing is not allowed (the read-only mark, or the item's permissions or security settings). On Windows it SHALL also list who has access, each user or group with a level in words (Full control, Modify, Read & run, Read, Write, Special), whether it is allowed or not allowed, whether it comes from the folder above, and what it applies to, and note when the item does not take its access from the folder above.

#### Scenario: Customized folder
- **WHEN** the user opens Properties on `C:\Users\me\Pictures\Screenshots` (read-only flag set, `desktop.ini` inside, Full control for the user)
- **THEN** Attributes says it is not read-only and that Windows uses the mark for a custom name or icon, and Access shows the user can open, change and delete it

#### Scenario: Read-only file
- **WHEN** the user opens Properties on a file whose read-only flag is set
- **THEN** Access shows it cannot be changed because the Read-only mark is on

#### Scenario: Remote item
- **WHEN** the user opens Properties on an SFTP file
- **THEN** no Access section is shown and the permission grid behaves as before
