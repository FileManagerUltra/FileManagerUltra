## 1. Pipeline (`fm-ops`)

- [ ] 1.1 First pass sets existing files aside with size and time of both sides, and goes on
- [ ] 1.2 Second pass over set-aside files with answers; reads both sides again (design 4)
- [ ] 1.3 Folder times and removal of moved originals wait for the second pass where needed
- [ ] 1.4 Tests on tempdirs and the in-memory backend: each answer, apply to all, Cancel halfway, symlinks, nested folders, existing file changed or gone, source gone
- [ ] 1.5 Move tests: no original is removed without a verified copy, for every answer and for a failure in either pass
- [ ] 1.6 Cancelled or out of space in the first pass: set-aside files are listed as not copied

## 2. Jobs (`fm-engine`)

- [ ] 2.1 Waiting state; check every `is_running()` use; a waiting job holds no worker and does not keep `is_busy()` true
- [ ] 2.2 `job.resolve_conflict` collects answers and queues the second pass; bad params, unknown job and a job that is not waiting return `Err`
- [ ] 2.3 One undo step, one Console entry and one summary for both passes
- [ ] 2.4 Archives a waiting job reads from stay open; `job.cancel` on a waiting job leaves the files alone and finishes it
- [ ] 2.5 Tests: a second copy on the same lane finishes while the first waits; undo after both passes
- [ ] 2.6 Quit prompt lists waiting files; test with Keep running and Quit anyway

## 3. Interface

- [ ] 3.1 "File exists" shows "1 of 3"; Cancel's label and tooltip say the files are left alone
- [ ] 3.2 Status bar and Activity card: "3 files need your answer", with an accessible name
- [ ] 3.3 `dialog_interaction` tests and snapshots in dark and light

## 4. Wrap-up

- [ ] 4.1 `docs/architecture.md` §7: conflicts, waiting jobs, and the lane worker counts (they say 4 and 2 threads; the code has one per lane, three for archives)
- [ ] 4.2 `GLOSSARY.md`: set-aside file
- [ ] 4.3 CHANGELOG `[Unreleased]` → Changed
- [ ] 4.4 Clippy, `cargo xtask layers`, `cargo xtask brand-check`, fmt; `log/devlog.md` entry
