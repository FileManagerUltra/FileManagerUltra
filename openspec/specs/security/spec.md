# security

## Purpose

Security baseline: hostile input, no secrets on disk, owner-only state files, no unsafe, symlink containment. Later changes extend this capability.
## Requirements
### Requirement: Hostile input never crashes or escapes
All parsers and entry points that touch attacker-controlled data — `VfsUri` parsing, command parameters, directory listings (local and, from change 4, remote), and drop payloads — SHALL reject malformed input with `Err`, never panic, never allocate unbounded memory, and never treat input as a trusted path. Directory reads are capped at a bounded entry count; names and metadata from listings are rendered as data, never interpreted as markup or paths.

#### Scenario: Adversarial URIs
- **WHEN** `VfsUri` parsing is fuzzed/pro property-tested with inputs containing `..` segments, NUL bytes, overlong components (≥ 4 KiB), non-UTF-8 bytes, missing schemes, `file://` with a host, repeated `//`, and 10 000-character paths
- **THEN** every case returns `Err(InvalidUri)` or a normalized safe `Ok`, and no case panics or takes more than the bounded time/size budget

#### Scenario: Absolute paths stay absolute and contained
- **WHEN** a parsed `VfsUri::parent()` or `join()` chain is applied to any hostile path
- **THEN** the result is either `None` or a URI that still parses and is still absolute (no `..` in the normalized form)

#### Scenario: Command parameters are untrusted
- **WHEN** the command fuzz suite feeds every registered command wrong-typed, oversized (≥ 1 MiB string), empty and deeply-nested parameters
- **THEN** each call returns `Ok`/`Err`, the process survives, and no single call allocates more than the configured cap

#### Scenario: Hostile directory content
- **WHEN** a directory fixture contains more than the configured entry cap, 4 KiB component names, control characters, non-UTF-8 bytes and special files (fifo/device/socket)
- **THEN** reads either return a bounded capped `Err` or a bounded `Ok`, tree and listing render every entry as inert data without panic or unbounded allocation, and special files are never opened as regular files

#### Scenario: Capped reads, explicit failures
- **WHEN** a local or in-memory backend is asked to read a directory with more than `MAX_DIR_ENTRIES` entries
- **THEN** the read fails with an actionable error naming the cap — the user is never silently shown a truncated listing

### Requirement: Secrets are never written to disk
The scaffolded preferences file SHALL contain only non-secret settings (theme, window state). Passwords, passphrases, private keys and session tokens SHALL NOT be serializable into it, and error/reporting paths SHALL redact credentials.

#### Scenario: Prefs schema has no secret slots
- **AND** log preview configuration stores only non-secret numeric `log_poll_ms` and `log_tail_mib`; zero tail size does not bypass preview safety caps, and hand-edited numeric values are clamped before scheduling or allocating
- **WHEN** the `Prefs` type and its serialized form are inspected by test
- **THEN** no field can hold a password/passphrase/token (the type is closed: theme + window fields only)
- **AND** saved window geometry contains only bounded numeric size, position and scale-factor fields, using the existing owner-only atomic preferences writer
- **AND** preview filters contain only non-secret filename patterns in 14 closed type groups, bounded to 256 bytes per pattern, 64 patterns and 1024 bytes per group, with no paths, list separators or control characters

#### Scenario: Redaction in errors
- **WHEN** a backend error message is constructed from a URI or connection string containing `user:password@host`
- **THEN** the resulting `Display` output contains no password (unit test over `FmError::Backend` formatting)

#### Scenario: Nothing sensitive in logs
- **WHEN** the app logs or prints an error anywhere in the scaffold
- **THEN** no credential-shaped string is emitted (checked by the same redaction test on every `FmError` variant's `Display`)

### Requirement: Application state files are owner-only
Any file the application writes for state (`prefs.toml` now; host-key and profile files later) SHALL be created with owner-only read/write permissions on Unix (mode `0600`, directory `0700`) and the platform-equivalent protection on Windows.

#### Scenario: Prefs file permissions
- **WHEN** `engine::prefs::save` creates or overwrites `prefs.toml` on Unix
- **THEN** the file's mode is `0600` and the containing directory is `0700` (test creates a temp config dir and asserts modes)

#### Scenario: Corrupt or hostile file content
- **WHEN** `prefs.toml` contains invalid TOML, absurdly large values (≥ 10 MiB), or a billion-field document
- **THEN** load returns defaults, bounded time/memory, never panics and never truncates/appends to the file

### Requirement: No unsafe code, no unchecked trust in dependencies
Our crates SHALL contain no `unsafe` (workspace-wide forbid), and every dependency added later that performs FFI or network I/O MUST be justified in `docs/architecture.md` and isolated in its L0 backend crate. The only exceptions are the user-approved platform drag-and-drop crates `fm-wayland` and `fm-winout`: each sets its own lints (`unsafe_code = "deny"`), allows `unsafe` in exactly one named module, documents the invariants of every `unsafe` call, and keeps all other code in the crate safe. The Windows drag source SHALL offer only the dragged local paths as a file-drop list, never read or modify the files, and SHALL validate the path list (absolute, no NUL, count-capped) before any OS call.

#### Scenario: Unsafe is structurally impossible
- **WHEN** any workspace crate other than `fm-wayland` and `fm-winout` enables `unsafe`
- **THEN** the build fails (`unsafe_code = "forbid"` in workspace lints)

#### Scenario: Dependency additions are auditable
- **WHEN** a change adds a dependency that does network or FFI work
- **THEN** the change updates the dependency table in `docs/architecture.md` (review checklist item; enforced by change review, not tooling)

#### Scenario: Hostile drag-out paths
- **WHEN** a drag-out payload contains an empty list, relative paths, paths with NUL, or more than the cap
- **THEN** the drag is refused with an error before any OS call and the application does not crash

### Requirement: Symlinks cannot be used to escape a destination
Operations that write into a directory (copy, move, mkdir) SHALL resolve symlinks explicitly and refuse to write through a symlink that leaves the intended destination tree — the rule is specified here and exercised by `ops` tests from change 3 onward.

#### Scenario: Symlinked destination directory
- **WHEN** a copy targets a directory that is a symlink pointing outside the parent tree
- **THEN** the operation fails with `Err(FmError::…)` rather than following the link (implemented with tests in change 3; the policy is fixed now)

#### Scenario: Symlinked file inside the tree
- **WHEN** a source entry is a symlink to a file inside the same tree
- **THEN** the copy copies the symlink's target contents (or the link itself, per documented policy) and never silently follows it outside the root

### Requirement: Operations never escape or silently destroy
File operations and drop payloads SHALL be treated as hostile: sources and destinations are validated `VfsUri`s; operations never write outside the chosen destination directory, never overwrite without an explicit decision, never delete a source before a verified copy, and never downgrade trash to permanent delete silently.

#### Scenario: Traversal in a dropped name
- **WHEN** a payload entry name contains `..` or a separator
- **THEN** the item is rejected and nothing is written outside the destination

#### Scenario: Cancelled write leaves no partial file
- **WHEN** a copy is cancelled or fails mid-file
- **THEN** no destination file with partial content remains

#### Scenario: Errors stay redacted
- **WHEN** an operation fails on a URI carrying credentials
- **THEN** the displayed error contains no secret

### Requirement: Terminal child hygiene
The terminal child SHALL inherit the user's environment minus app-internal variables (`FM_*`, `CARGO_*`, `RUST_BACKTRACE`), run as the current user only, and be terminated on pane close and app exit. Terminal output and input MUST NOT be written to logs, devlog or state files, and `Prefs` stores no terminal content (only the `terminal_shell` choice: `default`/`powershell`/`cmd`). The shell executable SHALL be resolved only from absolute locations (`%SystemRoot%`, `%COMSPEC%` when absolute, absolute `PATH` entries), never the working directory, and paths typed into a shell SHALL be quoted for that shell's dialect so a file name cannot inject commands.

#### Scenario: No content on disk
- **WHEN** a terminal session prints text and the app saves state
- **THEN** the state files contain none of that text

#### Scenario: Injection via directory name
- **WHEN** `term.cd_here` targets a directory named `x; rm -rf ~`
- **THEN** the name is quoted so it is a single literal argument

### Requirement: Previews are untrusted-input safe
File content shown in a Preview SHALL be treated as hostile: bounded reads, header checks before allocation, no network access except opt-in remote Markdown images as defined below, no execution of embedded content, decoder panics contained, and decoder child processes (video) started without a shell and with fixed arguments, the file passed as a single argument after `--`/via `file:` protocol guard.

Markdown images SHALL be limited to 8 MiB of source and 100 megapixels, at most 200 per document. Local images SHALL resolve only inside the previewed file's root. Remote images SHALL load only with the explicit, default-off preference, over `http`/`https` with URLs of at most 2048 characters and no embedded credentials, no cookies, at most 3 redirects, a 10 second timeout and the byte cap enforced on both `Content-Length` and streamed data. Every resolved address, including after each redirect, SHALL be public; loopback, private, link-local, unique-local, CGNAT, multicast, unspecified and IPv4-mapped equivalents SHALL be refused, and the connection SHALL use the validated address. The preference SHALL hold no secret and a malformed value SHALL mean off.

SVG files and SVG images in Markdown SHALL be parsed from at most 16 MiB and drawn within the image pixel limits. Rendering SHALL NOT follow any `<image>` reference (local path, relative path, URL or `data:` payload), load stylesheets, scripts or remote fonts, or run animation; the only files read besides the SVG are the installed system fonts. Font files SHALL be read, not memory-mapped.

#### Scenario: Rich Markdown remains inert and bounded
- **WHEN** Markdown contains remote images/links, HTML/script tags, deeply nested
  lists/quotes or excessive table cells and inline nodes
- **THEN** links are not fetched, markup is not executed, remote images are not fetched unless enabled, document depth and
  allocation counts remain bounded, and exceeded caps produce a truncation notice
- **AND** magnifying a preview cannot increase source-read or decoder limits

#### Scenario: Hostile filename to the decoder
- **WHEN** a video file is named `-i evil.mp4` or contains shell metacharacters
- **THEN** the decoder receives it as one argument and no other file or command is touched

#### Scenario: SVG cannot read other files
- **WHEN** a previewed SVG (or an SVG image in Markdown) contains `<image href="/home/u/secret.svg">` or a `data:` image
- **THEN** nothing is read or drawn for that element, and the rest of the drawing renders

#### Scenario: Remote image targets an internal host
- **WHEN** remote images are enabled and an image URL (or a redirect) resolves to `127.0.0.1`, `192.168.x.x`, `169.254.169.254` or `::1`
- **THEN** no request is sent to that address, the placeholder is shown and an error is recorded without any URL credentials

#### Scenario: Oversized or slow remote image
- **WHEN** a remote image declares or streams more than 8 MiB, or stalls beyond 10 seconds
- **THEN** the transfer is aborted and the placeholder is shown without growing memory past the cap

### Requirement: Starting programs is explicit and shell-free
Activating a program SHALL require an explicit user choice and explicit `confirm: true` on `file.open`; the spawn SHALL use the OS process API with the file as one absolute path argument (no shell, no argument string interpolation), inherit no pipes, run in its own process group and be detached from the file manager's lifetime. Activation of a remote uri SHALL be refused rather than downloaded and executed. The UI SHALL never classify an entry as a document and then silently run it.

#### Scenario: Program cannot start by accident
- **WHEN** any code path dispatches `file.open` for a program without both `mode: "run"` and `confirm: true`
- **THEN** it returns an error and no process starts (typed tests cover the refusal)

#### Scenario: Remote uri is refused
- **WHEN** `file.open` is dispatched for a non-local uri
- **THEN** it returns `Err(Unsupported)` and nothing is spawned or downloaded

### Requirement: Thumbnail cache files are owner-only
The on-disk thumbnail cache SHALL be created in the platform cache directory with owner-only permissions on Unix (files `0600`, directory `0700`, written via a temp file + atomic rename) and SHALL be treated as regenerable: corrupt, foreign-versioned or oversized cache files are ignored, never loaded into the UI, never executed. The cache SHALL NOT contain anything beyond decoded image pixels and derived file identity (uri, mtime, size).

#### Scenario: Cache permissions
- **WHEN** the thumbnail cache writes its first file on Unix
- **THEN** the directory mode is `0700` and the PNG mode is `0600` (test asserts both)

#### Scenario: Hostile cache entry
- **WHEN** a cache file is truncated, has the wrong version, or is larger than a plausible thumbnail
- **THEN** it is ignored and the thumbnail is regenerated from the source file

### Requirement: Saved workspaces are private and bounded
`workspaces.json` SHALL hold only pane trees, locations and per-pane view settings — never credentials, terminal scrollback or command history. It SHALL be written atomically with owner-only permissions (`0600`, directory `0700`) through the same writer as `prefs.toml`, and SHALL be size-capped before it is read.

#### Scenario: Oversized or hostile file
- **WHEN** `workspaces.json` exceeds the size cap, is malformed, or holds duplicate or oversize pane trees
- **THEN** unreadable entries are skipped with a notice and the app starts with a built-in single pane, never panicking

### Requirement: Remote credentials and host keys are handled safely
SFTP passwords and key passphrases SHALL be held in zeroizing secret types for the lifetime of the connection only, SHALL NOT implement `Debug`/`Display` of their value, and SHALL never be written to disk, logs, the profile store or an error message (a test SHALL format every `FmError` variant built from a failing connect with a known secret and assert it is absent). The known-hosts file SHALL be created owner-only (`0600`, directory `0700`) and bounded in size and entries; a corrupt line SHALL be skipped, not trusted. Remote listings and transfers SHALL obey the entry, depth and size caps before allocation.

#### Scenario: Secret never surfaces
- **WHEN** a connect fails with the password `hunter2`
- **THEN** no error string, job label, notice or state file contains it

#### Scenario: Known-hosts permissions
- **WHEN** a host key is first saved
- **THEN** the file mode is `0600` and unreadable to other users

### Requirement: SMB credentials and transport safety
SMB passwords SHALL live in memory only (never in `Prefs`, profiles, workspaces or logs) and SHALL NOT appear in any `FmError` display; a canary-secret test SHALL cover every SMB error path. Authentication SHALL be NTLM username/password or guest; other mechanisms SHALL fail with a message saying they are unsupported. A preference "Require encryption" (`smb_require_encryption`) SHALL, when on, make every new SMB connection demand encryption and refuse servers that cannot provide it; the connect popup SHALL start with that checkbox set from the preference. Plain sessions are always signed or labelled "NOT signed". Remote size and entry caps apply as for SFTP.

#### Scenario: Canary password
- **WHEN** every SMB connect and I/O failure is formatted
- **THEN** none of the strings contains the canary password

#### Scenario: Require encryption
- **WHEN** the preference is on and the server cannot encrypt
- **THEN** the connection is refused with an actionable message

### Requirement: Temporary opened files and vendored crates
A remote file opened with its default application SHALL be downloaded to an owner-only (0700) per-process folder as a non-executable file; remote `run` mode and downloads over 1 GiB SHALL be refused. The app SHALL delete its own folders on quit and folders older than 24 hours at start. Vendored crates (every directory under `vendor/`) SHALL be listed with their deviations in `vendor/FM-VENDORED.md`.

#### Scenario: Open a remote file
- **WHEN** the user opens a file on a remote location
- **THEN** a job with progress downloads it to the private folder, then the default app opens it, and the folder is removed when the app quits

### Requirement: Search, sizes and Open With are bounded
Find Files and Properties walks SHALL NOT follow symlinks and SHALL be capped (see `file-search`; sizes stop at 5 M entries or depth 256). Wildcard patterns SHALL be capped at 1024 bytes and 64 alternatives and matched without backtracking blow-up. Open With SHALL parse `.desktop` `Exec` lines without a shell, drop field codes other than `%f %F %u %U %%`, cap arguments at 256 and launch detached; chmod SHALL mask modes to `0o7777` and refuse to change a symlink.

#### Scenario: Oversized wildcard pattern
- **WHEN** a search pattern exceeds 1024 bytes or 64 alternatives
- **THEN** it is rejected before any walk starts

### Requirement: Mounted-volume removal is identity-checked and non-forced
Eject/Dismount SHALL derive arguments from a currently listed OS mount, revalidate
its identity before acting and refuse malformed, stale or unsupported targets.
Tools SHALL use fixed argument arrays; required PowerShell source SHALL be fixed
with separately validated arguments, never interpolated mount names. Tool output
and runtime SHALL be bounded. Display labels SHALL be capped, stripped of control
characters and redacted; raw operation identities SHALL remain separate.

#### Scenario: A mount point is reused
- **WHEN** another volume replaces the one selected for removal
- **THEN** removal is refused without executing its tool

### Requirement: Encrypted volume discovery requires no secrets
Discovery/removal SHALL NOT unlock containers, request or store credentials,
inspect locked contents or log raw operation identities. Unknown encrypted/virtual
mounts SHALL stay browseable with an explanatory disabled Dismount action.
Dismount SHALL never power off the underlying disk or sibling volumes.

#### Scenario: VeraCrypt container on a USB disk
- **WHEN** no verified volume-manager adapter exists
- **THEN** the app directs the user to VeraCrypt instead of attempting hardware eject

### Requirement: Hostile repositories are inert
Opening a repository for status or diff SHALL never execute hooks, filter drivers, fsmonitor,
credential helpers, textconv or any external program, and SHALL ignore configuration that would
reference them. Repository paths, ref names, file names and blob contents are untrusted:
discovery depth, entry counts, blob sizes, ref lookups and diff input sizes are capped, and
symlinks are never followed out of the working tree.

#### Scenario: Malicious config
- **WHEN** a repo's config sets `core.fsmonitor` or a filter driver to a command
- **THEN** status and diff complete without running it

#### Scenario: Filter driver
- **WHEN** a repo's config defines `filter.<name>.clean`/`process` and `.gitattributes` applies it
- **THEN** repository-local `filter.*` sections are removed from the in-memory config and nothing runs

#### Scenario: Oversized or corrupt data
- **WHEN** a repo has a corrupt object, a 10 GiB blob or 1 000 000 untracked files
- **THEN** the feature degrades with a visible notice, bounded memory and no panic

### Requirement: Markdown HTML is inert and bounded
HTML in Markdown SHALL never execute, load styles, scripts, frames or any resource other than images under the Markdown image rules. HTML blocks SHALL be limited to 256 KiB each and nesting depth to 32; attribute values SHALL be length-bounded; exceeded limits SHALL truncate with the existing notice rather than fail.

#### Scenario: Hostile HTML
- **WHEN** Markdown contains deeply nested tags, huge attributes, unterminated tags or entity bombs
- **THEN** the preview stays responsive, memory stays within the caps and nothing is fetched except permitted images

### Requirement: Release checks do not execute remote code
Update checks SHALL only fetch bounded release metadata over verified HTTPS.
Downloads SHALL be initiated by the user in a browser at the official repository.
No release-provided URL, command, executable or markup SHALL be executed.

#### Scenario: Release metadata contains an unrelated download URL
- **WHEN** metadata supplies an external or non-HTTPS URL
- **THEN** the application ignores it and uses the locally constructed official release page

### Requirement: Removal runs fixed tools with listed arguments only
Eject and Dismount SHALL execute fixed per-OS adapters with argument arrays and SHALL derive the device identity from the scanned list, not from command parameters. No untrusted text may be interpolated into shell or PowerShell source; any required script SHALL be fixed with separately validated arguments. Device labels and mount paths are untrusted: display copies are length-capped and stripped of control characters, while operation identities are preserved separately and never interpreted as commands or markup. Removal SHALL verify the current mount identity before acting so a reused mount point cannot target a replacement volume.

#### Scenario: Hostile volume label
- **WHEN** a device label contains control characters, a newline or shell metacharacters
- **THEN** it is shown sanitised and has no effect on any executed command

### Requirement: Media files, playlists and decoders are untrusted and bounded
Media files, tags, cover art, subtitles and playlists SHALL be treated as hostile input. Decoders other than `symphonia` for audio SHALL run as subprocesses with the discovered tool path, no shell, an argument list built from validated paths, a wall-clock timeout for probing, and killed on stop, pane close or app quit. Playlists SHALL be capped (size, entry count, line length, nesting), entries SHALL be parsed as paths or `VfsUri`s and never executed, and `http`, `file` or other URL schemes in playlist entries SHALL be refused. Embedded cover art and tag text SHALL be size-capped before decoding. The audio buffer and frame queue SHALL be bounded. Persisted queue state SHALL contain paths only and be owner-only (`0600`/`0700`); spooled remote files follow the temporary-file rules. Credentials SHALL never appear in playlists, queue state, notices or logs.

#### Scenario: Hostile subtitle file
- **WHEN** a subtitle file is binary, larger than 8 MiB, has more than 100 000 cues, absurd timestamps or huge lines
- **THEN** it is refused or truncated to the caps with an error notice, nothing panics, and subtitle extraction runs as a capped, cancellable `ffmpeg` subprocess restricted to the `file` protocol

#### Scenario: Hostile disc image
- **WHEN** a `.iso` has a corrupt or oversized file table, records pointing past its end, or no DVD-Video folder
- **THEN** it is refused with an error and nothing panics; directory reads are capped at 1 MiB, ranges are checked against the image length, and ffmpeg reads the title only through `subfile` over the `file` protocol

#### Scenario: Oversized playlist
- **WHEN** a playlist larger than the cap or with too many entries is loaded
- **THEN** it is rejected with an actionable error and nothing is enqueued

#### Scenario: URL entry
- **WHEN** a playlist contains `http://` or `file://` entries
- **THEN** those entries are skipped with a notice and never fetched or launched

#### Scenario: Hung decoder
- **WHEN** a decoder subprocess stops responding
- **THEN** it is killed after its timeout (probe 10 s, audio output 20 s without data), an error notice is shown and the next item plays

#### Scenario: Decoder process lifetime
- **WHEN** an ffmpeg decoder is running and the user seeks, stops, closes the pane or quits
- **THEN** the running process is killed and reaped before any replacement starts, so no orphaned decoder keeps running

#### Scenario: Hostile tags and cover art
- **WHEN** a file carries a 40 000-character title, a cover picture over 4 MiB and an absurd picture media type
- **THEN** tag text is cut to 4 096 characters, the oversized picture is never kept or decoded, a smaller picture is used if present, and its media type is cut to 128 characters

#### Scenario: Corrupt media
- **WHEN** a decoder fails or panics on a corrupt file
- **THEN** the app keeps running and playback advances

### Requirement: Watcher input is untrusted and bounded
Watcher events and paths SHALL be normalized and bounds-checked before mapping to a `VfsUri`; the number of concurrent watches and queued events SHALL be capped, with overflow degrading to invalidate/poll rather than unbounded memory growth.

#### Scenario: Hostile event flood
- **WHEN** a directory emits events faster than they are drained
- **THEN** memory stays bounded and the directory is invalidated at most once per debounce window

#### Scenario: Event for an unexpected path
- **WHEN** an event path cannot be mapped to a displayed `VfsUri`
- **THEN** it is ignored without error or panic

#### Scenario: Oversized event path list
- **WHEN** one event contains more than four paths
- **THEN** all active watches are marked for a debounced rescan without inspecting or allocating per remaining path
- **AND** changes in paths beyond the inspection limit are not silently lost

### Requirement: Downloaded helper tools are pinned and verified
Any executable the app downloads at the user's request SHALL come from a pin compiled into the app (HTTPS URL, exact size, SHA-256, expected archive members). The download SHALL be rejected, and nothing unpacked or executed, unless its size and SHA-256 match the pin. Pins are never fetched from the network, and a "latest" URL is never used.

#### Scenario: Wrong hash
- **WHEN** the downloaded bytes do not match the pinned SHA-256
- **THEN** installation fails with an actionable error, no tool file is created or replaced, and temporary files are removed

#### Scenario: Oversized or endless download
- **WHEN** the response is larger than the pinned size or the hard cap
- **THEN** reading stops at the cap and installation fails without writing the rest

#### Scenario: Hostile archive
- **WHEN** the verified archive contains entries with `..` or absolute paths, symlinks, duplicate or extra members, or members above the per-file cap
- **THEN** only the exactly-named expected members are extracted, to fixed file names chosen by the app, and any other entry is ignored or rejects the install

#### Scenario: Safe install location
- **WHEN** the tools are installed
- **THEN** they are written to a temporary file in the app's tools folder, then renamed into place; the folder is owner-only on Unix and the manifest records only the version and hashes (no secrets)

#### Scenario: HTTPS only
- **WHEN** the download or any redirect uses a scheme other than `https`
- **THEN** the request is refused

### Requirement: Diagnostic log is private and bounded
The diagnostic log SHALL never contain file names, paths, URIs, host names, user names, command parameters or credentials: events carry command ids, numbers and fixed labels only, and records from the `log` crate are accepted only from the graphics stack (`egui_glow` at debug level and above; `eframe`, `egui_winit`, `winit` and `glutin` at warning level and above). The log folder SHALL be created owner-only (`0700`) and log files owner-only (`0600`) on Unix. Size and rate are capped (capability `diagnostics`).

#### Scenario: Commands with paths
- **WHEN** the user opens a file from an SMB share while the log is on
- **THEN** the log shows the command id (for example `open.entry`) and never the share, host, user or file name

### Requirement: Mermaid diagrams are offline and bounded
Mermaid source in a previewed document is untrusted. Drawing it SHALL never happen on the UI thread and SHALL never load any resource: no network access, no file reads, no fonts, images, icons, stylesheets or links named by the diagram (text is measured and drawn with the bundled reading face, falling back to installed system fonts for missing characters). A document's own directives SHALL NOT change the renderer's hardened settings or any theme setting. Each diagram's source SHALL be at most 64 KiB; the renderer's own limits on nodes, edges and nesting SHALL apply; one render SHALL be abandoned after 2 seconds; the intermediate SVG SHALL be at most 8 MiB; the bitmap SHALL obey the image preview's edge and pixel limits; drawn diagrams SHALL be cached in at most 64 MiB, least recently drawn evicted; at most one diagram SHALL be drawn at a time, with at most 32 waiting, and work for a document that is no longer shown SHALL be dropped. A renderer failure, including a panic inside the renderer, SHALL become a "Diagram not drawn" reason and SHALL NOT crash the app. The `content.md_diagrams.want` command SHALL reject malformed parameters (unknown pane or block, colours that are not `#rrggbb`, an out-of-range scale) with an error.

#### Scenario: Hostile diagram source
- **WHEN** a document contains a 3000-edge chain, 200 nested subgraphs, a 10 MiB `mermaid` block, and diagrams referencing `https://` images, icons and `click` links
- **THEN** the preview stays responsive, oversized or over-limit diagrams show their reason, memory stays within the caps, and nothing is fetched or read

#### Scenario: Renderer failure is contained
- **WHEN** the renderer panics or runs past its deadline on a diagram
- **THEN** that block shows "Diagram not drawn" with a reason, other diagrams still draw, and the app keeps running

#### Scenario: Malformed command parameters
- **WHEN** `content.md_diagrams.want` receives a colour `red; url(x)`, a scale of 0 or NaN, or a block index past the end
- **THEN** it returns an error and queues nothing

### Requirement: PDF documents are inert and bounded
PDF content SHALL be treated as hostile. JavaScript, Launch, remote go-to, import,
submit-form and embedded-file actions SHALL never be performed. Embedded files SHALL
never be extracted or opened. Rendering SHALL use no network and no file other than
the document itself and the renderer's built-in fonts and CMaps. URI links SHALL open
only through the app's explicit link-opening path after a user click. The `pdf-view`
size, pixel, cache and time limits SHALL hold for previews, thumbnails, text
extraction and verification, and the editing parser SHALL only be used for files up
to 64 MiB. CMS signature data SHALL be parsed from at most 64 KiB per signature,
`/ByteRange` values SHALL be bounds-checked before any read, and certificate chains
SHALL be capped at 16 certificates.

#### Scenario: PDF with an auto-run script and an attachment
- **WHEN** a PDF has an OpenAction JavaScript and an embedded executable
- **THEN** previewing, filling, signing and verifying it never run the script or write the attachment anywhere

#### Scenario: Malicious ByteRange
- **WHEN** a signature's `/ByteRange` points past the end of the file or overlaps itself
- **THEN** verification reports Broken (malformed) without reading out of bounds

### Requirement: Signing and document secrets never persist
PDF user passwords, PKCS#12 passwords and private keys SHALL be carried as secret
values that are cleared after use. They SHALL never be written to disk, preferences,
saved workspaces, the diagnostic log or any error or notice text. A command whose
parameters contain them SHALL redact them in every logged or displayed form. Filled
form values SHALL NOT be written to disk before the user saves. Remembered visual
signatures SHALL be opt-in, stored only under the app data folder's `signatures/`
directory with owner-only permissions (`0700`/`0600`, temporary file then rename),
and bounded (8 entries, 8 MiB). PDF preferences SHALL contain only the non-secret fit
and colour modes. The RSA implementation's known timing side channel
(RUSTSEC-2023-0071) is accepted because signing runs locally with no attacker-observable
oracle; this exception SHALL be revisited when a fixed release is available.

#### Scenario: Secrets are absent from errors and logs
- **WHEN** signing fails because of a wrong PKCS#12 password, or a PDF password is wrong
- **THEN** the error, notice and diagnostic log contain neither the password nor any key bytes (unit tests over every PDF error's `Display`)

#### Scenario: Remembered signature files are private
- **WHEN** a signature is remembered on Unix
- **THEN** its folder is `0700` and its file `0600`, and no signature data appears in `prefs.toml`

### Requirement: Sync state is owner-only and secret-free
Sync snapshots, profile files and sync logs SHALL be created owner-only (`0600` files, `0700` directories) and SHALL NOT contain passwords, passphrases or `user:password@` URIs; no `FmError::Display` or log line produced by sync SHALL include a credential.

#### Scenario: Snapshot permissions
- **WHEN** a snapshot is written on Unix
- **THEN** its mode is `0600` and its directory is `0700`

#### Scenario: Redaction
- **WHEN** a sync against a remote with a wrong password fails
- **THEN** the message and log contain no part of the password

### Requirement: Destructive sync actions are guarded
Mass deletion, permanent deletion and mirroring from an empty source SHALL require explicit user confirmation, and auto-apply SHALL NOT bypass it. Symlinks under the `Preserve` policy SHALL NOT be followed outside the sync root, and sync-created paths SHALL be validated so a hostile remote name cannot escape the target root.

#### Scenario: Traversal name
- **WHEN** a remote listing contains an entry named `../../etc/x`
- **THEN** it is dropped and never written or deleted

### Requirement: Editor and parsers handle hostile input safely
Syntax parsers (tree-sitter) and the editor buffer SHALL treat file content as untrusted. Parsing SHALL run off the UI thread with a size threshold, a time budget and cancellation; exceeding any of them SHALL fall back to plain text, never crash and never block a frame. Grammar crates SHALL be limited to the curated, feature-gated set, and the workspace's own code SHALL remain free of `unsafe`. Buffer operations SHALL bound-check positions, cap undo memory, cap regular-expression size and run time, and cap allocation from file-declared sizes. Credentials SHALL never be written into buffers, temp files or messages; temporary files created for saving SHALL be owner-only and removed on failure. Editing SHALL NOT follow symlinks to write outside the file the user opened without the same symlink rules as `file-operations`.

#### Scenario: Pathological nesting
- **WHEN** a JSON file with 1 million nested brackets is opened in Edit mode
- **THEN** the editor stays responsive, colouring falls back to plain text if the budget is exceeded, and nothing panics

#### Scenario: Failed save cleans up
- **WHEN** a save fails after the temporary sibling was created
- **THEN** the temporary file is removed and the original file is unchanged

#### Scenario: Temp file permissions
- **WHEN** a local file is saved through a temporary sibling
- **THEN** the temporary file is created owner-only and the final file keeps the original permissions

### Requirement: Archives are untrusted and bounded
Archive indexes and members SHALL be treated as hostile input: at most 1 000 000 entries, 4 096-byte names and 64 path levels per archive; names normalised so that `..`, absolute paths, drive letters and backslashes cannot leave the archive root; control characters shown escaped; every decoder run inside `catch_unwind` with panics turned into errors; decompressed reads bounded by the declared size and the spool cap. Exceeding a limit SHALL fail the mount or the read with an actionable error, never crash or allocate without bound. Spooled data SHALL live only in the owner-only private temporary folder and be removed on unmount and quit.

#### Scenario: Fuzzed archives
- **WHEN** the fuzz corpus (truncated, bit-flipped and oversized-header zip, tar, 7z and ISO files) is mounted and listed
- **THEN** every case returns a listing or an error, none panics, and memory stays under the test's cap

#### Scenario: Million-entry archive
- **WHEN** a zip declares 5 000 000 entries
- **THEN** mounting stops with "too many entries (limit 1 000 000)" without reading them all

### Requirement: Split-archive parts are found by name, in one folder
The parts of a split archive SHALL be resolved only from the entered part's own folder on the same backend, by name pattern, capped at 10 000 parts; names or offsets read from archive content SHALL never point the app at other files or folders.

#### Scenario: Hostile volume name in a RAR header
- **WHEN** a RAR volume's header names its next volume `../../etc/passwd`
- **THEN** the app resolves parts only from the folder listing and reports a missing part instead of reading that path

### Requirement: Nothing inside an archive is executed
A program inside an archive SHALL NOT be run: `file.open` in run mode SHALL be refused for archive locations, and opening a member with its default application SHALL extract it to the owner-only private temporary folder as a non-executable file first.

#### Scenario: Run an exe from a zip
- **WHEN** `file.open` with `mode: "run"` and `confirm: true` is dispatched for `tools.zip/setup.exe`
- **THEN** it returns `Err` and no process starts

### Requirement: Archive passwords never persist
Archive passwords, for reading and for creating or re-encrypting archives, SHALL be held in memory only while needed (reading: while the archive is mounted; creating: for the job), zeroised on unmount, job end and quit, and never written to disk, logs, notices, `Display` output, command history, workspaces or the diagnostic log. New encryption SHALL default to AES-256; weaker ZipCrypto SHALL only be used when the user explicitly chooses it.

#### Scenario: Password not in the workspace
- **WHEN** a workspace is saved while an encrypted zip is open with its password entered
- **THEN** the workspace file contains the archive's location but no password, and reopening asks for the password again

### Requirement: The RAR helper runs a fixed program with an argument array
The RAR helper SHALL run only 7-Zip or unrar from the found or configured path, with a fixed argument array where the archive path and member name are single arguments after `--`, without a shell, with a timeout and a cap on output size. Member names from the tool's output SHALL be parsed as untrusted text with the archive limits. A password for an encrypted RAR SHALL be passed only to that child process (`-p`), which the password prompt SHALL state.

#### Scenario: Hostile member name
- **WHEN** a RAR contains a member named `a; rm -rf ~` or `-o+ x`
- **THEN** it is listed as a name, and reading it passes it as a single argument after `--` with no effect beyond reading that member

### Requirement: Console entries never carry secrets
Console text and detail SHALL be redacted before storage: passwords, passphrases, tokens, private-key material and credentials inside URLs (`scheme://user:secret@host`) SHALL NOT appear, whatever the source. The Console SHALL NOT be persisted automatically and a saved file SHALL be created owner-only (`0600`).

#### Scenario: URL with credentials
- **WHEN** a failing connection's error text contains `sftp://me:hunter2@host/`
- **THEN** the entry shows `sftp://me:*******@host/` (the password masked) and `hunter2` appears nowhere in the Console or in a saved export

### Requirement: Git writes are credential-free and injection-safe
The app SHALL run git write operations only as argument vectors with user paths after `--`, SHALL reject paths outside the repository root, containing NUL, or beyond length/count caps, SHALL set `GIT_TERMINAL_PROMPT=0`, and SHALL NOT read, store, log or pass credentials (authentication is left to git's own credential helpers and agents). Captured git output shown in the pane or Console SHALL pass through the Console redaction.

#### Scenario: Remote URL with a token
- **WHEN** a push fails and git's stderr contains `https://user:token@host/repo.git`
- **THEN** the pane and the Console show the URL with the secret replaced and the token appears nowhere

### Requirement: RTF documents are inert and bounded
An RTF document SHALL be treated as untrusted data. Embedded OLE objects (`\object`, `\objdata`), embedded fonts, macros and field codes other than `HYPERLINK` (such as `INCLUDEPICTURE`, `INCLUDETEXT`, `DDE`, `DDEAUTO`) SHALL never be run, loaded, opened or fetched; at most their result text (`\fldrslt`) is shown. Linked pictures and any URL or path in the document SHALL NOT cause a file or network access; a hyperlink opens only on an explicit click and only through the same link handling as Markdown. Reading SHALL use the limits of `rtf-preview` and SHALL run on the preview worker, picture decoding on the bounded image pool inside `catch_unwind`, so a hostile file can neither block the interface nor exhaust memory.

#### Scenario: A field that would load a remote picture
- **WHEN** an RTF contains `{\field{\*\fldinst INCLUDEPICTURE "http://example.test/x.png" \d}{\fldrslt picture}}`
- **THEN** no network or file access happens and only the result text is shown

#### Scenario: An embedded OLE object
- **WHEN** an RTF holds an `\object` group with `\objdata`
- **THEN** the object is neither decoded nor started; its `\result` picture or text is shown when present, otherwise nothing

#### Scenario: Oversized picture data
- **WHEN** a `\pict` claims a 100 000 × 100 000 bitmap or holds more than the image byte limit
- **THEN** a placeholder is shown, the rest of the document is unaffected, and memory use stays within the image cache limit

### Requirement: .gitignore edits stay inside the repository
Adding a path to a `.gitignore` from the Git pane SHALL only write a regular `.gitignore` file inside the repository: a `.gitignore` that is a symbolic link SHALL NOT be written through, one over 1 MiB SHALL be left alone, the path SHALL pass the repository path checks (no absolute paths, no `..`, no NUL), and a name with a line break SHALL be refused so it cannot add a second rule. Glob and comment characters in names SHALL be escaped so a name matches only itself.

#### Scenario: Linked .gitignore
- **WHEN** the repository's `.gitignore` is a link to a file outside it and the user ignores `a.txt`
- **THEN** the action fails with an error and the linked file is unchanged

### Requirement: Access checks never modify and parse bounded
Access probes SHALL NOT create, truncate, write or change the times of any item. The Windows DACL parser SHALL be safe code that bounds-checks every offset and size, keeps at most 64 entries and rejects malformed descriptors with an error instead of a panic.

#### Scenario: Hostile descriptor
- **WHEN** the parser is given truncated, oversized or self-overlapping descriptors and ACEs
- **THEN** it returns an error or a capped list and never panics

### Requirement: Elevated owner and permission changes
Elevation SHALL happen only after the user chooses it for one apply, only on local Linux and macOS, and SHALL run exactly one fixed program (`/usr/bin/pkexec` with `/usr/bin/chown` or `/usr/bin/chmod`; on macOS `/usr/bin/osascript` with a fixed script) with numeric ids, an absolute canonical path and `--` before it, never through a shell string built from input. The app SHALL NOT see, store or cache the administrator password or the elevated session. Changing the owner away from the current user SHALL ask for confirmation.

#### Scenario: Hostile file name
- **WHEN** an elevated change is prepared for a file named `x; rm -rf ~ $(id) "quote` or starting with `-`
- **THEN** the program receives the name as one argument after `--` and nothing else is run

### Requirement: Direct mDNS answers are bounded and on-link
The parser for direct mDNS answers SHALL be safe code that reads every field with bounds checks, accepts at most 9000 bytes and 64 records, limits names to 255 bytes and 128 labels, follows at most 32 compression pointers and only backwards, and skips unknown record types by their length. It SHALL ignore replies whose id does not match the query, that are not responses, that do not come from port 5353, or whose sender is outside the receiving interface's subnet. Names from answers SHALL be sanitised and capped like other discovered names.

#### Scenario: Hostile reply
- **WHEN** a reply has a compression loop, a forward pointer, an over-long name, a record length past the end, or 10 000 records
- **THEN** the parser returns an error or a capped list and never panics or loops

#### Scenario: Off-link or spoofed sender
- **WHEN** a reply arrives from an address outside the interface's subnet, from a port other than 5353, or with another query id
- **THEN** it is ignored

### Requirement: Elevated Windows network changes are fixed and scoped
The Windows firewall and network-profile changes SHALL run only after the user presses the suggestion card's button (and, for making a network private, confirms) and approves the Windows administrator prompt; nothing SHALL be elevated by detection, a refresh or start-up. Each elevated script SHALL be fixed text with exactly one inserted value: the interface index as a number, or the program's own path from the operating system as a single-quoted literal, passed encoded. The non-elevated read of profiles and firewall rules SHALL be fixed text that receives the program's path only through an environment variable, and its output SHALL be size- and count-capped and parsed as untrusted. Network names, rule names, command parameters and anything from the network SHALL never be inserted into a script. Making a network private SHALL change only that interface's profile, and only if it is still Public and not managed by the organisation. Allowing on private networks SHALL change only this program's inbound local-store rules, and only their Private profile. Error messages SHALL NOT include script text.

#### Scenario: Hostile network name
- **WHEN** the Wi-Fi network is named `x'; Remove-Item -Recurse C:\ #` or contains control or bidi characters
- **THEN** the card shows a sanitised name and the elevated script receives only the interface index

#### Scenario: Hostile install path
- **WHEN** the program runs from a path containing `'`, `;`, `$(…)` or backticks
- **THEN** the elevated script receives the path as one literal string and runs nothing else, and the rule read receives it only through its environment

#### Scenario: Hostile rule output
- **WHEN** the rule read returns oversized output, hundreds of rules, wrong types or rule names with control characters
- **THEN** it is capped or skipped, nothing is shown from rule names, and the verdict falls back to "may be blocking"

#### Scenario: Command parameters
- **WHEN** a firewall command is dispatched with parameters such as an interface index, a path or a rule name
- **THEN** it returns an error and changes nothing

### Requirement: File property extraction is bounded and inert
Reading properties for Details columns (EXIF, image dimensions, audio tags and duration, PDF info, folder item counts) SHALL treat every file as hostile input. Each extraction SHALL be bounded: EXIF and image headers SHALL read at most 512 KiB from the start of the file and decode no pixels; the audio probe SHALL read only container headers and tags (tag data capped at 64 KiB, cover art skipped), SHALL decode no audio and SHALL never start an external program; PDF info SHALL be read only from files of at most 32 MiB. Reads SHALL run on a dedicated pool of two workers with a queue of at most 256 requests, and requests for folders no pane shows any more SHALL be dropped before they run; folder item counts SHALL stop at 100 000 entries and show `100 000+`. Parsers SHALL NOT panic on malformed input; a parse failure leaves the cell empty. Every extracted string SHALL be capped (256 characters), stripped of control and bidirectional-override characters before display, and SHALL never be interpreted (no markup, links or paths are followed). Extraction SHALL only read files the user can already list, SHALL not follow symlinks out of the folder for content reads beyond what opening the file does, and SHALL never write anything (no cache files beside the user's files). Owner/group name lookups SHALL use bounded, cached system calls and SHALL never spawn a program.

#### Scenario: Malformed EXIF
- **WHEN** a JPEG's EXIF block declares an IFD offset beyond the file and a 4 GiB tag count
- **THEN** extraction stops within its byte and time budget, the cells stay empty, and the app keeps running

#### Scenario: A hostile camera model string
- **WHEN** a photo's Model tag holds 10 000 characters including a right-to-left override and newlines
- **THEN** the cell shows at most 256 characters without the control or override characters

#### Scenario: Hostile EXIF and image headers
- **WHEN** a folder holds files whose EXIF loops back on itself, nests 4 000 pointers, overflows count × size, or whose PNG/GIF/TIFF/HEIF headers claim gigapixel sizes or 4 GiB boxes
- **THEN** every reader returns within its budget without panicking, unreadable values stay empty, and no pixels are decoded

#### Scenario: A huge folder for Items
- **WHEN** the Items column is shown for a folder containing 2 million entries
- **THEN** counting stops at 100 000 and the cell reads `100 000+`

### Requirement: Nothing hides from the listing and nothing acts on the wrong path
A file SHALL NOT be left out of a local listing because of its name. A row flagged unusable SHALL have no context menu, SHALL NOT start a drag or accept a drop, SHALL NOT be previewed or have its contents read for columns, and SHALL be left out of the targets of every selection-based command; opening it SHALL put an explanation in the message log, and its tooltip SHALL say that it cannot be opened, copied or changed here and should be renamed from a terminal.

#### Scenario: A selection with an unusable row
- **WHEN** `ok.txt` and a file named with a line break are selected and Copy Path runs
- **THEN** only `ok.txt`'s path is copied

#### Scenario: Opening an unusable row
- **WHEN** the user double-clicks a row whose name is not valid UTF-8
- **THEN** nothing is opened and the message log explains that the name is not valid text

