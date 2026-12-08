## Why

The Preview pane now shows far more than previews: folders and thumbnail grids, file details, logs as they grow, Git diffs and picture comparisons, and it edits text. "Preview" undersells it, and no single word covers every job. Pane headers also repeat themselves: Terminal, Git, Trash and Media show their kind as the title while the kind selector beside it says the same.

Mockup: https://claude.ai/artifact/3KzvfWUmQdgVku4uUzLmxi

## What Changes

- The pane kind is called **Content** wherever users see it: kind selector, View ▸ Pane Type, Pane Switcher (letter **C**, was P), menus, command labels, tooltips, Preferences, shortcut list, README and docs.
- A **mode label** at the left of the Content pane header says what the pane is doing: *Preview*, *Editing*, *Read-only*, *Compare*, *Live log*, *Folder* or *N files*, followed by what it shows (file, folder or selection). Only *Editing* is coloured (the existing editing colour and frame); the others are a muted chip. It replaces today's *Editing* / *Viewing* badge.
- "Preview" stays the name of the read-only mode, so texts that mean that mode keep it; texts that name the pane change ("Open in Preview Panel" → "Open in Content Pane").
- Header titles name the content, never the kind: Terminal shows its current folder, Git the repository, Media the current title; Trash shows none. Files panes keep their path.
- **The code follows the name.** Everything that refers to the pane is renamed to *content*: `PaneKind::Content`, `content.*` command ids, engine `content_*` modules and types, UI `content*` modules, the `fm-preview` crate becomes `fm-content`, snapshot files, docs and the spec capabilities (`preview-pane` → `content-pane`, `preview-thumbnails` → `content-thumbnails`, `table-preview` → `content-table`). *Preview* survives in code only where it names the Preview mode (`ContentMode::Preview`, the Preview / Diff toggle).
- **Saved data keeps loading.** Workspaces with a `"Preview"` pane or a `preview_source` field, and preferences with `preview_*` fields, are read through aliases and written back under the new names. `pane.kind.set {"kind":"preview"}` is accepted as an alias of `content`. Shortcuts are fixed in code, so no user binding refers to old command ids.

## Capabilities

### New Capabilities

(none)

### Modified Capabilities

- `pane-types`: the kind's user-facing name; header titles show content, not the kind.
- `pane-switcher`: the Content row and its letter.
- `content-pane` (formerly `preview-pane`): the mode label in the header.
- `text-editor`: the Editing / Read-only badge becomes the mode label.

## Impact

- Every crate that names the pane: about 140 files named `*preview*`, about 3 700 occurrences in Rust, 91 command ids, 72 snapshot files (renamed with `git mv`, never deleted).
- `crates/preview` (`fm-preview`, L1) → `crates/content` (`fm-content`); `xtask/src/layers.rs`, `deny.toml` notices paths and `THIRD-PARTY-NOTICES.md` follow.
- `crates/layout`: `PaneKind::Content` (+ alias), `preview_source` → `content_source` (+ alias).
- `crates/engine`: `preview_*_cmds.rs` → `content_*_cmds.rs`, `preview.*` → `content.*` ids, `Prefs` `preview_*` fields → `content_*` (+ aliases); the mode query.
- `crates/ui`, `apps/fm-app`: modules, menus, shortcuts tables, header titles, mode chip.
- README, `docs/`, `AGENTS.md`/`CLAUDE.md` crate lists, specs.
- No new dependencies. Old workspaces and preferences load through serde aliases (tested).
