## 1. State and commands

- [x] 1.1 `GitPaneState`: `#[serde(skip)] filter: Option<String>`, `#[serde(skip)] filter_focus: bool`; serde round-trip test (not saved)
- [x] 1.2 `view.filter` / `view.filter.clear` accept a focused Git pane (write `GitPaneState`; selection pruning Files-only); `enabled` covers both; params doc updated
- [x] 1.3 Clear the Git pane's filter when its repository root changes; keep it across status refreshes and pinning
- [x] 1.4 Tests: filter/clear on a Git pane leave Files panes untouched; malformed params (non-string text, too long, non-bool focus) → `Err` for both pane kinds; repository change clears

## 2. Filtered rows (engine)

- [x] 2.1 `RepoPanel` filtered view per group keyed by (status, filter): `glob::NameTest` on the repository path and a rename's old path; unusable filter → no rows
- [x] 2.2 Matching and hidden-checked count helpers (`checked_hidden(filter)`)
- [x] 2.3 Tests: substring on folder names (`ui`), case-insensitive, `*.rs` across folders, `docs/*`, `?` and `[..]`, `;` alternatives, renamed old path, hostile/oversized patterns, each group incl. Ignored and Conflicts

## 3. Git pane UI

- [x] 3.1 Move the Files filter bar body into a shared `kit` helper; Files bar unchanged (snapshots identical)
- [x] 3.2 Git pane bar under the toolbar: label "Filter", hint "part of a path, or * ? [a-z]", "N shown", clear button; Esc clears and refocuses the tree, Enter/Down return to the tree
- [x] 3.3 Typing a printable character (not a leading space) in the focused tree opens the bar with it; not while the commit message has focus
- [x] 3.4 `build_rows` over the filtered ids; groups without a match hidden; headers "N of M" while filtering; folding unchanged
- [x] 3.5 Group and folder checkboxes count and toggle visible rows only (`git.check` with visible paths)
- [x] 3.6 Commit area note "N checked file(s) are hidden by the filter" (singular/plural), muted, readable as text
- [x] 3.7 Accessibility: field label and description, live "N shown", header names with counts, note as text; kittest checks by label and role
- [x] 3.8 Tests: typing opens the bar; Esc clears and keeps checks; header checkbox under a filter checks visible rows only; note text with a hidden checked file; snapshots `pane_git_filter` dark and light

## 4. Wrap-up

- [x] 4.1 `CHANGELOG.md` `[Unreleased]` → Added: filter the Git pane like the Files pane
- [x] 4.2 `cargo test -p fm-layout -p fm-engine -p fm-ui --lib --tests` (one crate per run), snapshots; clippy `-D warnings` for those and `fm-app`; layers; brand-check; fmt
- [ ] 4.3 Orca check: the filter field, the shown count and the hidden-checked note are read
- [ ] 4.4 `log/devlog.md` entry; archive (syncs `git-commit` and `file-listing` deltas)
