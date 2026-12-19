## Why

The Network folder lists every host twice when it offers both SMB and SSH, for example
`nas (File Sharing)` and `nas (Remote Login)`. "Remote Login" is SFTP, which has its own pane,
with saved servers and a Connect… popup. Users expect network shares in the Network pane and SFTP
servers in the SFTP pane (user decision, 2026-12-19).

## What Changes

- **BREAKING (UI)** The Network folder lists SMB hosts only (`<host> (File Sharing)`). SFTP
  hosts are no longer listed there, and neither are SFTP servers opened by address.
- The SFTP pane's server list (`servers:///`) lists the saved servers first and then the SFTP
  hosts discovery found that are not saved yet, as `<host> (found on network)`. Opening one
  signs in through the usual credentials popup. Its context menu offers only Connect, because
  Edit and Delete apply to saved profiles.
- Showing the SFTP pane's server list starts discovery, as showing the Network folder does.
- The folder is renamed from "Saved servers" to "Servers" (tree heading, path picker sidebar), since it no longer holds only saved servers.
- The "Remote Login hosts" requirement (an Open SFTP Pane popup from the Network folder) is
  removed: there is nothing left to open from there.

## Capabilities

### Modified Capabilities
- `network-browsing`: the Network location lists SMB hosts only; the Remote Login requirement
  is removed.
- `pane-types`: the server list, renamed "Servers", also lists SFTP hosts found on the network.
- `path-picker`: the sidebar entry reads "Servers".

## Impact

- `fm-discovery` (`network_fs.rs`): SMB-only listing and remembered hosts; new `sftp_hosts()`.
- `fm-engine` (`servers.rs`): found hosts merged into the server list; `Session::found_server`.
- `fm-ui` (`context_menu.rs`): Connect only for found hosts.
- Tests: discovery, engine `network` and `servers`, a UI snapshot of the SFTP pane with a found
  host.
