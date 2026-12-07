## 1. Status (fm-git)

- [x] 1.1 Resolve the user's global excludes file (repo config, else global config key, else XDG default) and set `core.excludesFile` in `open()`'s snapshot
- [x] 1.2 Keep ignored entries in `RepoStatus::ignored` (folders collapsed, capped, truncation flag) with their rules; `ignore_rule(path)`
- [x] 1.3 Tests: global ignore file honoured (HOME/XDG pointed at a temp dir via the resolver's injectable env), rule text/source/line, ignored folder, cap

## 2. Engine

- [x] 2.1 `Group::Ignored` in `groups_of`, `has_row` and selection pruning; fold flag `GitPaneState::ignored_open` and `git.fold` for it
- [x] 2.2 `git_panel_stage(paths, force)`: `Confirm::StageIgnored` for ignored paths, `git add -f` when forced; `git.stage` `force` param
- [x] 2.3 Recognise git's "paths are ignored" refusal and offer the confirmation
- [x] 2.4 Tests: confirm-then-force, cancel leaves selection, refusal parse, malformed `force` param fuzz

## 3. UI

- [x] 3.1 Ignored group rows with the rule text, folded by default
- [x] 3.2 Confirmation dialog (Stage anyway / Cancel) naming paths and rules, folder warning
- [x] 3.3 Snapshot of the Ignored group and the dialog (dark and light)

## 4. Wrap-up

- [x] 4.1 CHANGELOG, devlog, `docs/architecture.md` note on the global excludes file
