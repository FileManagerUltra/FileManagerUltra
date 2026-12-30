# theming

## Purpose

Dark/light/system theming from semantic tokens, switched at runtime through commands and persisted in prefs.
## Requirements
### Requirement: Theme follows the system by default
On first run the application SHALL render in the theme the operating system reports (dark or light), with no user action required.

#### Scenario: System reports dark
- **WHEN** the OS theme preference is dark and no user preference has been saved
- **THEN** the window renders with dark visuals (light text on dark surfaces)

#### Scenario: System reports light
- **WHEN** the OS theme preference is light and no user preference has been saved
- **THEN** the window renders with light visuals

### Requirement: The theme is switchable at runtime
The user SHALL be able to switch between dark, light and follow-the-system themes while the application is running, through commands available in the View menu.

#### Scenario: Toggle with the keyboard
- **WHEN** the user presses the theme toggle shortcut (`Ctrl+Shift+T`)
- **THEN** the theme switches between dark and light immediately, without restarting
- **AND** the window re-renders in the new theme on the next frame

#### Scenario: Choose follow-the-system
- **WHEN** the user picks View ▸ Theme ▸ System
- **THEN** the rendered theme matches the OS preference again, including when the OS theme changes later

### Requirement: The theme choice persists across restarts
A theme chosen by the user SHALL be written to `prefs.toml` in the platform config directory and restored on the next launch.

#### Scenario: Persist and restore
- **WHEN** the user switches to dark mode and quits
- **THEN** `prefs.toml` records the dark preference
- **AND** the next launch renders dark even if the OS reports light

#### Scenario: Corrupt or missing prefs file
- **WHEN** `prefs.toml` is missing, unreadable or contains invalid data
- **THEN** the application starts with the system default theme and reports no error to the user (the bad file is ignored, never a panic)

### Requirement: Colours come only from semantic tokens
Every widget SHALL derive its colours from the `fm-ui` theme token set; colour literals SHALL appear only in the theme module, and dark and light token sets SHALL stay in lockstep.

#### Scenario: Token coverage
- **WHEN** a new token field is added to `Tokens`
- **THEN** both `Tokens::dark()` and `Tokens::light()` must define it or the code fails to compile (exhaustive destructuring)

#### Scenario: No stray colour literals
- **WHEN** the brand-check-style source scan runs over `crates/ui` and `apps/fm-app`
- **THEN** a `Color32::` literal outside the theme module fails the check

#### Scenario: Both themes are verified
- **WHEN** UI snapshot tests run
- **THEN** each captured state exists in both dark and light variants

### Requirement: Readable accent text
Custom accent preferences SHALL be saved unchanged. On screen, accent-coloured text and icons SHALL have at least 4.5:1 contrast against normal, panel and hover surfaces in both themes, and focus borders, control boundaries, underlines and stripes at least 3:1; a colour that falls short SHALL be adjusted toward the theme's foreground only as far as needed. Places, Bookmarks and Devices headings SHALL use the normal text colour with visibly heavier or spaced lettering for small-size readability.

#### Scenario: Pale custom accent in the light theme
- **WHEN** the user chooses a pale accent and uses the light theme
- **THEN** accent links and focus borders use a darker readable variant of it
- **AND** the saved accent stays as chosen and is used unadjusted where it is readable, such as in the dark theme

### Requirement: Interface zoom
The View menu SHALL offer Zoom In, Zoom Out and Reset Zoom (`view.zoom.in|out|reset`, Ctrl+Shift +/-/0). The factor SHALL stay within 0.5-3.0 and be stored in preferences and restored at start-up.

#### Scenario: Zoom persists
- **WHEN** the user zooms in and restarts the app
- **THEN** the interface opens at the same zoom

### Requirement: System fallback fonts
At startup the app SHALL read, off the UI thread, at most one installed font per group (broad coverage, CJK, symbols) from well-known locations of the operating system (at most 64 MiB each, TrueType/OpenType/collection files only) and add them after every font family's own faces, so text in those scripts renders instead of boxes. No font SHALL be bundled for this; colour-only emoji fonts SHALL be skipped; a machine without such fonts SHALL keep working with boxes for missing glyphs. UI tests SHALL NOT load system fonts.

#### Scenario: A CJK title
- **WHEN** Noto Sans CJK is installed and a PDF titled `日本語` is listed with the Title column
- **THEN** the title renders in CJK glyphs

#### Scenario: No fallback fonts installed
- **WHEN** none of the candidate files exist
- **THEN** the app starts normally and missing glyphs show as boxes

### Requirement: Application line spacing
Preferences › Appearance SHALL offer Line spacing (`prefs.set` key `line_spacing_pct`), 100-200 % of the font's own line height in 5 % steps, default 130 %. It SHALL apply at once, without reopening anything, to text previews (code, plain text, logs, hex), Markdown, diffs and the Console, on top of a pane's own zoom, and to the terminal and the editor while these follow the application. The rows of file lists, the folder tree, places, the Git pane, search results, the sync table, the trash, the media queue and table previews SHALL follow it too: Density sets their height at 130 %, and another spacing makes them higher or lower in proportion, never lower than their text. Icons, indents and buttons in those rows SHALL NOT grow with the spacing. Dialog text and controls, menus, PDF pages and subtitles SHALL NOT change.

The same percentage SHALL give the same line height for the same font and size in every one of these views, in whole physical pixels. Text SHALL be centred in its line; selection, Find highlights and change backgrounds SHALL join without gaps between lines, and line numbers, pointer actions, Find, change navigation and the overview strip SHALL agree with the lines as drawn. When the spacing changes, the line or row at the top of a view that scrolls by rows SHALL stay there. `prefs.set` SHALL refuse values outside the range, not on a 5 % step, fractional or of the wrong type without changing preferences; hand-edited values SHALL be bounded to the range and step when read. The setting SHALL be a slider with a name and a percentage for assistive technologies, operable from the keyboard, with sample lines beside it that show the spacing.

#### Scenario: One setting for reading
- **WHEN** the user sets Line spacing to 170 % with a code preview, a Markdown file, a diff and the Console open
- **THEN** all four redraw with lines at 170 % of their font's line height, and the rows of file lists become higher in the same proportion

#### Scenario: Density and line spacing together
- **WHEN** the user changes Density from Normal to Compact at a line spacing of 170 %
- **THEN** the rows of lists, trees and tables get lower, and the line height of text does not change

#### Scenario: Place kept
- **WHEN** a long file is scrolled to line 5 000 and the spacing changes from 130 % to 200 %
- **THEN** line 5 000 is still at the top, and Find's highlights are on the matching text

#### Scenario: Bad values
- **WHEN** `prefs.set` is given `line_spacing_pct` 95, 205, 112, 1.5 or "wide"
- **THEN** it returns an error and the preference is unchanged

#### Scenario: Screen reader
- **WHEN** a screen reader user moves to the slider and presses an arrow key
- **THEN** its name and the new percentage are announced and the open views follow

### Requirement: Neutral surfaces and distinguishable state
The shell SHALL use neutral charcoal surfaces in dark mode and white listings with pale grey navigation in light mode. Theme tokens SHALL distinguish surfaces with subtle separators, not nested outlines. The user's accent SHALL drive the workspace underline, active pane stripe, focus, links, checked controls, progress and tinted selection. It SHALL NOT recolour file-type icons, syntax, warnings, errors or the dedicated editing indicator. A change of accent SHALL update open panes and dialogs without changing layout or resetting user settings.

#### Scenario: Compare focused and selected panes
- **WHEN** Files, Git and Media each have a selection and focus moves from Files to Git
- **THEN** only Git has the active header stripe, every selection remains identifiable, and the keyboard cursor has a separate focus outline

#### Scenario: Light accent
- **WHEN** a user chooses amber on a white background
- **THEN** foreground variants or contrasting backing surfaces preserve at least 4.5:1 text and icon contrast and 3:1 focus and control boundaries without changing the saved accent

### Requirement: Typography and interaction
The UI SHALL use proportional labels and filenames, tabular digits for aligned numeric columns, and monospace for code, terminals and permission strings. Primary controls SHALL have accessible names, focus indication, keyboard equivalents and explicit checked, selected or expanded state as applicable. A lower-priority icon revealed on hover SHALL also be reachable by keyboard without shifting existing targets. High contrast and larger text SHALL preserve action access.

#### Scenario: Keyboard-only navigation
- **WHEN** a user tabs through a narrow pane with enlarged text
- **THEN** controls do not overlap, focus is visible and no action depends on hover or colour alone

