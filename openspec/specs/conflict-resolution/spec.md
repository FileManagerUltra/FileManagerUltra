# conflict-resolution Specification

## Purpose
TBD - created by archiving change dnd-and-file-ops. Update Purpose after archive.
## Requirements
### Requirement: Conflicts need an explicit decision
When a destination exists, the pipeline SHALL apply the job's `ConflictPolicy`; under `Ask` it SHALL report the source's and the existing destination's metadata (name, size, mtime) and write nothing for that item until a decision is made. The UI thread SHALL never be blocked. Nothing SHALL be overwritten without `Overwrite` being chosen.

#### Scenario: Ask writes nothing
- **WHEN** a copy hits an existing file under `Ask`
- **THEN** a conflict is reported, nothing is written for that item, and the UI thread is not blocked

#### Scenario: Overwrite decision
- **WHEN** the decision is Overwrite
- **THEN** the destination is replaced via temp-file-then-rename and the job continues

### Requirement: Decisions and apply-to-all
Decisions SHALL be Overwrite, Keep both, Skip or Cancel, each optionally "apply to all remaining conflicts" for that job, and SHALL be delivered through the `job.resolve_conflict` command. For set-aside files, Cancel SHALL leave the current and all remaining files alone, while answers already given are carried out. For a job that asks at once, Cancel SHALL stop the job.

#### Scenario: Apply to all
- **WHEN** the user chooses Skip with apply-to-all on the first of five conflicts
- **THEN** the remaining four are skipped without further prompts

#### Scenario: Cancel leaves set-aside files alone
- **WHEN** the user chooses Overwrite for the first of three set-aside files and Cancel for the second
- **THEN** the first is overwritten, the other two are unchanged, and everything copied before stays

#### Scenario: Cancel ends a job that asks at once
- **WHEN** adding files to an archive asks about an existing name and the decision is Cancel
- **THEN** the job stops and the archive is unchanged

### Requirement: Keep-both naming
Keep both SHALL pick the first free `name (N).ext` (N from 2) by probing the destination, giving up with an error after a fixed cap.

#### Scenario: Next free name
- **WHEN** `a.txt` and `a (2).txt` exist and the incoming file is `a.txt`
- **THEN** it is written as `a (3).txt`

### Requirement: Unanswered conflicts never deadlock
A job that waits for an answer SHALL observe cancellation, and SHALL NOT keep other jobs from running when its questions are about set-aside files. A job that asks at once and whose decision channel is dropped SHALL end as cancelled.

#### Scenario: Cancel while waiting
- **WHEN** `job.cancel` runs while a job waits on a conflict
- **THEN** the job ends promptly and the files it asked about are unchanged

#### Scenario: Another copy starts
- **WHEN** a finished first pass waits for answers and the user starts another copy at the same kind of location
- **THEN** the second copy runs and finishes without the first being answered

### Requirement: Existing files are set aside and asked about at the end
A copy, move or duplicate under `Ask` SHALL set aside each file whose destination exists, write nothing for it, and go on with the other items. When those are done, the job SHALL ask about the set-aside files, with the number of files that exist as the heading, the position ("1 of 3") beside it, and the name, folder, size and time of the incoming and the existing file. Jobs that write into an archive, extract, join parts or write one file SHALL ask at once instead.

#### Scenario: The rest is copied without an answer
- **WHEN** 100 files are copied, 3 of them already exist and nobody answers
- **THEN** the other 97 are copied, the 3 existing files are unchanged, and the job says 3 files need an answer

#### Scenario: Cancelled before the end
- **WHEN** the copy is cancelled while files are set aside
- **THEN** nothing is asked and the set-aside files are listed as not copied

### Requirement: Answers are checked against the current files
Before carrying out an answer the job SHALL read the source and the existing file again. If the existing file's size or modification time changed since it was set aside, it SHALL NOT be overwritten and SHALL be asked about again. That question SHALL say that the file changed while the job waited and was not overwritten, and show its size and time before and now; it SHALL NOT look like the first question. If it is gone, Overwrite and Keep both SHALL copy the file; Skip and Cancel SHALL write nothing. If the source is gone, the item SHALL be reported as failed.

#### Scenario: Changed while waiting
- **WHEN** the user chooses Overwrite for a file that another program changed after it was set aside
- **THEN** the file is not overwritten, and a question with the heading "1 file changed while waiting" says so and shows the old and the new size and time

### Requirement: A move keeps originals until answered
A move SHALL keep the original of every set-aside file until its answer has been carried out and the copy verified. A skipped file and the folders that hold it SHALL stay at the source.

#### Scenario: Skip during a move
- **WHEN** a folder is moved, one file in it already exists and the user chooses Skip
- **THEN** that file and its folder stay at the source and all other files have been moved

