## MODIFIED Requirements

### Requirement: Code colour schemes and line spacing
Preferences › Editor SHALL offer code colour schemes (App colours, Warm, High contrast), each with a dark and a light version chosen by the app's theme, through `prefs.editor_scheme {scheme}`. The scheme SHALL colour code in the editor and in the Content pane alike. Every colour of a scheme SHALL keep at least 4.5:1 contrast on its background and on the caret line's band, and at least 7:1 in the High contrast scheme, including its rainbow bracket colours. The editor's line height SHALL follow the application's line spacing (capability `theming`) by default. A *Same as application* checkbox and an own slider SHALL set it apart, through `prefs.editor_line_spacing {percent?, same?}` (100–200, relative to the font's line height): giving a percentage switches following off, and switching following off restores the own value. The own value SHALL start at 145 %. An editor spacing the user changed before this setting existed SHALL be kept. While following, the slider SHALL be disabled and show the application's value. The caret stays as tall as the text. Comments SHALL be shown in italics. The editor's toolbar, find bar and go-to bar SHALL use painted icon buttons with tooltips and accessible names, growing with the pane's zoom.

#### Scenario: High contrast
- **WHEN** the user picks High contrast with the dark app theme
- **THEN** code is drawn on black with every colour at 7:1 or more, in the editor and in the Content pane

#### Scenario: Bad scheme
- **WHEN** `prefs.editor_scheme` receives an unknown name, or `prefs.editor_line_spacing` a value outside 100–200
- **THEN** it returns `Err(InvalidParams)` and the preference is unchanged

#### Scenario: The editor follows
- **WHEN** the editor's spacing was never changed and the user sets the application's to 170 %
- **THEN** the editor's lines are 170 % of the font's line height too

#### Scenario: An own choice is kept
- **WHEN** a user who had set the editor to 120 % updates
- **THEN** the editor stays at 120 % and Same as application is off
