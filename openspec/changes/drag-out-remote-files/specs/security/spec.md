## ADDED Requirements

### Requirement: Files handed to other programs from a phone or server
Names offered to another program SHALL be a single file name, or for the contents of a dragged folder a relative path of such names, without separators, parent references, control characters or, on Windows, reserved names and characters. The number of offered items SHALL be capped. Temporary copies SHALL be in a new folder only the user can read, SHALL NOT be executable, and SHALL be removed when the application quits. Names and messages SHALL NOT contain credentials or the address of the server.

#### Scenario: Hostile file name
- **WHEN** a server lists a file named `..\..\Startup\run.bat` and the user drags it out
- **THEN** the offered name holds no separator or parent reference, so the file lands in the folder the user dropped it on
