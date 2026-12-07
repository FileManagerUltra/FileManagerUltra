---
name: clear-workflow
description: Clear up the GitHub Actions workflow runs of this repository, keeping every run made for a version tag (vX.Y.Z). Use when the user types /clear-workflow or asks to clean up, prune or delete old workflow runs.
---

# clear-workflow

Deletes the finished GitHub Actions runs of this repository, except the runs made for a
version tag (`v` + semver, such as `v0.4.4`: the release builds). Runs that are still
queued or in progress are never touched.

The script lives next to this file: `clear-runs.sh`. Without `--yes` it only lists.

## Steps

1. Dry run, and show the user its summary (how many runs per workflow will go, how many
   tagged runs stay):

   ```sh
   .claude/skills/clear-workflow/clear-runs.sh
   ```

2. Deleting runs cannot be undone (their logs and artifacts go with them). Ask the user to
   confirm, naming the count, unless their request already said to go ahead without asking.

3. Delete:

   ```sh
   .claude/skills/clear-workflow/clear-runs.sh --yes
   ```

4. Report what was deleted and what was kept, and any run the API refused to delete (the
   script prints them and exits non-zero).

## Notes

- Needs `gh` logged in with rights to delete runs on the repository, and `jq`.
- "Tagged with a version" means the run's ref is a tag named `vMAJOR.MINOR.PATCH`
  (pre-release suffixes such as `v1.0.0-rc.1` count too). A CI run on `main` for a release
  commit is not tagged and is deleted.
- Pass `--repo owner/name` to work on another repository than the current one.
