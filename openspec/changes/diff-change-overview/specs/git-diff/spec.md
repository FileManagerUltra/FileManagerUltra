## ADDED Requirements

### Requirement: Diffs show where the changes are
A text diff that has changes SHALL show a change overview strip at its right edge, beside the scroll bar, as tall as the diff rows, that stands for the whole file. Each change block SHALL be marked at its place in the file, at least 2 px tall, coloured with the Git added colour when it only adds lines, the Git removed colour when it only removes lines, and the Git modified colour otherwise. The current change SHALL be outlined in the accent colour and the part of the file in view SHALL be shaded. While Find is open with matches, every match SHALL add a thin tick in the text colour at its line (one per pixel row), the current match a taller tick in the accent colour. Marks SHALL follow the layout in use (side by side or unified, wrapped or not). A click or drag on the strip SHALL scroll the diff so that spot is centred. When the user scrolls by hand (wheel, scroll bar or the strip) and the current change is no longer in view, the change in view nearest the middle SHALL become current, or with none in view the last change above the view, without moving the view (`content.diff.current`); Next/Previous Change and Find never count as scrolling by hand. Identical files, binary files and picture comparisons SHALL NOT show the strip. The strip SHALL expose a name with the number of changes (and, while Find shows matches, the number of matches) to assistive technologies and show a tooltip explaining it.

#### Scenario: Changes spread over a long file
- **WHEN** a diff has changes near the top and near the bottom of a long file
- **THEN** the strip shows a mark near its top and one near its bottom, in the colour of each change's kind

#### Scenario: Jump by clicking
- **WHEN** the user clicks the strip near its bottom
- **THEN** the diff scrolls so the end of the file is in view

#### Scenario: Scrolling by hand
- **WHEN** the user scrolls with the wheel, the scroll bar or the strip until the current change is out of view and another change is in view
- **THEN** that change becomes current (outline and "Change N of M"), the view does not move, and Next Change goes on from it

#### Scenario: Find matches on the strip
- **WHEN** Find is open and matches three lines of a long diff
- **THEN** the strip shows three ticks at those lines' places, the current match in the accent colour, and its name says "3 Find matches"

#### Scenario: Nothing changed
- **WHEN** two identical files are compared
- **THEN** no strip is shown
