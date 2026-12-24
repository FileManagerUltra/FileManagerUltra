## 1. Settings

- [ ] 1.1 Archive `terminal-line-spacing` (only its archive step is open), so this change modifies the synced requirement
- [ ] 1.2 `line_spacing_pct` (100-200, step 5, default 145) and `terminal_line_spacing_same` (default off) in the preferences and `prefs.set`; hand-edited values bounded; bad-value tests
- [ ] 1.3 Editor: `prefs.editor_line_spacing {percent?, same?}`; older files follow unless 145 % was changed; tests with old files
- [ ] 1.4 Correct the "100 to 150" error and the `prefs.set` help text; a test that the help lists exactly the accepted keys

## 2. Views

- [ ] 2.1 One row-height function on `Tokens`, whole physical pixels; unit tests at 100/125/150 % display scaling
- [ ] 2.2 Text, code, log and hex previews, with line numbers, Find highlights, selection and strip
- [ ] 2.3 Markdown text, headings, lists, quotes, tables' cell text and code blocks
- [ ] 2.4 Diffs: side by side, unified, wrapped; change jumps, Find and strip
- [ ] 2.5 Console
- [ ] 2.6 Editor and terminal take the application's value while following; the shell is resized once per change
- [ ] 2.7 The line at the top of the view stays there when the spacing changes

## 3. Preferences

- [ ] 3.1 Appearance: labelled slider with percentage and sample lines; Density's hint says lists, trees and tables
- [ ] 3.2 Terminal and Editor: *Same as application* checkbox; slider disabled with the application's value while on
- [ ] 3.3 Kittest: found by name with value and state, changed by keyboard, disabled state exposed

## 4. Wrap-up

- [ ] 4.1 Look at every changed snapshot, dark and light; new ones for 100 % and 200 % (preview, Markdown, diff) and the three Preferences pages
- [ ] 4.2 `CHANGELOG.md`: the new setting, that text views are roomier and which value restores the old look
- [ ] 4.3 Tests, clippy, fmt, layers, brand-check; `docs/architecture.md`; `log/devlog.md`
- [ ] 4.4 Try by hand, with Orca: sliders and checkboxes read with name, value and state
