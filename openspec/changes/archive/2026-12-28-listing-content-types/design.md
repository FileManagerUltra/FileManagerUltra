## Context

- `ContentFilters` (preferences) compiles to `ContentRules`, which maps a filename to an `fm_content::Kind`; the first matching group wins. It is compiled where needed today.
- `type_label(&EntryKind)` in `crates/ui/src/listing.rs` produces the column text for Regular and Details view, and the fitted width assumes its four values.
- `SortSpec::compare` in `fm-layout` (L2) orders `SortKey::Type` by entry kind, then name. `fm-layout` cannot see the preferences (L3).
- `Session::view_index` caches the order per pane by revision, sort, hidden and filter.

## Goals / Non-Goals

**Goals:** one function decides the type text, and cells, widths, sorting and accessibility all use it; the same result on every backend; no work per frame that grows with the folder.

**Non-Goals:** matching icons, MIME detection, reading file contents.

## Decisions

1. **One function in the engine.** `ContentRules::type_name(&Entry) -> Cow<'static, str>` returns `Dir`/`Link`/`Other` by entry kind; for files the singular name of the first matching type, else the extension, else `File`. `ContentType::singular()` sits next to `label()`; Preferences keeps the plural labels. Links stay `Link` even when their name matches, because the column is where a link shows as one.
2. **Extension fallback is strict.** Filenames are untrusted. The text after the last dot counts only if it is 1–10 ASCII letters or digits with at least one letter, and the name has something before the dot (`extension_of`). So `a.rs` → `RS`, `x.7z` → `7Z`; `.bashrc`, `disk.001` and `Notes v1. final version` → `File`.
3. **Compiled rules live on the session** (`TypeRules`) and follow the preferences: `Session::poll` and `view_index` compare the patterns in use with `prefs.content_filters` and compile only when they differ. `prefs` is a public field that is replaced as a whole at startup, so comparing is safer than asking every writer to report a change. Patterns that do not compile keep the previous rules.
4. **The engine sorts by Type.** For `SortKey::Type`, `view_index` computes each shown entry's type name once, then sorts by folders-first, entry kind, type name (case-insensitive), name. Direction applies as for other keys. Names are therefore matched once per entry, not once per comparison. Plain `*.ext` patterns, nearly all of them, are looked up in a map; only the others run as globs, and only for types that rank above the map's answer. Alternative: give `SortSpec::compare` a type lookup; rejected because every caller would have to pass one and it would match on each comparison.
5. **A rules generation in the cache key.** `ViewIndex` and both width caches also compare a counter that goes up when the rules change. That covers every pane without hunting for caches to clear.
6. **Cells ask per visible row.** Only visible rows are painted, so matching there is bounded by the window. Widths are measured over the distinct type names of a bounded set of entries, as other Details columns do.
7. **The Content pane follows the pane's order** without work of its own: it takes its files from the source pane's `view_index`.
8. **Split archive parts** keep their `part n of N` text in Regular view and sort like any other file.

## Risks / Trade-offs

- Sorting 100 000 entries matches every name against every pattern group once → in an unoptimised build trying every glob added 2.0 s to a 1.5 s name sort, the extension map 0.5 s; an optimised build is much faster.
- Icon and type text can disagree for custom patterns → accepted; the icon could follow in a later change.
- Many snapshots show the Type column → each changed baseline is looked at before it is rewritten.
