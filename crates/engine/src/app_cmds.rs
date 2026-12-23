//! Application commands: quit, about.

use crate::registry::{CommandSpec, Params};

/// `app.quit` — ask the shell to stop (the eframe loop observes `running == false`); with
/// unsaved workspace changes it raises the confirmation first.
pub fn quit() -> CommandSpec {
    CommandSpec {
        id: "app.quit",
        label: "Quit",
        menu: &["File", "Quit"],
        shortcut: Some("Ctrl+Q"),
        params: "none",
        enabled: |_session| true,
        run: |session, _params: &Params| {
            session.request_quit();
            Ok(())
        },
    }
}

impl crate::session::Session {
    /// Work that quitting would stop, one readable line each.
    pub fn background_work(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .fileops
            .jobs()
            .iter()
            .filter(|j| !j.state.is_finished())
            .map(|j| match j.files_to_answer() {
                0 => j.label.clone(),
                1 => format!("{}: 1 file needs your answer", j.label),
                n => format!("{}: {n} files need your answer", j.label),
            })
            .collect();
        for st in self.sync.states.values() {
            let name = if st.profile.name.trim().is_empty() {
                "Unnamed sync"
            } else {
                st.profile.name.as_str()
            };
            if st.busy() {
                out.push(format!("Synchronizing \u{201c}{name}\u{201d}"));
            } else if st.watching() {
                out.push(format!("Keeping \u{201c}{name}\u{201d} in sync"));
            }
        }
        // Programs running in terminals (not an idle shell): quitting ends them.
        let mut panes: Vec<_> = self.terminals.keys().copied().collect();
        panes.sort_unstable();
        out.extend(self.busy_terminals(&panes));
        out
    }
}

/// `app.about` — raise the About dialog flag (the UI renders and clears it).
pub fn about() -> CommandSpec {
    CommandSpec {
        id: "app.about",
        label: "About",
        menu: &["Help", "About"],
        shortcut: None,
        params: "none",
        enabled: |_session| true,
        run: |session, _params: &Params| {
            session.about_open = true;
            Ok(())
        },
    }
}

/// `app.licenses` — raise the Third-party Licences window flag (the UI renders and clears it).
pub fn licenses() -> CommandSpec {
    CommandSpec {
        id: "app.licenses",
        label: "Third-party Licences",
        menu: &["Help", "Third-party Licences"],
        shortcut: None,
        params: "none",
        enabled: |_session| true,
        run: |session, _params: &Params| {
            session.licenses_open = true;
            Ok(())
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::session::Session;

    #[test]
    fn quit_sets_running_false() {
        let mut session = Session::default();
        (quit().run)(&mut session, &Params::Null).expect("run");
        assert!(!session.running);
    }

    /// A program running in a terminal holds up quitting like a running copy does, and is
    /// listed by name where the OS gives it; an idle shell does not.
    #[cfg(unix)]
    #[test]
    fn quitting_asks_while_a_terminal_runs_a_program() {
        use std::time::{Duration, Instant};
        let Ok(mut term) =
            fm_term::TermSession::spawn(fm_term::Shell::Default, Some("/tmp"), 24, 80)
        else {
            return;
        };
        let mut session = Session::default();
        // Wait for the shell's prompt before typing.
        let ready = |t: &mut fm_term::TermSession, needle: &str| {
            let deadline = Instant::now() + Duration::from_secs(10);
            loop {
                t.pump();
                let snap = t.snapshot();
                if snap
                    .text_between((0, 0), (snap.rows - 1, snap.cols - 1))
                    .contains(needle)
                {
                    return true;
                }
                if Instant::now() > deadline {
                    return false;
                }
                std::thread::sleep(Duration::from_millis(10));
            }
        };
        term.write(b"echo idle-ok\r").expect("write");
        assert!(ready(&mut term, "idle-ok"));
        session.terminals.insert(7, term);
        assert!(
            session.background_work().is_empty(),
            "an idle shell is no work"
        );

        if let Some(t) = session.terminals.get_mut(&7) {
            t.write(b"sleep 30\r").expect("write");
        }
        let deadline = Instant::now() + Duration::from_secs(10);
        // Busy shows once the shell forks; the child is "sleep" only after its exec.
        let named = |s: &Session| {
            cfg!(not(target_os = "linux"))
                || s.terminals
                    .get(&7)
                    .and_then(|t| t.foreground_name())
                    .as_deref()
                    == Some("sleep")
        };
        while !(session.terminal_busy(7) && named(&session)) {
            assert!(Instant::now() < deadline, "sleep never took the terminal");
            std::thread::sleep(Duration::from_millis(10));
        }
        let work = session.background_work();
        assert_eq!(work.len(), 1, "{work:?}");
        #[cfg(target_os = "linux")]
        assert_eq!(work[0], "\u{201c}sleep\u{201d} in a terminal");

        (quit().run)(&mut session, &Params::Null).expect("run");
        assert!(session.running, "quit waits for an answer");
        let busy = session.unsaved_prompt.as_ref().map(|p| p.busy.clone());
        assert_eq!(busy, Some(work));
    }

    #[test]
    fn about_raises_the_flag() {
        let mut session = Session::default();
        (about().run)(&mut session, &Params::Null).expect("run");
        assert!(session.about_open);
    }

    #[test]
    fn commands_are_well_formed() {
        for spec in [quit(), about()] {
            assert!(!spec.id.is_empty());
            assert!(!spec.label.is_empty());
            assert!(!spec.menu.is_empty());
            assert!(!spec.params.is_empty());
        }
    }
}
