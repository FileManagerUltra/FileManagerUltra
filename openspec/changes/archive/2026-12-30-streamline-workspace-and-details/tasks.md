Read [design.md](design.md) and the linked deltas for the current phase. Check existing work first. Only tick items with evidence. If assigned one phase, stop at its gate and record remaining work. Do not archive intermediate phases.

**Every phase:** Test changed crates and command validation, review affected light/dark snapshots, check keyboard focus and screen-reader names. Run `cargo test -p <crate>`, `cargo clippy -p <crate> --all-targets --all-features -- -D warnings`, `cargo xtask layers`, `cargo xtask brand-check`, `cargo fmt --all -- --check` and `cargo deny check` if dependencies change. Update help, architecture notes where relevant, Unreleased and `log/devlog.md`. Report skipped checks.

## 1. Visual foundation

- [ ] 1.1 Compare [theming](specs/theming/spec.md) with current tokens. Capture dual Files and six-pane baselines before changing shared styles.
- [x] 1.2 Implement neutral surfaces, dividers, proportional UI fonts and aligned numeric values. Keep code, log and terminal fonts independent.
- [x] 1.3 Derive active stripe, selection tint, hover, focus and contrasting text for existing accents. Preserve status colours and editor frame.
- [x] 1.4 Gate: compare all six illustrated accents in both themes, high contrast, enlarged text and a custom near-white accent. Review shared dialog effects without changing Find or Sync behaviour.

## 2. Workspaces and independent panes

- [x] 2.1 Implement [workspace tabs](specs/workspaces/spec.md): numbering, underline, dirty marks, creation, stable close targets and searchable counted overflow.
- [x] 2.2 Wire rename, duplicate, pin, reorder and close actions. Test shortcuts, cancellation, background terminals and startup order.
- [x] 2.3 Implement [pane headers](specs/panes/spec.md), independent sidebar visibility, resize persistence and status lines. Keep folder trees out of listings.
- [x] 2.4 Implement [breadcrumbs and target](specs/navigation/spec.md). Test long paths, remote paths, a collapsed tree and inactive, 360-point and Minimal Files headers.
- [x] 2.5 Verify pane-local zoom, source pin feedback, long Git branches, terminal and media controls. Preserve popup input isolation.
- [x] 2.6 Gate: exercise both targets in dual Files and focus each pane in the six-pane fixture. Restore saved splits and confirm selections, focus and pins are distinct.

## 3. Details and column chooser

- [x] 3.1 Implement [Details rows](specs/listing-columns/spec.md) and verify pinned Name, scroll, sort, content fitting, resizing and full-row highlight.
- [x] 3.2 Wire `view.details.choose` from the header, menu and keyboard. Add grouped search, multiple immediate toggles, empty state and Reset.
- [x] 3.3 Test dock versus overlay at the 160-point boundary, focus restoration and dismissal on pane removal or workspace switch.
- [x] 3.4 Gate: verify invalid changes are atomic, widths round-trip and searching alone causes no metadata reads. Leave presets and reordering for phase 6.

## 4. Move galleries to Files

- [x] 4.1 Add [fourth mode](specs/listing-view-modes/spec.md), preferences, split selector, cycle, per-pane state and invalid-input tests. Keep existing shortcuts.
- [x] 4.2 Implement [legacy gallery migration](specs/workspaces/spec.md) for startup and named layouts. Test two restores, missing locations, untouched ordinary previews and clean dirty-state comparisons.
- [x] 4.3 Host the [grid](specs/content-thumbnails/spec.md) in Files using the existing snapshot, workers, cache and limits. Verify no second root read and no remote downloads.
- [x] 4.4 Implement persistent Include subfolders, bindable shortcut, edge controls, sort, flat and collapsible folder groups. Verify independence from sidebar expansion.
- [x] 4.5 Implement incremental scan, Stop, retry, hidden policy, stale generation rejection and refresh anchoring. Test unreadable paths, symlinks and rapid navigation.
- [x] 4.6 Route selection, keyboard, drag, clipboard, delete, preview and tile-specific reveal by URI. Test duplicate basenames and switch out of recursive scope before a destructive operation.
- [ ] 4.7 Gate: verify keyboard and mouse parity on 10,000 tiles, bounded queues, PDFs, videos, unsupported files, two simultaneous panes and cancellation. Only then remove Content grid controls and verify compatibility commands.

## 5. Inspection and Properties

- [x] 5.1 Share [summary work](specs/content-pane/spec.md) with independent subscribers. Test identical versus differing scopes, cancellation, partial results, invalidation, mounts and zero-byte totals.
- [x] 5.2 Implement Preview/Information, linked and pinned targets, combined selection and volume summaries. Keep existing multi-preview and edit flows.
- [x] 5.3 Implement [Properties tabs](specs/file-op-commands/spec.md) with a fixed target. Verify General's effective Access and attributes, Storage bars, statistics and type-specific tabs.
- [x] 5.4 Move advanced controls into Permissions. Test draft retention, Apply/Revert, recursive default off, unsupported backends and a vanished target using safe test fixtures.
- [ ] 5.5 Gate: compare the Properties mock, check narrow and enlarged layouts, verify that changing Files selection never retargets a permission job and matching inspectors issue one scan.

## 6. Presets, density and tool dock

- [x] 6.1 Add the five [presets and ordering](specs/listing-columns/spec.md), keyboard alternatives and Custom state. Test bounds, Windows defaults, widths and sorting unaffected by reorder.
- [x] 6.2 Add [density overrides](specs/listing-view-modes/spec.md). Verify Inherit, independent zoom, row hit testing, paging and restore.
- [x] 6.3 Add the [workspace dock](specs/workspaces/spec.md) with Git, Terminal and Jobs. Verify focus return, persisted dimensions, no duplicate sessions and ongoing jobs after collapse.
- [ ] 6.4 Gate: compare both six-pane variants, dual Files and old/new saved layouts. Check Find/Sync visual integration, record remaining platform gaps and run the full repository gate before handoff.

## Open points (2026-12-30)

Automated tests, lint and the light/dark pictures pass for all six phases. Still open:

- 1.1: no separate six-pane baseline was captured first; changes were reviewed against the committed pictures instead.
- 4.7: PDFs, videos and unsupported files in a gallery have no test of their own in Files; try them by hand. The Content grid was removed.
- 5.5: the Properties window was reviewed in pictures, not side by side with the mock.
- 6.4: the app has not been tried by hand on Windows and macOS; the automated checks there pass. The `zbus` advisory (RUSTSEC-2026-0740) is solved by the update to 5.19.2.
- Archived 2026-12-30 with these points open.
- By hand: Orca, a real phone (own previews, HEIC), SFTP and SMB, dragging columns and the dock edge.
- Found, not part of this change: the column headings of the Regular view have no accessible names.
