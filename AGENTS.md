# AGENTS.md: guide for AI agents and contributors

**FileManagerUltra** is a cross-platform multi-pane file manager written in **Rust only** (no JavaScript/TypeScript UI): native `eframe`/egui, no Tauri, no Electron, no webview. The workflow follows [PhotoCraft](https://github.com/storytold/photocraft): a layered Cargo workspace, everything user-visible is a command, tests are the gate, and sessions end with a green tree plus a `log/devlog.md` entry. Read this file first, then `docs/architecture.md`.

## 1. Orientation (5 minutes)

| Read | Why |
|---|---|
| `docs/architecture.md` | Crate map, layers, `Vfs`/`Session` model, concurrency lanes, the drag & drop contract |
| `docs/roadmap.md` | The five OpenSpec changes, current focus, what's next |
| `docs/development.md` | Build, test, run, system dependencies, platform quirks |
| `docs/contributing.md` | Style, commits, the "add a command" checklist |
| `openspec/specs/` | Approved specifications (what the product must do) |
| `openspec/changes/` | In-flight proposals: `proposal.md`, `specs/`, `design.md`, `tasks.md` |
| `log/devlog.md` | What actually landed, what is still open |

Work is driven by **OpenSpec**: propose with `/opsx-propose`, implement with `/opsx-apply`, archive with `/opsx-archive` (which syncs the change's deltas into `openspec/specs/`). Do not start work that is not covered by an approved change or an existing spec; if the spec is missing, update it in the same change.

## 2. Workspace map

```text
crates/
  brand        L0  product name/ids — the ONLY place branding strings live
  vfs          L0  VfsUri, Entry, Vfs trait (pure data, no I/O)
  fs-local     L0  local + mounted volumes
  fs-smb       L0  SMB (pure-Rust `smb` crate, same code on every OS)
  fs-sftp      L0  SSH/SFTP (russh + russh-sftp)
  testkit      L0  in-memory Vfs, temp-tree builders, command fuzzing
  ops          L1  copy/move/delete/mkdir/rename pipelines, conflicts, progress
  media        L1  shared audio decoder, bounded PCM pipeline and native device output
  layout       L2  pane tree, per-pane history/selection/state
  engine       L3  Session, command registry, job scheduler, watcher, dir cache
  ui           L4  egui widgets (tree, virtualized listing, dialogs, theme)
apps/
  fm-app       L5  eframe shell: window, menus, shortcuts, wiring
xtask/                layers | brand-check | ci | hooks | mess | bench
```

**Layering is enforced by `cargo xtask layers`.** A crate may depend only on equal-or-lower layers. A new crate must be registered in `xtask/src/layers.rs`. Nothing below L4 names an egui type; nothing above L3 performs filesystem I/O except through `engine`.

## 3. Golden rules

1. **Never crash.** No `unwrap()`, `expect()`, `panic!`, `todo!`, `unimplemented!`, `unreachable!` in non-test code — return `FmError` and propagate with `?`. A vanished file, a dead share, a full disk or a 100 000-entry directory must produce an actionable error. Fix a crash before building on top of it.
2. **No `unsafe`.** Workspace sets `unsafe_code = "forbid"`. There is no FFI; every backend is pure Rust. One user-approved exception: `crates/wayland` (`fm-wayland`, native-Wayland drag & drop) sets its own lint and contains two `unsafe` calls in `foreign.rs`; removing it is roadmap priority 1 (winit 0.31). A second user-approved exception: `crates/winout` (`fm-winout`, Windows OLE drag-out, since 2026-12-31 reading the pointer position when files are dropped in, and since 2027-01-02 offering files on a phone or server as streams) denies `unsafe` and allows it only in `ole.rs` and `ole/remote.rs`; it goes away with the same winit 0.31 work. A third user-approved exception (2026-11-16): `crates/winsec` (`fm-winsec`, Windows owner/group/DACL for file sync) denies `unsafe` and allows it only in `sd.rs`; it has no removal path (no safe alternative exists), so keep it small, bounded and `SAFETY:`-commented. A fourth user-approved exception (2026-12-14): `crates/winmtp` (`fm-winmtp`, Windows Portable Devices access to phones over MTP) denies `unsafe` and allows it only in one COM module; phones on Windows are reachable only through WPD, so it has no removal path either: same rules as `fm-winsec`. A fifth user-approved exception (2027-01-02): `crates/macout` (`fm-macout`, macOS drag-out with file URLs and file promises) denies `unsafe` and allows it only in `appkit.rs` (two Objective-C class declarations and the calls they need): same rules as `fm-winsec`.
3. **Everything is a command.** New behaviour = `CommandSpec` in `crates/engine/src/<area>_cmds.rs` + a `specs()` list extended in `commands.rs`, with id, label, menu path, shortcut, params doc, `enabled`, `run` and tests. The UI, shortcuts and (later) the control channel all dispatch by id. Never call `fm-ops` or a backend from `fm-ui`/`fm-app`.
4. **The UI thread never blocks.** All filesystem work goes through `engine`'s job lanes (`local`/`smb`/`sftp`). If your change makes a frame wait on I/O, it is wrong.
5. **Thin, data-driven UI.** View state lives in `fm-layout`'s pane state; colours come from `fm-ui/src/theme.rs` semantic tokens (`Tokens::dark()` / `Tokens::light()`, both exhaustive), never hard-coded — no `Color32::` literals outside `theme.rs`, and every widget must render correctly in both dark and light.
6. **Tests are the gate.** Every change ships tests: backends round-trip on tempdirs, `ops` covers progress/cancel/conflicts, `layout` covers split invariants, `engine` fuzzes every command with malformed params (must return `Err`, not panic), `ui` snapshots with `egui_kittest`.
7. **Names are not hard-coded.** Window title, About, installers and desktop entries read `fm-brand`. Rename with `cargo xtask rename "NewName"`; `cargo xtask brand-check` fails the build if a stale name survives.
8. **Hostile input.** Filenames, remote listings, drop payloads and command params are untrusted: bounds-check, use `get()` instead of indexing, cap allocation sizes. `VfsUri` parsing and command dispatch reject oversized/deep input before any work happens.
9. **Security is tested, not assumed.** Secrets never touch disk (`Prefs` has no secret fields), never appear in `FmError::Display` (redaction has tests), and state files are owner-only (`0600`/`0700`). Never introduce a code path that logs or formats a credential. The `security` OpenSpec capability is the checklist — extend it in the same change that adds the behaviour (credentials, host keys, symlink rules).

## 4. Before you finish a task

```sh
cargo test  -p <crates you touched>
cargo clippy -p <crates> --all-targets --all-features -- -D warnings
cargo xtask layers
cargo xtask brand-check
cargo fmt --all -- --check
cargo deny check                 # when you changed dependencies
```

CI (`.github/workflows/ci.yml`) runs the full gate on every push and PR; `cargo xtask hooks` installs git hooks that run the fast part before each commit and push. Clippy denies unchecked indexing and `str` byte slicing in non-test code: use `get()`, slice patterns, `split_once`/`strip_prefix` or iterators. New licences need the user's approval and a scoped exception in `deny.toml`.

If the change is visible to users (features, behaviour changes, fixes, removals, install notes), add a short, human-readable line under `## [Unreleased]` in `CHANGELOG.md`, following [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) (`Added`, `Changed`, `Deprecated`, `Removed`, `Fixed`, `Security`). Write for users, not developers: no crate names, no internals. Skip purely internal work (refactors, tests, CI). On release, rename `[Unreleased]` to the version and date.

Then append a terse entry to `log/devlog.md`: what landed, numbers (rows virtualized, copy throughput, test counts), what is still open. Sessions can end abruptly — the dev log plus a green tree is how the next agent picks up. Keep the tree building at every step.

If you added a command, also verify its shortcut/menu wiring and add a graceful-failure test (bad params → `Err`).

## 4a. Versioning and releases

The project uses [Semantic Versioning](https://semver.org/). The single source of truth is `[workspace.package] version` in the root `Cargo.toml`; installers (`cargo xtask packager-config`) and the in-app update check (`crates/engine/src/updates.rs`, compares the latest GitHub release tag with `CARGO_PKG_VERSION`) both read it. To release:

1. Pick the next version: patch for fixes, minor for new features, major for breaking changes (while `0.x`, breaking changes bump minor).
2. Move the `[Unreleased]` entries in `CHANGELOG.md` under `## [X.Y.Z] - YYYY-MM-DD`, start a fresh empty `[Unreleased]`, and update the compare links.
3. Bump `version` in the root `Cargo.toml`, run `cargo check` so `Cargo.lock` follows, and commit (`Release X.Y.Z`).
4. Tag exactly `vX.Y.Z` as an **annotated tag whose description is the changelog**: copy the `## [X.Y.Z]` section from `CHANGELOG.md` (the `Added`/`Changed`/`Fixed`… lists) into the tag message, e.g. `git tag -a vX.Y.Z -F <file with the section>`. A release without notes shows only a "Full Changelog" compare link. Then push the tag. The release workflow publishes the tag description as the release notes, followed by a "Full changelog" link to `CHANGELOG.md` at that tag, anchored to the version heading (e.g. `#012---2026-11-08`), so the `## [X.Y.Z] - date` heading format must stay unchanged. The release workflow refuses a tag that differs from the `Cargo.toml` version, then builds the installers and publishes the GitHub release.

Never publish a pre-release or draft expecting users to be notified: the update check ignores them. Never reuse or move a published tag.

## 5. Parallel agents

- Use your own target dir (`CARGO_TARGET_DIR=target/agent-<name>`) to avoid the Cargo lock, and edit only files you own. Shared files (`engine/src/commands.rs`, `fm-app` menu/shortcut tables) get small surgical edits; re-read before editing.
- Put new commands in a **new module** (`engine/src/<area>_cmds.rs`) rather than growing an existing one.
- Keep every `Cargo.toml` valid at all times; write manifests atomically (temp file, then `mv`).

## 6. Where things are tracked

- `docs/roadmap.md` — milestones, current focus.
- `openspec/specs/` — approved behaviour specs (source of truth for "what the product must do").
- `openspec/changes/` — in-flight proposals and their task lists; archive when done (`/opsx-archive`).
- `docs/architecture.md` — structural decisions; update it in the same change that changes structure.
- `CHANGELOG.md` — user-facing changes, Keep a Changelog format.
- `log/devlog.md` — the running engineering log (local, gitignored).

## 7. Dependencies to know about

- **Approved media exception (2026-11-09):** `fm-media` uses the safe `cpal` API for native audio. This permits platform FFI inside that dependency and requires `pkg-config`/`libasound2-dev` to build on Linux (CI installs them). It does not permit `unsafe` or direct audio FFI in workspace code. Windows/macOS use native audio APIs.
- **Approved tree-sitter exception (2026-11-26):** the editor may use `tree-sitter` and per-language grammar crates (C, compiled statically via `cc`, MIT) for incremental parsing, highlighting, folding and rainbow brackets. Since 2026-11-26 (user decision) the code preview colours through the same grammars (`fm-content` → `fm-editor`), with syntect kept only as the fallback for languages without a grammar. Speed, binary weight and cross-platform support outrank the pure-Rust rule here. Workspace code stays `unsafe`-free; grammars sit behind cargo features (curated set); parsing is bounded (size cap, time budget, cancellable) and runs off the UI thread.
- **Approved accessibility exception (2026-12-11):** eframe's `accesskit` feature (`accesskit_winit` → `accesskit_unix` AT-SPI over `zbus`, `accesskit_windows` UIA, `accesskit_macos`) exposes the UI to screen readers. Platform FFI stays inside those crates; workspace code stays `unsafe`-free. egui builds the tree only while an assistive technology is active. The vendored `egui-winit` already has the feature; re-diff it on every egui bump. Text that reaches the tree from terminal output is sanitised and capped (`security` spec).
- **Media controls (add-media-pane design 17):** `fm-app` uses `souvlaki` for MPRIS (pure-Rust `zbus`, no libdbus), Windows SMTC and macOS Now Playing; platform FFI stays inside that dependency. Its events may dispatch only `media.*` commands.
- `smb` (SMB) is used in its blocking mode and needs every opened handle closed explicitly → directory reads and file jobs stay on the `smb` lane (2 workers); bounded single-thread walks (Find Files, Properties sizes) may use the session from their own thread; never call it from the UI thread.
- `russh-sftp` is async → the `fs-sftp` crate owns a tokio runtime and blocks on it inside its `Vfs` impl; no other crate depends on tokio directly.
- `merman` (Mermaid diagrams, pure Rust) is pinned to an exact version with default features off and only the listed diagram types plus `layout-elk`. That feature brings `merman-elk-layered` under **EPL-2.0** (user-approved 2026-11-16): keep its notice in `fm_content::notices` (shown in About), `crates/content/licenses/EPL-2.0.txt` and `THIRD-PARTY-NOTICES.md` in step with its locked version; any other non-permissive licence needs the user's approval first. it is used only behind `fm_content::mermaid`, never named elsewhere. Its output goes through `fm_content::svg` like every SVG; document theme directives are locked so the app palette wins.
- `libbz2-rs-sys` (pure-Rust bzip2, used by `fm-archive` through `bzip2`, `zip` and `sevenz-rust2`) is under the permissive **bzip2-1.0.6** licence (user-approved 2026-11-23, scoped in `deny.toml`): keep its notice in `fm_content::notices`, `crates/content/licenses/bzip2-1.0.6.txt` and `THIRD-PARTY-NOTICES.md` in step with its locked version.
- `trash` handles XDG/Recycle Bin/macOS trash — deletes must go through `ops::trash`, never `fs::remove_dir_all`.
- `notify` events are debounced and only invalidate `DirCache`; they never call `read_dir` inline.
