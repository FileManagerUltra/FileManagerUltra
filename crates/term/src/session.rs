use std::io::{Read, Write};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread::JoinHandle;

use crossbeam_channel::{Receiver, Sender, bounded, unbounded};
use fm_vfs::FmError;
use portable_pty::{Child, MasterPty, PtySize, native_pty_system};

use crate::emulator::{Emulator, MAX_COLS, MAX_ROWS, MIN_SIZE, Snapshot};
use crate::quote::Dialect;
use crate::shell::Shell;

/// Largest single write accepted from the UI (keystrokes, pastes).
pub const MAX_INPUT: usize = 1024 * 1024;
/// Bytes parsed per [`TermSession::pump`] call, so output floods cannot stall a frame.
pub const PUMP_BUDGET: usize = 256 * 1024;
const CHUNK: usize = 16 * 1024;
const QUEUE_CHUNKS: usize = 64;
/// Most input bytes waiting for the shell to read them. Counted in bytes, not writes: one
/// keystroke is a write, and a shell busy with a build reads nothing for minutes.
pub const MAX_QUEUED_INPUT: usize = 4 * MAX_INPUT;

/// Whether a parent environment variable is handed to the child. App-internal and build
/// variables stay out so the shell does not see (or leak) them.
pub fn spawn_env_allowed(name: &str) -> bool {
    !(name.starts_with("FM_") || name.starts_with("CARGO_") || name == "RUST_BACKTRACE")
}

/// Result of one [`TermSession::pump`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Pump {
    /// The screen or the exit status changed.
    pub changed: bool,
    /// More output is already queued: ask for another frame.
    pub backlog: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Running,
    Exited(i32),
}

/// Submitted lines remembered between two looks of the announcer.
const MAX_SUBMITTED: usize = 16;

fn io_err(e: impl std::fmt::Display) -> FmError {
    FmError::backend("term", e.to_string())
}

/// One shell on a pty. The parser lives on the caller's thread; reading and writing the
/// pty happen on helper threads, so nothing here blocks a frame.
pub struct TermSession {
    emulator: Emulator,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    output: Receiver<Vec<u8>>,
    input: Sender<Vec<u8>>,
    /// Bytes sent to `input` and not yet written to the pty (at most [`MAX_QUEUED_INPUT`]).
    queued: Arc<AtomicUsize>,
    status: Status,
    reader: Option<JoinHandle<()>>,
    dialect: Dialect,
    /// The folder the shell started in, last reported, or was last sent to (`note_cwd`).
    known_dir: Option<String>,
    /// Logical lines the user submitted (`(first row, last row)` absolute), oldest first,
    /// so the announcer can skip the echo of the command line.
    submitted: Vec<(u64, u64)>,
}

impl TermSession {
    pub fn scrollback_capacity(&self) -> usize {
        self.emulator.scrollback_capacity()
    }

    /// Start `shell` in `cwd` (or the shell's default directory).
    pub fn spawn(shell: Shell, cwd: Option<&str>, rows: u16, cols: u16) -> Result<Self, FmError> {
        Self::spawn_with_scrollback(shell, cwd, rows, cols, crate::SCROLLBACK)
    }

    pub fn spawn_with_scrollback(
        shell: Shell,
        cwd: Option<&str>,
        rows: u16,
        cols: u16,
        scrollback: usize,
    ) -> Result<Self, FmError> {
        let (program, dialect) = shell.resolve()?;
        let rows = rows.clamp(MIN_SIZE, MAX_ROWS);
        let cols = cols.clamp(MIN_SIZE, MAX_COLS);
        let pair = native_pty_system()
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(io_err)?;

        let mut cmd = program.command();
        for (name, _) in std::env::vars_os() {
            if name.to_str().is_none_or(|n| !spawn_env_allowed(n)) {
                cmd.env_remove(name);
            }
        }
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        // Shells that cannot be asked where they are report it from their prompt.
        match dialect {
            Dialect::PowerShell => {
                cmd.args(["-NoExit", "-EncodedCommand", &crate::cwd::powershell_hook()]);
            }
            Dialect::Cmd if cfg!(windows) => {
                let own = std::env::var("PROMPT").ok();
                cmd.env("PROMPT", crate::cwd::cmd_prompt(own.as_deref()));
            }
            _ => {}
        }
        if let Some(dir) = cwd {
            cmd.cwd(dir);
        }
        let child = pair.slave.spawn_command(cmd).map_err(io_err)?;
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader().map_err(io_err)?;
        let mut writer = pair.master.take_writer().map_err(io_err)?;

        let (out_tx, output) = bounded::<Vec<u8>>(QUEUE_CHUNKS);
        let reader = std::thread::Builder::new()
            .name("fm-term-read".into())
            .spawn(move || {
                let mut buf = vec![0u8; CHUNK];
                loop {
                    match reader.read(&mut buf) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            let chunk = buf.get(..n).unwrap_or_default().to_vec();
                            if out_tx.send(chunk).is_err() {
                                break;
                            }
                        }
                    }
                }
            })
            .map_err(FmError::Io)?;

        // Unbounded in count, bounded in bytes by `queued`: input waits for a busy shell.
        let (input, in_rx) = unbounded::<Vec<u8>>();
        let queued = Arc::new(AtomicUsize::new(0));
        let written = Arc::clone(&queued);
        std::thread::Builder::new()
            .name("fm-term-write".into())
            .spawn(move || {
                while let Ok(bytes) = in_rx.recv() {
                    let ok = writer
                        .write_all(&bytes)
                        .and_then(|()| writer.flush())
                        .is_ok();
                    written.fetch_sub(bytes.len(), Ordering::AcqRel);
                    if !ok {
                        break;
                    }
                }
            })
            .map_err(FmError::Io)?;

        Ok(Self {
            emulator: Emulator::with_scrollback(rows, cols, scrollback),
            master: pair.master,
            child,
            output,
            input,
            queued,
            status: Status::Running,
            reader: Some(reader),
            dialect,
            known_dir: cwd.map(str::to_string),
            submitted: Vec::new(),
        })
    }

    /// Queue bytes for the shell. Typing snaps the view back to the live screen.
    pub fn write(&mut self, bytes: &[u8]) -> Result<(), FmError> {
        if bytes.len() > MAX_INPUT {
            return Err(FmError::InvalidParams(format!(
                "input larger than {MAX_INPUT} bytes"
            )));
        }
        if bytes.is_empty() || self.status != Status::Running {
            return Ok(());
        }
        self.emulator.scroll_to_bottom();
        if bytes.iter().any(|b| matches!(b, b'\r' | b'\n'))
            && let Some(row) = self.emulator.cursor_abs_row()
        {
            if self.submitted.len() >= MAX_SUBMITTED {
                self.submitted.remove(0);
            }
            self.submitted.push((self.emulator.line_start(row), row));
        }
        if !self.queue(bytes) {
            return Err(FmError::backend(
                "term",
                "the shell is not reading input (more than 4 MB is waiting)",
            ));
        }
        Ok(())
    }

    /// Hand `bytes` to the writer thread, after everything queued before; `false` when that
    /// would put more than [`MAX_QUEUED_INPUT`] bytes in waiting. A shell that is gone takes
    /// nothing and reports nothing.
    fn queue(&self, bytes: &[u8]) -> bool {
        let reserved = self
            .queued
            .try_update(Ordering::AcqRel, Ordering::Acquire, |q| {
                q.checked_add(bytes.len())
                    .filter(|&total| total <= MAX_QUEUED_INPUT)
            })
            .is_ok();
        if reserved && self.input.send(bytes.to_vec()).is_err() {
            self.queued.fetch_sub(bytes.len(), Ordering::AcqRel);
        }
        reserved
    }

    /// Feed pending output to the parser (bounded by [`PUMP_BUDGET`]) and notice exit.
    pub fn pump(&mut self) -> Pump {
        let mut used = 0;
        let was = self.status;
        while used < PUMP_BUDGET {
            match self.output.try_recv() {
                Ok(chunk) => {
                    used += chunk.len();
                    self.emulator.feed(&chunk);
                }
                Err(_) => break,
            }
        }
        if let Some(dir) = self.emulator.take_cwd() {
            self.known_dir = Some(dir);
        }
        let replies = self.emulator.take_replies();
        if !replies.is_empty() {
            // Best effort: past the cap an answer is lost; nothing blocks the frame.
            let _ = self.queue(&replies);
        }
        let backlog = !self.output.is_empty();
        if !backlog
            && self.status == Status::Running
            && let Ok(Some(code)) = self.child.try_wait().map(|s| s.map(|s| s.exit_code()))
        {
            self.status = Status::Exited(i32::try_from(code).unwrap_or(i32::MAX));
        }
        Pump {
            changed: used > 0 || was != self.status,
            backlog,
        }
    }

    /// Text the program asked to copy to the clipboard (OSC 52) since the last call.
    pub fn take_clipboard(&mut self) -> Option<String> {
        self.emulator.take_clipboard()
    }

    /// Scrollback erases and resets since the last call (Console diagnostics).
    pub fn take_erases(&mut self) -> Vec<crate::Erase> {
        self.emulator.take_erases()
    }

    /// The command language of the running shell, for quoting paths sent to it.
    pub fn dialect(&self) -> Dialect {
        self.dialect
    }

    pub fn status(&self) -> Status {
        self.status
    }

    pub fn mouse(&mut self, event: crate::MouseEvent) -> Result<(), FmError> {
        let bytes = self.emulator.mouse_report(event)?;
        self.write(&bytes)
    }

    /// Whether something other than the shell owns the terminal (a running command).
    /// Always `false` where the platform cannot tell.
    pub fn has_foreground_job(&self) -> bool {
        if self.status != Status::Running {
            return false;
        }
        #[cfg(unix)]
        {
            if let (Some(fg), Some(shell)) =
                (self.master.process_group_leader(), self.child.process_id())
            {
                return u32::try_from(fg).is_ok_and(|fg| fg != shell);
            }
        }
        false
    }

    /// The name of the program running in the foreground, where the OS shows it without FFI
    /// (Linux: `/proc/<group>/comm`). `None` while only the shell runs or where it cannot be
    /// read. The name comes from another process, so it is cleaned: control characters are
    /// dropped and it is capped at 32 characters.
    pub fn foreground_name(&self) -> Option<String> {
        if !self.has_foreground_job() {
            return None;
        }
        #[cfg(target_os = "linux")]
        {
            let group = self.master.process_group_leader()?;
            let raw = std::fs::read(format!("/proc/{group}/comm")).ok()?;
            let raw = raw.get(..raw.len().min(256)).unwrap_or_default();
            let name: String = String::from_utf8_lossy(raw)
                .chars()
                .filter(|c| !c.is_control())
                .take(32)
                .collect();
            let name = name.trim();
            return (!name.is_empty()).then(|| name.to_string());
        }
        #[allow(unreachable_code)]
        None
    }

    pub fn process_id(&self) -> Option<u32> {
        self.child.process_id()
    }

    /// The shell's current folder: its real working directory where the OS shows it
    /// without FFI (Linux), else the folder it last reported (OSC 7 / OSC 9;9, see
    /// `crate::cwd`), started in or was last sent to.
    pub fn cwd(&self) -> Option<String> {
        #[cfg(target_os = "linux")]
        if let Some(dir) = self
            .process_id()
            .and_then(|pid| std::fs::read_link(format!("/proc/{pid}/cwd")).ok())
            .and_then(|path| path.to_str().map(str::to_string))
        {
            return Some(dir);
        }
        self.known_dir.clone()
    }

    /// Remember that the app sent the shell to `dir` (`cd` to another pane's folder).
    pub fn note_cwd(&mut self, dir: &str) {
        self.known_dir = Some(dir.to_string());
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.clamp(MIN_SIZE, MAX_ROWS);
        let cols = cols.clamp(MIN_SIZE, MAX_COLS);
        if self.emulator.size() == (rows, cols) {
            return;
        }
        self.emulator.resize(rows, cols);
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
    }

    pub fn scroll(&mut self, lines: i32) {
        self.emulator.scroll(lines);
    }

    /// `(scrollback offset, retained history rows)`.
    pub fn scroll_extent(&self) -> (usize, usize) {
        self.emulator.scroll_extent()
    }

    pub fn text_between(&mut self, a: (usize, u16), b: (usize, u16)) -> String {
        self.emulator.text_between(a, b)
    }

    pub fn clear_scrollback(&mut self) {
        self.emulator.clear_scrollback();
    }

    /// Rows that scrolled off the top of the normal screen since the start.
    pub fn rows_scrolled_total(&self) -> u64 {
        self.emulator.rows_scrolled_total()
    }

    /// The cursor's absolute row; `None` on the alternate screen.
    pub fn cursor_abs_row(&self) -> Option<u64> {
        self.emulator.cursor_abs_row()
    }

    /// Read absolute rows `[from, to)`, stopping after about `max_chars` characters.
    pub fn read_rows(&self, from: u64, to: u64, max_chars: usize) -> crate::RowRead {
        self.emulator.read_rows(from, to, max_chars)
    }

    /// One row's text by absolute number.
    pub fn row_text(&self, abs: u64) -> Option<crate::RowText> {
        self.emulator.row_text(abs)
    }

    /// Differs whenever the text may have changed.
    pub fn revision(&self) -> u64 {
        self.emulator.revision()
    }

    pub fn numbering(&self) -> crate::Numbering {
        self.emulator.numbering()
    }

    /// Goes on copying the text for Find; see [`crate::TextCopy::advance`].
    pub fn copy_text(
        &self,
        copy: &mut crate::TextCopy,
        budget: std::time::Duration,
    ) -> Option<crate::TermText> {
        copy.advance(&self.emulator, budget)
    }

    /// The absolute row where the logical line containing `abs` starts.
    pub fn line_start(&self, abs: u64) -> u64 {
        self.emulator.line_start(abs)
    }

    /// The lines submitted with Enter since the last call, as `(first row, last row)`.
    pub fn take_submitted(&mut self) -> Vec<(u64, u64)> {
        std::mem::take(&mut self.submitted)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.emulator.snapshot()
    }
}

impl std::fmt::Debug for TermSession {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TermSession")
            .field("status", &self.status)
            .finish_non_exhaustive()
    }
}

impl Drop for TermSession {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.try_wait();
        // The reader ends when the pty closes; never join (it could block on a stuck child).
        drop(self.reader.take());
    }
}

#[cfg(all(test, unix))]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn spawn() -> Option<TermSession> {
        TermSession::spawn(Shell::Default, Some("/tmp"), 24, 80).ok()
    }

    fn wait_for(s: &mut TermSession, needle: &str) -> bool {
        wait_up_to(s, needle, Duration::from_secs(10))
    }

    fn wait_up_to(s: &mut TermSession, needle: &str, limit: Duration) -> bool {
        let deadline = Instant::now() + limit;
        while Instant::now() < deadline {
            s.pump();
            let snap = s.snapshot();
            if snap
                .text_between((0, 0), (snap.rows - 1, snap.cols - 1))
                .contains(needle)
            {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    fn echo_round_trips_through_the_pty() {
        let Some(mut s) = spawn() else { return };
        s.write(b"echo fm-$((20+22))-ok\r").expect("write");
        assert!(wait_for(&mut s, "fm-42-ok"), "echo output never arrived");
    }

    #[test]
    fn a_running_command_is_seen_as_a_foreground_job() {
        let Some(mut s) = spawn() else { return };
        s.write(b"echo ready\r").expect("write");
        assert!(wait_for(&mut s, "ready"));
        assert!(!s.has_foreground_job(), "only the shell runs");
        assert_eq!(s.foreground_name(), None);
        s.write(b"sleep 30\r").expect("write");
        let deadline = Instant::now() + Duration::from_secs(10);
        // Busy shows as soon as the shell forks; the child is named "sleep" only after its
        // exec, a moment later.
        let named = |s: &TermSession| {
            cfg!(not(target_os = "linux")) || s.foreground_name().as_deref() == Some("sleep")
        };
        while !(s.has_foreground_job() && named(&s)) {
            assert!(Instant::now() < deadline, "sleep never took the terminal");
            s.pump();
            std::thread::sleep(Duration::from_millis(10));
        }
        // Ctrl+C ends it and the shell has the terminal again.
        s.write(b"\x03").expect("interrupt");
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.has_foreground_job() {
            assert!(Instant::now() < deadline, "sleep kept the terminal");
            s.pump();
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn typing_while_the_shell_is_busy_waits_instead_of_failing() {
        let Some(mut s) = spawn() else { return };
        s.write(b"echo ready\r").expect("write");
        assert!(wait_for(&mut s, "ready"));
        // Raw input, so the pty keeps every byte; then nothing reads for two seconds while
        // 120 kB arrive one small write at a time, more than the pty itself holds.
        // (`tr`: macOS pads the count with spaces.)
        s.write(
            b"stty -icanon -echo; printf 'ra%s\\n' w; sleep 2; head -c 120000 | wc -c | tr -d ' ' | sed 's/^/got=/'; stty sane\r",
        )
        .expect("write");
        // Not the echo of the line: that shows before `stty` ran, while the pty still edits
        // lines and may drop what does not fit.
        assert!(wait_for(&mut s, "raw"));
        for _ in 0..6000 {
            s.write(b"0123456789abcdefghi\n")
                .expect("queued, not refused");
        }
        // A pty takes about 1 kB at a time on macOS: over a hundred turns on a busy machine.
        assert!(
            wait_up_to(&mut s, "got=120000", Duration::from_secs(60)),
            "every byte arrived"
        );
    }

    #[test]
    fn starts_in_the_requested_directory() {
        let Some(mut s) = spawn() else { return };
        s.write(b"pwd\r").expect("write");
        assert!(wait_for(&mut s, "/tmp"));
    }

    #[test]
    fn resize_reaches_the_shell() {
        let Some(mut s) = spawn() else { return };
        s.resize(10, 33);
        s.write(b"stty size\r").expect("write");
        assert!(wait_for(&mut s, "10 33"));
        assert_eq!(s.snapshot().cols, 33);
    }

    #[test]
    fn the_current_folder_follows_the_shell() {
        let Some(mut s) = spawn() else { return };
        assert!(s.cwd().is_some_and(|d| d.ends_with("tmp")), "{:?}", s.cwd());
        if cfg!(target_os = "linux") {
            let dir = tempfile::tempdir().expect("tmp");
            let path = dir.path().to_str().expect("utf8").to_string();
            s.write(format!("cd '{path}' && echo moved-$((40+2))\r").as_bytes())
                .expect("write");
            assert!(wait_for(&mut s, "moved-42"));
            assert_eq!(s.cwd().as_deref(), Some(path.as_str()));
        } else {
            s.note_cwd("/elsewhere");
            assert_eq!(s.cwd().as_deref(), Some("/elsewhere"));
        }
    }

    #[test]
    fn a_folder_the_shell_reports_is_its_current_folder_where_the_os_does_not_say() {
        let Some(mut s) = spawn() else { return };
        let dir = tempfile::tempdir().expect("tmp");
        let path = dir.path().to_str().expect("utf8").to_string();
        // OSC 7, as zsh, fish and many prompts send it; the shell itself stays in /tmp.
        s.write(
            format!("printf '\\033]7;file://localhost{path}\\007'; echo sent-$((40+2))\r")
                .as_bytes(),
        )
        .expect("write");
        assert!(wait_for(&mut s, "sent-42"));
        s.pump();
        if cfg!(target_os = "linux") {
            // Linux shows the real working directory, which wins.
            assert!(s.cwd().is_some_and(|d| d.ends_with("tmp")), "{:?}", s.cwd());
        } else {
            assert_eq!(s.cwd().as_deref(), Some(path.as_str()));
        }
    }

    #[test]
    fn exit_code_is_reported() {
        let Some(mut s) = spawn() else { return };
        s.write(b"exit 7\r").expect("write");
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.status() == Status::Running && Instant::now() < deadline {
            s.pump();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(s.status(), Status::Exited(7));
        s.write(b"ignored").expect("writes after exit are ignored");
    }

    #[test]
    fn dropping_the_session_kills_the_child() {
        let Some(s) = spawn() else { return };
        let Some(pid) = s.process_id() else { return };
        let proc_dir = format!("/proc/{pid}");
        drop(s);
        let deadline = Instant::now() + Duration::from_secs(5);
        while std::path::Path::new(&proc_dir).exists() && Instant::now() < deadline {
            // A killed, unreaped child lingers as a zombie; reading its state tells them apart.
            let state = std::fs::read_to_string(format!("{proc_dir}/stat")).unwrap_or_default();
            if state
                .split(')')
                .nth(1)
                .is_some_and(|r| r.trim_start().starts_with('Z'))
            {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(!std::path::Path::new(&proc_dir).exists() || cfg!(not(target_os = "linux")));
    }

    #[test]
    fn output_flood_is_pumped_within_the_budget() {
        let Some(mut s) = spawn() else { return };
        s.write(b"yes flood | head -c 20000000\r").expect("write");
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut saw_backlog = false;
        while Instant::now() < deadline && !saw_backlog {
            saw_backlog = s.pump().backlog;
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(
            saw_backlog,
            "a flood should leave a backlog beyond one frame's budget"
        );
    }

    #[test]
    fn oversized_input_is_rejected() {
        let Some(mut s) = spawn() else { return };
        assert!(s.write(&vec![b'x'; MAX_INPUT + 1]).is_err());
    }

    #[test]
    fn app_variables_are_not_passed_on() {
        assert!(!spawn_env_allowed("FM_WAYLAND"));
        assert!(!spawn_env_allowed("CARGO_TARGET_DIR"));
        assert!(spawn_env_allowed("PATH"));
        assert!(spawn_env_allowed("HOME"));
    }
}

/// Windows shells cannot be asked for their folder; they report it from their prompt.
#[cfg(all(test, windows))]
#[allow(clippy::expect_used)]
mod windows_tests {
    use super::*;
    use std::time::{Duration, Instant};

    /// The same folder: case-insensitive, and an 8.3 short path (`RUNNER~1`, as the
    /// temp folder can be) equals its long form, which is what the shells report.
    fn same_dir(a: &str, b: &str) -> bool {
        a.eq_ignore_ascii_case(b)
            || matches!(
                (std::fs::canonicalize(a), std::fs::canonicalize(b)),
                (Ok(x), Ok(y)) if x == y
            )
    }

    /// Pump until the shell's folder is `want`.
    fn wait_cwd(s: &mut TermSession, want: &str) -> Option<String> {
        let deadline = Instant::now() + Duration::from_secs(30);
        while Instant::now() < deadline {
            s.pump();
            if s.cwd().is_some_and(|d| same_dir(&d, want)) {
                return s.cwd();
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        s.cwd()
    }

    fn follows_cd(shell: Shell, cd: &str) {
        let start = std::env::temp_dir();
        let start = start
            .to_str()
            .expect("utf8")
            .trim_end_matches('\\')
            .to_string();
        let mut s = TermSession::spawn(shell, Some(&start), 24, 120).expect("spawn");
        let target = tempfile::tempdir().expect("tmp");
        let target = target.path().to_str().expect("utf8").to_string();
        // Wait for the first prompt (it reports the start folder) before typing.
        let _ = wait_cwd(&mut s, &start);
        s.write(format!("{cd} \"{target}\"\r").as_bytes())
            .expect("write");
        let seen = wait_cwd(&mut s, &target);
        assert!(
            seen.as_deref().is_some_and(|d| same_dir(d, &target)),
            "{shell:?}: the terminal still thinks it is in {seen:?}, not {target}"
        );
    }

    #[test]
    fn powershell_reports_its_folder_after_cd() {
        follows_cd(Shell::PowerShell, "Set-Location -LiteralPath");
    }

    #[test]
    fn cmd_reports_its_folder_after_cd() {
        follows_cd(Shell::Cmd, "cd /d");
    }
}
