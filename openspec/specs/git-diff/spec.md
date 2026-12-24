# git-diff Specification

## Purpose
TBD - created by archiving change git-status-and-diff. Update Purpose after archive.
## Requirements
### Requirement: Content pane shows a diff against a revision
A Content pane showing a single local file inside a git repository SHALL offer a **Diff** view
next to the normal preview. The diff compares the working copy (right) with the file at a
revision (left, default `HEAD`) in aligned columns. Added, removed and changed lines are
highlighted, and changed line pairs highlight the differing words. Folders, larger multi-selections,
and files outside a repository have no revision Diff view. A file selected in a Files pane or
opened with Preview SHALL open in the normal preview, also when it is modified; only a row
selected in the Git pane opens as a diff by default (see `git-commit`).

#### Requirement note: file-vs-file comparison
When exactly two files are selected, the pane offers a **Diff** toggle that compares them directly
(no git needed, never auto-shown, no revision picker). **File > Compare With…** and the context menu
open an in-app file picker; the chosen pair stays pinned until the selection moves. Files may be
local or on SFTP/SMB; each side is size-capped and loaded on its backend's job lane.

Each column has a header exactly as wide as the column below it, naming its side (the file name,
or `file @ revision` and "Working copy"): red over the old left side, green over the new right
side. A two-file comparison offers **Swap** (`content.diff.swap`) to exchange the sides, so the
newer file can sit on the right where additions are green; it is an error for a revision diff.
Padding where the other side has no line is neutral, not red.

#### Scenario: Modified file opens in Preview
- **WHEN** a Modified, Added, Renamed or Conflicted file is selected in a Files pane
- **THEN** the Content pane shows the normal preview, and `content.diff.toggle {show:true}` switches to Diff with changed lines highlighted

#### Scenario: Unmodified file opens in Preview
- **WHEN** the previewed file is clean
- **THEN** the pane shows the normal preview and `content.diff.toggle {show:true}` switches to Diff

#### Scenario: Identical inputs
- **WHEN** the working copy matches the revision
- **THEN** the view says there are no changes against that revision

### Requirement: The view choice and revision follow the pane
The pane SHALL carry over the user's Preview/Diff choice, the chosen revision (within the same
repository), the layout mode and the ignore-line-endings option when the pane moves to another file.
Only a choice the user made carries over: a diff shown because a Git pane row was selected
SHALL NOT make the next file from a Files pane open as a diff.

#### Scenario: Next file keeps Diff and the branch
- **WHEN** the pane shows the diff against branch `topic` and the selection moves to another file in the same repository
- **THEN** that file is also shown as a diff against `topic`, even if it is unmodified

#### Scenario: A Git pane diff does not stick
- **WHEN** the pane showed a Git pane row's diff without the user choosing Diff, and then shows a modified file selected in a Files pane
- **THEN** that file opens in the normal preview

### Requirement: Revision picker
`content.diff.picker` SHALL open a searchable, resizable list of HEAD, recent checkouts, local
branches, remote branches and tags (folders for `prefix/` names, current branch marked).
`content.diff.rev {rev}` sets the revision; empty, oversized, `-`-prefixed or NUL-containing
revisions are rejected, and an unknown revision shows an error in the view.

#### Scenario: Choose a branch
- **WHEN** the user picks a branch in the picker
- **THEN** the picker closes and the diff reloads against that branch

### Requirement: Diff navigation and modes
`content.diff.next` (F7) and `content.diff.prev` (Shift+F7) SHALL move to the next or previous
change and centre it in the view when the content allows it (a change taller than the view
starts three lines from the top; the view never scrolls past either end). The current change is
marked with an accent bar down its left edge and an outline around the block, and the bar shows
"Change N of M". Find in a diff SHALL centre the current match's line the same way and mark that
line with a solid accent outline and bar (only the side holding the match in split view), so
the search position stays easy to follow; the Find row's Previous/Next buttons are labelled in
words, like the Preview's Find bar. F7/Shift+F7 keep their file meanings when no diff is shown.
`content.diff.mode` switches side-by-side/unified (unified is the automatic fallback in narrow
panes), `content.diff.eol` toggles ignoring line endings and `content.diff.reload` reloads.
The options sit in the diff bar and fold into a menu when the pane is narrow. Bad parameters
return `Err` and change nothing.

#### Scenario: Next change
- **WHEN** `content.diff.next` runs, including when there is only one change
- **THEN** the view scrolls so the change sits in the middle of the view and the change is marked

#### Scenario: Find in a diff
- **WHEN** Find has matches in a diff and the user moves to the next match
- **THEN** the match's line is centred and outlined, and the match itself keeps its current-match highlight

#### Scenario: Line endings
- **WHEN** the platform is Windows
- **THEN** line endings are ignored by default, since a CRLF checkout would otherwise differ on every line

#### Scenario: Linked horizontal scrolling
- **WHEN** long lines extend beyond either side of a split diff
- **THEN** one shared horizontal scrollbar and horizontal wheel/trackpad gestures over either side move both text columns by the same pixel offset
- **AND** line-number gutters, the split divider, row backgrounds and change markers remain fixed
- **AND** each side clips text to its own content area so it cannot cover its gutter or the other side
- **AND** resizing keeps the columns within the new pane width without feeding scrollable text width into the pane layout
- **AND** rows remain virtualized, unified mode can scroll long lines horizontally, and change navigation retains its vertical behavior

### Requirement: Diff inputs are bounded
Each side SHALL be capped at 32 MiB of text and 1 000 000 lines; larger inputs show a notice instead of a diff.
Binary inputs show "binary files differ". Loading runs on the lane of the files' location, and so
does diffing small files; large ones are compared one at a time beside the lanes, so folders
keep loading meanwhile, and a comparison no pane waits for any more is skipped. The UI
thread never diffs, and results are dropped when the pane goes away or the file changes.

#### Scenario: Binary file
- **WHEN** a side is binary and not a picture
- **THEN** no text diff is attempted and the view reports binary files differ

#### Scenario: Large text files
- **WHEN** two text files of 30 MiB with 450 000 lines each are compared
- **THEN** the pane says it is loading, folders can be opened meanwhile, and the diff appears when it is ready

#### Scenario: Over the limit
- **WHEN** a side holds more than 32 MiB of text or more than 1 000 000 lines
- **THEN** the pane says which limit was passed and no diff is attempted

### Requirement: Pictures are compared visually
The diff view SHALL show a picture comparison instead of "binary files differ" when both sides
are pictures in a format the preview decodes (or one side is missing), or are SVG documents.
Decoding and the pixel difference run on the load worker; sides above 12 megapixels fall back to
the binary notice. Three modes are offered through `content.diff.image`: side by side, a swipe
divider revealing old or new, and a difference map with changed pixels highlighted (small
channel noise is ignored). Differently sized pictures share one scale. SVGs are rendered, and
`content.diff.source` switches to the text diff of their source.

#### Scenario: Changed PNG
- **WHEN** a committed PNG differs from its working copy
- **THEN** the pane offers Side by side, Swipe and Difference, and reports how many pixels differ

#### Scenario: Added or deleted picture
- **WHEN** a picture exists on one side only
- **THEN** the other side is shown as none and the whole picture counts as changed

#### Scenario: SVG
- **WHEN** both sides are SVG files
- **THEN** the rendered pictures are compared, and a "Show source" button switches to the text diff

#### Scenario: Missing path at the revision
- **WHEN** the file does not exist at the chosen revision
- **THEN** that side is shown empty, not as an error

### Requirement: Compare state follows the pane and can be exported
The compare toggle and its sides SHALL persist while the pane's workspace is not showing. A text diff
SHALL be exportable as a unified `.patch` file (`content.diff.save_patch`), written through the file's
filesystem on a job lane; an existing file is only replaced when asked.

#### Scenario: Workspace round trip
- **WHEN** the user switches to another workspace and back
- **THEN** the compare view is still on

#### Scenario: Save as patch
- **WHEN** the user chooses Save as patch in the compare bar and confirms a name
- **THEN** a unified diff (3 lines of context) is written next to the compared file and a confirmation shows
- **AND** binary or identical comparisons and existing files are refused with a message

### Requirement: Find in a diff works like Find in the preview
Find in a diff SHALL offer Match case, Whole words and Regular expression with the meaning and limits they have in the preview, and SHALL search in the background, never while a frame is drawn. A row that is the same on both sides SHALL count once. All matches SHALL be counted and reachable with Next and Previous, also past 10 000. When the query, an option or the compared content changes, the earlier matches SHALL disappear at once and matches of the earlier content SHALL never be shown on the new one. An invalid or too large pattern SHALL be reported in the Find bar. Find in a diff SHALL be remembered while its workspace is in the background and forgotten when the pane closes.

#### Scenario: Typing in a large diff
- **WHEN** a diff of 100 000 lines a side is shown and the user types a query
- **THEN** typing and scrolling stay responsive while the search runs, and the count appears when it is done without further input

#### Scenario: Regular expression
- **WHEN** Regular expression is on and the query is `fn \w+_cmds`
- **THEN** matches on both sides are highlighted and counted

#### Scenario: Whole words
- **WHEN** Whole words is on and the query is `OPTS`
- **THEN** `JAVA_OPTS` matches and `OPTSX` does not

#### Scenario: Invalid pattern
- **WHEN** Regular expression is on and the query is `(`
- **THEN** the Find bar shows the error, nothing is highlighted and Next and Previous are disabled

#### Scenario: Many matches
- **WHEN** a query has 25 000 matches and the user presses Previous on the first
- **THEN** the last match is shown and the bar reads "25000 of 25000"

#### Scenario: The diff reloads during a search
- **WHEN** the compared files change or the sides are swapped while a search runs
- **THEN** that search's result is discarded and the new content is searched

