## Context

`nav.goto.commit` resolves text to a `VfsUri` and dispatches `nav.open`, which navigates
and queues a directory read. Reading a file yields `FmError::NotADirectory` on local,
SMB and archive backends. `file.reveal` already selects an item through
`listing.reveal = Some(name)` once the folder loads.

## Decisions

1. **Detect by read failure, not stat.** A stat on commit would block the UI thread on
   slow remotes. Navigating as today and reacting to the failed read keeps the frame
   loop free and needs no new job type; cost: one failed read for file paths (cheap).
2. **Pending marker.** `goto.commit` records `(pane, target)`; `after_read` on a failure
   containing "not a directory" for that exact target replaces the pane's location with
   the parent via `navigate`, sets `listing.reveal`, and clears the marker. The marker is
   dropped on any other navigation of that pane, so a later failure never moves it.
3. **History stays clean.** The failed file location is replaced rather than pushed, so
   back returns to where the user was, not to a dead entry.
4. **Cleanup in one function** (`normalise_typed`) used by commit and by completions,
   covered by table tests including quotes with spaces, CRLF and `file://`.
5. **Match on the typed error kind where available**, falling back to the message text
   for backends that stringify errors (SFTP); a false negative just shows the error.

## Risks / Trade-offs

- A brief flash of the failed state before the parent loads; acceptable, can be hidden by keeping the previous view until the read result is known.
- Backends that report other errors for file-as-folder will keep showing an error; add mappings as found.
