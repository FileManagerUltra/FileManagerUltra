## ADDED Requirements

### Requirement: Platform accessibility bridge
The application SHALL expose its user interface to the platform's assistive technologies: AT-SPI on
Linux (X11 and Wayland), UI Automation on Windows and NSAccessibility on macOS, through eframe's
AccessKit integration. The accessibility tree SHALL be built only while an assistive technology has
requested it, so frames cost nothing extra otherwise. Focus changes SHALL move the screen reader's
focus to the focused control.

#### Scenario: Orca sees the app
- **WHEN** Orca is running on a Linux desktop (X11 or Wayland) and the app starts
- **THEN** Orca announces the window title and, on Tab, the name and role of each focused control

#### Scenario: Narrator and NVDA see the app on Windows
- **WHEN** Narrator or NVDA is running on Windows and the app starts
- **THEN** the window title and, on Tab, the name and role of each focused control are announced

#### Scenario: No screen reader
- **WHEN** no assistive technology is running
- **THEN** no accessibility tree is built and frame times are unchanged

### Requirement: Every control is named and operable
Every interactive control SHALL expose a role, an accessible name (its visible label or, for
icon-only buttons, its tooltip text), its state (enabled, checked, expanded, selected, value) and the
actions it supports, and SHALL be operable from the keyboard. Widgets that paint their own content
(listing rows, terminal, editor, canvases, scroll bars) SHALL add accessibility nodes for what they
show. A change that adds or alters a user-visible control SHALL include automated tests that find it
by role and name and check its state, and SHALL add or update a manual screen-reader check in
`docs/development.md`.

#### Scenario: Icon-only button
- **WHEN** a screen-reader user tabs to an icon-only button
- **THEN** its tooltip text is announced as its name, with the button role and whether it is enabled

#### Scenario: Painted widget
- **WHEN** a widget draws its content with the painter instead of egui widgets
- **THEN** its content is present in the accessibility tree with suitable roles and names
