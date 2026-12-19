//! Console commands: show/hide the panel, clear, copy, save and filter.

use std::io::Write;
use std::path::{Path, PathBuf};

use fm_vfs::FmError;

use crate::console::{ConsoleLog, apply_filter_params};
use crate::file_cmds::object;
use crate::jobs::JobLane;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Longest path `console.save` accepts.
const MAX_PATH_BYTES: usize = 4096;

fn no_params(p: &Params) -> Result<(), FmError> {
    if p.is_null() {
        Ok(())
    } else {
        Err(FmError::InvalidParams(
            "This command takes no parameters".into(),
        ))
    }
}

/// `scope`: `visible` (default, what the filter shows), `all`, or `entry` with an `id`.
fn scoped_text(s: &Session, p: &Params) -> Result<String, FmError> {
    let map = object(p)?;
    let scope = match map.and_then(|m| m.get("scope")) {
        None | Some(Params::Null) => "visible",
        Some(v) => v
            .as_str()
            .ok_or_else(|| FmError::InvalidParams("scope: a string is required".into()))?,
    };
    let tz = &s.file_time_zone;
    match scope {
        "visible" => Ok(ConsoleLog::to_text(s.console.visible(), tz)),
        "all" => Ok(ConsoleLog::to_text(s.console.entries(), tz)),
        "entry" => {
            let id = map
                .and_then(|m| m.get("id"))
                .and_then(Params::as_u64)
                .ok_or_else(|| FmError::InvalidParams("id: integer is required".into()))?;
            let entry = s
                .console
                .get(id)
                .ok_or_else(|| FmError::NotFound(format!("console entry {id}")))?;
            Ok(ConsoleLog::to_text(std::iter::once(entry), tz))
        }
        _ => Err(FmError::InvalidParams(
            "scope: expected visible, all or entry".into(),
        )),
    }
}

fn save_path(p: &Params) -> Result<PathBuf, FmError> {
    let text = object(p)?
        .and_then(|m| m.get("path"))
        .and_then(Params::as_str)
        .ok_or_else(|| FmError::InvalidParams("path: string required".into()))?;
    if text.is_empty() || text.len() > MAX_PATH_BYTES || text.contains('\0') {
        return Err(FmError::InvalidParams(
            "path: not a usable file path".into(),
        ));
    }
    let path = PathBuf::from(text);
    if !path.is_absolute() {
        return Err(FmError::InvalidParams("path: must be absolute".into()));
    }
    if path.file_name().is_none() || path.is_dir() {
        return Err(FmError::InvalidParams("path: must name a file".into()));
    }
    Ok(path)
}

/// The export holds paths and file names, so it is owner-only like every state file.
fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(text.as_bytes())?;
    file.flush()
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "console.toggle",
            label: "Console",
            menu: &["View", "Console"],
            shortcut: Some("Ctrl+Shift+J"),
            params: "none",
            enabled: |_s| true,
            run: |s, p: &Params| {
                no_params(p)?;
                s.console.open = !s.console.open;
                Ok(())
            },
        },
        CommandSpec {
            id: "console.clear",
            label: "Clear Console",
            menu: &["View", "Clear Console"],
            shortcut: None,
            params: "none",
            enabled: |s| !s.console.is_empty(),
            run: |s, p: &Params| {
                no_params(p)?;
                s.console.clear();
                Ok(())
            },
        },
        CommandSpec {
            id: "console.copy",
            label: "Copy Console Text",
            menu: &["View", "Copy Console Text"],
            shortcut: None,
            params: "{scope?: \"visible\" | \"all\" | \"entry\" (default visible), id?: integer (for entry)}",
            enabled: |s| !s.console.is_empty(),
            run: |s, p: &Params| {
                let text = scoped_text(s, p)?;
                if text.is_empty() {
                    return Err(FmError::Unsupported("there are no console lines to copy"));
                }
                s.clipboard_out = Some(text);
                s.info = Some(("Copied console text".to_string(), std::time::Instant::now()));
                Ok(())
            },
        },
        CommandSpec {
            id: "console.save",
            label: "Save Console…",
            menu: &["View", "Save Console…"],
            shortcut: None,
            params: "{path: string (absolute file to write), scope?: \"visible\" | \"all\" (default visible)}",
            enabled: |s| !s.console.is_empty(),
            run: |s, p: &Params| {
                let path = save_path(p)?;
                if p.get("scope").and_then(Params::as_str) == Some("entry") {
                    return Err(FmError::InvalidParams(
                        "scope: expected visible or all".into(),
                    ));
                }
                let text = scoped_text(s, p)?;
                let done = s.console.saves.clone();
                s.jobs.submit(JobLane::Local, move |_ctx| {
                    let result = write_private(&path, &text).map_err(|e| e.to_string());
                    done.lock()
                        .unwrap_or_else(|poisoned| poisoned.into_inner())
                        .push((path, result));
                    Ok(())
                });
                Ok(())
            },
        },
        CommandSpec {
            id: "console.filter.set",
            label: "Filter Console",
            menu: &["View", "Filter Console"],
            shortcut: None,
            params: "{source?: job|sync|sftp|smb|local|git|phone|network|app|all, level?: debug|info|warn|error|all, text?: string} (absent keys stay; null or \"all\" clears)",
            enabled: |_s| true,
            run: |s, p: &Params| apply_filter_params(&mut s.console.filter, p),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::console::{Level, Source};

    fn session() -> Session {
        let mut s = Session::new().expect("session");
        s.console.error(Source::Git, "push failed");
        s.console.info(Source::Job, "copied 3 files");
        s
    }

    #[test]
    fn toggle_opens_and_closes_the_panel() {
        let mut s = session();
        assert!(!s.console.open);
        s.dispatch("console.toggle", &Params::Null).expect("open");
        assert!(s.console.open);
        s.dispatch("console.toggle", &Params::Null).expect("close");
        assert!(!s.console.open);
        assert!(
            s.dispatch("console.toggle", &serde_json::json!({"x": 1}))
                .is_err()
        );
    }

    #[test]
    fn clear_empties_the_log() {
        let mut s = session();
        s.dispatch("console.clear", &Params::Null).expect("clear");
        assert!(s.console.is_empty());
    }

    #[test]
    fn copy_follows_the_filter_and_entry_scope() {
        let mut s = session();
        s.dispatch(
            "console.filter.set",
            &serde_json::json!({"source": "git", "level": "error"}),
        )
        .expect("filter");
        s.dispatch("console.copy", &serde_json::json!({}))
            .expect("copy");
        let text = s.clipboard_out.take().expect("copied");
        assert!(text.contains("push failed") && !text.contains("copied 3 files"));
        s.dispatch("console.copy", &serde_json::json!({"scope": "all"}))
            .expect("copy all");
        assert!(
            s.clipboard_out
                .take()
                .is_some_and(|t| t.contains("copied 3 files"))
        );
        let id = s.console.entries().last().map(|e| e.id).expect("entry");
        s.dispatch(
            "console.copy",
            &serde_json::json!({"scope": "entry", "id": id}),
        )
        .expect("copy entry");
        assert!(
            s.clipboard_out
                .take()
                .is_some_and(|t| t.contains("copied 3 files"))
        );
    }

    #[test]
    fn bad_params_fail_and_change_nothing() {
        let mut s = session();
        for (id, p) in [
            ("console.copy", serde_json::json!({"scope": "everything"})),
            ("console.copy", serde_json::json!({"scope": "entry"})),
            (
                "console.copy",
                serde_json::json!({"scope": "entry", "id": 99999}),
            ),
            ("console.copy", serde_json::json!({"scope": 5})),
            ("console.save", serde_json::json!({})),
            ("console.save", serde_json::json!({"path": "relative.txt"})),
            ("console.save", serde_json::json!({"path": 5})),
            (
                "console.save",
                serde_json::json!({"path": "/tmp/x", "scope": "entry", "id": 1}),
            ),
            ("console.filter.set", serde_json::json!({"level": "loud"})),
            ("console.filter.set", serde_json::json!({"text": 5})),
            ("console.filter.set", serde_json::json!([])),
        ] {
            assert!(s.dispatch(id, &p).is_err(), "{id} {p}");
        }
        assert!(s.console.filter.is_default());
        assert!(s.clipboard_out.is_none());
        assert_eq!(s.console.len(), 2);
    }

    #[test]
    fn save_writes_an_owner_only_file_without_secrets() {
        let mut s = session();
        s.console.push(
            Source::Sftp,
            Level::Error,
            "connect to sftp://me:hunter2@host/ failed",
            None,
        );
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("console.txt");
        s.dispatch(
            "console.save",
            &serde_json::json!({"path": path.to_string_lossy()}),
        )
        .expect("save");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(30);
        while !s
            .console
            .entries()
            .any(|e| e.text.starts_with("Saved the console to"))
        {
            assert!(std::time::Instant::now() < deadline, "save timed out");
            s.poll();
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let text = std::fs::read_to_string(&path).expect("read");
        assert!(text.contains("sftp://me:") && !text.contains("hunter2"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).expect("meta").permissions().mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }
}
