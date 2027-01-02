## ADDED Requirements

### Requirement: Phones implement the whole Vfs contract
The phone backend SHALL implement every `Vfs` method for `mtp://<device>/<storage>/<path>` URIs on Windows, Linux and macOS: `read_dir`, `stat`, `open_read`, `open_read_at`, `open_write`, `create_dir`, `remove`, `rename` (within the phone), `same_device` and `space`. Entries SHALL carry kind, size and modified time with the same semantics as the local backend. An operation the phone cannot do SHALL return `FmError::Unsupported` naming it, never panic.

#### Scenario: Round trip against the fake device
- **WHEN** a file is written, listed, statted, read back from an offset, renamed and removed through the backend against the in-process fake MTP device
- **THEN** each step returns the expected entries and bytes and the final listing is empty

### Requirement: Phones appear in Devices
A connected MTP device SHALL appear in Devices under its own name within the device scan interval, with each of its storages as a place, and SHALL disappear when it is unplugged; panes showing it SHALL move to their home folder with a notice. A locked phone SHALL show "Unlock your phone to allow access" and open by itself once unlocked. A phone held by another program SHALL say so and, on Linux with GVFS, offer to take it over.

#### Scenario: Plug in a phone
- **WHEN** a phone in File transfer mode is plugged in
- **THEN** Devices shows its name and storages, and opening a storage lists its folders

#### Scenario: Unplug mid-copy
- **WHEN** the phone is unplugged during a copy
- **THEN** the job fails with "The phone was disconnected", files finished so far stay, and nothing crashes

### Requirement: Phone transfers run at the speed of the phone
The backend SHALL keep several large USB transfers in flight per data phase, overlap disk I/O with USB I/O through a bounded buffer pool, list a folder's children with one property-list request where the phone supports it, take new object handles from the send response instead of listing again, use the phone's thumbnails for thumbnail grids, and use ranged reads only for previews, seeking and resume. A benchmark (`cargo xtask bench mtp`, real phone) SHALL measure large-file MB/s each way, small-file files/s, a 10 000-file listing and a 500-photo thumbnail grid, and the backend SHALL be no slower than Explorer (Windows) or GVFS (Linux) on any of them, with large-file throughput within 10 % of the best rate observed for that phone.

#### Scenario: Large folder listing
- **WHEN** a folder with 10 000 photos is opened on a phone that supports property lists
- **THEN** the backend sends one listing request for the children, not one per file

#### Scenario: Thumbnails without full downloads
- **WHEN** the thumbnail grid shows 500 photos from a phone
- **THEN** it requests the phone's thumbnails and transfers no full image

### Requirement: Phone copies can be cancelled and never leave partial files
Cancelling a phone transfer SHALL stop it within one second using the protocol's cancel request, keep the session usable without reconnecting, and SHALL leave no partial file on the phone. Long reads SHALL be split so a folder listing can run between parts.

#### Scenario: Cancel an upload
- **WHEN** the user cancels a 2 GiB upload halfway
- **THEN** the job stops within a second, the partial file is not on the phone, and the next listing works without reconnecting

### Requirement: A phone that stops responding does not hang the app
A transfer, listing or other call whose phone answers nothing for one minute SHALL be stopped and reported as "The phone stopped responding", with advice to check that the phone is unlocked and connected; the phone SHALL stay usable for the next operation. Time spent waiting on this computer's side (a slow source or destination) SHALL NOT count towards that minute, and a long call during which the phone keeps answering (a large folder) SHALL NOT be stopped. Over USB the transport's own timeouts provide this; on Windows a watchdog interrupts the stalled call.

#### Scenario: Phone goes silent mid-copy
- **WHEN** the phone stops sending data halfway through a copy from it
- **THEN** within about a minute the job fails with "The phone stopped responding", leaves no partial file on the phone, and a folder listing afterwards works

#### Scenario: Phone goes silent while listing
- **WHEN** the phone stops answering while a folder is being listed
- **THEN** within about a minute the listing fails with "The phone stopped responding", and the next listing works once the phone answers again

#### Scenario: Large folder
- **WHEN** a folder with 50 000 photos takes several minutes to list and the phone keeps answering
- **THEN** the listing is not stopped

#### Scenario: Slow destination
- **WHEN** a copy from the phone to a slow network share keeps the phone waiting longer than a minute between buffers
- **THEN** the copy is not stopped

### Requirement: Optional ADB fast path
When the user has enabled USB debugging, approved this computer and switched the fast path on for the phone, the backend SHALL use ADB for transfers: parallel streams for large files, one archive stream for folders with many small files, compression when the phone supports it. It SHALL fall back to MTP when ADB is unavailable and SHALL never enable USB debugging or ask for it implicitly.

#### Scenario: Many small files with ADB
- **WHEN** 2 000 small files are copied from a phone with the fast path on
- **THEN** they arrive through one stream and the job is faster than the same copy over MTP

### Requirement: Phone panes refresh by themselves
A phone folder shown by a visible Files pane SHALL be checked in the background at the remote refresh interval and on window focus regain, and SHALL show files added, removed or renamed on the phone without user action. A change the phone reports itself (MTP or WPD events) SHALL bring the next check forward, so that it shows within about a second; such a report SHALL only be a hint, and the interval checks SHALL go on beside it. A check SHALL ask for the folder's object ids first and then only for new files and those reported as changed, and SHALL list the folder in full only when there are many of those or when the last full listing is older than one minute (longer for a folder that is slow to list). Checks SHALL take at most a tenth of the phone's time, SHALL wait while a file job uses the phone, SHALL back off after failures, and SHALL never open a phone the user released. Selection and focus SHALL be kept as for any refresh.

A visible pane whose phone could not be read because it is locked, set to charge only, disconnected or held by another program SHALL be tried again about every second (every three seconds while another program holds the phone; less often when a try itself is slow), whatever the refresh interval, while the phone is listed in Devices, SHALL open by itself once the phone can be read, and SHALL say what it waits for when that changes. Repeated tries with the same outcome SHALL NOT be logged again.

#### Scenario: File transfer chosen on a charge-only phone
- **WHEN** a pane says the phone is set to charge only and the user chooses File transfer on the phone, which drops off USB for a moment
- **THEN** the pane lists the phone without F5

#### Scenario: Photo taken with the folder open
- **WHEN** a visible pane shows the Camera folder and a photo is taken on the phone
- **THEN** the photo appears in the pane without F5 and the selection stays

#### Scenario: Phone reports a change
- **WHEN** the phone sends an event for a file added to the folder on show
- **THEN** the file appears within about a second, and only that file is asked about

#### Scenario: Flood of events
- **WHEN** the phone sends thousands of events
- **THEN** the memory they take is bounded and the folder is listed once instead of asking file by file

#### Scenario: Nothing changed
- **WHEN** a check finds the same object ids
- **THEN** one short request was sent, no full listing was made and the pane is not redrawn

#### Scenario: Copy in progress
- **WHEN** a copy to or from the phone runs
- **THEN** no check is made until it ends

#### Scenario: Folder deleted on the phone
- **WHEN** the folder on show is deleted on the phone
- **THEN** the pane says it was not found instead of showing the old listing

### Requirement: Previews do not keep a phone's folders waiting
A Content pane SHALL show a phone folder from the listing the app already has when a visible Files pane shows that folder or it was listed moments ago, instead of requesting it again. A preview that is no longer wanted SHALL request nothing more from the phone: one still waiting SHALL be skipped, and one under way SHALL stop at its next read, also while it counts subfolders. A preview SHALL NOT download a file again because it looked at the file's start first.

#### Scenario: Open a large folder with Content open
- **WHEN** a folder with thousands of photos is opened in a Files pane that a Content pane follows
- **THEN** the phone is asked for that folder's listing once

#### Scenario: Move through photos
- **WHEN** the cursor passes several files while the phone is busy
- **THEN** only the file the cursor rests on is read, and a small one only once

### Requirement: The tree follows a pane to a phone
When a Files pane goes to a phone, its tree SHALL be rooted at that phone, labelled with the phone's name, with the folders above the current one expanded. When the pane leaves the phone for local files, by any navigation including Back, the tree SHALL be rooted at the local files again. An archive opened on the phone SHALL stay in the phone's tree.

#### Scenario: Phone opened from Devices
- **WHEN** the user opens a phone from Devices
- **THEN** the tree shows the phone's name at its top and the phone's storages below it

#### Scenario: Back to a local folder
- **WHEN** the user goes Back from the phone to a local folder
- **THEN** the tree shows the local folders with that folder in view

### Requirement: The user goes before background work on a phone
Counting folders, thumbnails and the background checks of phone panes SHALL give way to what the user asks for on that phone (opening a folder or file, a file job): also while they list a large folder they SHALL leave the phone within about half a second, and SHALL go on afterwards without asking again for what they already know. They SHALL NOT occupy the queue the user's own listings wait in for longer than that.

#### Scenario: Folder opened during a count
- **WHEN** Content counts a folder with subfolders and is listing one of 5 000 photos, and the user opens another folder
- **THEN** that folder's listing starts within about half a second

A folder the user leaves while it is still being listed SHALL stop loading, so the next one waits at most for the request the phone is answering (on Windows, for a large folder not listed since the phone was connected, that can be its list of object ids: about 5 s for 2 000 photos on a Pixel 7); opened again within ten minutes, its listing SHALL go on where it was on devices that list in parts (Windows).

#### Scenario: Large folder left while it loads
- **WHEN** the user opens a folder of 5 000 photos and, before it is listed, another folder
- **THEN** the second folder is listed after the request under way, without waiting for the rest of the first

#### Scenario: Count interrupted in a large folder
- **WHEN** the count of a large folder is interrupted and goes on within ten minutes
- **THEN** only the files not yet asked about, and new ones, are asked about
