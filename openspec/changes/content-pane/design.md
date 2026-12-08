## Context

`PaneKind::Preview` (the pane users will see as Content) grew into a pane that renders files, folders and thumbnails, tails logs, diffs and compares, and edits text. Its name appears in about 290 user-visible strings plus the switcher letter, README, docs and specs. Command ids (`preview.*`), the kind's serde name and `pane.kind.set {"kind":"preview"}` are interfaces for shortcuts, saved workspaces and the control channel. Each pane header has the kind selector on the right; on the left, Files panes show their path, Preview panes the subject (with an *Editing*/*Viewing* badge from the editor), and other kinds repeat their kind label. A mockup of the result: https://claude.ai/artifact/3KzvfWUmQdgVku4uUzLmxi

## Goals / Non-Goals

**Goals:** a stable, short kind name (*Content*); a mode label that says what the pane is doing; headers that name content, not kinds; nothing a user saved or bound stops working.

**Goals (code):** one word per concept in the code too: *content* for the pane and everything it holds, *preview* only for the Preview mode, so future work never has to guess which "preview" is meant.

**Non-Goals:** making the mode label a control (modes keep their existing switches); new modes beyond the table; renaming archived OpenSpec changes or past CHANGELOG entries (history stays as written).

## Decisions

- **The naming rule.** *content* = the pane, its slots, sources, commands, models and settings; *preview* = only the read-only Preview mode (`ContentMode::Preview`, the Preview / Diff toggle, "Back to the rendered preview"). Applied to identifiers, file and module names, command ids, the crate, snapshot names, docs and specs alike.
- **Crate.** `crates/preview` → `crates/content`, package `fm-content`, still L1 (`xtask/src/layers.rs`); its notices (`fm_content::notices`, `crates/content/licenses/`) and the EPL-2.0 / bzip2 paths in `deny.toml`, `THIRD-PARTY-NOTICES.md` and AGENTS.md move with it.
- **Command ids.** `preview.*` → `content.*` (91 ids); `pane.kind.set` accepts `"preview"` as an alias of `"content"`. Shortcut and menu tables are code, so nothing user-saved names an id; the registry fuzz tests cover the new ids.
- **Saved data.** `PaneKind` deserialises `"Preview"` and `"Content"`, serialises `"Content"`; `content_source` takes `#[serde(alias = "preview_source")]`; each `Prefs` `preview_*` field takes `#[serde(alias = …)]` to its `content_*` name. Tests load a workspace and a preferences file written by 0.4.5 and check nothing is lost.
- **Order of work.** First the mechanical rename with no behaviour change (one crate at a time, the tree building and green after each step, `git mv` so history follows), then the mode label and header titles on top. Shared files (`commands.rs`, app menus) are edited last in each step.
- **Specs.** The deltas of this change target the current capability names; after archiving, the folders are renamed (`git mv`) and their text updated, in the archive commit.
- **Mode is derived, not stored.** An engine query `content_mode(pane) -> Option<ContentMode>` checks, in order: editor holds the file (Editing, or Read-only when not savable or blocked), Diff view shown or a compare pair, log mode following, more than one subject, subject is a folder, else Preview; `None` with no subject. The UI only renders it, so it is testable without egui and can never disagree with the pane.
- **One chip, replacing the editor badge.** The existing *Editing* badge (editing colour, pencil) becomes the Editing case of the chip; *Viewing* becomes *Read-only* so it is not confused with *Preview*. Other modes use muted tokens; no new colour tokens beyond the existing editing colour.
- **Compare is one mode** for the Git diff, Compare With and the picture compare: the user cares that two things are side by side, and the toolbar already shows which.
- **Switcher letter C.** Matches the name; `C` is free (`W` is reserved).
- **Header titles per kind.** `pane.rs` stops calling `ui.label(kind.label())`; Terminal from `fm-term`'s `cwd()` (home as `~`), Git from the panel's repository root name, Media from the current item's title (the Media pane's `title_of`), Trash none.
- **Snapshots** with the old wording are re-rendered in the same change and checked by eye; new snapshots cover each mode chip in dark and light.

## Risks / Trade-offs

- Users who learned `P` in the switcher must learn `C`; the switcher lists its letters.
- *Content* is abstract and a Files pane also lists a folder's contents; side by side (list vs content) and with the mode label the difference is clear.
- The header gains a chip; in narrow panes the subject truncates first, the chip and the kind selector stay readable.
- Some old wording may survive; the tasks end with a grep for `preview` that must only find the Preview mode, aliases, history (archived changes, CHANGELOG) and third-party names.
- A rename this wide touches files other work is changing; it lands in a short series of commits with no feature work mixed in, so a conflicting branch rebases on one mechanical step at a time.
- Build cost on this machine: one crate per build at `CARGO_BUILD_JOBS=1`.
