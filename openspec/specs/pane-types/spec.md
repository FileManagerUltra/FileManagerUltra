# pane-types Specification

## Purpose
TBD - created by archiving change pane-types. Update Purpose after archive.
## Requirements
### Requirement: Pane kinds
Every pane SHALL have exactly one `PaneKind` from `Files`, `Terminal`, `Sftp`, `Network`, `Git`; new panes are `Files`. The kind is view state in `fm-layout` and changes only through the `pane.kind.set {kind}` command.

#### Scenario: Switch a pane to Git
- **WHEN** `pane.kind.set {"kind":"git"}` runs on the focused pane
- **THEN** that pane's kind is `Git` and other panes are unchanged

#### Scenario: Unknown kind
- **WHEN** `pane.kind.set` runs with an unknown kind, a missing or non-string `kind`, or non-object params
- **THEN** it returns an error and the pane is unchanged

### Requirement: Leaving a terminal ends it
Switching a pane away from `Terminal` SHALL terminate its shell and everything running in it. When a command other than the shell owns the terminal (where the platform can tell), `pane.kind.set` MUST NOT switch until the user confirms (`confirm: true`); the UI shows a confirmation and cancelling leaves the terminal untouched.

#### Scenario: Idle terminal
- **WHEN** a terminal with only its shell running switches to `Files`
- **THEN** the shell is terminated and the pane is `Files`, with no prompt

#### Scenario: Busy terminal
- **WHEN** a terminal running `sleep 30` switches to `Files` without `confirm`
- **THEN** the pane stays `Terminal`, a confirmation is pending, and nothing is killed
- **WHEN** the switch is repeated with `confirm: true`
- **THEN** the terminal and its processes are terminated and the pane is `Files`

### Requirement: Files state survives a kind switch
Switching a pane away from `Files` and back SHALL restore its location, history, selection, sort and tree state unchanged.

#### Scenario: Round trip
- **WHEN** a Files pane at `/a/b` with a selection switches to `Terminal` and back to `Files`
- **THEN** it shows `/a/b` with the same selection and history

### Requirement: Placeholder kinds
`Network` SHALL appear in the selector and command but be disabled until its backend lands; running the command for it returns an actionable error and never changes the pane. `Sftp` SHALL be a working kind: a pane of kind `Sftp` that has no server yet shows an inline connect form (profile picker, host, port, user, auth, start folder) instead of a listing, and once connected behaves as a Files pane on the server (tree, listing, history, file commands). `remote.connect.dialog` (File ▸ Connect to Server…) switches the focused pane to `Sftp`.

#### Scenario: Selecting Sftp
- **WHEN** `pane.kind.set {"kind":"sftp"}` runs
- **THEN** the pane's kind is `Sftp` and it shows the connect form until a connection is made

#### Scenario: Selecting Network
- **WHEN** `pane.kind.set {"kind":"network"}` runs
- **THEN** it returns an error naming the missing backend and the pane keeps its kind

### Requirement: Kind selector
Each pane header SHALL offer a kind selector (and View ▸ Pane Type menu) that dispatches `pane.kind.set`; the UI MUST NOT mutate the kind directly. Colours come from theme tokens and render in dark and light.

#### Scenario: Selector dispatches the command
- **WHEN** the user picks Terminal in the selector
- **THEN** `pane.kind.set` is dispatched for that pane

### Requirement: Kind-aware commands
File commands (`file.*`, `nav.*`, drag & drop) SHALL be disabled when the focused pane is not `Files`; a non-Files pane is never a drop target or an F5/F6 destination.

#### Scenario: Copy with a terminal focused
- **WHEN** a Terminal pane is focused and `file.copy` is queried
- **THEN** it is disabled (running it anyway is a no-op)

### Requirement: Content is a supported pane kind
`PaneKind::Content` SHALL appear in the type switcher and be accepted by `pane.kind.set`; switching to it SHALL not change any Files pane, and switching away SHALL stop any playback.

#### Scenario: Switch to Content
- **WHEN** `pane.kind.set {kind: "content"}` runs on a Files pane
- **THEN** the pane becomes a Content pane following the most recently focused other Files pane

### Requirement: Remote pane controls
A remote pane SHALL show a Disconnect button left of the pane-type dropdown, and its location label SHALL include the host. Delete on a remote pane SHALL be labelled "Delete Permanently".

#### Scenario: Disconnect
- **WHEN** the user presses Disconnect
- **THEN** the pane returns to the local home folder

### Requirement: SMB connects through the Network pane
There SHALL be no SMB pane type in the selector. SMB is connected from the Network pane: its header "Connect…" button and File ▸ Connect to SMB Server… (`network.connect.dialog`) open a popup asking for host, optional port, optional share, username, domain, password and "Require encryption". Once connected, the pane SHALL behave as a Files pane on the share with a Disconnect button and "Delete Permanently" instead of "Move to Trash". `PaneKind::Smb` SHALL remain deserialisable only so saved workspaces load; it SHALL restore as a Network pane.

#### Scenario: Connect to Server
- **WHEN** the user presses Connect… in a Network pane and submits a host, user and password
- **THEN** the pane lists the share (or the server's shares when none was given) and shows Disconnect

#### Scenario: Legacy workspace
- **WHEN** a saved workspace contains a pane of kind `Smb`
- **THEN** it restores as a Network pane

### Requirement: Saved servers in the SFTP pane
An SFTP pane without a connection SHALL show `servers:///`, named "Servers", as its tree root, listing the saved SFTP profiles as folders; it SHALL NOT show a full-page form. After the saved servers, sorted by name, it SHALL list the SFTP hosts found on the local network (mDNS `_sftp-ssh._tcp`) that no saved server already points at (same host name or address, same port), as `<host> (found on network)`. Showing the folder SHALL start discovery in the background, as the Network folder does; names from the network are sanitised and capped as there. Opening a saved server SHALL connect (silently with a remembered password, otherwise through the credentials popup); opening a found host SHALL ask for credentials through the same popup. The context menu of a found host SHALL offer only Connect. The pane header SHALL have a Connect… button that opens a popup to connect to a new server and optionally save it under a name.

#### Scenario: Open a saved server
- **WHEN** the user switches a pane to SFTP and opens `nas` in the tree
- **THEN** the credentials popup appears (or it connects silently) and the pane then lists the server

#### Scenario: Add a server
- **WHEN** the user presses Connect…, fills the popup with a "Save as" name and connects
- **THEN** the pane connects and the server appears under Servers on the next visit

#### Scenario: A server found on the network
- **WHEN** a NAS advertises `_sftp-ssh._tcp` and no saved server points at it
- **THEN** the SFTP pane's server list shows `nas (found on network)` after the saved servers, and opening it asks for credentials

#### Scenario: A found server that is already saved
- **WHEN** a saved server points at the same host and port as a found one
- **THEN** only the saved server is listed

### Requirement: Managing saved servers
A context menu on a saved server SHALL offer Connect, Edit and Delete. Edit SHALL reopen the popup prefilled (never with a password). Delete SHALL remove the profile after the existing command rules and SHALL NOT touch an open connection. The Saved servers row SHALL have a "+" button, as the Bookmarks heading does (`servers.add`), that opens the connect popup for a new server with "Save as" filled in as the first free "Connection N" (names compared without regard to case); it SHALL be a focusable button named "Add saved server" for screen readers.

#### Scenario: Add with a name filled in
- **WHEN** servers `nas` and `Connection 1` are saved and the user clicks "+" on the Servers row
- **THEN** the connect popup opens empty except "Save as", which reads "Connection 2"

#### Scenario: Delete
- **WHEN** the user chooses Delete on `nas`
- **THEN** the profile is removed from the list and from `prefs.toml` on exit

### Requirement: Media pane kind
`PaneKind` SHALL include `Media`, selectable through `pane.kind.set {"kind":"media"}` and the pane kind selector. Switching a pane to `Media` SHALL NOT start playback by itself and SHALL keep the session queue; switching away SHALL stop video and, unless background playback is on, audio. A saved workspace containing a Media pane SHALL restore it empty-state (queue from persisted state, paused). Files state SHALL survive a round trip through `Media` as for other kinds.

#### Scenario: Switch to media
- **WHEN** `pane.kind.set {"kind":"media"}` runs on the focused pane
- **THEN** its kind is `Media`, nothing starts playing, and other panes are unchanged

#### Scenario: Round trip
- **WHEN** a Files pane at `/a/b` with a selection switches to `Media` and back
- **THEN** it shows `/a/b` with the same selection and history

#### Scenario: Leave while playing video
- **WHEN** a Media pane playing video switches to `Files`
- **THEN** the video decoder process no longer exists

#### Scenario: Only one Media pane
- **WHEN** a Media pane exists and `pane.kind.set {"kind":"media"}` runs on another pane
- **THEN** the existing Media pane is focused and the other pane is unchanged

### Requirement: Opening a new pane of a kind
`pane.open {kind, axis?}` SHALL split the focused pane (`axis`: `"horizontal"` = right, `"vertical"` = down; default horizontal) and give the new pane the requested kind, then focus it. It SHALL accept the same kind names as `pane.kind.set` and SHALL work even when a pane of that kind already exists, except for `media`: when a Media pane exists, it focuses that pane and adds nothing. The new pane SHALL start exactly as a fresh pane switched to that kind with `pane.kind.set` would; a new Files pane opens at the focused pane's local folder, or at home. The menu SHALL offer Panes ▸ New Pane ▸ <kind> for every kind, each dispatching `pane.open`.

#### Scenario: New terminal beside a terminal
- **WHEN** a Terminal pane is focused and `pane.open {"kind":"terminal"}` runs
- **THEN** there are two Terminal panes, the new one on the right is focused, and the first shell is untouched

#### Scenario: Down
- **WHEN** `pane.open {"kind":"git","axis":"vertical"}` runs
- **THEN** a Git pane opens below the focused pane

#### Scenario: Media exists
- **WHEN** a Media pane exists and `pane.open {"kind":"media"}` runs
- **THEN** the pane count is unchanged and the Media pane is focused

#### Scenario: Bad params
- **WHEN** `pane.open` receives non-object params, a missing or unknown `kind`, or an `axis` other than `"horizontal"`/`"vertical"`
- **THEN** it returns an error and the layout is unchanged

### Requirement: Content is the pane's name
The pane kind formerly called Preview SHALL be `Content` (`PaneKind::Content`, kind `content` in `pane.kind.set`) and SHALL be shown to users as **Content** in the kind selector, View ▸ Pane Type, the Pane Switcher, menus, command labels, tooltips, Preferences, the shortcut list and the documentation. Its commands SHALL use `content.*` ids. Only the read-only mode of that pane SHALL be called *Preview*, in text and in code. Saved data SHALL keep loading: a workspace pane of kind `"Preview"`, a `preview_source` field and preference fields named `preview_*` SHALL be read as their `Content` / `content_*` counterparts and saved under the new names, and `pane.kind.set {"kind":"preview"}` SHALL be accepted as `content`.

#### Scenario: Kind selector
- **WHEN** the user opens a pane's kind selector
- **THEN** it lists *Content* and no entry named *Preview*

#### Scenario: Old workspace
- **WHEN** a workspace saved with a `"Preview"` pane is loaded
- **THEN** that pane opens as a Content pane with its source and zoom as saved

#### Scenario: Old kind name
- **WHEN** `pane.kind.set {"kind":"preview"}` runs
- **THEN** the pane becomes a Content pane

#### Scenario: Old preferences
- **WHEN** preferences saved by 0.4.5 with `preview_mermaid: false` are loaded
- **THEN** Mermaid diagrams stay off, and the next save writes `content_mermaid: false`

#### Scenario: Every old preference field
- **WHEN** preferences saved by 0.4.5 with every `preview_*` field set to a non-default value are loaded and saved again
- **THEN** each value survives under its `content_*` name and no `preview_*` field is written

### Requirement: Header titles show content, not the kind
The title area of a pane header SHALL show what the pane holds and SHALL NOT repeat the pane's kind, which the kind selector in the same header shows: Files panes their location, Content panes the mode label and subject defined by the Content pane capability, Terminal its shell's current folder when known (home as `~`), Git the name of the repository it shows, Media the title of the current item. A pane with nothing of its own to name (Trash, a Terminal whose folder is unknown, a Git pane outside a repository, an idle Media pane) SHALL leave the title area empty.

#### Scenario: Terminal header
- **WHEN** a Terminal pane's shell is in `~/code/FileManagerUltra`
- **THEN** its header title is `~/code/FileManagerUltra` and the word *Terminal* appears only in the kind selector

#### Scenario: Git header
- **WHEN** a Git pane follows the repository `FileManagerUltra`
- **THEN** its header title is `FileManagerUltra`

#### Scenario: Trash header
- **WHEN** a pane is switched to Trash
- **THEN** its header shows the kind selector and no title text

### Requirement: Content pane shortcut is unchanged
The command that opens a new Content pane to the right of the active pane (`view.content.toggle`, formerly `view.preview.toggle`; the id is kept, its label is "New Content Pane") SHALL keep the shortcut `Ctrl+Shift+P`, shown next to its menu entry and in the shortcut list. It SHALL always open a new Content pane and SHALL NOT close any pane; focus SHALL stay on the pane it was pressed in, and a maximized pane SHALL be restored so the new pane is visible. Pressed in a Content pane in Edit mode, the new pane SHALL be a live preview of that editor (see `text-editor`, "Live preview source"); pressed anywhere else, it SHALL follow focus. The Pane Switcher letter `C` SHALL NOT change that shortcut, and no other command SHALL take `Ctrl+Shift+P`. `Ctrl+Shift+C` stays the terminal's copy.

#### Scenario: Open with the old shortcut
- **WHEN** the user presses Ctrl+Shift+P in a Files pane
- **THEN** a Content pane opens to the right of it, following focus, and the Files pane keeps focus

#### Scenario: Pressing again opens another
- **WHEN** a Content pane is open and the user presses Ctrl+Shift+P again
- **THEN** a second Content pane opens and no pane closes

#### Scenario: Pressed while editing
- **WHEN** the user presses Ctrl+Shift+P in a Content pane editing `README.md`
- **THEN** a new Content pane opens beside it as a live preview of that editor, its pin reads "Live preview of README.md", and the editor keeps focus

#### Scenario: Shortcut shown
- **WHEN** the user opens the View menu
- **THEN** its New Content Pane entry (formerly Content) shows `Ctrl+Shift+P`

