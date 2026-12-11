## 1. Data

- [x] 1.1 `fm-vfs`: `AccessInfo`, `YourAccess`, `AccessEntry`, `AccessLevel`, mask classification; `Vfs::access` default `Ok(None)`; tests
- [x] 1.2 `fm-winsec`: safe `acl.rs` DACL parser + SID string; `account_name` via `LookupAccountSidW`; hostile-descriptor tests
- [x] 1.3 `fm-fs-local`: `access` on Unix (`access(2)`) and Windows (handle probes + DACL); tests

## 2. Engine

- [x] 2.1 Properties thread stores `access` for a single item; test with a local temp file

## 3. UI

- [x] 3.1 Attributes column: `C` for customized folders, tooltip/help text
- [x] 3.2 Properties: Attributes section in plain words
- [x] 3.3 Properties: Access section (what you can do + reason; who has access; inheritance)
- [x] 3.4 Snapshot / unit tests for the wording

## 4. Wrap-up

- [ ] 4.1 CHANGELOG, devlog; Windows clippy/tests on the desktop
