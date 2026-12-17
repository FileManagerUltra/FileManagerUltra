## Context

The Files quick filter lives in `fm-layout`'s `ListingState::filter` (transient), is set by
`view.filter {text?, focus?}` / `view.filter.clear`, and is applied when the engine builds a pane's
`ViewIndex` with `glob::NameTest` (case-insensitive substring, or a wildcard pattern list). The
filter bar is `fm-ui/src/listing.rs::filter_bar`.

The Git pane draws `RepoPanel` (per repository, in the engine): `groups` holds indices into each
group's entries, sorted by path; `fm-ui/src/git_panel.rs::build_rows` turns them into header,
folder and file rows, honouring folded groups and folders. Checks are per repository
(`RepoPanel::checked`), set by `git.check {group, paths, on}` with explicit paths. View state per
pane is `fm-layout`'s `GitPaneState` (pin, folded groups).

## Goals / Non-Goals

**Goals:** the same filter experience as Files (typing opens it, Esc clears, same commands, same
pattern syntax); matching on the whole repository path; checks are never changed by filtering;
accessible.

**Non-Goals:** filtering by status letter or group; a persistent filter; filtering the branch
picker; filtering the diff in the Content pane.

## Decisions

### D1. State and commands

`GitPaneState` gains `#[serde(skip)] filter: Option<String>` and `#[serde(skip)] filter_focus:
bool`, per pane like the Files filter, so two Git panes on one repository filter independently.
`view.filter` and `view.filter.clear` keep their ids and params and accept a focused Git pane: they
write to `GitPaneState` instead of `ListingState`. Their `enabled` covers both kinds. Selection
pruning stays Files-only. The filter survives status refreshes and pinning; it is cleared when the
pane's repository root changes (it followed another Files pane), as Files clears it on navigation.

### D2. Matching the whole path

`NameTest::parse(text)` against the row's repository-relative path (`/`-separated, as git prints
it). Plain text is a case-insensitive substring of the path, so `ui` matches `crates/ui/...` and
`build.rs` matches `xtask/build.rs`. Wildcards are anchored to the whole path and `*` crosses `/`,
so `*.rs` matches every Rust file and `docs/*` everything under `docs`. A renamed row also matches
on its old path. An unusable filter (too long) shows nothing, as in Files.

### D3. Filtered index in the engine

`RepoPanel` keeps `groups` as now and adds a cached filtered view keyed by (status revision,
filter text): `visible(group, filter) -> &[u32]`. Built once per change, not per frame; bounded by
the existing status size caps. `build_rows` takes the visible ids, so folders appear only above
matching files and their ranges (`lo..hi`) are within the visible ids. Group headers show
"matching of total" while filtering (e.g. "Changes 3 of 41"); a group with no match is not shown.

### D4. Checks are never changed by the filter

The group and folder checkboxes send `git.check` with the visible paths only; their tri-state
counts visible rows only. Hidden checked files stay in `RepoPanel::checked`. The commit area shows a
muted note when any checked file is hidden: "N checked files are hidden by the filter" (and the
same text in its accessible description). Commit/Amend act on all checked files, exactly as
without a filter.

### D5. Bar and keyboard

The bar sits above the change tree, below the toolbar, with the same widgets as the Files bar
(label "Filter", hint "part of a path, or * ? [a-z]", "N shown", clear button). Shared code: the
Files bar's body moves to a `kit` helper used by both. Typing a printable character while the tree
(not the commit message) has focus opens the bar with that character; a leading space does not.
Esc in the bar clears and returns focus to the tree; Enter or Down returns to the tree keeping the
filter.

### D6. Accessibility

The field is labelled "Filter" with the hint as description; the "N shown" count is a live label
so screen readers hear the result while typing. Group headers expose "matching of total" in their
names. The hidden-checked note is a status text after the commit button.

## Risks / Trade-offs

- [A hidden checked file gets committed unnoticed] → the persistent note in the commit area (D4).
- [Substring on paths matches more than expected (`ui` hits a `ui` folder)] → user-chosen; the
  count and the folder rows make it visible; wildcards give precision.
- [Two filters with one command id] → the command acts on the focused pane's kind only; fuzz tests
  for both kinds.
