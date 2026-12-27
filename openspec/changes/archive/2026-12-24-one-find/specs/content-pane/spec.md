## MODIFIED Requirements

### Requirement: Preview has pane-local Find
`Ctrl+F`, the Content menu and the toolbar Find button SHALL open/focus Find in the
focused Content pane, without opening the Files-pane filter. Text, structured text
(including raw/pretty mode) and rendered Markdown SHALL offer a query field,
case-sensitive, whole-word and regular-expression options, a current/total match
counter, Previous/Next buttons, and distinct current/other match highlighting in
both themes. The Find bar SHALL look and work the same in the preview, the Diff view
and Edit mode: query field, `Aa` / `W` / `.*` toggle buttons (named Match case, Whole
words, Regular expression for screen readers),
the count ("2 of 6"), up/down arrows, and a close button at the right. Whole words SHALL count only letters and digits as word characters: `_` and punctuation separate words, so `OPTS` is found in `JAVA_OPTS` and `$OPTS` but not in `OPTSX`. Searches SHALL use already-loaded content only, not read files or
search hidden Markdown syntax. Text is searched per source line; Markdown is
searched per rendered paragraph/heading, code block or table cell; a Mermaid
code block drawn as a diagram is not searched (it has no text to highlight) and
is searched as code whenever it is shown as code.

#### Scenario: Navigate matches without leaving Find
- **WHEN** a query has matches and the user presses Enter/F3 or Shift+Enter/Shift+F3
- **THEN** the next/previous match is revealed vertically and horizontally, wrapping at either end
- **AND** Enter/Shift+Enter work while the query retains keyboard focus
- **AND** Escape/Close hides Find and its highlights without changing the document or its copyable text
- **AND** line-number gutters, code-language labels, copy buttons and other UI chrome are not searched

#### Scenario: Bounded asynchronous matching and content changes
- **WHEN** a query, option, loaded document or raw/pretty mode changes
- **THEN** matching runs off the UI thread, at most one worker per pane; a search for obsolete inputs is stopped and its results are discarded
- **AND** the current match resets and match locations are recomputed for the new displayed content
- **AND** text rendering remains virtualized when wrapping is off
- **AND** queries are limited to 1024 Unicode characters, regex compilation is bounded, and at most 10 000 matches are retained with a visible `+` when more exist
- **AND** invalid patterns and worker failures are shown inline; empty/no-match queries disable navigation

#### Scenario: Content-specific search and keyboard ownership
- **WHEN** Ctrl+F or the toolbar Find button is used in a log preview
- **THEN** the existing record-filter panel opens (the button toggles it and shows it as active) and its search field gains focus, retaining severity/time/regex controls and applied filters
- **AND** logs have no separate Filter button
- **AND** Escape hides that panel without clearing its filters
- **WHEN** Find is used in a table preview
- **THEN** the table's quick filter gains focus
- **WHEN** the Content pane is an image, video, folder, binary, error or multi-file card grid
- **THEN** Find is disabled with an explanation rather than implying unavailable text/OCR/byte search
- **AND** Files Ctrl+F, terminal input, dialogs and query-field Ctrl+A/Ctrl+C retain their existing behavior

The `content.find.{open,close,set,next,previous}` commands SHALL validate their
parameters and remain pane-local; `set` accepts query/case/word/regex options and
the other commands accept only an optional pane.

The Find control SHALL share the main source/title toolbar row (preview zoom is in the pane header, see `panes` "Pane zoom"),
not consume a separate row. At narrow widths view controls SHALL move into the
existing View options overflow menu; the source picker SHALL be clipped to keep that
menu and Wrap, Find and the Edit/Preview switch visible. An open search/filter panel MAY appear
below the toolbar.
