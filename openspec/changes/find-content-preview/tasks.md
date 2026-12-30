## 1. Engine

- [x] 1.1 Count matches in both walkers with the limits of design 2. Test matches across read chunks, overlapping text, the cap, binary files and Stop.
- [x] 1.2 Sort by matches; `search.sort {key: "matches"}` with malformed parameters.
- [x] 1.3 Measure a text search on a large source tree before and after; record it here. Result (release, one thread, cached, 66,402 files, 1.4 GiB): "code" 0.53-0.57 s before, 0.61-0.65 s after; "the" (in 47,001 files) 0.50-0.53 s, 0.66 s after; without a match 0.59 s both. Counting stays in the walk.
- [x] 1.4 Preview loader with cancel and delay. Test that an old selection never replaces a newer one, and missing, large and binary files, local and over a server.
- [x] 1.5 Commands for next and previous match and for hiding the preview.

## 2. Find Files window

- [x] 2.1 Matches column in text searches only, at narrow widths and large text too.
- [x] 2.2 Preview with line numbers, colours, marked matches, "2 of 14", Previous and Next.
- [x] 2.3 Border to drag, Hide preview, both remembered; small screens.
- [ ] 2.4 Keyboard in the list and preview, names for screen readers (built and tested). Still open: check with Orca.

## 3. Finish

- [x] 3.1 Snapshots in both themes; a name search looks as before.
- [x] 3.2 Tests, clippy, fmt, layers, brand-check; `CHANGELOG.md`, `docs/architecture.md`, `log/devlog.md`.

## 4. After the first try-out

- [x] 4.1 Open in Content: the preview's match as the current one in a Content pane, once the file has loaded.
