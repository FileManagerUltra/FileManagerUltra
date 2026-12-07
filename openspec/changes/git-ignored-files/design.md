## Context

`fm-git` reads status with `gix` opened `isolated()`: no user/system config, so no hooks, filters or credential helpers from outside the repository can run or change results. gix only loads the global excludes file from `core.excludesFile` or, failing that, the XDG default, and isolated mode denies the environment/home access the XDG default needs. Writes go through the user's `git` (`fm_git::exec`), which does read the global ignore file, hence the mismatch.

## Goals / Non-Goals

**Goals:** status agrees with `git status` on what is ignored; the user can see why a file is ignored and stage it deliberately.

**Non-Goals:** editing ignore files from the pane ("add to .gitignore"); honouring any other user/system config key; showing ignored files' contents in the tree beyond one entry per ignored folder.

## Decisions

1. **Set `core.excludesFile` in memory, as `default_autocrlf` does.** In `open()`, when the repository config sets no `core.excludesFile`, resolve the user's: read only that key from the user's global git config files (`$XDG_CONFIG_HOME/git/config`, `~/.gitconfig`, later wins, no includes), expand `~/`, else `gix::path::env::xdg_config("ignore")`; then set it as an absolute path in the config snapshot. *Alternative:* open non-isolated: rejected, it would bring in every user/system key (filters, fsmonitor…) the isolation exists to keep out. Reading a file of glob patterns runs nothing.
2. **Ignored entries live beside `changes`, not in it.** `RepoStatus::ignored: Vec<Change>` (`unstaged = Some(Ignored)`, `folder` for collapsed folders), capped at 10 000 (`ignored_truncated`), plus a rule per path. `changes` keeps meaning "what differs" for its many users (counts, diff, listing, menus).
3. **Rules from gix's exclude stack.** After the walk, one `repo.excludes(index, None, WorktreeThenIdMappingIfNotSkipped)` stack and `at_entry(path, is_dir).matching_exclude_pattern()` per ignored entry give pattern (`Display`), source path and line. Bounded by the cap; it runs in the status job, off the UI thread.
4. **Group and keys.** `Group::Ignored` is the fifth group; its rows index `status.ignored`. Row keys stay `(staged=false, path)`: a path cannot be both ignored and untracked/changed. The fold flag is a new `GitPaneState::ignored_open` (serde default `false` = folded), so the old `collapsed: [bool; 3]` keeps its meaning.
5. **Confirmation in the engine.** `git_panel_stage(paths, force)`: without `force`, ticked paths that are ignored (in `status.ignored` or under an ignored folder) set `Confirm::StageIgnored { items: [(path, rule text, folder)] }` and nothing runs; the UI dialog dispatches `git.stage {force: true}`. Mixed selections confirm the ignored ones together with the rest, so one press stages all or nothing. A plain `git add` that fails with "The following paths are ignored by one of your .gitignore files" parses the indented paths from stderr and sets the same confirm (rule "a rule git found").

## Risks / Trade-offs

- [Global config read breaks "user config is ignored"] → limited to one key naming a pattern file; documented in `fm-git` and the security spec is unaffected (no secrets, nothing executed).
- [Forced staging of an ignored folder such as `target/` adds thousands of files] → the dialog says so explicitly for folders; nothing runs without Stage anyway.
- [git's refusal message is localised] → the stderr parse only adds the dialog; when it does not match, the failure is reported as before.
