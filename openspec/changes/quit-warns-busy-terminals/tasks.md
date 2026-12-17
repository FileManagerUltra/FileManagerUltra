## 1. Detection

- [x] 1.1 `TermSession::foreground_name()`: Linux `/proc/<group>/comm`, control characters removed, capped at 32 characters; `None` while only the shell runs
- [x] 1.2 Test: `sleep 30` makes the terminal busy with the name `sleep`; Ctrl+C makes it idle again

## 2. Quit prompt

- [x] 2.1 `Session::background_work()` adds one entry per busy terminal, in pane order
- [x] 2.2 The "Still running" note mentions programs in terminals
- [x] 2.3 Test: an idle shell adds nothing; a terminal running `sleep` makes quit ask and lists it

## 3. Closing a pane or tab

- [x] 3.1 `close_or_ask` lists busy terminals among the panes a pane or tab close removes (`busy_terminals`, shared with quit)
- [x] 3.2 The prompt says "Close while a program is running?", Keep running / Close anyway, with a closing note
- [x] 3.3 Tests: a busy terminal pane and its tab ask (Cancel keeps it, Close anyway ends it); an idle one closes unasked; the dialog uses closing words

## 4. Wrap-up

- [x] 4.1 CHANGELOG `[Unreleased]` → Added
- [ ] 4.2 Clippy, layers, brand-check, fmt; Orca check that the prompt's list is read; `log/devlog.md` entry
