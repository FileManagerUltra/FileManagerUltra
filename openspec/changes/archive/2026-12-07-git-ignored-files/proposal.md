## Why

The Git pane listed `.claude/settings.local.json` under *Unversioned Files*, yet staging it failed with git's "paths are ignored" error. The status reader opens repositories isolated from the user's git config, so it never read the user's global ignore file (`core.excludesFile`, default `~/.config/git/ignore`), while the user's `git` does. The pane and git disagreed, and the pane gave no way to see *why* git refuses a file, nor to stage an ignored file on purpose.

## What Changes

- Status honours the user's global ignore file (from `core.excludesFile` in the user's global git config, else git's default `$XDG_CONFIG_HOME/git/ignore` / `~/.config/git/ignore`), so the listing, the tree and the Git pane mark exactly what `git status` treats as ignored. Only that one file of patterns is read; other user/system config stays ignored.
- Status also keeps the ignored entries (ignored folders as one entry, capped) and, for each, the rule that ignores it: pattern, source file and line.
- The Git pane gets an **Ignored** group, last, folded by default (fold state saved with the pane), each row showing its rule.
- Staging an ignored file (from the Ignored group, or when git refuses a path as ignored) asks first in a dialog that names the rule and explains what ignoring is for; **Stage anyway** runs `git add -f -- <paths>`, Cancel does nothing.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `git-status`: ignored entries follow the user's global ignore file too, and status reports which rule ignores each ignored entry.
- `git-commit`: the Git pane shows an Ignored group, and staging ignored files needs an explicit, explained confirmation (`git add -f`).

## Impact

- `crates/git` (`fm-git`): global excludes file in `open()`, `RepoStatus::ignored` + rules.
- `crates/engine`: `git_panel` (Ignored group, `Confirm::StageIgnored`, forced stage, recognising git's ignored-path refusal), `git_write_cmds` (`git.stage` `force` param, fold of the new group).
- `crates/layout`: `GitPaneState` gains the Ignored group's fold flag (serde default: folded).
- `crates/ui`: Git pane group/rows, rule text, confirmation dialog.
- No new dependencies.
