## ADDED Requirements

### Requirement: Terminal text for assistive technology is bounded and inert
Text from terminal output passed to assistive technology SHALL be treated as untrusted data: at most
the visible rows are exposed (bounded by the terminal's maximum size), each announcement is capped
at 1 000 characters, at most two announcements are made per second per terminal, pending
announcement text is bounded, and control characters, escape sequences and bidirectional override
characters are removed before it is exposed. Output SHALL NOT be able to change the terminal's
accessible name, role or actions, or make the app announce text as if it came from the app itself.

#### Scenario: Hostile output for screen readers
- **WHEN** a program prints random bytes, megabyte-long lines, bidi overrides and a rapid stream of lines with announcements on
- **THEN** the exposed text and announcements stay within their caps, contain no control or override characters, and the app stays responsive
