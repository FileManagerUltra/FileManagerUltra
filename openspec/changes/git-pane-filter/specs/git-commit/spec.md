## ADDED Requirements

### Requirement: Filter the Git pane
The Git pane SHALL have a quick filter like the Files pane's: typing a printable character (not a
leading space) while its change tree has focus SHALL open a filter bar above the tree with that text
and the cursor in it; `view.filter {text?, focus?}` with a Git pane focused SHALL do the same, and
Esc in the bar, its clear button or `view.filter.clear` SHALL close it. The filter SHALL be per
pane and transient: not saved with the workspace, kept across status refreshes, cleared when the
pane moves to another repository.

The text SHALL match each row's whole repository-relative path (`/`-separated) and, for a moved
or renamed row, its old path too: plain text as a case-insensitive substring, text with wildcards
(`*` any run of characters including `/`, `?`, `[..]`, alternatives separated by `;`) as a
pattern for the whole path. Every group (Conflicts, Staged, Changes, Unversioned Files, Ignored)
SHALL show only its matching files, under the folders that contain them; a group without a match
SHALL be hidden, and a group's header SHALL show the matching count of its total while filtering.
Folding groups and folders SHALL keep working on the filtered rows. A filter that cannot be used
(too long) SHALL show no rows.

Filtering SHALL NOT change which files are checked for a commit. A group's or folder's checkbox
SHALL count and toggle only the rows it shows. While any checked file is hidden by the filter, the
commit area SHALL say how many ("2 checked files are hidden by the filter"), and Commit, Amend and
Commit and Push SHALL act on every checked file as without a filter.

The bar SHALL be accessible: the field labelled "Filter" with its hint as description, the number
of rows shown as text that screen readers announce while typing, the header counts in the group
names, the hidden-checked note readable as text, and Enter or Down in the field returning focus to
the tree with the filter kept.

#### Scenario: Type to filter
- **WHEN** the change tree has focus and the user types `lib`
- **THEN** the filter bar opens with `lib` and only files whose path contains `lib` are listed, under their folders

#### Scenario: A folder name matches its files
- **WHEN** the filter is `ui` and `crates/ui/src/kit.rs` and `README.md` are changed
- **THEN** `crates/ui/src/kit.rs` is listed and `README.md` is not

#### Scenario: Wildcards match the whole path
- **WHEN** the filter is `*.rs`
- **THEN** every changed Rust file in every folder is listed, and `docs/*` lists everything under `docs`

#### Scenario: Group checkbox acts on what is shown
- **WHEN** Changes holds `a.rs` and `b.md`, the filter is `*.rs` and the user checks the Changes header
- **THEN** only `a.rs` is checked

#### Scenario: Hidden checked files are announced and committed
- **WHEN** `b.md` is checked and the filter `*.rs` hides it
- **THEN** `b.md` stays checked, the commit area says "1 checked file is hidden by the filter", and Commit includes `b.md`

#### Scenario: Clearing
- **WHEN** the user presses Esc in the filter bar
- **THEN** the bar closes, every row is listed again, checks are unchanged and the tree has focus

#### Scenario: Other repository
- **WHEN** a filtered Git pane follows the Files pane into another repository
- **THEN** the filter is cleared
