## Context

`fm_ops::transfer` goes through a plan item by item. At an existing file it calls `on_conflict`,
and the engine's worker blocks there until `job.resolve_conflict` arrives. Each bulk lane (local,
SMB, SFTP, phone) has one worker, so a blocked job holds up every later file job on that lane.
Directory reads use other lanes and are not affected.

## Goals / Non-Goals

**Goals:** everything that needs no answer is copied without one; a waiting job holds no worker;
no file is overwritten, and no original removed, without a valid answer.

**Non-Goals:** answering while the first pass still runs; keeping open answers across a restart;
archive add, extract and join, and single-file writes (they keep asking on the spot).

## Decisions

**1. Two passes.** The first pass records each existing file with what was seen of both sides
(size, modification time) and goes on. The second gets the recorded files with their answers.
*Alternative: ask while copying goes on in parallel.* Rejected for now: it needs a second writer
on the same destination, for little gain.

**2. Waiting is a state of its own.** After the first pass the job is neither running nor
finished: it holds no worker and does not keep the UI drawing, but cannot be dismissed. Every use
of `is_running()` is checked for which of the two it means. An archive a waiting job reads from
stays open.

**3. Answers are collected, then run once.** The dialog walks through the files; the second pass
is queued on the same lane after the last answer or Cancel. Cancel leaves the current and
remaining files alone; answers already given are still carried out.

Later (`job.question.later`, also Esc and ×) hides the question of one job and keeps its answers:
an open dialog has the keyboard, so without it nobody could type while files wait. It comes back
only through `job.question.show`; another job's question still opens by itself.

**4. The second pass trusts nothing.** It reads both sides again. Destination gone: copy, unless the
answer was Skip or Cancel. Overwrite of a file changed in size or time: set aside again, with
what it was before (`Conflict::changed_from`), so the dialog can say why it asks twice. Keep both
does not touch the existing file, so it goes on. Source gone: reported as failed. Overwrite still
writes a temporary file and renames it.

**5. Folder steps come last.** Folder times are applied, and a moved folder's originals removed,
after the second pass for folders with set-aside files. Files copied in the first pass of a move
are verified and removed as today; a skipped file and its folders stay at the source.

**6. One job for the user.** One Activity entry, one Console entry and one undo step cover both
passes. If the first pass is cancelled or the disk is full, nothing is asked: set-aside files are
listed as not copied.

## Risks / Trade-offs

- [Data loss on move] → originals go only after a verified copy; tests for every answer, a changed
  file and a failure in each pass.
- [A folder is half moved while answers are open] → the Activity entry says how many files are
  still at the source.
- [Many thousands of existing files] → the list is limited by the plan's item limit; the dialog
  shows one file at a time.
- [The server is gone when the answer comes] → those files are reported as failed and can be
  retried.
