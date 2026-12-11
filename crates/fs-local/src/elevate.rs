//! Owner and permission changes with administrator rights, after the user chose it for
//! one apply (capability `security`, "Elevated owner and permission changes").
//!
//! Exactly one fixed program runs, never a shell string built from input:
//! - Linux: `/usr/bin/pkexec /usr/bin/chown -h [-R] -- SPEC PATH` (or `/usr/bin/chmod -- MODE
//!   PATH`); polkit's own dialog asks for the password.
//! - macOS: `/usr/bin/osascript` with a fixed script that passes every value through
//!   `quoted form of` to `do shell script … with administrator privileges`; the values
//!   arrive as `argv`, never inside the script text.
//!
//! Owner and group are numbers, the path is absolute and canonical (its folder resolved,
//! its final component kept, so a final symlink is changed itself with `-h`), `--` ends the
//! options, and nothing about the elevated session is kept. The app never sees the password.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

use fm_vfs::FmError;

/// What to change with administrator rights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Elevated {
    /// New uid and/or gid; `recursive` changes everything inside a folder too (links are
    /// changed themselves, never followed).
    Chown {
        uid: Option<u32>,
        gid: Option<u32>,
        recursive: bool,
    },
    /// New permission bits of one item (never recursive: `chmod -R` cannot keep each file's
    /// execute bits).
    Chmod { mode: u32 },
}

/// The program and its arguments for `op` on `path`; nothing is run.
pub fn command(op: Elevated, path: &Path) -> Result<(PathBuf, Vec<OsString>), FmError> {
    let path = canonical(path)?;
    let mut args: Vec<OsString> = Vec::new();
    match op {
        Elevated::Chown {
            uid,
            gid,
            recursive,
        } => {
            let spec = match (uid, gid) {
                (Some(u), Some(g)) => format!("{u}:{g}"),
                (Some(u), None) => u.to_string(),
                (None, Some(g)) => format!(":{g}"),
                (None, None) => return Err(FmError::InvalidParams("nothing to change".into())),
            };
            let flags = if recursive { "-hR" } else { "-h" };
            platform_chown(&mut args, flags, &spec, path.as_os_str().to_owned())
        }
        Elevated::Chmod { mode } => {
            if mode > 0o7777 {
                return Err(FmError::InvalidParams(
                    "mode must be 0..=7777 (octal)".into(),
                ));
            }
            if std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_symlink()) {
                return Err(FmError::Unsupported(
                    "permissions of a symbolic link cannot be changed",
                ));
            }
            platform_chmod(&mut args, &format!("{mode:o}"), path.as_os_str().to_owned())
        }
    }
}

/// Run `op` on `path` with administrator rights; `Cancelled` when the user dismissed the
/// password dialog.
pub fn run(op: Elevated, path: &Path) -> Result<(), FmError> {
    let (program, args) = command(op, path)?;
    if !program.exists() {
        return Err(FmError::Unsupported(
            "administrator rights cannot be requested here (polkit's pkexec is not installed)",
        ));
    }
    let out = std::process::Command::new(&program)
        .args(&args)
        .stdin(std::process::Stdio::null())
        .output()
        .map_err(FmError::Io)?;
    if out.status.success() {
        return Ok(());
    }
    let tail = out.stderr.get(..out.stderr.len().min(2048)).unwrap_or(&[]);
    let message = String::from_utf8_lossy(tail).trim().to_string();
    if dismissed(out.status.code(), &message) {
        return Err(FmError::Cancelled);
    }
    Err(FmError::PermissionDenied(if message.is_empty() {
        "the change with administrator rights failed".to_string()
    } else {
        message
    }))
}

/// pkexec exits 126 when the dialog is dismissed (127: not authorized); osascript reports
/// error -128 "User canceled".
fn dismissed(code: Option<i32>, stderr: &str) -> bool {
    if cfg!(target_os = "macos") {
        stderr.contains("-128")
    } else {
        matches!(code, Some(126))
    }
}

/// Absolute path with its folder resolved and its final component kept as is.
fn canonical(path: &Path) -> Result<PathBuf, FmError> {
    let name = path.file_name().ok_or_else(|| {
        FmError::InvalidParams("a whole drive or root cannot be changed here".into())
    })?;
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .ok_or_else(|| FmError::InvalidParams("the path must be absolute".into()))?;
    let parent =
        std::fs::canonicalize(parent).map_err(|e| crate::map_io(e, &parent.to_string_lossy()))?;
    if !parent.is_absolute() {
        return Err(FmError::InvalidParams("the path must be absolute".into()));
    }
    Ok(parent.join(name))
}

#[cfg(not(target_os = "macos"))]
const PKEXEC: &str = "/usr/bin/pkexec";

#[cfg(not(target_os = "macos"))]
fn platform_chown(
    args: &mut Vec<OsString>,
    flags: &str,
    spec: &str,
    path: OsString,
) -> Result<(PathBuf, Vec<OsString>), FmError> {
    args.extend(["/usr/bin/chown", flags, "--", spec].map(OsString::from));
    args.push(path);
    Ok((PathBuf::from(PKEXEC), std::mem::take(args)))
}

#[cfg(not(target_os = "macos"))]
fn platform_chmod(
    args: &mut Vec<OsString>,
    mode: &str,
    path: OsString,
) -> Result<(PathBuf, Vec<OsString>), FmError> {
    args.extend(["/usr/bin/chmod", "--", mode].map(OsString::from));
    args.push(path);
    Ok((PathBuf::from(PKEXEC), std::mem::take(args)))
}

#[cfg(target_os = "macos")]
const CHOWN_SCRIPT: &str = "on run argv\n\
do shell script \"/usr/sbin/chown \" & quoted form of (item 1 of argv) & \" -- \" & \
quoted form of (item 2 of argv) & \" \" & quoted form of (item 3 of argv) with administrator privileges\n\
end run";

#[cfg(target_os = "macos")]
const CHMOD_SCRIPT: &str = "on run argv\n\
do shell script \"/bin/chmod -- \" & quoted form of (item 1 of argv) & \" \" & \
quoted form of (item 2 of argv) with administrator privileges\n\
end run";

#[cfg(target_os = "macos")]
fn platform_chown(
    args: &mut Vec<OsString>,
    flags: &str,
    spec: &str,
    path: OsString,
) -> Result<(PathBuf, Vec<OsString>), FmError> {
    args.extend(["-e", CHOWN_SCRIPT, flags, spec].map(OsString::from));
    args.push(path);
    Ok((PathBuf::from("/usr/bin/osascript"), std::mem::take(args)))
}

#[cfg(target_os = "macos")]
fn platform_chmod(
    args: &mut Vec<OsString>,
    mode: &str,
    path: OsString,
) -> Result<(PathBuf, Vec<OsString>), FmError> {
    args.extend(["-e", CHMOD_SCRIPT, mode].map(OsString::from));
    args.push(path);
    Ok((PathBuf::from("/usr/bin/osascript"), std::mem::take(args)))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    const HOSTILE: [&str; 6] = [
        "x; rm -rf ~ $(id) \"quote",
        "-rf",
        "--",
        "it's `id` & | > *",
        "new\nline",
        "' ; touch pwned ; '",
    ];

    #[test]
    fn hostile_names_stay_one_final_argument() {
        let dir = tempfile::tempdir().expect("tmp");
        let root = std::fs::canonicalize(dir.path()).expect("canon");
        for name in HOSTILE {
            let path = dir.path().join(name);
            let op = Elevated::Chown {
                uid: Some(0),
                gid: Some(0),
                recursive: true,
            };
            let (program, args) = command(op, &path).expect("command");
            let last = args.last().expect("path argument");
            assert_eq!(Path::new(last), root.join(name), "{name}");
            assert!(Path::new(last).is_absolute());
            #[cfg(not(target_os = "macos"))]
            {
                assert_eq!(program, PathBuf::from("/usr/bin/pkexec"));
                let shown: Vec<String> = args
                    .iter()
                    .map(|a| a.to_string_lossy().into_owned())
                    .collect();
                assert_eq!(
                    shown.get(..4),
                    Some(&["/usr/bin/chown", "-hR", "--", "0:0"].map(String::from)[..])
                );
                assert_eq!(args.len(), 5, "nothing else is passed");
            }
            #[cfg(target_os = "macos")]
            {
                assert_eq!(program, PathBuf::from("/usr/bin/osascript"));
                assert_eq!(args.get(1).map(|a| a.to_str()), Some(Some(CHOWN_SCRIPT)));
            }
        }
    }

    #[test]
    fn specs_are_numeric_and_options_end_before_values() {
        let dir = tempfile::tempdir().expect("tmp");
        let file = dir.path().join("f");
        std::fs::write(&file, b"x").expect("w");
        let spec = |uid, gid| {
            let (_, args) = command(
                Elevated::Chown {
                    uid,
                    gid,
                    recursive: false,
                },
                &file,
            )
            .expect("command");
            args.get(args.len() - 2)
                .map(|a| a.to_string_lossy().into_owned())
                .unwrap_or_default()
        };
        assert_eq!(spec(Some(5), None), "5");
        assert_eq!(spec(None, Some(7)), ":7");
        assert_eq!(spec(Some(5), Some(7)), "5:7");
        assert!(
            command(
                Elevated::Chown {
                    uid: None,
                    gid: None,
                    recursive: false
                },
                &file
            )
            .is_err()
        );
        let (_, chmod) = command(Elevated::Chmod { mode: 0o4755 }, &file).expect("chmod");
        assert_eq!(
            chmod
                .get(chmod.len() - 2)
                .map(|a| a.to_string_lossy().into_owned()),
            Some("4755".to_string())
        );
        assert!(command(Elevated::Chmod { mode: 0o17777 }, &file).is_err());
    }

    #[test]
    fn relative_paths_roots_and_link_chmod_are_refused() {
        assert!(command(Elevated::Chmod { mode: 0o644 }, Path::new("f")).is_err());
        assert!(command(Elevated::Chmod { mode: 0o644 }, Path::new("/")).is_err());
        let dir = tempfile::tempdir().expect("tmp");
        let link = dir.path().join("l");
        std::os::unix::fs::symlink("/etc/passwd", &link).expect("link");
        assert!(matches!(
            command(Elevated::Chmod { mode: 0o777 }, &link),
            Err(FmError::Unsupported(_))
        ));
        // chown -h changes the link itself: allowed.
        assert!(
            command(
                Elevated::Chown {
                    uid: Some(0),
                    gid: None,
                    recursive: false
                },
                &link
            )
            .is_ok()
        );
    }

    #[test]
    fn a_dismissed_dialog_is_a_cancel() {
        if cfg!(target_os = "macos") {
            assert!(dismissed(Some(1), "execution error: User canceled. (-128)"));
        } else {
            assert!(dismissed(Some(126), ""));
            assert!(!dismissed(Some(127), "Not authorized"));
        }
    }
}
