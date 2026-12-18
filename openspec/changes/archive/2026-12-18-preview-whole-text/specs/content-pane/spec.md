## ADDED Requirements

### Requirement: Text previews show the whole file
Text, source and structured (JSON, YAML, TOML, XML) previews SHALL hold the file as raw text
in a read-only buffer, up to 1 GiB, and SHALL do work only for what is in view: only visible
rows are laid out and coloured, and Find searches the buffer in the background. No line SHALL
be cut: with Wrap on, lines break by character count at the pane's width; with Wrap off, long
lines scroll sideways. A file with a line longer than 4 000 characters SHALL open with Wrap
on; turning Wrap off SHALL keep it off for that file. While Pretty is shown, the re-indented
lines decide instead: Pretty of a one-line file SHALL follow the Wrap preference unless a
re-indented line is itself longer than 4 000 characters. Loading SHALL happen off the UI thread
and show the first screen before the rest is read. A file over 1 GiB SHALL show its first
1 GiB with a notice naming the shown and total size. Pretty SHALL be available up to 16 MiB.
Syntax colour MAY be limited by the editor's syntax-size preference, past which text is plain.
Find SHALL always cover the whole file: Next and Previous search onward from the current match,
so every match is reachable however many there are (the count may read "1 000 000+"); in a
file larger than what the preview holds, Find SHALL go on scanning the rest of the file on disk
in the background, and going to a match there SHALL move the shown part of the file to it.

The Find overview strip beside the scroll bar SHALL stand for the whole file and show every
match, including matches past the listed 1 000 000 and outside the part the preview holds. A
match SHALL sit at the height the scroll bar gives its position (by wrapped row when Wrap is
on, so the matches of a one-line file spread over its length; by position in the file for the
part not held). Clicking a spot outside the held part SHALL move the shown part there.

#### Scenario: Ticks in a one-line file
- **WHEN** Find matches near the start, middle and end of a 12 MiB one-line JSON shown wrapped
- **THEN** the strip shows ticks near its top, middle and bottom, not all at the top

#### Scenario: Ticks past the shown part
- **WHEN** a 3 GiB log is previewed and Find matches only in its last gigabyte
- **THEN** the strip shows ticks near its bottom, and clicking one shows that part of the file

#### Scenario: One very long line
- **WHEN** a 12 MiB JSON file that is a single line is previewed
- **THEN** all of it is shown, wrapped to the pane, and no "…" cuts it

#### Scenario: Pretty of a one-line file does not wrap by itself
- **WHEN** that one-line JSON is wrapped by itself and the user turns on Pretty
- **THEN** the re-indented text is shown unwrapped (with Wrap off in Preferences), and the Wrap
  button shows off

#### Scenario: Find in a long line
- **WHEN** the user searches for text near the end of that line
- **THEN** Find finds it and scrolls the view to it

#### Scenario: Find past the shown part
- **WHEN** a 3 GiB log is previewed and the user searches for a word that only occurs near its end
- **THEN** Find reports the match, and going to it shows that part of the file with the match highlighted

#### Scenario: More matches than are listed
- **WHEN** a search matches more than 1 000 000 times and the user keeps pressing Next
- **THEN** every match is reached in order, up to the end of the file

#### Scenario: A large log file
- **WHEN** a 500 MB text file is previewed
- **THEN** its first screen shows promptly, it scrolls smoothly to the end, and the UI never blocks while it loads

#### Scenario: Larger than the preview holds
- **WHEN** a 3 GiB text file is previewed
- **THEN** its first 1 GiB is shown with a notice saying so

### Requirement: The Find button closes Find
The Content pane's Find button SHALL show whether Find is open. Clicking it while Find is open
SHALL close Find, as Esc does, in the preview and in Edit mode alike; its tooltip SHALL say so.
In tables and logs the button keeps its own behaviour (row filter, log search and filters).

#### Scenario: Second click closes
- **WHEN** Find is open in a text preview or in Edit mode and the user clicks the Find button
- **THEN** Find closes and the button is no longer shown as active

## MODIFIED Requirements

### Requirement: Select and copy loaded preview text
A focused single text, source, structured-text or Markdown preview SHALL support
`Ctrl+A` (`Cmd+A` on macOS) followed by `Ctrl+C` (`Cmd+C`) to copy all document text,
including rows outside the viewport. The commands
`content.text.select_all` and `content.text.copy` SHALL also be available in the
Content menu, reject non-null parameters and report unsupported or missing selections.
Selection SHALL be highlighted in both themes. Clicking document content or Escape
SHALL restore ordinary selection; dialogs, popups and focused text fields retain
their own shortcuts.

Copy SHALL omit line-number gutters and follow the current raw/pretty view.
Markdown SHALL copy rendered text, code and list markers rather than Markdown source
formatting. When the preview shows a file's text (text, source, structured, Markdown source),
copying all SHALL copy the file itself, never only what the preview holds: it is read again
off the UI thread on the file's backend lane (re-indented when Pretty is shown), up to 64 MiB;
a larger file SHALL be refused with a message saying so, never copied in part. Changing
document identity or raw/pretty mode SHALL invalidate a previous whole-document selection.

#### Scenario: Copy offscreen text
- **WHEN** a text preview has more loaded rows than fit in the viewport and the user presses Ctrl+A then Ctrl+C
- **THEN** the clipboard includes every row, not just visible labels
- **AND** selecting another file prevents copying the old document selection

#### Scenario: Copy a file larger than the preview holds
- **WHEN** a JSON file that is one 6 MB line is previewed and the user presses Ctrl+A then Ctrl+C
- **THEN** the clipboard holds the whole file, not a line cut at 4 000 characters

#### Scenario: Too large to copy as text
- **WHEN** the previewed file is larger than 64 MiB
- **THEN** copying reports that it is too large to copy as text and the clipboard is unchanged

#### Scenario: Copy rendered Markdown
- **WHEN** a Markdown preview containing a heading, formatted paragraph and code block is selected and copied
- **THEN** their rendered text is copied in document order without heading or emphasis syntax
