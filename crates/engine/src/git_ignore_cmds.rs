//! `git.ignore`: add unversioned files and folders to the nearest `.gitignore` (capability
//! `git-commit`).
//!
//! Each path gets an anchored rule (`/build/`, `/notes.txt`) in the `.gitignore` closest
//! to it: its own folder's, else a parent's, up to the repository root, whose file is
//! created when no folder on the way has one. Names are untrusted: glob characters are
//! escaped, names that a `.gitignore` line cannot hold are refused, a `.gitignore` that is
//! a link is never written through, and the file read is capped. The file work runs on a
//! job lane, never on the UI thread.

use std::path::{Path, PathBuf};

use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::git_panel::{OpKind, OpResult, done, failed};
use crate::git_write_cmds::{bad, git_on, repo};
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

/// Largest `.gitignore` read before appending; a bigger one is left alone.
const MAX_GITIGNORE_BYTES: u64 = 1024 * 1024;

/// The `.gitignore` line for `rel` (relative to the `.gitignore`'s folder, `/`-separated):
/// anchored with a leading `/`, a trailing `/` for a folder, and the characters git reads
/// as patterns escaped. `None` for a name a line cannot hold (line breaks).
pub(crate) fn rule_for(rel: &str, folder: bool) -> Option<String> {
    if rel.is_empty() || rel.contains(['\n', '\r']) {
        return None;
    }
    let mut out = String::from("/");
    let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
    for (i, part) in parts.iter().enumerate() {
        if i > 0 {
            out.push('/');
        }
        for c in part.chars() {
            if matches!(c, '*' | '?' | '[' | ']' | '\\' | '!' | '#') {
                out.push('\\');
            }
            out.push(c);
        }
    }
    // Trailing spaces are dropped by git unless escaped.
    let kept = out.trim_end_matches(' ').len();
    let spaces = out.len() - kept;
    out.truncate(kept);
    for _ in 0..spaces {
        out.push_str("\\ ");
    }
    if folder {
        out.push('/');
    }
    Some(out)
}

/// The folder (relative to `root`, `""` for the root) whose `.gitignore` takes `path`: the
/// nearest one on the way up that has a `.gitignore` file, else the root.
fn nearest_gitignore_dir(root: &Path, path: &str) -> String {
    let mut dir = path.rsplit_once('/').map_or("", |(d, _)| d);
    loop {
        if dir.is_empty() {
            return String::new();
        }
        if root.join(dir).join(".gitignore").is_file() {
            return dir.to_string();
        }
        dir = dir.rsplit_once('/').map_or("", |(d, _)| d);
    }
}

/// Append `rules` that `file` does not hold yet, creating it if needed. Returns how many
/// were added.
fn append_rules(file: &Path, rules: &[String]) -> Result<usize, String> {
    let existing = match std::fs::symlink_metadata(file) {
        Ok(meta) if meta.file_type().is_symlink() => {
            return Err(format!(
                "{} is a link; not writing through it",
                file.display()
            ));
        }
        Ok(meta) if !meta.is_file() => {
            return Err(format!("{} is not a file", file.display()));
        }
        Ok(meta) if meta.len() > MAX_GITIGNORE_BYTES => {
            return Err(format!("{} is too large to edit here", file.display()));
        }
        Ok(_) => std::fs::read_to_string(file).map_err(|e| e.to_string())?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(e) => return Err(e.to_string()),
    };
    let have: std::collections::HashSet<&str> = existing.lines().map(str::trim_end).collect();
    let mut fresh: Vec<&str> = Vec::new();
    for rule in rules {
        if !have.contains(rule.as_str()) && !fresh.contains(&rule.as_str()) {
            fresh.push(rule);
        }
    }
    if fresh.is_empty() {
        return Ok(0);
    }
    let mut text = String::new();
    if !existing.is_empty() && !existing.ends_with('\n') {
        text.push('\n');
    }
    for rule in &fresh {
        text.push_str(rule);
        text.push('\n');
    }
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(file)
        .map_err(|e| e.to_string())?;
    f.write_all(text.as_bytes()).map_err(|e| e.to_string())?;
    Ok(fresh.len())
}

/// Add each path to its nearest `.gitignore`; the work behind [`Session::git_panel_ignore`].
fn ignore_paths(root: &Path, paths: &[String]) -> OpResult {
    // Group the rules by the .gitignore they go to, keeping the order paths came in.
    let mut groups: Vec<(String, Vec<String>)> = Vec::new();
    for path in paths {
        let path = path.trim_end_matches('/');
        let folder = std::fs::symlink_metadata(root.join(path)).is_ok_and(|m| m.is_dir());
        let dir = nearest_gitignore_dir(root, path);
        let rel = if dir.is_empty() {
            path
        } else {
            path.strip_prefix(dir.as_str())
                .and_then(|r| r.strip_prefix('/'))
                .unwrap_or(path)
        };
        let Some(rule) = rule_for(rel, folder) else {
            return failed(
                "Not added to .gitignore",
                format!("a .gitignore line cannot hold this name: {path:?}"),
            );
        };
        match groups.iter_mut().find(|(d, _)| *d == dir) {
            Some((_, rules)) => rules.push(rule),
            None => groups.push((dir, vec![rule])),
        }
    }
    let mut added = 0;
    let mut files: Vec<String> = Vec::new();
    for (dir, rules) in &groups {
        let file: PathBuf = root.join(dir).join(".gitignore");
        match append_rules(&file, rules) {
            Ok(n) => {
                added += n;
                if n > 0 {
                    files.push(if dir.is_empty() {
                        ".gitignore".to_string()
                    } else {
                        format!("{dir}/.gitignore")
                    });
                }
            }
            Err(e) => return failed("Could not update .gitignore", e),
        }
    }
    match (added, files.as_slice()) {
        (0, _) => done("Already in .gitignore".to_string()),
        (1, [file]) => done(format!("Added 1 rule to {file}")),
        (n, [file]) => done(format!("Added {n} rules to {file}")),
        (n, files) => done(format!(
            "Added {n} rules to {} .gitignore files",
            files.len()
        )),
    }
}

impl Session {
    /// Add `paths` (repository-relative) to their nearest `.gitignore` files on a job lane.
    pub fn git_panel_ignore(&mut self, root: &Path, paths: Vec<String>) -> Result<(), FmError> {
        if paths.is_empty() {
            return Err(FmError::InvalidParams(
                "tick files under Unversioned Files first".to_string(),
            ));
        }
        for path in &paths {
            fm_git::exec::check_path(path).map_err(|e| bad(&e.to_string()))?;
            if path.contains(['\n', '\r']) {
                return Err(bad("a .gitignore line cannot hold a line break"));
            }
        }
        self.git_start(root, OpKind::Ignore, move |root, _run| {
            ignore_paths(root, &paths)
        })
    }
}

/// `git.ignore {paths?, repo?}` — add files or folders to the nearest `.gitignore`,
/// default the checked Unversioned rows.
pub fn ignore() -> CommandSpec {
    CommandSpec {
        id: "git.ignore",
        label: "Add Checked Files to .gitignore",
        menu: &["Git", "Add to .gitignore"],
        shortcut: None,
        params: "{paths?: [string], repo?: string}",
        enabled: git_on,
        run: |s, p: &Params| {
            let map = object(p)?;
            let named = crate::git_write_cmds::paths(map)?;
            let root = repo(s, map)?;
            let list = match named {
                Some(list) => list,
                None => s.git_unversioned(&root, None),
            };
            s.git_panel_ignore(&root, list)
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![ignore()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_are_anchored_escaped_and_mark_folders() {
        assert_eq!(rule_for("notes.txt", false).as_deref(), Some("/notes.txt"));
        assert_eq!(rule_for("build", true).as_deref(), Some("/build/"));
        assert_eq!(rule_for("a/b c.txt", false).as_deref(), Some("/a/b c.txt"));
        assert_eq!(
            rule_for("#x[1]*?!.txt", false).as_deref(),
            Some("/\\#x\\[1\\]\\*\\?\\!.txt")
        );
        assert_eq!(
            rule_for("back\\slash", false).as_deref(),
            Some("/back\\\\slash")
        );
        assert_eq!(rule_for("trail  ", false).as_deref(), Some("/trail\\ \\ "));
        assert_eq!(rule_for("two\nlines", false), None);
        assert_eq!(rule_for("", false), None);
    }

    #[test]
    fn rules_go_to_the_nearest_gitignore_and_are_not_repeated() {
        let t = tempfile::tempdir().expect("tmp");
        let root = t.path();
        std::fs::create_dir_all(root.join("src/deep/build")).expect("dirs");
        std::fs::write(root.join("src/.gitignore"), "*.log").expect("write");
        std::fs::write(root.join("src/deep/x.tmp"), "x").expect("write");
        std::fs::write(root.join("top.txt"), "x").expect("write");

        let r = ignore_paths(
            root,
            &[
                "src/deep/x.tmp".into(),
                "src/deep/build".into(),
                "top.txt".into(),
            ],
        );
        assert!(r.ok, "{}", r.failure);
        assert_eq!(
            std::fs::read_to_string(root.join("src/.gitignore")).expect("read"),
            "*.log\n/deep/x.tmp\n/deep/build/\n",
            "appended after a missing final newline"
        );
        assert_eq!(
            std::fs::read_to_string(root.join(".gitignore")).expect("read"),
            "/top.txt\n",
            "created at the root when no folder on the way has one"
        );
        assert_eq!(r.summary, "Added 3 rules to 2 .gitignore files");

        let again = ignore_paths(root, &["top.txt".into()]);
        assert_eq!(again.summary, "Already in .gitignore");
        assert_eq!(
            std::fs::read_to_string(root.join(".gitignore")).expect("read"),
            "/top.txt\n"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_gitignore_is_not_written_through() {
        let t = tempfile::tempdir().expect("tmp");
        let outside = tempfile::tempdir().expect("tmp");
        let target = outside.path().join("victim");
        std::fs::write(&target, "keep\n").expect("write");
        std::os::unix::fs::symlink(&target, t.path().join(".gitignore")).expect("link");
        let r = ignore_paths(t.path(), &["a.txt".into()]);
        assert!(!r.ok);
        assert_eq!(std::fs::read_to_string(&target).expect("read"), "keep\n");
    }
}
