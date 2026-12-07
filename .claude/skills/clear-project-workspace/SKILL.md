---
name: clear-project-workspace
description: Free disk space in this workspace (Cargo build output in target/, leftover snapshot images and backups), then rebuild the app so a compiled version is ready. Use when the user types /clear-project-workspace or asks to clean the project, remove build artifacts or free disk space.
---

# clear-project-workspace

Deletes this workspace's build output (`cargo clean`: all of `target/`, including the
`target/agent-*` folders of parallel agents) and leftover temporary files (failed-snapshot
`*.diff.png`/`*.new.png`/`*.old.png` beside the baselines, `*.rs.bk`), then builds the app
again so `cargo run -p fm-app` starts at once.

It never touches local files that git ignores but people need: `log/` (the devlog),
`tests/` (manual test files), `corpus/`, `macsigning/`, `.claude/settings.local.json`,
`.opencode/`. Never use `git clean -X` for this: it would delete those.

The script lives next to this file: `clear-project.sh`. Without `--yes` it only lists.

## Steps

1. Dry run, and show the user what would go and how much space that is:

   ```sh
   .claude/skills/clear-project-workspace/clear-project.sh
   ```

2. Make sure no build or test is running in this workspace (a background `cargo` of this
   session, or another agent): cleaning under it breaks it. Ask the user to confirm, with
   the size, unless their request already said to go ahead without asking.

3. Clean:

   ```sh
   .claude/skills/clear-project-workspace/clear-project.sh --yes
   ```

4. Rebuild the app, in the background (a build from scratch takes a while), with one job
   at a time: parallel builds have run this machine out of memory.

   ```sh
   CARGO_BUILD_JOBS=1 cargo build -p fm-app
   ```

   Build `--release` too only if the user asks for a release build.

5. When the build finishes, report the space freed and that `cargo run -p fm-app` is ready
   (or the build error, if it failed).
