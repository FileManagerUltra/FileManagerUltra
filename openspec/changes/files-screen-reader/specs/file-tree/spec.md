## ADDED Requirements

### Requirement: The tree and Places are exposed to screen readers
The folder tree SHALL be exposed as a tree whose items are named by the folder's name (no leading
spaces or glyphs), carry their level, expanded or collapsed state and selected state, and say when
they are loading or could not be read. Places SHALL be a list whose items are named by their label,
with the path in the description. Expanding or collapsing with the keyboard SHALL be reflected in
the item's state, and the item that has the keyboard cursor SHALL be the tree's active item.

#### Scenario: Walking the tree
- **WHEN** the user presses Right on a collapsed folder, then Down
- **THEN** the folder is read as expanded, then its first child is read with its level

#### Scenario: A place
- **WHEN** the user tabs to the Downloads place
- **THEN** it is read as "Downloads" with its path as description, not as an unnamed node
