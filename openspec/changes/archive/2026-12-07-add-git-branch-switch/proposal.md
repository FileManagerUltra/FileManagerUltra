## Why

The Git pane can stage, commit and push, but changing branch still means leaving for a
terminal. The Diff view already has a branch picker (search, Recent, Local, Remote), so
users expect the same picker in the Git pane, except that there it should really check out
the branch. Switching with local changes is where people lose work or get stuck, so the
pane must say what will happen and handle the common cases safely.

## What Changes

- **The branch name in the Git pane toolbar becomes a button** that opens a picker
  like the Diff view's: a search box, then Recent, Local and Remote branches, with
  `feature/x` names folded into folders. The current branch is marked. Typing a name that
  does not exist offers **New branch "x" from <current>**.
- **`git.switch {repo?, branch, create?, stash?}`** runs the user's `git`
  (`git switch <branch>`, `git switch -c <new>`, `git switch --track origin/x` for a remote
  branch with no local copy, or the local `x` when it already exists). Hooks
  (`post-checkout`) run, with the live output, elapsed time and Cancel the pane already
  has. Every command goes to the Console.
- **Local changes:** a plain switch is tried first. Git carries uncommitted changes
  that do not collide with the target branch, and nothing is lost. When git refuses
  because files would be overwritten, the pane lists those files and offers:
  - **Stash and switch**: `git stash push --include-untracked`, switch, then
    `git stash pop`.
  - **Cancel**.
  
  There is never a discard or force option.
- **Conflicts:** when restoring the stash on the new branch conflicts, the switch
  still counts as done. The conflicted files show in a new **Conflicts** group at the
  top, marked `U`. A strip explains that the changes are kept in the stash. Commit is
  disabled with "Resolve the conflicts first" until no conflicted files remain.
  Resolving conflicts in the app is out of scope; selecting a row shows its diff, and
  double-click opens the file as today.
- **Disabled, with the reason as tooltip:** while a merge, rebase, cherry-pick or
  revert is in progress, while another git operation runs, and when `git` is missing.
- **Out of scope:** tags and detached HEAD, deleting/renaming branches, fetch/pull,
  merge-conflict resolution UI, and a stash list.
