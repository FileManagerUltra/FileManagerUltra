## ADDED Requirements

### Requirement: Finished jobs write to the Console
When a file job ends (finished, failed or cancelled) the engine SHALL append a Console entry whose detail lists the outcome of each top-level item (created, moved, trashed, left out) and every failure with its reason, using the job's final report. Progress ticks SHALL NOT be logged.

#### Scenario: Cancelled job
- **WHEN** a large copy is cancelled after two of five files
- **THEN** one `job` entry reports it cancelled with two copied and the rest not started
