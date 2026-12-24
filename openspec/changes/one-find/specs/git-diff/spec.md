## ADDED Requirements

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

## MODIFIED Requirements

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
