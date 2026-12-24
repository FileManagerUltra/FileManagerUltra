## Why

How far lines of text are apart matters for reading, most of all with low vision. Only the
terminal and the editor let the user choose it. The preview, Markdown, diffs and the Console each
have a fixed spacing of their own, and all of them differ: at the default text size a line takes
112 % (diffs), 124 % (preview), 126 % (Console) or 129-135 % (Markdown) of the font's line
height, next to 130 % in the terminal and 145 % in the editor.

## What Changes

- **Appearance gets Line spacing**: 100-200 % of the font's line height in 5 % steps, default
  **145 %** (the editor's present default), with a few sample lines that follow the slider. It
  applies live to text previews (code, plain text, logs, hex), Markdown, diffs and the Console.
- **These views get roomier after the update.** About 16 % fewer lines fit in a text preview
  and about 23 % fewer in a diff. 125 % brings the preview back to about what it was.
- **Terminal and editor can follow it.** Beside their own Line spacing slider comes a checkbox
  *Same as application*. While it is on, the slider is disabled and shows the application's
  value; switching it off brings back the own value.
  - The terminal starts with it off and keeps its present spacing (75-200 %).
  - The editor starts with it on, unless the user had changed its spacing; that value stays.
- **Density stays what it is**: the row height of file lists, trees and tables. Its hint says so,
  and points to Line spacing for text.
- Fixed along the way: the terminal's spacing error says "100 to 150" while 75 to 200 is
  accepted, and the help text of `prefs.set` lists three settings it refuses and leaves out four
  that work.

Not included: letter and paragraph spacing, dialogs and menus, PDF pages, and subtitles (they
have their own setting).

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `theming`: the application's line spacing, what it applies to and how it is measured.
- `terminal-pane`: the terminal's spacing can follow the application's.
- `text-editor`: the editor's spacing follows the application's unless set apart.
- `app-shell`: Preferences › Appearance offers Line spacing.

## Impact

- `crates/engine`: `prefs.rs`, `display_prefs_cmds.rs` (new `prefs.set` keys), `editor_prefs.rs`.
- `crates/ui`: `theme.rs` (one line-height function), `content.rs`, `content_markdown.rs`,
  `diff.rs`, `console.rs`, `editor.rs`, `preferences.rs`.
- Many preview, Markdown, diff, Console and Preferences snapshots change; each is looked at.
- No new dependencies. Goes after `terminal-line-spacing` is archived: it changes that requirement.
