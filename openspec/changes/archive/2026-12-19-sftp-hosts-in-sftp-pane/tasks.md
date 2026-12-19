## 1. Discovery

- [x] 1.1 `NetworkFs` lists SMB hosts only, and remembers only SMB hosts opened by address
- [x] 1.2 `NetworkFs::sftp_hosts()` returns the found SFTP hosts (name, `sftp://addr[:port]/`) and starts discovery
- [x] 1.3 Tests: SMB-only listing, SFTP hosts reported, remembered SFTP roots not listed

## 2. Engine

- [x] 2.1 `Server.found`; while a pane shows `servers:///`, `sync_servers` appends found SFTP hosts not matching a saved server (host name or address, port)
- [x] 2.2 `Session::found_server(uri)`
- [x] 2.3 Tests: merge, de-duplication against saved profiles, nothing found without a shown server list

## 3. UI

- [x] 3.1 Context menu: Connect only for a found host
- [x] 3.2 Snapshot of the SFTP pane listing a saved and a found server, dark and light
- [x] 3.3 Rename the folder "Saved servers" to "Servers" (tree heading, folder name, path picker)

## 4. Wrap-up

- [x] 4.1 `docs/architecture.md` discovery row; CHANGELOG Changed line
- [x] 4.2 Gate: tests and clippy for discovery, engine, ui; fmt, layers, brand-check; `openspec validate --strict`
