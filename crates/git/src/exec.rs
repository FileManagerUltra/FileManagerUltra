//! Runs the user's `git` for the operations that must behave exactly as in a terminal
//! (hooks, signing, credential helpers): staging, commit, push.
//!
//! Always an argument vector, never a shell; user paths go after `--` and are taken
//! literally (no pathspec magic). The environment is fixed so nothing can wait for input
//! nobody sees, and both the runtime and the captured output are bounded.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use crate::GitError;

/// Captured bytes kept per stream; the rest is read and dropped.
pub const MAX_OUTPUT: usize = 256 * 1024;
/// Longest argument vector, and the most paths a single run may name.
pub const MAX_ARGS: usize = 20_000;
/// Longest single path, in bytes.
pub const MAX_PATH_BYTES: usize = 4096;
/// Longest commit message, in bytes.
pub const MAX_MESSAGE: usize = 256 * 1024;
/// Longest live output line passed to [`Run::on_line`]; longer lines are cut.
pub const MAX_LINE: usize = 1000;

/// Receives git's output (hooks included) line by line while it runs.
pub type LineSink = Arc<dyn Fn(&str) + Send + Sync>;

/// What a finished run produced.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// Exit code; `None` when the process was killed (timeout, cancel) or by a signal.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
    /// More output than [`MAX_OUTPUT`] was produced and the rest dropped.
    pub truncated: bool,
    pub timed_out: bool,
    pub cancelled: bool,
}

impl Output {
    pub fn success(&self) -> bool {
        self.code == Some(0)
    }

    /// Whatever git said, most useful part first: stderr, else stdout.
    pub fn message(&self) -> String {
        let text = if self.stderr.trim().is_empty() {
            &self.stdout
        } else {
            &self.stderr
        };
        text.trim().to_string()
    }
}

/// How to run one `git` command.
pub struct Run<'a> {
    pub root: &'a Path,
    /// Arguments after `git`, e.g. `["add", "--", "a.txt"]`.
    pub args: &'a [String],
    /// Written to the process's stdin (commit messages go here, never into argv).
    pub stdin: Option<&'a [u8]>,
    pub timeout: Duration,
    /// Any of these set stops the run, git and whatever it started (hooks).
    pub cancel: &'a [&'a AtomicBool],
    /// Called with each non-empty output line (stdout and stderr, `\r` progress included)
    /// as it arrives.
    pub on_line: Option<LineSink>,
}

/// The `git` executable on `PATH`, if any.
pub fn locate() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let names: &[&str] = if cfg!(windows) {
        &["git.exe", "git.cmd"]
    } else {
        &["git"]
    };
    std::env::split_paths(&path)
        .flat_map(|dir| names.iter().map(move |n| dir.join(n)))
        .find(|candidate| candidate.is_file())
}

/// The command as a user would type it, for logs. Arguments that need it are quoted.
pub fn command_line(args: &[String]) -> String {
    let mut out = String::from("git");
    for arg in args {
        out.push(' ');
        let plain = !arg.is_empty()
            && arg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || "-_./=:@%+,~".contains(c));
        if plain {
            out.push_str(arg);
        } else {
            out.push('\'');
            out.push_str(&arg.replace('\'', "'\\''").replace('\n', "\\n"));
            out.push('\'');
        }
    }
    out
}

/// A path that may be passed to git: relative, inside the repository, no NUL, bounded.
pub fn check_path(path: &str) -> Result<(), GitError> {
    let bad = path.is_empty()
        || path.len() > MAX_PATH_BYTES
        || path.contains('\0')
        || path.starts_with('/')
        || path.starts_with('\\')
        || path.split(['/', '\\']).any(|c| c == "..")
        || path.as_bytes().get(1) == Some(&b':');
    if bad {
        return Err(GitError(format!(
            "not a path inside the repository: {path}"
        )));
    }
    Ok(())
}

/// `args` for `git <verb> [flags] -- <paths>`.
pub fn with_paths(verb: &[&str], paths: &[String]) -> Result<Vec<String>, GitError> {
    if paths.is_empty() {
        return Err(GitError("no files given".into()));
    }
    if paths.len() > MAX_ARGS {
        return Err(GitError(format!("more than {MAX_ARGS} files at once")));
    }
    for path in paths {
        check_path(path)?;
    }
    let mut args: Vec<String> = verb.iter().map(|a| (*a).to_string()).collect();
    args.push("--".to_string());
    args.extend(paths.iter().cloned());
    Ok(args)
}

/// Run `git` and wait for it, killing it on timeout or cancel.
pub fn run(run: &Run<'_>) -> Result<Output, GitError> {
    let git = locate().ok_or_else(|| {
        GitError("git was not found; install it (git-scm.com) and make sure it is on PATH".into())
    })?;
    if run.args.len() > MAX_ARGS + 8 {
        return Err(GitError("too many arguments".into()));
    }
    let mut command = Command::new(git);
    command
        .args(run.args)
        .current_dir(run.root)
        .stdin(if run.stdin.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // Nothing may wait for a password or a question nobody sees.
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GCM_INTERACTIVE", "never")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_EDITOR", "true")
        .env("GIT_PAGER", "cat");
    // Its own process group, so a cancel or timeout can stop the hooks git started too.
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    if !cfg!(windows) {
        // ssh would otherwise ask for a passphrase on the terminal that started the app.
        command
            .env("SSH_ASKPASS_REQUIRE", "force")
            .env("SSH_ASKPASS", "false");
    }
    let mut child = command
        .spawn()
        .map_err(|e| GitError(format!("could not start git: {e}")))?;
    let writer = child.stdin.take().zip(run.stdin).map(|(mut pipe, bytes)| {
        let bytes = bytes.to_vec();
        std::thread::spawn(move || {
            // A process that exits early closes the pipe; its exit code says why.
            let _ = pipe.write_all(&bytes);
        })
    });
    let out = child.stdout.take().map(|s| capture(s, run.on_line.clone()));
    let err = child.stderr.take().map(|s| capture(s, run.on_line.clone()));
    let started = Instant::now();
    let mut result = Output::default();
    loop {
        match child.try_wait() {
            Ok(Some(status)) => {
                result.code = status.code();
                break;
            }
            Ok(None) => {}
            Err(e) => return Err(GitError(format!("could not wait for git: {e}"))),
        }
        if run.cancel.iter().any(|c| c.load(Ordering::Relaxed)) {
            result.cancelled = true;
        } else if started.elapsed() >= run.timeout {
            result.timed_out = true;
        }
        if result.cancelled || result.timed_out {
            kill_tree(&mut child);
            break;
        }
        std::thread::sleep(Duration::from_millis(15));
    }
    if let Some(writer) = writer {
        let _ = writer.join();
    }
    for (slot, handle) in [(&mut result.stdout, out), (&mut result.stderr, err)] {
        // A killed process can leave a grandchild (a hook's `sleep`) holding the pipe open.
        let wait = if result.timed_out || result.cancelled {
            Duration::from_millis(300)
        } else {
            Duration::from_secs(30)
        };
        if let Some((text, cut)) = handle.and_then(|rx| rx.recv_timeout(wait).ok()) {
            *slot = text;
            result.truncated |= cut;
        }
    }
    Ok(result)
}

/// Stop git and everything in its process group (hooks and what they started), then git
/// itself for certain.
fn kill_tree(child: &mut Child) {
    let pid = child.id().to_string();
    #[cfg(unix)]
    let mut killer = {
        let mut c = Command::new("kill");
        c.args(["-TERM", "--", &format!("-{pid}")]);
        c
    };
    #[cfg(windows)]
    let mut killer = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("taskkill");
        c.args(["/T", "/F", "/PID", &pid]);
        c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        c
    };
    #[cfg(any(unix, windows))]
    {
        let _ = killer
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
}

type Captured = mpsc::Receiver<(String, bool)>;

/// Splits a byte stream into lines (`\n` or `\r`) for a live sink, bounded per line.
#[derive(Default)]
struct Lines {
    pending: Vec<u8>,
}

impl Lines {
    fn feed(&mut self, bytes: &[u8], sink: &LineSink) {
        for &b in bytes {
            if b == b'\n' || b == b'\r' {
                self.flush(sink);
            } else if self.pending.len() < MAX_LINE {
                self.pending.push(b);
            }
        }
    }

    fn flush(&mut self, sink: &LineSink) {
        let line = String::from_utf8_lossy(&self.pending);
        let line = line.trim_end();
        if !line.trim().is_empty() {
            sink(line);
        }
        self.pending.clear();
    }
}

fn capture(mut stream: impl Read + Send + 'static, on_line: Option<LineSink>) -> Captured {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut kept = Vec::new();
        let mut cut = false;
        let mut lines = Lines::default();
        let mut chunk = [0u8; 8192];
        while let Ok(n) = stream.read(&mut chunk) {
            if n == 0 {
                break;
            }
            let read = chunk.get(..n).unwrap_or_default();
            if let Some(sink) = &on_line {
                lines.feed(read, sink);
            }
            let room = MAX_OUTPUT.saturating_sub(kept.len());
            if let Some(part) = read.get(..n.min(room)) {
                kept.extend_from_slice(part);
            }
            cut |= n > room;
        }
        if let Some(sink) = &on_line {
            lines.flush(sink);
        }
        let _ = tx.send((String::from_utf8_lossy(&kept).into_owned(), cut));
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    fn collect() -> (LineSink, Arc<std::sync::Mutex<Vec<String>>>) {
        let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
        let sink_seen = seen.clone();
        let sink: LineSink = Arc::new(move |line: &str| {
            sink_seen
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(line.to_string());
        });
        (sink, seen)
    }

    #[test]
    fn live_lines_split_on_newlines_and_carriage_returns_and_stay_bounded() {
        let (sink, seen) = collect();
        let mut lines = Lines::default();
        lines.feed(b"one\r\ntw", &sink);
        lines.feed(b"o\rWriting 50%\rWriting 100%\n\n   \n", &sink);
        lines.feed(&[b'x'; MAX_LINE * 2], &sink);
        lines.flush(&sink);
        let got = seen.lock().unwrap_or_else(|p| p.into_inner()).clone();
        assert_eq!(
            got.get(..4).map(<[String]>::to_vec),
            Some(vec![
                "one".to_string(),
                "two".to_string(),
                "Writing 50%".to_string(),
                "Writing 100%".to_string(),
            ])
        );
        assert_eq!(got.get(4).map(String::len), Some(MAX_LINE));
        assert_eq!(got.len(), 5);
    }

    /// A cancelled run stops what git started too (here a shell alias standing in for a
    /// hook), and its output arrived line by line before that.
    #[cfg(unix)]
    #[test]
    fn cancel_stops_git_and_the_processes_it_started() {
        if locate().is_none() {
            eprintln!("skipping: git not installed");
            return;
        }
        let dir = tempfile::tempdir().expect("tempdir");
        let marker = dir.path().join("hook-finished");
        let args: Vec<String> = [
            "-c",
            "alias.slow=!echo started; sleep 2; touch hook-finished",
            "slow",
        ]
        .map(String::from)
        .to_vec();
        let (sink, seen) = collect();
        let cancel = AtomicBool::new(false);
        let started = Instant::now();
        let out = std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                run(&Run {
                    root: dir.path(),
                    args: &args,
                    stdin: None,
                    timeout: Duration::from_secs(30),
                    cancel: &[&cancel],
                    on_line: Some(sink.clone()),
                })
            });
            while seen.lock().unwrap_or_else(|p| p.into_inner()).is_empty() {
                assert!(
                    started.elapsed() < Duration::from_secs(10),
                    "no live output"
                );
                std::thread::sleep(Duration::from_millis(10));
            }
            cancel.store(true, Ordering::Relaxed);
            worker.join().expect("join")
        })
        .expect("run");
        assert!(out.cancelled);
        assert!(
            started.elapsed() < Duration::from_secs(2),
            "cancel was slow"
        );
        std::thread::sleep(Duration::from_millis(2500));
        assert!(!marker.exists(), "the alias kept running after cancel");
        assert_eq!(
            seen.lock()
                .unwrap_or_else(|p| p.into_inner())
                .first()
                .map(String::as_str),
            Some("started")
        );
    }

    #[test]
    fn paths_must_stay_inside_the_repository() {
        for bad in [
            "",
            "/etc/passwd",
            "../x",
            "a/../../x",
            "a\0b",
            "C:/x",
            "\\\\host\\share",
        ] {
            assert!(check_path(bad).is_err(), "{bad:?}");
        }
        for good in ["a.txt", "dir/sub/file", "--force; rm -rf ~", "line\nbreak"] {
            assert!(check_path(good).is_ok(), "{good:?}");
        }
    }

    #[test]
    fn hostile_names_come_after_the_separator() {
        let paths = vec!["--force; rm -rf ~".to_string(), "a b".to_string()];
        let args = with_paths(&["add"], &paths).expect("args");
        assert_eq!(args, ["add", "--", "--force; rm -rf ~", "a b"]);
        assert!(with_paths(&["add"], &[]).is_err());
        assert!(with_paths(&["add"], &["../x".to_string()]).is_err());
    }

    #[test]
    fn the_logged_command_line_is_copy_pasteable() {
        let args: Vec<String> = ["commit", "-F", "-", "--", "it's here.txt", "x\ny"]
            .into_iter()
            .map(String::from)
            .collect();
        assert_eq!(
            command_line(&args),
            "git commit -F - -- 'it'\\''s here.txt' 'x\\ny'"
        );
    }
}
