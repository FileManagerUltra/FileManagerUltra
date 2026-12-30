# Number of matches and a preview in Find Files

## Goals / Non-Goals

See where the text is without opening files. Not in this change: replacing text, regular expressions, whole words, match case, editing in the preview, and text inside PDF or Office files.

## Decisions

### 1. One row per file (user decision, 2026-12-30)

The list stays as it is: Name, Folder, Size, Modified. In a text search a Matches column is added, right-aligned, and it can be sorted. It is not there in a name search, so names keep the room.

Alternative: one row per matching line, as PhpStorm has. It shows the text at once, but changes what sorting, filtering and the buttons act on, and the search has to keep all those lines.

### 2. The walk counts

`Needle::in_reader` stops at the first match today. It goes on and counts matches that do not overlap, up to 1000 in a file, then stops reading and shows "1000+". Also shown with a "+" when the 64 MiB limit was reached. Binary files are skipped as now.

Reading a matching file to its end is slower than stopping at the first match. Measure on a large source tree before and after (task 1.3). If searches become clearly slower, list the file at its first match and fill in the number later.

### 3. The preview

Load it with `fm_content` text rendering off the UI thread, on one worker of its own (never a job lane), so a slow server delays only the preview. Only the latest selection counts: an older load is cancelled. Selecting waits 80 ms before loading, so holding Down does not read every file.

Show line numbers, code colours, the current match apart from the others, and the line it is on. Reuse the drawing of the Content pane's text preview and its Find; matches follow the search's rule (ASCII case-insensitive), so preview and column agree. The heading has the file name, its folder, "2 of 14" and Previous and Next. Next after the last match goes to the first match of the same file.

The preview reads as far as the search does (64 MiB), so it holds every match that was counted. Of a larger file it says that only the first part is shown. A file that is gone or cannot be read shows the reason there. File text is untrusted: shown as plain text only and never logged.

The preview is not a pane: it has no pin, zoom or history, and does not change the Content pane.

### 4. Room

The preview takes the lower half of the area between form and buttons; the border can be dragged and the height is remembered. Hide preview gives the list all the room and is remembered too. On a screen too low for both, the preview is left out before the list or the buttons. With nothing selected it says "Select a file to see its matches".

### 5. Keyboard and screen readers

Up, Down, Page Up, Page Down, Home and End move the selection in the list; Enter opens the file. F3 and Shift+F3 are Next and Previous, as in the other Find bars; check the existing chords first, since a chord means the same everywhere. A row's description includes the number of matches. The preview is a labelled read-only text ("Preview of grumphp.yml, match 2 of 14, line 11"). Stepping announces the match and its line, not the file.

## Risks / Trade-offs

- Text searches read more of each matching file: capped above and measured.
- A file changed since the search can have another number of matches: the preview shows what it finds now.
