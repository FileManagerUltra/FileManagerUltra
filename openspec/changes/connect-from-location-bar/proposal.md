## Why

On the Servers page the location bar rejects what people naturally type. `192.168.0.50` becomes
`servers:///192.168.0.50`, which fails with "invalid uri". Only a full `sftp://` address opens the
connection window. The page's own suggestions (`servers:///nas/`) fail in the same way.

## What Changes

- On the Servers page and the Network page, typed text that is not a full path is a server: a name,
  an IP address or a domain name, optionally with a user, a port and a folder
  (`me@nas:2222/srv`). `servers:///nas` and `network:///nas` mean the same, in any pane.
- A listed server is recognised by its name or address and opens as if its row was opened.
- Any other server opens the connection window with the address filled in: SFTP from the Servers
  page, SMB from the Network page.
- The Servers page reads `sftp://` instead of `servers:///`, and the Network page `smb://` instead of
  `network:///`, so the address goes right after a prefix people know. Stored locations do not change.
- Before a sign-in window opens for a typed address, the app checks that the server answers. If not,
  the error says why and the address can be corrected.
- Text that cannot be a server says what to type and leaves the editor open.

In an ordinary folder, a bare name stays a folder name.

## Capabilities

### Modified Capabilities
- `remote-connections`: server names and addresses typed without a scheme.
- `path-display`: how the Servers and Network pages are shown.

## Impact

- `fm-vfs`: the display form of the Servers and Network folders.
- `fm-engine`: `goto_cmds.rs` (commit of a typed path), tests in `tests/network.rs`.
- No new command, dependency or setting.
