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
Places, Bookmarks and Devices headings SHALL retain the user's unmodified accent
colour and use visibly heavier lettering for small-size readability in both themes,
rather than darkening the accent toward black.
Other accent-coloured text SHALL have
at least 4.5:1 contrast against normal, panel and hover surfaces in both themes.
Custom accent preferences SHALL retain their original colour for decoration;
a separate semantic text colour SHALL be adjusted toward the theme's foreground
only when necessary for readability.

#### Scenario: Pale custom accent in the light theme
- **WHEN** the user chooses a pale accent and uses the light theme
- **THEN** sidebar headings retain the accent with heavier lettering, while accent links use a darker readable variant
- **AND** focus borders and selection tints retain the chosen accent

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

