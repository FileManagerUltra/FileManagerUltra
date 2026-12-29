## MODIFIED Requirements

### Requirement: Show in Files and copying from a row
Every file and folder row SHALL show a Show in Files button (the target icon) at its end while hovered or selected; it reveals the item in the latest Files pane, as double-clicking does. Right-clicking a row SHALL select it (file rows) and offer Show in Files, Copy Name, Copy Relative Path (from the repository root, `git.copy_path`) and Copy Full Path. Ctrl+C in a focused Git pane SHALL copy the selected row as Copy does in a Files pane (`file.clip_copy`: pastable into a Files pane, its full path on the OS clipboard); Cut and Paste SHALL NOT act on Git rows.

#### Scenario: Copy a relative path
- **WHEN** the user right-clicks the row `src/main.rs` and chooses Copy Relative Path
- **THEN** the clipboard holds `src/main.rs`

#### Scenario: Ctrl+C on a Git row
- **WHEN** the Git pane is focused with `notes.txt` selected and the user presses Ctrl+C
- **THEN** pasting into a Files pane copies `notes.txt` there, and pasting into a text field gives its full path
