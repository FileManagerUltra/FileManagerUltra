## Context

`fm-git` (L0) is read-only `gix`. The roadmap leaves "writing (checkout, stage, commit?)"
as a scope decision. The user chose real git staging ("stay close to git") with a
PHPStorm-like panel, and a Console showing executed git commands (`add-console-log`).

## Decisions

1. **Pane kind, not a Preview mode or dialog.** A commit panel is repository-scoped and
   long-lived; the Preview pane is selection-scoped. A `Git` pane kind reuses layout,
   splitting and workspace persistence, and sits beside Files and Preview panes.
2. **Run the `git` executable for writes; keep `gix` for reads.** `gix` index/commit
   writing would skip hooks, signing, `commit.template`, attributes and credential
   helpers, so results could differ from the terminal. Spawning `git` gives exactness
   and gives the Console real command lines to show. Cost: needs `git` at runtime
   (read-only fallback without it). Spawning a helper process is already accepted
   practice here (ffmpeg); no `unsafe`, no FFI.
3. **Real staging, PHPStorm look, explicit apply.** Groups show the real index;
   checkboxes are only a selection and Stage/Unstage buttons apply it, so no click
   changes the repository by accident. Selection is the only app-side state, so
   terminal and panel always agree about the index.
4. **Safety rules before features.** Argument vectors with `--`, repo-root path
   validation, no shell, no `reset --hard`/`clean`/force-push, rollback always
   confirmed and untracked files go to the trash via `ops::trash`.
5. **Push without credentials in the app.** `GIT_TERMINAL_PROMPT=0` plus the user's
   helpers/agent; failing fast beats hanging on a prompt nobody sees. A later change
   could add an askpass bridge.
6. **Status model.** Extend `RepoStatus` with index vs worktree per path; existing
   `Mark` stays for Files panes so nothing regresses.
7. **Refresh.** On `notify` events (debounced, via the existing dir-cache path) and
   after each command, never inline on the UI thread; status uses `fingerprint` to
   skip unchanged repos.
8. **Bounded execution.** Per-command timeout, capped stdout/stderr, cooperative cancel
   through the job system, one write job per repository at a time.

## Risks / Trade-offs

- Different git versions: use only long-stable flags (`add`, `restore --staged`, `commit -F -`, `push`); message goes via stdin, never argv.
- Amending a pushed commit: warn, never block.
- Large untracked trees make status slow: reuse gix status with ignore rules and the fingerprint cache; virtualize rows.
- Windows: path quoting is moot (argv), but `core.autocrlf` output differences are git's own.

## Dependency

Requires `add-console-log` (Console API and redaction) to land first.

## Open Questions

- Follow-the-focused-pane versus pinned repository: default follow, with a pin toggle?
- Commit message history dropdown (PHPStorm's clock icon) and AI message button: later.
