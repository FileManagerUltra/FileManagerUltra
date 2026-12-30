# Development

## Prerequisites

- Rust stable via [rustup](https://rustup.rs) (`cargo 1.99+`). The workspace uses edition 2024.
- Linux audio output (`fm-media`, `cpal`) requires `pkg-config` and ALSA development headers: `sudo apt install pkg-config libasound2-dev`. This is an approved exception to the no-system-build-dependencies rule; the windowing stack itself needs no development packages. Windows and macOS use their native audio APIs.
- Linux audio runtime: `libasound2` (or `libasound2t64` on newer distributions), plus the desktop's ALSA output or PipeWire/PulseAudio ALSA compatibility plugin. A missing output device is reported rather than crashing. The `.deb` declares `libc6 (>= 2.35), libgcc-s1, libasound2t64 | libasound2` (`DEB_DEPENDS` in `xtask/src/brand.rs`; keep it in step with `readelf -d` on the release binary); the AppImage leaves `libasound.so.2` to the host, as the AppImage excludelist does.
- Windows: the MSVC Build Tools (C++ workload), also for the tree-sitter grammars. NASM is optional: `aws-lc-sys` (TLS crypto) assembles with [NASM](https://www.nasm.us) when it is on `PATH`, and otherwise falls back to the assembled objects that ship with the crate, because `.cargo/config.toml` sets `AWS_LC_SYS_PREBUILT_NASM=1` (without it, a clean build on a machine without NASM stops with "NASM command not found"). Set the variable to `0` in the environment to require NASM.
- A display is required to **run** the app (Wayland or X11). CI and headless work use the test/snapshot paths that never open a window.
- Linux runtime packages for the window itself: `libxkbcommon0`, `libwayland-client0`, `libGL.so.1`, `libEGL.so.1` — present on a normal desktop install; a bare server may need them (`sudo apt install libxkbcommon0 libgl1 libegl1`).

## Media playback

Single-file audio previews offer Play/Pause, seek, volume and mute, with tags and
cover art when present. Preferences > Content > Audio can enable autoplay (off by
default). Playback stops when the preview selection changes or its pane closes.
Video previews play with sound and offer volume/mute controls. Video autoplay is
on by default and can be disabled in Preferences > Content > Playback. Without an
audio device, video plays silently with a hint. Audio formats Symphonia cannot
decode (WMA, Opus, APE, AC-3…) and all video need ffmpeg. Installers do not bundle ffmpeg or ffprobe; Windows builds download a pinned, hash-verified copy from Preferences > Media (see "Managed
tools" in `docs/architecture.md`; to bump the pin edit `Pin::WINDOWS` in
`crates/engine/src/ffmpeg_install.rs`: URL, size and the SHA-256 published by the
build's author, then run the ignored `real_pin_archive_installs` test with
`FM_FFMPEG_ARCHIVE=<zip>`); elsewhere they must be installed separately.

Playback smoke checks (Linux, Windows and macOS): preview a video with speech,
check picture/sound alignment, pause/resume, seek and adjust volume/mute. Browse
to another file, close/switch the Content pane, switch workspaces and quit while
playing; sound must stop and no ffmpeg child should remain. Check an audio-only
file with autoplay off/on, a silent video, a delayed soundtrack and a machine
without an output device (silent video plus hint, actionable error for audio).

Hardware decoding (Preferences > Media > Playback, on by default): play a video and
open the player menu; it says "Decoding: hardware (VA-API / Direct3D 11 /
VideoToolbox)" where the GPU decodes, otherwise "Decoding: software" with no error.
Switch the preference off and on during playback: the video restarts in the chosen
mode. On Linux without a working VA-API driver, playback must start normally in
software. Picture subtitles: play a Blu-ray rip (PGS) or DVD/`.iso` (VobSub), pick
the "(picture)" track under Subtitles and check timing, then change Size and Distance
from bottom in Preferences > Media while it plays; audio must not stutter and the
picture subtitles must follow within a second. Seek into the middle of a line: it is
shown. Interlaced video: play a DVD (or a TV recording) with fast motion; moving edges
show no comb lines in the player, the poster and the folder thumbnail.
Drag a file that is already in the playlist onto the player: no duplicate row
appears, its row is selected and it plays; dropping the playing file keeps playing.

## Everyday commands

```sh
cargo run -p fm-app                 # run the desktop app
cargo xtask desktop-install         # Linux: register this build's launcher and dock icon
cargo test  --workspace              # the suite
cargo test  -p fm-ops                # one crate
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo fmt --all -- --check
cargo xtask layers                   # layering enforcement (fails on a bad dependency)
cargo xtask brand-check              # no hard-coded product name outside brand/
cargo deny check                     # licences, advisories, sources (deny.toml)
cargo machete crates apps xtask      # unused dependencies
cargo xtask ci                       # everything CI runs, locally
cargo xtask hooks                    # once per clone: git hooks (see below)
cargo xtask mess                     # report-only: longest/most complex functions
```

## Quality gate: CI and git hooks

`.github/workflows/ci.yml` runs on every push to `main` and every pull request
(Dependabot's too): format, clippy with warnings denied (Linux, plus Windows and macOS
for platform-only code), layers, branding, `cargo deny`, `cargo machete`, the tests and a
release-profile check of the app (code behind debug assertions breaks only there).
Pixel snapshots and the mess report are informational there. `cargo xtask ci` runs the
same gate locally, except that release check; it needs `cargo install cargo-deny cargo-machete --locked`.

Beyond the panic bans, clippy denies unchecked indexing (`v[i]`, `&s[a..b]`) and byte
slicing of `str`, because filenames, listings and documents are hostile input (golden
rules 1 and 8): use `get()`, `split_once`, `strip_prefix`, slice patterns or iterators.
Test functions keep `[i]` (`clippy.toml`); test helpers outside `#[test]` do not.
`deny.toml` allows permissive licences only; a new licence or an ignored advisory needs
a scoped entry with its reason.

Run `cargo xtask hooks` once per clone. It sets `core.hooksPath` to `.githooks/`, whose
scripts call `cargo xtask hook <name>`:

- **pre-commit** (seconds): `cargo fmt --check`, `cargo xtask layers`, `brand-check`.
- **pre-push** (a minute or more): workspace clippy (`CARGO_BUILD_JOBS=2` unless set),
  then `cargo deny` and `cargo machete` when installed.

Skip a hook once with `--no-verify`; remove them with `cargo xtask hooks uninstall`.
Tests are not in the hooks: run them per crate while working, and CI runs them all.

Faster inner loop: `cargo nextest run` if `cargo install cargo-nextest` is available; while iterating use `cargo test -p <crate> --lib --tests` to skip examples/doctests.

For dependency/dead-code cleanup, check source, tests and platform-specific
configuration before removing a dependency. Some dependencies intentionally
enable transitive features (for example `winit`'s Wayland title bar support).
Run Clippy with `--workspace --all-targets --all-features` to cover optional test
helpers too; public APIs still need a separate caller search because Rust's
dead-code lint does not flag exported, unused APIs.

On memory-constrained desktops, limit compilation and test concurrency:

```sh
CARGO_BUILD_JOBS=1 cargo build -p fm-app
CARGO_BUILD_JOBS=1 cargo test -p fm-engine -- --test-threads=1
```

Avoid simultaneous builds. On Linux, programs launched from the embedded terminal
share the application's systemd scope. Memory pressure from a Cargo build can
therefore cause the desktop's OOM manager to kill the whole scope and attribute
the notification to the file manager, not just the compiler.

Development builds keep line-table debug information (`debug = 1`) rather than
full variable/type information to reduce build-artifact size. Use
`CARGO_PROFILE_DEV_DEBUG=2` when full debugger inspection is needed.
Cargo output lives under `target/`; `cargo clean` removes it, including the
binary used by the development desktop launcher, so rebuild before launching
again. Remove unused agent-specific target directories after their work ends.
Keep `crates/ui/tests/snapshots/`: these are test baselines, not disposable
screenshots.

Use your own target dir when working in parallel with another agent:

```sh
CARGO_TARGET_DIR=target/agent-<name> cargo test -p fm-engine
```

## Updating dependencies

Every external crate is declared once, in `[workspace.dependencies]` of the root
`Cargo.toml`; member crates use `name.workspace = true`. Keep it that way so a bump is
one line.

- Dependabot (`.github/dependabot.yml`) opens weekly PRs: minor/patch bumps grouped per
  ecosystem (Cargo, GitHub Actions), majors separately. The `ci` workflow checks each
  PR; start the Windows workflow on the branch too for a full Windows test run.
- By hand: `cargo update` moves `Cargo.lock` to the newest semver-compatible versions;
  `cargo update -p <crate>` updates one. A major bump means editing the version in the
  root `Cargo.toml`, then `cargo check`.
- The vendored crates (`sspi`, `vt100`, `egui-winit`, `russh-sftp`, patched in `[patch.crates-io]`)
  are excluded from Dependabot: re-vendor and re-diff them as `vendor/FM-VENDORED.md`
  describes.

## Rust toolchain

`rust-toolchain.toml` pins one Rust version (with clippy and rustfmt) for every machine
and CI job; `rustup` installs it on the first `cargo` call. A new stable release brings
new clippy lints, so the pin keeps the gate from failing overnight and keeps Linux,
Windows and CI in agreement. To bump it, change `channel`, run the workspace clippy and
tests (expect a full rebuild), fix what the new lints report, and commit the bump on its
own. `rust-version` in `Cargo.toml` is the minimum supported version and moves
separately.

## Layout of the tree

See `AGENTS.md` §2. `docs/architecture.md` explains why each crate exists and how data flows.

## Platform notes

- **Application artwork**: the yellow/blue split-folder masters live in
  `crates/brand/assets/logo.svg` (flat Linux), `logo-windows.svg` (shaded), and
  `logo-macos.svg` (rounded tile). After editing them, run
  `python3 crates/brand/assets/generate-icons.py` with Inkscape and ImageMagick
  (`magick`) installed. This regenerates all three 256 px runtime/About PNGs,
  packaging PNG/SVG, the six-size Windows ICO and standard/Retina macOS ICNS.
  These tools are only required for artwork changes, not normal builds.
  `cargo test -p fm-brand` checks asset dimensions and container representations.

- **Linux development icon**: `cargo run` sets the window icon but does not install
  an icon-theme entry or desktop launcher. GNOME/Wayland docks need those to show
  the application icon. Run `cargo xtask desktop-install` once, then restart the
  app and re-pin any old generic dock shortcut. It writes
  `$XDG_DATA_HOME/applications/<slug>.desktop` and
  `$XDG_DATA_HOME/icons/hicolor/256x256/apps/<slug>.png` (default data directory:
  `~/.local/share`). The launcher points at the binary alongside the running
  xtask, normally `target/debug/<executable>`; re-run after moving the checkout
  or switching the Cargo target/profile. No root privileges are needed. To undo,
  remove those two files. An installed package supplies its own desktop entry.

- **Windows upgrade icons**: the executable and NSIS installer both embed the
  branded ICO. Interactive installers notify Explorer to refresh its icon cache
  when the installer closes. Windows can still retain an old icon in a pinned
  shortcut: unpin the old entry, start the installed app from Start, and pin it
  again. Check a fresh desktop shortcut too. The installer does not restart
  Explorer or delete user shortcuts/cache files. Verify upgrades on Windows;
  config tests on Linux cannot confirm Explorer's cache behavior.

- **Dragging files out** to other apps (`fm-dragout`, XDND source) works on X11 targets (XDND) and on native Wayland (`fm-wayland`, `wl_data_source`). Wayland sessions run natively by default; `FM_X11=1` forces XWayland. On Windows, `fm-winout` starts an OLE drag (`DoDragDrop` with the shell's file data object); macOS: not implemented.
- **Wayland**: file drops from other applications are received by `fm-wayland` (winit 0.30 cannot); in-app pane-to-pane drag & drop is unaffected, and pasting paths from the clipboard always works. See `docs/architecture.md` §11.

The main window saves its normal size, position and maximized state about a second
after they stop changing (and on exit) and restores them on launch, re-asserting the
position for the first moments in case the window manager places the window itself. Positions on disconnected monitors are not restored.
Native Wayland controls placement in the compositor, so only size/maximized state
can be restored there; X11/XWayland, Windows and macOS also restore position.
- **Network discovery** (manual smoke; multicast cannot run in CI): File ▸ Network should list Samba/NAS hosts (mDNS) and Windows PCs (WS-Discovery) within ~5 s; opening one asks for credentials in a popup, a wrong password reopens it with an error, and `Remember until you quit` reconnects silently. VLANs/VPNs may hide hosts; use the Network pane's Connect… button (or File ▸ Connect to SMB Server…) as the fallback.
- **Discovery behind a firewall (Windows)**: on a Wi-Fi Windows marks Public, with the app not allowed on Public networks, File ▸ Network still lists mDNS hosts by name within ~2 s (direct questions; again every 30 s while the folder is shown). After two rounds the Activity panel opens with a Suggestion card that names the network and offers *Make this network private…*: the confirmation warns, *Make Private* brings up Windows' administrator prompt; declining it says so and changes nothing; approving it makes the network Private and the card goes away. On a Private network where the app is blocked the card offers *Allow on private networks* instead. *Not now* hides it until the app restarts. Where the app's rules already allow it (the usual case after Windows' first-run firewall prompt), no card appears and the Console (network source) says announcements are missing for another reason. Check that Narrator/NVDA announces the card when it appears and reads the dialog's question and warning.
- **Manual SMB host**: Host accepts `nas`, an IP address, or a UNC server name
  such as `\\192.168.0.50` (an optional final backslash is allowed). Enter the
  share separately in Share; a complete `\\server\share` path is not a host name.
- **SMB**: pure Rust on every OS, no system libraries. The `fm-fs-smb` integration tests start `dperson/samba` in Docker and skip themselves when Docker or the image is missing.
- **macOS**: local roots are `/` and `/Volumes`.
- **Trash**: only local paths can be trashed (SMB/SFTP report `Unsupported`; permanent delete is always an explicit command). Undoing a trash restores via `trash::os_limited`, available on Linux and Windows; on macOS the `trash` crate cannot restore, so undo-delete is unavailable there (undo of rename/move/create still works).

## Adding tests

- Backend behaviour → `crates/fs-*/tests/` against `tempfile` tempdirs.
- Anything with side effects on a tree → `fm-testkit`'s in-memory `Vfs` (fast, no disk), including `hostile_tree()` for adversarial fixtures.
- Commands → fuzzed inside `crates/engine/src/commands.rs`: every command × empty/wrong-typed/oversized/deep params → `Ok`/`Err`, never panic.
- UI widgets → headless `egui::Context::run_ui` renders in `crates/ui/src/*` unit tests, plus hostile end-to-end renders in `crates/ui/tests/hostile.rs`.
- UI snapshots → `egui_kittest` image snapshots in `crates/ui/tests/snapshots.rs`, committed under `crates/ui/tests/snapshots/`.

## Updating UI snapshots

Snapshots need a GPU (or CPU) adapter for `wgpu`; on machines without one the
snapshot tests **skip themselves** (they print a note and pass) so headless CI
stays green. To (re)generate or verify:

```sh
cargo test -p fm-ui --test snapshots                      # verify against committed PNGs
UPDATE_SNAPSHOTS=1 cargo test -p fm-ui --test snapshots   # rewrite the committed PNGs
```

Commit the updated PNGs together with the change that altered the pixels.
Snapshot fixtures use a fixed mtime and synthesized error messages so the
images are machine-independent.

## Running the real window (manual smoke)

In the file tree, clicking a folder name opens it and expands it; repeated or
double clicks on the name never collapse it. Click the disclosure arrow to
expand/collapse without changing the listing. Right/Left keyboard behavior is
unchanged.

The windowed launch is `#[ignore]`d in CI. Run it by hand:

```sh
cargo test -p fm-app -- --ignored window_launches_and_closes --nocapture
cargo run -p fm-app   # or the installed binary name from fm_brand::EXECUTABLE
```

Manual checklist:

Preferences: select General, Appearance, Files, Copy and move, Content, Terminal, Connections,
Workspaces, Keyboard shortcuts and Advanced in the left topic column; only that topic's controls appear on the right.
Keyboard shortcuts is a grouped read-only reference, searchable by action, key or
context; check pane-local keys, aliases and focus-dependent meanings without
changing settings or bindings.
With a Content pane focused, Ctrl+0 (Cmd+0 on macOS) resets its zoom rather than
switching to workspace 10; Ctrl+1..9 still switch tabs. In Files, Ctrl+0
continues to select workspace 10. Ctrl+Shift+1..9 work the same as Ctrl+1..9
(the digit key counts, not the character it types); Ctrl+Shift+0 is Zoom Reset.
Ctrl+Tab switches workspace tabs, a focused terminal included, in
most-recently-used order by default (hold Ctrl and press Tab again to go further
back, Shift+Tab to step back) or tab order (Preferences › Workspaces).
Ctrl+Shift+Tab outside such a walk opens the Pane Switcher (`pane.switcher`):
letters open a new pane of a kind, digits switch workspace, `W`/`+` adds one; it
owns every key while open. Dialogs, text fields and terminals otherwise keep
their keyboard ownership.
Terminal scrolling: run `seq 1 100000` in a terminal pane. A thin bar appears on the
right edge; drag its handle and click the track (no selection change, also inside an
app that reports the mouse). Mouse wheel scrolls 3 lines per notch (quick turns
accelerate; Preferences › Terminal sets speed and acceleration); a precision touchpad
follows the fingers pixel by pixel. Drag a selection past the top or bottom edge,
holding the pointer still or outside the window: it scrolls faster the further you go.
`vim`, `less` and `mc` (hold Shift to select) show no bar. With Orca (Linux; Narrator on
Windows and VoiceOver on macOS when available) the bar is announced as "Terminal
history" with a position, and Page Up/Down on it scrolls. On Windows 11 also try a
notched wheel, a precision touchpad, a high-resolution wheel, 125 %/150 % display
scaling (no seams between rows while scrolling), and PowerShell and cmd with long output.
Check proportional typography, left-aligned navigation and flat, divider-separated sections
with aligned controls; the file listing keeps its existing typography. Connections separates SMB
security, remote timing and a bordered trusted-host list with aligned Forget buttons.
Theme, density, sizes, dates, shell, accent and subtitle choices are choice rows: one Tab
stop each, arrows (and Home/End) pick an option and apply it. Keyboard-only walk: opening
Preferences focuses the selected topic; Tab goes through that topic's controls to Close and
back to the topic list (Shift+Tab the other way) and never reaches the panes behind; Up/Down
in the topic list and Ctrl+Tab / Ctrl+Shift+Tab (or Ctrl+PageDown/PageUp) anywhere change
topic. The focused control has an accent ring after a key press (none after a click) and
scrolls into view. Esc closes an open dropdown first, then leaves a text field, then closes
the window. Changes apply immediately; Close/Escape and
reopening retain the topic. Shrink the window to check independent scrolling and that Close
remains accessible; verify both themes.

All dialogs follow [the dialog style guide](style-guide.md). Drag title bars and
check that the position stays put on subsequent frames. Check the title-bar close
button in file-operation confirmations, unsaved-workspace prompts, remote login /
host-key prompts, the key-file picker, Properties, Find Files, Open With, log time
range, Jobs and About. Closing must cancel/dismiss, never approve. The key picker
closes independently; hiding Jobs must not cancel work and its indicator reopens it.

Multi-file log preview: select several logs, open Filter, and use Refresh (in place of
Live tail) after appending to the files. It reloads all selected sources even before a
change notification; filters, ordering and expanded-record settings remain applied.
Single-file logs still offer Live tail.

Preferences > Content also sets Live tail's polling interval (100..60000 ms, default
500) and initial log tail (1..64 MiB, default 8). Unlimited initial tail removes that
window preference, not safety limits: at most 64 MiB for a single log or 32 MiB shared
across selected files, with existing parser/time limits. Larger files still start at
the tail. Interval changes reschedule active polling; initial size applies on next open
or reload. Hover Live tail for delta-transfer and marker behavior.

File-column resizing: Size, Modified and Type start fitted to content; Name takes spare
space. Drag a header divider back and forth, including beyond a width limit: it should
track the pointer and redistribute neighboring space. Double-click it to fit the column
to its right. Shrink and expand a pane: details compress smoothly, text never overlaps,
and preferred widths return. Save/reload a workspace to verify manual widths and fit
choices persist. Check both themes and application zoom.

1. Window opens with the product name from `fm-brand` in the title bar.
No, titlebar is empty

2. Menu bar shows File / Panes / View / Help; `Ctrl+Q` quits, `Ctrl+Shift+T` toggles dark ↔ light.
Yes, works as expected

3. View → Theme → System follows the OS setting (toggle the OS theme and watch the window).
No, system does behave different to dark or light, but my system is set to dark and I would expect dark. I only see the menubar and the status bar go dark.

4. One pane shows a tree (left) and a virtualized listing (right); the line below it shows the item count, the selection and the free space, and has the button (also `F9`) that hides the tree. Click a folder in the path to go there; `Ctrl+L` types a path.
Yes works

5. Panes → Split Horizontally/Vertically creates a second pane; click focuses a pane (accent ring), `Tab` swaps with the previous pane, `Panes → Close` removes it.
Everything works except Tab, this tabs through menu items, then direcotries in tree, then items in the file pane

6. Click a sort header to re-sort in place; `Ctrl+H`, View → Show Hidden Files or the status-bar button toggles hidden files (hidden by default).
Works, but size column is overflowed by date column, no clear column distinctions/boundaries.


7. `Backspace` goes up, `Alt+Left`/`Alt+Right` walk history, `Ctrl+R` refreshes; double-click or `Enter` opens a directory.
Works

8. Help → About opens a dialog with name, version and organisation; closing it does not quit.
Works, but it would be nice to have the dialog centered in the view window

9. Quit; `prefs.toml` appears in the config directory (see below) with mode `0600`.
Correct

### File operations & drag and drop (change 3)

Use a scratch directory with a few files, a subfolder and one name that exists in two places. Split into two panes.

1. Drag a file from one pane onto a folder row in the other: accent outline + `Move 1 item` (same device) or `Copy 1 item`. Hold Ctrl → `Copy`, Shift → `Move`, Ctrl+Shift or dropping a folder onto itself → no-drop cursor. Escape cancels the drag.
2. Select several files, drag one of them: the badge counts the whole selection. Drag a tree node onto the other pane's listing background.
3. `F5` / `F6` copy / move to the other pane; with a single pane a destination dialog asks. Same-named file: the conflict dialog offers Overwrite / Keep both / Skip / Cancel + Apply to all; Escape cancels.
4. `Shift+F7` new empty file (never overwrites); `Ctrl+,` opens Preferences (theme, re-target links on copy); copying a tree with absolute in-tree symlinks (e.g. `node_modules/.bin`) recreates them as links.
4. `F7` new folder (invalid or duplicate name shows the error and disables OK); `F2` rename.
5. `F8` moves to the OS trash, `Shift+Delete` asks for confirmation; `Ctrl+Z` undoes the last copy / move / rename / trash (macOS cannot restore from the trash — an error is shown).
6. A large copy shows progress in the status bar and Activity panel; Cancel stops it and leaves no partial files. Failures list per item and can be dismissed. Command errors and warnings open the Activity panel for 5 seconds, then close it; the icon at the bottom right of the status bar reopens it with the recent messages, and Clear empties the list.
7. Drop files from the OS file manager onto a pane: they are copied into that pane's directory.


### Pane types & arrangement (changes `pane-types`, `pane-arrange`)

1. Pane header, right side: the type button (Files / Terminal / Content; Sftp and Network show "(soon)"). Switching a pane with a running foreground job asks "End running process?".
2. Terminal: shell prompt in the pane's directory; `top`/`vim` redraw; Backspace, Ctrl+C/D/L work; Ctrl+Shift+C/V copy/paste; drag a file from a Files pane (or the OS) onto it to paste its quoted path, and the terminal regains focus. Select output, scroll with the wheel or Shift+PageUp/PageDown, then Shift-click to extend: selection stays anchored to the original text, and copy includes off-screen rows without moving the view. Drag near the top/bottom edge to extend selection with automatic scrolling. Resizing or clearing/evicting history may clear selection. Print long lines mixed with explicit newlines, colours and wide characters, then narrow/widen the pane: normal output and scrollback reflow, hard line breaks remain, and typing continues at the right position. Repeat while scrolled up; the same logical line should remain at the top unless history was evicted (10 000 visual-row cap). Resize `vim`/`top`: alternate-screen content is not reflowed and the app redraws; exit and check the reflowed shell output is restored. In mouse-enabled applications such as `mc` and `btop`, click menus, drag, and scroll the wheel; hold Shift to select text or scroll terminal history instead. After exiting the application, ordinary selection and scrollback work again.
3. `Ctrl+Shift+E` split right, `Ctrl+Shift+O` split down (new pane next to the active one); `Ctrl+Shift+Arrows` resize the nearest divider, `Ctrl+Shift+B` equalize, `Ctrl+Shift+R` rotate, `Ctrl+Shift+X` zoom toggle. All also work with a terminal focused.
5. Content: `Ctrl+Shift+P` opens a new Content pane to the right of the active pane every time (it never closes one; pressed in an editor, the new pane is a live preview of it). Arrow through text, JSON (Pretty button), Markdown, an image, a binary (hex) and a folder; the preview follows the cursor of the last focused Files or Git pane, or pin it to that pane with the pin in its toolbar (hover it to see which pane it shows). A `*.log` switches to Log mode: level/search/time filters, Live tail (menu or toolbar) while another process appends, Mark (`Ctrl+Shift+M`) to drop a divider rule at the current end, folded stack traces, access-log columns. Time offers quick ranges starting the selected interval before Apply time with To left open for new Live tail rows, or custom `YYYY-MM-DD` dates (also calendars) and `HH:MM[:SS]` times in UTC. Check open-ended bounds, invalid/reversed input, Cancel without changes, and Clear keeping other filters; only loaded records are filtered and From does not slide automatically. Video plays with sound when ffmpeg is installed, with metadata and a poster frame before playback.
4. Drag a pane by its outer border (the edge highlights) onto another: the outer quarter of an edge inserts there, the middle swaps; Esc cancels. Terminals keep running through moves. Switch focus repeatedly between panes: only the accent outlines change, never header/body size or content positions, in either theme.
5. Dividers highlight on hover; double-click resets to an equal split. In a Files pane drag the tree divider and the listing header borders (double-click resets).

### View modes and Details columns (change `add-listing-view-modes`)

1. In a Files pane press `Ctrl+F1` (List), `Ctrl+F2` (Regular), `Ctrl+F3` (Details); View → View mode shows these and Thumbnails with a check, and the button at the right end of the column header cycles them or opens a menu. Each pane keeps its own view; save and reopen a workspace and the views come back. Preferences → Files → Default view sets the view of new panes (split one to check).
2. List: names flow top to bottom, then into the next column; the wheel and the thin bar scroll sideways. Arrows move within and across columns, Page Up/Down a screenful of columns, Home/End the ends; long names show in full in a tooltip. The "Sort:" dropdown sets key, direction and Folders first.
3. Details: the default columns are Size, Modified, Type, Permissions, Owner, Group. Right-click the header for the chooser (groups, "Local files only" on content groups, Reset). Presets fill the chooser with a ready set. Drag a header (or use Move left/right in the chooser) to reorder; Escape cancels. View → Density sets the row height of this pane only. Drag a column's left edge to resize, double-click to fit; with many columns the table scrolls sideways while Name stays put.
4. A folder of photos with Date taken / Camera model / Exposure: values fill in shortly after the rows appear (faint dots while reading). Sort by Date taken: the header shows a progress bar, then the list re-sorts once. Music files show artist, album, track and duration; PDFs pages and title. On an SFTP or SMB location these columns stay empty and their header tooltip says they are not available there.

### Thumbnails, opening files, paging (change `thumbnails-and-open`)

1. In a Files pane go to a folder of images and choose View → View mode → Thumbnails. Tiles appear; tick Include subfolders and the pictures of the folders below come in while Stop ends the search; scroll a large folder and confirm the UI never stalls and off-screen tiles are not all decoded.
2. View → Thumbnail Size cycles small → medium → large and the visible tiles re-render. Arrow keys / PageUp / PageDown / Home / End move over the tiles. View → Clear Thumbnail Cache empties it (tiles reload).
3. A folder on a server shows name tiles and says why (no downloads); a phone folder shows the small previews of the phone, HEIC photos included. A file edited on disk shows a regenerated thumbnail.
4. Double-click a document (e.g. a PDF or an image) in a Files pane: it opens in the system default application; the pane does not navigate.
5. Double-click an executable script: a "Run program?" dialog offers *Run* / *Open as document* / *Cancel*; nothing starts until chosen. Cancel leaves the app untouched.
6. A folder still navigates on Enter/double-click. Layout keys in the listing: PageUp/PageDown move a screenful, Shift extends the selection, the view scrolls to the focused row.

### SFTP connections (change `sftp-backend`)

Needs a real OpenSSH server (e.g. `sudo systemctl start sshd`, or `docker run -p 2222:2222 lscr.io/linuxserver/openssh-server`).

1. Pane type selector ▸ SFTP (or File ▸ Connect to Server…): the pane shows the connect form; enter host/port/user/password, Connect. A "Trust this host?" dialog shows the fingerprint (compare with `ssh-keygen -lf /etc/ssh/ssh_host_ed25519_key.pub`); Trust, and the same pane lists the remote folder, with a badge in its header and free space in the line below the list.
2. Reconnect: the second connect does not prompt. Wrong password shows an error and keeps the form; the password is never written to disk (`grep -r` the config dir).
3. Copy/move between a local and the remote pane (F5/F6, drag & drop); cancel a large transfer and confirm no `.part` file remains. Delete/rename/mkdir on the remote.
4. Stop sshd: within ~5 s the pane shows the offline banner, keeps its listing, mutating commands are disabled; restart sshd and click Reconnect.
5. Change the server host key: the connect refuses with the "identity changed" card (remove the entry from `known_hosts.json` by hand to trust the new key).
6. Save a profile ("Save as"), restart the app: it appears in the Profile picker (no password stored). `known_hosts.json` and `prefs.toml` are `0600`.
7. Disconnect (button left of the pane-type dropdown) returns the pane to the home folder. Preferences ▸ SFTP sets poll/timeout/keepalive; Preferences ▸ Trusted hosts forgets a host key (next connect asks again). Typing `sftp://user@host/path` in the location bar opens the connect form. A `.ppk` key shows an "Export OpenSSH key" hint.
8. Also worth a look: View ▸ Zoom In/Out/Reset (Ctrl+Shift +/-/0, remembered), Left on a tree root collapses all, `exit`/Ctrl-D closes a terminal pane, narrow Content toolbar folds into a hamburger, text preview copies without line numbers, Trash pane: expand/open trashed folders and restore inner items.

### Current folder row (change `current-folder-row`)

1. Select folders in the tree: each time the listing opens, its cursor is on the `.` row (nothing selected) and a Content pane following that Files pane shows the folder itself (summary card).
2. Arrow Up from the first entry walks `..` then `.`; Home lands on `.`; Enter/double-click on `.` does nothing. Dragging from `.` starts no drag and `.` is not a drop target.
3. In an empty folder the cursor starts on `.`; Up reaches `..` and stays there across frames. `nav.refresh` leaves the cursor wherever it was.

## Config files

Preferences live in the platform config directory named `fm_brand::APP_DIR_NAME`
(the slug on Linux and macOS, the product name on Windows), file `prefs.toml`:

- Linux: `~/.config/filemanagerultra/prefs.toml`
- macOS: `~/Library/Application Support/filemanagerultra/prefs.toml`
- Windows: `%APPDATA%\FileManagerUltra\config\prefs.toml`

On Windows the cache (thumbnails) and data (managed ffmpeg) folders are in
`%LOCALAPPDATA%\FileManagerUltra\`, the folder the installer also uses, so both
`AppData` folders carry the same name. Folders created by earlier versions as
`filemanagerultra` are renamed at startup (`prefs::fix_app_dir_case`).

The file is created `0600` (directory `0700`) on Unix and contains **only**
non-secret settings (theme, window state, last directory).

Regenerable data lives in the platform **cache** directory instead
(`<cache>/thumbs`, trimmed to 256 MiB on use, files `0600` / directory `0700`
on Unix): deleting it is always safe — thumbnails are rebuilt on demand.

### Workspaces, preview and panes (recent changes)

1. `Ctrl+T` adds a tab, `Ctrl+1..0` switches, `Ctrl+W` closes; a non-auto-save tab with changes prompts Save / Discard / Cancel on close and quit. Restart restores the saved workspaces flagged Open at startup.
Works as expected

2. A terminal pane restored at startup shows a live shell, not a black screen.
Works as expected

3. Folder preview: Total size is human-readable, a recursive scan keeps running in the background with a 1 s refresh and stops when you pick another folder; the list shows subfolders with recursive sizes.
Works as expected

4. Resize the window and drag split handles (also in a 2-over-1 layout): panes fill their slots and each divider moves only its own split. The preview scrolls when short.
Works as expected

5. Thumbnails view: click / Ctrl+click / Shift+click / double-click / Enter / Ctrl+A / drag behave like in the other views, also for files of subfolders with the same name. `F5`, `F6`, `F2`, `F7`, `F8`, `Delete` act on the selection, and the grid updates after the action.
Seems to work, but Ctrl-c ctlv-v, ctrl-x to copy, paste, move a file does not, that should be added.
Double click a folder in the thumbnail view should open that folder (also affects the connected Files panel)
Files panel: Single click on a selected file selects the file, another single click on that file should deselect that file and select the current directory (.)

6. Right-click a row or thumbnail: the same item context menu in both views; entries are greyed when not applicable. **Open in Content Pane** shows the pointed item in an existing Content pane, or creates one to the right when none exists; repeated actions must never close it or add extra panes. Test another previously unfocused Files pane, multiple selected files, a Content pane pinned to another Files pane, and a zoomed Files pane. A thumbnail action selects the item in its connected Files pane, navigating to its parent if needed. Ctrl+Shift+P always opens another Content pane. Right-click blank Files-listing space or `.` for current-folder actions (New Folder, New File, Paste, Refresh, Copy Path/Name, Add Bookmark, Properties). The same folder menu on a tree folder targets that folder without navigating into it; saved-server entries retain their Connect/Edit/Delete menu.
Works as expected

7. Every pane header has a `×` (hidden on the last pane).
8. `Ctrl+C` / `Ctrl+X` / `Ctrl+V` copy, cut and paste files (any view of a Files pane) into the focused folder; Edit menu and context menu show the same entries. Double-clicking a folder tile opens it. Clicking the only selected file again selects `.`.
Works as expected

### SVG preview checks

Select an `.svg` with labels (for example a draw.io export using Helvetica): it shows as a picture over a checkerboard, text included, in both themes. The background dropdown next to 100% switches to White, Black or 50% grey, also from the ☰ menu in a narrow pane, and is remembered after a restart. A folder of `.svg` and `.svgz` files in thumbnail mode shows each drawing over that background; a gzip bomb renamed to `.svgz` is refused quickly without using much memory. In File types, click a pattern and use Up/Down to move the selection (one row per press), Tab/Shift+Tab or Left/Right to switch between the lists, then − removes the selected one. With a Files pane or a thumbnail grid behind Preferences, the arrow keys must not move their cursor. Fit enlarges small icons sharply; 100% shows the declared size. Turn off Preview: the XML source appears without a reload, Pretty and Wrap work, and selecting another file returns to the picture. A broken SVG shows "Cannot draw this SVG" above its source. An SVG with `<image href="/etc/hostname">` draws nothing for that element. Older settings: start with a prefs file from 0.2.1 and check Preferences > Content > File types lists SVG above XML with `*.svg`, and XML no longer has it.

### Content file-filter checks

In Preferences > Content, scroll to File types. In both themes, select Logs, press + and type `*.trace` (Enter) and confirm a selected `.trace` file changes to log preview immediately. Click a pattern twice (or the pencil, or F2) to edit it in place and leave the field to save; Escape cancels the edit without closing Preferences. Select a pattern and press − (or Delete) to drop a name association (unmatched files still use content detection). Add `*.trace` to CSV too and confirm Logs wins; select CSV, press the up arrow and confirm CSV now wins. Try `../*.log` or `a;b` and confirm an inline error preserves the previous setting. Restore default file types, verify every pattern resets, then restart to check persistence. Check custom image extensions in both individual previews and directory thumbnails. HTML/CSV remain text previews.

Focus a long `.txt`/source or `.md` preview, press Ctrl+A then Ctrl+C (Cmd on macOS)
and paste elsewhere: all loaded text, including offscreen rows, should copy without
line numbers. Markdown copies rendered text/code, not source formatting; structured
text copies the current raw/pretty view. Check selected colours in both themes,
Escape/click to resume normal selection, file changes invalidating selection, and
Preferences/text fields retaining their own select-all/copy shortcuts. Truncated
previews copy only their loaded portion.

Markdown document checks: preview `crates/ui/tests/fixtures/markdown.md` and
`markdown-table.md` in dark/light themes. Check real bold and combined emphasis,
strikethrough, preserved hard breaks, nested ordered/bullet lists and read-only
tasks, multi-paragraph/nested quotes, fenced code highlighting and language labels.
Tables must have aligned top edges/shared row heights and continuous borders,
including short symptoms alongside long explanations with inline code. Narrow the
pane: columns retain readable widths and scroll horizontally, never justify letters
or stagger rows. Select/copy includes tasks, nested blocks and tab-separated cells.
Links, raw HTML and image descriptions remain inert, with no external loads.

Mermaid diagram checks: preview `crates/ui/tests/fixtures/mermaid.md` and a real
architecture document with subgraphs and labelled edges, in dark and light and with
a few accents. Labels (also edge labels and subgroup titles) are complete and
unclipped; text is readable on nodes, lines visible on the background. Zoom the
Preview from 50% to 400%: the diagram redraws sharp at each step, never wider than
the column. The broken block shows "Diagram not drawn: …" above the code. Copy on a
diagram copies its source; Copy as image pastes into a word processor or image
editor as an opaque picture (check a dark-theme diagram on a white page); Show source swaps one diagram for its code (Show
diagram swaps back, another file starts drawn); Ctrl+A, Ctrl+C keeps the source as code; Find skips drawn
diagrams and finds text in the broken block; the source view shows everything as
text. Preferences ▸ Content ▸ Draw Mermaid diagrams off shows plain code blocks at
once. A screen reader announces "Mermaid diagram, flowchart".

Preview-only zoom: use the zoom button in the pane header (+ / percentage / −) or focus it and press
Ctrl+= / Ctrl+- / Ctrl+0 (Cmd on macOS; the Ctrl+Shift chords always zoom the whole
app). Verify text/Markdown, raw/pretty, logs, image Fit/Actual, hex, metadata,
folder summaries/thumbnails, mixed selections and video. Content scales between
50% and 400%; the toolbar, other panes and application zoom stay unchanged.
Open Preferences or focus a text field and verify its keyboard ownership.

Interface labels use an unmodified Noto Sans Regular 2.004 (SHA-256
`89c3c497f618fdaa0b2d1e98fef93582f28c71debd2c4a8cdf41f190ced2909d`), distributed with its
OFL copyright/license.

Markdown fonts are unmodified Atkinson Hyperlegible regular/bold from
<https://github.com/google/fonts/tree/main/ofl/atkinsonhyperlegible>, distributed
with their OFL copyright/license. SHA-256: regular
`7fb917c89019896d0b52ee84b7cbb3304c18cb90b19a62f5e32712bd23e97669`,
bold `5a3b0c8cc8ca545155150b4512a1fa248298df121c50d6557e651e61fbdab92f`.

Preferences > Terminal > Scrollback rows accepts 5,000-1,000,000 visual rows
(default 10,000). Change it with a terminal running, then open/restart another:
only new/restarted sessions adopt the new cap. Restart the app to check persistence.
The terminal resize smoke check above uses the configured cap (10,000 by default);
wrapped lines count as multiple rows and large histories consume substantial memory.

Preferences > Appearance / Files / Terminal / Advanced (all through `prefs.set`): pick an accent preset and a custom `#rrggbb` (invalid text is ignored; Default restores the theme colour); switch density and change text size up and down repeatedly (sizes must track the value, not shrink cumulatively). In Files, toggle show-hidden (the same setting as View > Show Hidden Files (remember), which saves it; Ctrl+H and the status-bar button change only the current session), single-click open, size units and date formats (listing, Properties and Search all follow), and turn off the delete/run prompts to confirm they proceed directly. Terminal font size applies to open terminals. In Advanced > Thumbnails check the "Stored in" path, set a parent folder (relative paths and unwritable folders are rejected with the old one kept), press Clear thumbnail cache, and lower the caps; the preview time limit applies to the next render.

### File timestamp timezone checks

File times follow the OS timezone detected at startup, including historical DST
rules; no separate application timezone preference is needed. Restart after
changing the OS timezone. The standard `TZ` environment variable can override
detection when launching the app (for example `TZ=Europe/Amsterdam cargo run -p fm-app`).
Check local and remote listings, Properties and both sides of a copy conflict:
the same instant must show the same local time everywhere and all four date
formats must still work. Compare winter and summer dates and a time near midnight;
sorting must remain chronological. Log source text and UTC log time filters are
unchanged. If detection fails, a notice and stderr diagnostic explain the UTC
fallback.

### Content Find checks

Focus a text, structured or Markdown Content pane and press Ctrl+F (or use Find in
the toolbar/Content menu). Check live match counts, Aa (case), Word and `.*`
(regex), invalid patterns, no matches and clearing the query. Enter/F3 advances;
Shift+Enter/Shift+F3 goes back, wrapping at either end. Confirm off-screen matches
are revealed in both axes, with Wrap off/on and preview zoom changed. Markdown
headings, formatted paragraphs, nested lists/quotes, code and table cells should
highlight; code languages, line numbers and controls should not. Ctrl+A/Ctrl+C
in the field affect only the query; copying document text must not include search
chrome. Escape/Close hides Find. Switch files/raw-pretty modes while searching
and check that stale highlights disappear and counts update.

Find should share the source/title toolbar row, with the filename truncated and
controls in View options when the pane is narrow (zoom is in the pane header).
Logs should show the Filter control, never a duplicate Find button.

Pane zoom: every pane header has a zoom button (magnifier with a plus) left of
the pane type. Click it for + / percentage / − stacked vertically; a click
outside or Escape closes it. Zoom a Files pane (text and rows grow, the header
and other panes do not), a Trash, Network and Media pane, a terminal and a
Preview (same as Ctrl+=). Ctrl+Shift+= / - / 0 zoom the whole app in every pane,
a terminal or Content pane included. While zoomed the button shows
the percentage. Keyboard: Tab to the button, Enter opens, Tab to +, Space zooms,
Escape closes and focus is back on the button. With a screen reader (Orca,
Narrator, VoiceOver) the button reads "Zoom" / "Zoom, 120%" and collapsed or
expanded. Reopen the workspace and check the zoom was kept.

In logs, Ctrl+F opens the existing filter panel and focuses record search;
Escape hides it without clearing filters. Images, videos, binary/folder previews
and multi-file card grids show Find disabled. In Files, Ctrl+F must open Find Files for
the current folder (Ctrl+Shift+F searches all local drives) and typing must
filter the listing; terminal Ctrl+F must reach the running application, and open dialogs
must retain keyboard ownership. Search is loaded-content-only, with at most
10,000 retained matches (`+` indicates more).

### Markdown code-copy checks

Markdown code blocks have a top-right copy icon: 50% opacity at rest, full opacity
on hover/focus. Check fenced/indented code, nested lists/quotes and multi-file
cards at narrow widths and different preview zoom levels. Copy must preserve
the loaded code exactly, omitting language labels and fences. Drag selection and
Ctrl+A/Ctrl+C must never include the copy control or its tooltip.

### Devices and mounted-volume checks

- With no eligible mounted volumes, there is no Devices heading in a Files pane
  or Go menu. Mount a USB stick: within 5 s while focused, its label, path and
  free/total appear. Background polling is 10 s; regaining focus refreshes now.
- Open the row, navigate into subfolders, and copy/drop files onto it. Collapse
  Devices, save a workspace and reopen it: the collapse state survives.
- Mount VeraCrypt externally, including a container on an internal disk. Its
  volume appears even when non-removable; the locked container does not.
  Unsupported Dismount explains that VeraCrypt/OS tools must be used. The app
  never asks for a password or powers off the container's host disk.
- Start a transfer from or to the device and try removal: it must fail before
  moving panes Home. After finishing, Eject/Dismount must move affected panes
  (including parked workspaces) Home and confirm the volume disappears.
- Unplug while browsing: the row disappears and the pane shows unavailable, not
  an empty mount directory. A new copy to that old location is refused until the
  volume reappears. Already-running OS I/O may fail normally.
- Linux requires `udisksctl` for block-device removal (`umount` for network mounts).
  Other mounted partitions prevent whole-disk power-off. macOS currently offers
  volume-only Dismount for identified physical volumes. Windows offers Eject for
  identified removable drive letters; fixed/virtual mappings remain browse-only.
  Test real media and VeraCrypt on each OS before considering the change archived.
- Test both themes, a long/hostile label, a busy mount, a missing tool and a network
  mount with unavailable capacity. Errors must be visible without blocking frames.

## Live directory refresh checks

Run on Linux, macOS and Windows (manual smoke; the OS watchers differ per platform).

- Open a Files pane on a local folder, then create, rename and delete files from
  another program (terminal, Explorer/Finder/file manager). The listing updates
  within ~1 s without Ctrl+R; the selected file stays selected and scroll holds.
- Show the same folder in two panes and in two workspace tabs; change it, then
  navigate one pane away: the other keeps updating. Switch tabs: hidden tabs
  must not keep refreshing (check CPU stays near idle).
- Delete the folder a pane shows (or unplug its volume): the pane shows an error,
  not a stale listing, and recovers when the folder reappears and is retried.
- Run a burst in a shown folder (`for i in $(seq 5000); do touch f$i; done`, or a
  build/`git checkout`): the UI stays responsive and settles on the final list.
  Watch memory in the task manager before and after; it must not grow.
- Windows: repeat on a mapped network drive and a UNC path (`\\server\share`).
  These poll every 2 s instead of using events; changes still appear, with delay.
  Also check a path with a trailing/mixed-case drive letter and a `\\?\` path.
- macOS: repeat on a folder under `/Volumes` and on an iCloud/Dropbox folder.
- Linux: lower `fs.inotify.max_user_watches` (for example `sudo sysctl
  fs.inotify.max_user_watches=8`), open several panes: a message in the Activity panel says some folders
  refresh periodically, and listings still update. Restore the value afterwards.
  Also try an NFS/sshfs mount (must poll, not error).
- Remote (SFTP/SMB) panes are unchanged: refresh on focus regain and every 5 s.

## Git status and diff checks

1. In a git repo, open it in a pane: modified files show a tinted name and an `M` in the icon gutter, untracked `U`, folders a dot; the footer shows `git: <branch> · N changed`.
2. Edit/save a file externally: the marker appears within about a second.
3. Open a Content pane and select a modified file in a Files pane: it opens in the preview. Click Diff: it shows the Diff view (aligned columns, word highlights, "Change N of M"), and following files stay in Diff. Select a changed row in the Git pane: its diff shows without clicking Diff. F7 / Shift+F7 (or the ▲▼ buttons) put the next/previous change's first line at the top; with the pane focused away from the diff, F7 is still New Folder. Narrow the pane: Unified/Ignore EOL/Reload fold into the ☰ menu and the columns shrink with it.
4. Click the revision button (`HEAD ▾`): a resizable picker lists Recent, Local, Remote and Tags with search. Pick a branch, then select another file: it stays in Diff against that branch. Click Preview: following files stay in Preview. Folders and multi-selections show no Diff button.
5. Preferences > Files > Git toggles the markers. Opening a huge repo must keep the UI responsive.
6. Tests: `cargo test -p fm-git -p fm-engine --test git_status --test diff_pane`; snapshots `content_diff_*` and `listing_git_markers_*` in `crates/ui/tests/snapshots.rs` (`UPDATE_SNAPSHOTS=1` to refresh). The fixtures call the real `git` binary; the product never does.
7. Windows/CRLF is untested on real hardware: check that a `core.autocrlf=true` checkout shows no markers.

## Terminal screen-reader checks

Manual, with a screen reader running (Orca on Linux, NVDA and Narrator on Windows 11, VoiceOver on macOS); CI covers the accessibility tree and announcer rules, not the speech:

1. Open a terminal pane: the screen reader says "Terminal, <folder>". Review the prompt by character, word and line; wide characters (CJK) read as one character.
2. Select text with Shift+arrows or the mouse: the selection is reported. Selecting and copying keeps working.
3. Run `ls` or `echo hello`: the output is spoken once, without the command you typed and without the prompt being edited.
4. Run `seq 1 100000`: one short announcement (capped, with a "more lines" note), not a flood.
5. Run `htop` or `vim`: nothing is announced while the full-screen program redraws; on leaving, only new output is read.
6. Run `term.read_output` (Terminal › Read Last Output): the last announcement is spoken again.
7. Preferences › Terminal › Screen reader › Announce new output off: nothing is spoken for new output; Read Last Output still works.
8. Type `exit`: "Process exited (code 0)" is spoken, and Tab reaches the Restart button, which is named.
9. Windows: in PowerShell (PSReadLine), cmd and WSL, resize the window and run `cls`: no earlier output is repeated.

## Windows drag-out checks

Manual, on Windows (the OLE drag cannot run in CI; `cargo check --target x86_64-pc-windows-msvc` covers compilation):

1. Select files in a Files pane and drag them out of the window onto an open Explorer window: they are copied (Ctrl) or moved (Shift/same drive default), the status bar says "Dropped files into another application", and the pane refreshes.
2. Drag onto a Chrome/Edge upload field, an Outlook/Teams/Slack message: the files attach.
3. Press Escape mid-drag, or release over the desktop or an app that takes no files: nothing happens, no error message, and the next click in the window works.
4. Drag a file with non-ASCII characters, a long path (over 260 characters) and a UNC/mapped-drive path: each is received intact.
5. Drag items from an SFTP/SMB pane out of the window: a message in the Activity panel says only local files can be dragged out.
6. The window is unresponsive while the OS drag runs (OLE's modal loop on the UI thread); it must come back to normal as soon as the button is released, and clicks must not stay captured by the app.

## Dev log

Append to `log/devlog.md` at the end of every working session (what landed, numbers, what is still open). It is gitignored and exists so the next session can pick up cold.
