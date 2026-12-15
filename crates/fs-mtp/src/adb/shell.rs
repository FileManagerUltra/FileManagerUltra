//! One-shot commands on the phone through the "shell:" service, for what the sync protocol
//! cannot do (make folders, move, remove).
//!
//! Every argument is single-quoted, so a file name never becomes shell syntax: a `'` inside
//! it is written as `'\''`. The plain shell service does not report an exit status, so the
//! command ends with `echo` of a marker and the status, and the output is checked for it.

use super::conn::{AdbError, Connection};
use crate::session::Transport;

/// The line that ends every command's output, followed by its exit status.
pub const MARKER: &str = "fm-exit:";
/// Most output read from one command.
const OUTPUT_MAX: usize = 64 * 1024;
/// Longest command line we send.
const COMMAND_MAX: usize = 8 * 1024;

/// `arg` as one shell word.
pub fn quote(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 2);
    out.push('\'');
    for c in arg.chars() {
        if c == '\'' {
            out.push_str("'\\''");
        } else {
            out.push(c);
        }
    }
    out.push('\'');
    out
}

/// The command line for `args`: each quoted, errors folded into the output, status last.
pub fn command(args: &[&str]) -> String {
    let words: Vec<String> = args.iter().map(|a| quote(a)).collect();
    format!("{} 2>&1; echo \"{MARKER}$?\"", words.join(" "))
}

/// Run `args` on the phone. A non-zero status is `Refused` with the command's first line
/// of output (such as "mv: …: Permission denied").
pub fn run<T: Transport>(conn: &mut Connection<T>, args: &[&str]) -> Result<(), AdbError> {
    if args.iter().any(|a| a.contains('\0')) {
        return Err(AdbError::Refused(
            "this name cannot be used on the phone".into(),
        ));
    }
    let line = command(args);
    if line.len() > COMMAND_MAX {
        return Err(AdbError::Refused(
            "this path is too long for the phone".into(),
        ));
    }
    let s = conn.open(&format!("shell:{line}"))?;
    let mut out: Vec<u8> = Vec::new();
    while let Some(data) = conn.read(s)? {
        if out.len() + data.len() > OUTPUT_MAX {
            conn.close(s)?;
            return Err(AdbError::Protocol("too much output from a command"));
        }
        out.extend_from_slice(&data);
    }
    conn.close(s)?;
    status(&String::from_utf8_lossy(&out))
}

/// The outcome in a command's output.
pub fn status(output: &str) -> Result<(), AdbError> {
    let mut lines = output.lines().map(str::trim_end);
    let last = output
        .lines()
        .rev()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or_default();
    let code = last
        .strip_prefix(MARKER)
        .ok_or(AdbError::Protocol("a command ended without its status"))?;
    if code == "0" {
        return Ok(());
    }
    let reason = lines
        .find(|l| !l.is_empty() && !l.starts_with(MARKER))
        .map(|l| l.chars().take(300).collect::<String>())
        .unwrap_or_else(|| format!("the command failed ({code})"));
    Err(AdbError::Refused(reason))
}

/// Split a command line made by [`command`] back into its words (for the fake phone).
pub fn words(line: &str) -> Option<Vec<String>> {
    let body = line.strip_suffix(&format!(" 2>&1; echo \"{MARKER}$?\""))?;
    let mut out = Vec::new();
    let mut rest = body;
    loop {
        rest = rest.trim_start_matches(' ');
        if rest.is_empty() {
            return Some(out);
        }
        let mut word = String::new();
        // A word is quoted pieces, glued by the `\'` of an escaped quote.
        loop {
            if let Some(r) = rest.strip_prefix('\'') {
                let (piece, after) = r.split_once('\'')?;
                word.push_str(piece);
                rest = after;
            } else if let Some(r) = rest.strip_prefix("\\'") {
                word.push('\'');
                rest = r;
            } else {
                break;
            }
        }
        if !rest.is_empty() && !rest.starts_with(' ') {
            return None;
        }
        out.push(word);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hostile_names_stay_one_word() {
        for name in [
            "plain",
            "it's",
            "'",
            "''",
            "a b",
            "$(reboot)",
            "`id`",
            "; rm -rf /",
            "x\ny",
            "\\'",
            "-rf",
            "🙂 émoji",
        ] {
            let line = command(&["mv", "-f", "--", name, "/sdcard/b"]);
            assert_eq!(
                words(&line),
                Some(vec![
                    "mv".to_owned(),
                    "-f".into(),
                    "--".into(),
                    name.into(),
                    "/sdcard/b".into()
                ]),
                "{line}"
            );
        }
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    #[test]
    fn status_is_read_from_the_marker() {
        assert!(status("fm-exit:0\n").is_ok());
        assert!(status("\nfm-exit:0\r\n\n").is_ok());
        match status("mv: /sdcard/a: Permission denied\nfm-exit:1\n") {
            Err(AdbError::Refused(m)) => assert_eq!(m, "mv: /sdcard/a: Permission denied"),
            other => panic!("{other:?}"),
        }
        match status("fm-exit:127\n") {
            Err(AdbError::Refused(m)) => assert!(m.contains("127"), "{m}"),
            other => panic!("{other:?}"),
        }
        // Cut off before the status: never taken as success.
        assert!(matches!(status("mv: partial"), Err(AdbError::Protocol(_))));
        assert!(matches!(status(""), Err(AdbError::Protocol(_))));
    }
}
