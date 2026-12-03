## Context

`MessageLog` (`engine/src/messages.rs`) holds at most 50 notices for the Activity panel;
the diagnostic log is a separate opt-in file without paths. Neither says what the app
did. Lower layers (`ops`, `fs-*`, `git`) must not depend on the engine, so they cannot
push to a log directly.

## Decisions

1. **The engine owns the log; lower layers return reports.** Job/sync/backend results
   already reach the engine through `Session::poll`. The engine converts them into
   entries there. No new crate, no layering exception, no global static. `ConsoleLog`
   lives in `Session` like `MessageLog`.
2. **Separate from `MessageLog`.** The Activity panel stays "things needing attention"
   (dismissable cards, hints, buttons). The Console is a complete, append-only record.
   An error may appear in both; they are not merged.
3. **Entry shape.** `{id, at, source: Source (enum), level, text, detail: Option<String>}`.
   `Source` is a closed enum so filters and commands validate against it; git is
   reserved for `add-git-commit-panel`.
4. **Bounded everything.** `VecDeque` capped at 5 000; per-entry caps; large runs write
   a summary entry plus capped detail (first N items, then "… and M more"), so a
   50 000-item sync cannot flood memory or the UI.
5. **Redaction at the single entry point** (`ConsoleLog::push`), so no caller can forget
   it. It reuses the redaction used for `FmError::Display` and adds URL-credential
   stripping. Tested with a fixture of hostile strings.
6. **UI.** A bottom panel in `fm-ui` using the virtualized row helper; fixed-height
   rows, expand-in-place detail. A small status-bar button always
   toggles it. Tokens only, snapshot-tested dark and light.
7. **Export off the UI thread.** `console.save` snapshots the entries and writes via the
   local job lane with `0600`.

## Risks / Trade-offs

- Showing paths is a privacy change versus diagnostics: acceptable because it is
  in-memory, local and user-visible only; documented in the security capability.
- Per-item detail for huge runs is capped, so the Console is not an audit trail; the
  summary counts stay exact.
- Hooks in several engine paths: keep each a one-line call to a helper to limit churn.

## Open Questions

- Default shortcut for `console.toggle` (suggest Ctrl+` , if not taken by the terminal pane).
