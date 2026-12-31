## ADDED Requirements

### Requirement: Background scans give way to the user's work on a server
While the app carries out work the user asked for on an SFTP server, SMB server or phone, background folder scans on that same server SHALL pause, and SHALL continue from where they were when that work is done. Background scans are the folder counts of Properties and of Content, in Preview and in Information. The user's work is a file operation with its source or destination on the server, opening a folder, and reading a file to show or open it. A file operation that waits for the user's decision SHALL NOT keep scans paused, and the automatic refresh of a visible folder SHALL NOT pause them. Searches and Synchronize Folders SHALL NOT be paused. Background scans SHALL together make at most one request at a time to a server. Scans of local folders and of other servers SHALL NOT be affected. A paused scan SHALL keep the totals it has, SHALL, while a file operation pauses it, say so, also to screen readers, and SHALL still stop at once when it is cancelled or nothing shows it any more.

#### Scenario: Copy during a count
- **WHEN** Properties counts a large folder on an SFTP server and the user copies a file from that server
- **THEN** the count opens no further folders until the copy ends, shows "Paused while a job runs on this server", and then continues without starting over

#### Scenario: Opening a folder during a count
- **WHEN** a count runs on a server and the user opens another folder there
- **THEN** the folder's listing goes first and the count continues shortly after

#### Scenario: Another server
- **WHEN** a copy runs on one server and a count runs on another server or on a local folder
- **THEN** the count is not paused

#### Scenario: Copy waiting for an answer
- **WHEN** a copy waits for the user to decide about an existing file
- **THEN** paused scans on that server continue until the copy goes on

#### Scenario: Copy fails or is cancelled
- **WHEN** the copy that paused a scan fails, is cancelled or loses its connection
- **THEN** the scan is not left paused

#### Scenario: Closing a paused count
- **WHEN** the user closes Properties while its count is paused
- **THEN** the count ends at once
