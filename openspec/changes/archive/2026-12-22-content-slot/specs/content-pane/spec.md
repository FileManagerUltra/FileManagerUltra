## ADDED Requirements

### Requirement: A preview reads from what it shows
Everything a Content pane reads for the item it shows (rendering, copying, reading a table again with another delimiter or header, a table's rows, a sharper picture, another part of a large file) SHALL come from the same source: the file on disk, or, in a live preview, the editor's text including unsaved changes. A result for a source the pane has moved on from SHALL be dropped.

#### Scenario: Delimiter of a live CSV preview
- **WHEN** a live preview shows a CSV file with an unsaved extra row and the user picks another delimiter
- **THEN** the table is split again from the unsaved text and still contains the extra row

#### Scenario: Late result
- **WHEN** the pane moves from a file to a live preview while the file is still being read
- **THEN** the late result of the file does not replace the live preview

### Requirement: View settings belong to the pane or to the file
A Content pane SHALL keep its zoom mode, magnification and thumbnail settings (pane settings) when it shows another file. Pretty, the Markdown source view and Wrap set by hand (file settings) SHALL hold for the shown file only: on another file Pretty and the source view SHALL be off and Wrap SHALL follow the Wrap preference. This SHALL be the same for live previews, and a file and an editor's unsaved text of it SHALL count as the same file.

A workspace SHALL restore the zoom mode and thumbnail settings as they were; it SHALL NOT store magnification, so a restored pane starts at 100%. It SHALL restore file settings, including Wrap turned off, only when the first file the pane shows is the file they were for. Settings from older workspace files SHALL load without an error.

#### Scenario: Another file
- **WHEN** the user turns on Pretty and Wrap for `a.json`, magnifies it to 140% and selects `b.json`
- **THEN** `b.json` is shown as stored, wrapped only if the Wrap preference or its long lines say so, at 140%

#### Scenario: Starting a live preview keeps the view
- **WHEN** Wrap is turned on for `a.txt` in a pane that then shows `a.txt` live from its editor
- **THEN** the live preview is still wrapped

#### Scenario: Restore on the same file
- **WHEN** a workspace is saved with `a.json` shown Pretty and Wrap turned off while the preference is on, and is opened again on `a.json`
- **THEN** `a.json` is shown Pretty and not wrapped

#### Scenario: Restore on another file
- **WHEN** that workspace opens and the pane first shows `b.json`
- **THEN** `b.json` is shown as stored and follows the Wrap preference

#### Scenario: Magnification is not stored
- **WHEN** a workspace is saved with a Content pane magnified to 140% and is opened again
- **THEN** that pane is at 100%

#### Scenario: Older workspace file
- **WHEN** a workspace saved by an earlier version, with Pretty but no file, is opened
- **THEN** it opens without an error, with its zoom mode and thumbnails, and Pretty is off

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
copying all SHALL copy the whole text the preview stands for, never only what it holds: a file
is read again off the UI thread on its backend lane, a live preview copies the editor's text it
shows, unsaved changes included (both re-indented when Pretty is shown), up to 64 MiB;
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

#### Scenario: Copy from a live preview
- **WHEN** a live preview shows a text file with unsaved changes and the user presses Ctrl+A then Ctrl+C in it
- **THEN** the clipboard holds the text with the unsaved changes, not the saved file

### Requirement: Markdown links are clickable and Markdown has a source view
Clicking a link in a rendered Markdown preview (paragraphs, headings, list items and table cells) SHALL follow it with `content.open_link {url, pane?}`. `http`, `https` and `mailto` URLs of at most 2048 characters without whitespace or control characters SHALL open in the default browser or mail client. A path relative to the previewed file (percent-decoded, `?query` and `#fragment` ignored, `.` and `..` resolved) SHALL be shown in a Files pane like `file.reveal`: its folder opens and the item is selected. Any other link (`file:`, `javascript:`, absolute or `//` paths, in-page `#anchors`, paths that climb above the root) SHALL NOT be launched and SHALL report an error. Link text SHALL show a pointing-hand cursor and its URL on hover, and selecting text by dragging SHALL NOT open a link.

A Markdown preview SHALL offer a toggleable Content toolbar button (`content.toggle_source`, View menu) that shows the highlighted Markdown text instead of the rendered document. Find and Copy SHALL operate on whichever view is shown, and the view SHALL reset to rendered when another file is previewed (a file setting, see "View settings belong to the pane or to the file"). JSON, YAML, TOML and XML keep their existing Pretty toggle, whose off state is the raw source.

#### Scenario: Open a web link
- **WHEN** the user clicks the text of `[docs](https://example.org)` in a rendered document
- **THEN** `https://example.org` opens in the default browser

#### Scenario: Jump to a linked file
- **WHEN** the user clicks `[install](docs/install.md)` in `/home/a/README.md`
- **THEN** a Files pane shows `/home/a/docs` with `install.md` selected

#### Scenario: Refuse an unsafe link
- **WHEN** a document links to `file:///etc/passwd` or `javascript:alert(1)` and the user clicks it
- **THEN** nothing is launched and `content.open_link` returns an error

#### Scenario: Toggle the source
- **WHEN** the user clicks the active Preview button on a Markdown preview and clicks it again
- **THEN** the Markdown text is shown, then the rendered document, with Find matching the visible view

### Requirement: Text previews show the whole file
Text, source and structured (JSON, YAML, TOML, XML) previews SHALL hold the file as raw text
in a read-only buffer, up to 1 GiB, and SHALL do work only for what is in view: only visible
rows are laid out and coloured, and Find searches the buffer in the background. No line SHALL
be cut: with Wrap on, lines break by character count at the pane's width; with Wrap off, long
lines scroll sideways. A file with a line longer than 4 000 characters SHALL open with Wrap
on; turning Wrap on or off SHALL hold for that file, and another file SHALL follow the Wrap
preference again. While Pretty is shown, the re-indented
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

### Requirement: Preview can follow an editor
A Content pane's source MAY be a Content pane in Edit mode in addition to a Files or Git pane; such a follower is started by `editor.open_live_preview` (see `text-editor`) or by `pane.content.source`. A Content pane following focus SHALL also show an editor live while that editor is the most recently focused source (see "Preview follows a source Files pane"); clicking its pin then pins it to the editor. A follower SHALL show the editor's current buffer as specified in `text-editor`, its pin SHALL read as pinned to that editor ("Live preview of <name>"), and it SHALL stay on that source until the user unpins it (it then follows focus), the editor pane closes (it then follows focus), or it is set to another source. A Content pane SHALL NOT be its own source, and a follower SHALL NOT itself be used as the source of another pane. `pane.content.source` SHALL accept an Edit-mode Content pane id; it SHALL refuse ids that name the pane itself or a follower.

#### Scenario: Live preview shows as pinned
- **WHEN** the user opens a live preview of `README.md` from its editor
- **THEN** the follower renders the buffer, updates as the text changes, and its pin reads "Live preview of README.md", pressed

#### Scenario: Unpin a live preview
- **WHEN** the user clicks the pin of a live-preview follower while the editor was the last source focused
- **THEN** it follows focus and still shows the editor live, and a second click pins it to the editor again
- **AND** once the user focuses a Files or Git pane it shows that pane's selection

#### Scenario: Cycle refused
- **WHEN** `pane.content.source` is given the pane's own id, or the id of a pane that follows it
- **THEN** it returns an error and the source is unchanged

#### Scenario: Source stops being an editor
- **WHEN** the source pane leaves Edit mode
- **THEN** the follower keeps showing that pane's file as a normal preview of the same content

#### Scenario: Unsaved text is discarded
- **WHEN** a pinned live preview shows unsaved text and the editor leaves Edit mode without saving
- **THEN** the follower shows the file as it is on disk, also when it had shown that file before the live preview
