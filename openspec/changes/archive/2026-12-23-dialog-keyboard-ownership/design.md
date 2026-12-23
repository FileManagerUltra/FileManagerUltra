## Context

Panes and shortcuts are handled before dialogs are drawn, so they need to know from the previous
frame whether a dialog is open. Today two predicates answer that: a flag written by
`Dialogs::show`, and a list of 12 `Session` conditions. Nearly all windows are already built by
`dialog_style::window`; the Equalizer and the Pane Switcher build their own.

## Goals / Non-Goals

**Goals:** one place that knows which dialogs are open, in what order, and who gets Esc and Enter.
Forgetting to register a dialog is impossible. The behaviour is testable without the app binary.

**Non-Goals:** changing how dialogs look; screen-reader roles and focus restore
(`files-screen-reader`); moving dialog state out of `Session`.

## Decisions

**1. Building a dialog registers it.** `dialog_style` offers one way to build a dialog and one to
build a panel, both with a fixed id. Building a dialog records it for this frame. Panes and
`menu.rs` ask one question, and `window_owns_keyboard`, `dialog_owns_keyboard` and
`keyboard_taken` are replaced by it. *Alternative: add the missing conditions to the list.*
Rejected: smaller, but the next dialog can be forgotten again.

**2. Order is by opening time.** A dialog that was not open in the previous frame goes on top.
Drawing order in `main.rs` no longer decides who gets Esc. A chooser opened from a form is newer
than the form, so it closes first.

**3. Only the top dialog gets Esc and Enter.** Esc is consumed. Enter is not, so that a focused
button in the dialog still gets it; panes ignore it because a dialog is open. Inside a dialog the inner
thing still goes first: an open drop-down or menu, then a text field where that is today's
behaviour (Preferences). A dialog gets no keys in the frame it first appears, so the key press
that opened it cannot also answer it.

**4. Job questions wait.** Conflict, yes/no and archive-password questions open only when no
dialog was open in the previous frame. Once shown, they behave like any dialog. Clicking "Waiting
for your answer" shows the question at once, on top, because the user asked for it. Host-key and
sign-in dialogs do not wait: a dialog in use can be what needs them.
*Alternative: open on top and ignore keys for a moment.* Rejected: depends on timing, and hard on
slow typists and screen-reader users.

**5. App-wide shortcuts keep today's rule.** Which chords still work while a dialog is open
(interface zoom, for example) does not change; only the test for "a dialog is open" does.

## Risks / Trade-offs

- [egui can run a frame in several passes] → record per frame, not per pass; test with a dialog
  that requests a second pass.
- [Tests set `preferences_open` and check shortcuts without drawing] → they draw one frame first.
- [A waiting question goes unnoticed] → status bar and Activity panel show it, and the question
  opens by itself when the last dialog closes.
- [Someone uses pane shortcuts beside an open sync window] → Minimize; noted in the changelog.
