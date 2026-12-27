## Why

How far lines of text are apart matters for reading, most of all with low vision. Only the
terminal and the editor let the user choose it. The preview, Markdown, diffs and the Console each
have a fixed spacing of their own, and all of them differ: at the default text size a line takes
112 % (diffs), 124 % (preview), 129-135 % (Markdown text), about 150 % (Markdown code blocks and
hex) or about 165 % (Console, counting the gap between its rows) of the font's line
height, next to 130 % in the terminal and 145 % in the editor.

## What Changes

- **Appearance gets Line spacing**: 100-200 % of the font's line height in 5 % steps, default
  **130 %** (the terminal's present default), with a few sample lines that follow the slider. It
  applies live to text previews (code, plain text, logs, hex), Markdown, diffs and the Console.
- **After the update** diffs get visibly roomier (112 % to 130 %, about 14 % fewer lines) and the
  preview a little; Markdown text hardly changes; the Console, hex and Markdown code blocks get
  tighter, and an editor whose spacing was never changed goes from 145 % to 130 %.
- **Terminal and editor can follow it.** Beside their own Line spacing slider comes a checkbox
  *Same as application*. While it is on, the slider is disabled and shows the application's
  value; switching it off brings back the own value.
  - The terminal starts with it off and keeps its present spacing (75-200 %).
  - The editor starts with it on, unless the user had changed its spacing; that value stays.
    Its own slider starts at 145 %, what it was.
- **Lists, trees and tables follow it too** (user decision after trying it, 2026-12-24): file
  lists, the folder tree, places, Git, search results, sync, trash, the media queue and tables.
  Density stays a choice of its own: it sets the row height at 130 %, and Line spacing makes the
  rows higher or lower from there. At 130 % they look as before.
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
