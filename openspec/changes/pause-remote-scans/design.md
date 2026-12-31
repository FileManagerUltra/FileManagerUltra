## Context

- Copies run on the `BulkSftp`/`BulkSmb`/`BulkMtp` lanes, listings on `Sftp`/`Smb`/`Mtp`. Folder
  counts (`SummaryHub`, 4 workers) have their own threads, outside the lanes. Thumbnails view never
  searches subfolders on a server, so it needs nothing.
- An SFTP connection has two channels, files and directories, over one TCP connection. Counts load
  the second one, and listing links also uses the first.
- The transfer itself is not the bottleneck by design: `russh-sftp` keeps 16 reads and 16 writes in
  flight.
- Not measured yet: how much of the slowdown on the reported server the scans cause (task 1.1).

## Decisions

1. **One traffic record per server** (`server_traffic::Traffic`, shared by the session), keyed like
   `remote::conn_key`. User work holds a guard that is released on drop, so an error, a cancel or a
   panic cannot leave a server paused. Local folders have no record and cost nothing.
2. **Scans wait between folders**, before the next `read_dir`. A listing under way is finished, not
   cut off. The wait ends when the server is free or the scan is cancelled, so Stop, closing the
   window and disconnecting work at once.
3. **What counts as user work:** a file operation, for its source and its destination server, for as
   long as it runs, but not while it waits for the user's answer to a conflict; a folder listing the
   user opened; reading a file to show or open it. Polling every 5 s does not count, or scans would
   hardly ever run.
4. **Short actions linger for 1 s**, so a scan does not start again between two clicks. A finished
   file operation releases the server at once.
5. **Never wait on a job lane.** The quick look Content takes at a remote folder runs on the
   listing lane; waiting there would hold up the listings it should give way to. It keeps its
   existing time budget and counts as user work.
6. **One background request at a time per server**, by a `Vfs` wrapper whose `read_dir` waits its
   turn (`Traffic::polite`): several counts on one server alternate folder by folder. Local counts
   keep their four workers; server counts have four of their own, so a waiting one never takes a
   local place.
7. **Paused time is not scan time:** it does not count for "slow scan" caching.

## Risks

- A copy of hours keeps a count paused for hours. That is what is asked, and the text says why.
- Another program using the server is not seen, nor is a Synchronize Folders run.
- If the copy is still slow with scans paused, the cause is elsewhere (server disk, cipher, many
  small files) and needs its own change. Task 1.1 decides that before anything is built.
