## 1. fm-git

- [x] 1.1 Branch-name validation (`check-ref-format --branch` rules); tests incl. hostile names
- [x] 1.2 Parse git switch refusals into the files that would be overwritten (tracked and untracked); tests on real temp repos

## 2. Engine

- [x] 2.1 `OpKind::Switch`, `Confirm::SwitchStash`, per-repo refs loading for the picker (`git.branches {open?, repo?}`)
- [x] 2.2 `git.switch {repo?, branch, create?, stash?}`: local, remote-tracking, new branch; stash sequence with restore on failure/cancel; Console lines; register in `commands.rs`
- [x] 2.3 `Group::Conflicts` and the commit block while conflicts exist
- [x] 2.4 Temp-repo tests: clean switch, carried changes, refusal → confirm, stash+switch, pop conflict (stash kept), failed switch restores, new branch, remote branch, mid-merge refusal; fuzz/bad params

## 3. UI

- [x] 3.1 Extract `ref_picker` from the Diff view's picker; Diff view unchanged (snapshots stay green)
- [x] 3.2 Branch button in the Git pane toolbar opening the picker; "New branch" row; disabled reasons
- [x] 3.3 Stash confirmation listing the files; Conflicts group and strip
- [x] 3.4 Menu entry Git ▸ Switch Branch…; snapshots dark and light

## 4. Wrap up

- [x] 4.1 CHANGELOG (Added), docs, devlog
- [x] 4.2 clippy, layers, brand-check, fmt
