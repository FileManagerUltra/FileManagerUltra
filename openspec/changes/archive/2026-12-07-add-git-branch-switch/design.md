## Context

`add-git-commit-panel` runs the user's `git` for writes (`fm_git::exec`, argv only,
`GIT_TERMINAL_PROMPT=0`, timeouts, capped output) on one op per repository at a time,
with live output and Cancel (`RepoPanel.busy`, `git_spawn_op`, `finish_git_op`).
The Diff view lists refs with `fm_git::refs::list` on a worker and renders them in
`ui::diff::picker`.

## Decisions

1. **One picker widget, two uses.** Move the list part of `ui::diff::picker` into a
   shared `ui::ref_picker`, which handles the search box, sections, folders and keyboard.
   Options choose which sections show. The Diff view keeps HEAD, Tags and typed
   revisions. The Git pane shows Recent, Local and Remote, plus the "New branch" row.
   The refs list is loaded on a worker each time the picker opens (same as the diff
   picker), held per repository in `RepoPanel`.
2. **`git switch`, not `checkout`.** `switch` (git ≥ 2.23, 2019) cannot be mistaken
   for restoring files and refuses to overwrite local changes. A remote pick `origin/x`
   maps to the local `x` if it exists, otherwise to `git switch --track origin/x`.
   Branch names are validated before anything runs: the same rules as
   `git check-ref-format --branch`, enforced in Rust; no leading `-`; bounded length.
   They are passed after the other arguments, never through a shell.
3. **Try first, then ask.** The switch is attempted without stashing. Git's own refusal is
   the authoritative "would be overwritten" check, which is cheaper and more exact than
   predicting it. The listed paths (see Risks) go into `Confirm::SwitchStash { branch, files }`. An unknown failure
   is shown as is.
4. **Stash sequence as one op.** `stash push -u -m "<brand>: switch to X"` (only popped
   when `refs/stash` moved, so an older stash is never touched; stash runs with
   `--no-literal-pathspecs` because git 2.53's stash fails on untracked files under
   `GIT_LITERAL_PATHSPECS=1`) → `switch X` →
   `stash pop`. Each step's result decides the next:
   - The push fails: stop, nothing changed.
   - The switch fails or is cancelled after the push: `stash pop` on the original
     branch, so the user's changes come back where they were. This step ignores the cancel
     flag. Report "Not switched; your changes were restored".
   - The pop conflicts (exit 1 with unmerged paths): the switch is done. Git keeps the
     stash; the outcome says so and names `stash@{0}`.
   - The pop fails otherwise: done, with the stash kept, and git's message shown.
5. **Conflicts are status, not a mode.** `Change.unstaged == Some(Mark::Conflicted)` already
   exists. The new `Group::Conflicts` is listed first and only when non-empty; conflicted
   rows are not repeated under Changes. `git_commit_block` returns
   "Resolve the conflicts first" while any exist (git would refuse anyway).
6. **Nothing destructive.** No `--force`, `--discard-changes` or `reset`. `--merge` is
   not offered: it can leave conflicts without the stash as a safety net.

## Risks / Trade-offs

- Git's messages are translated (`exec` does not force a locale, and hooks should keep
  the user's). The refusal is therefore recognised without reading the words: exit
  code 1, HEAD unchanged, and paths listed as tab-indented lines (a layout git keeps in
  every language). A unit test feeds it translated (Dutch) output.
- A long `post-checkout` hook: covered by the live output and Cancel. Cancelling after the
  switch has happened leaves the branch switched; the outcome says so.
- Huge ref counts: `refs::list` is already capped (5 000 per kind) and the list is
  virtualized.
