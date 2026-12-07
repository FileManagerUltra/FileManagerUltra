//! Branch names and what `git switch` says when it refuses (capability `git-commit`).
//!
//! Names are checked here before any process starts, with the rules of
//! `git check-ref-format --branch`, so a hostile or mistyped name never reaches git's
//! argument parser.

use crate::GitError;

/// Longest branch name accepted, in bytes.
pub const MAX_BRANCH: usize = 255;
/// Most paths kept from a refusal message.
pub const MAX_LISTED: usize = 1000;

/// Check `name` as a branch name (`feature/x`, or `origin/x` for a remote branch).
pub fn check_name(name: &str) -> Result<(), GitError> {
    let bad = |why: &str| Err(GitError(format!("not a valid branch name: {why}")));
    if name.is_empty() {
        return bad("it is empty");
    }
    if name.len() > MAX_BRANCH {
        return bad("it is too long");
    }
    if name.starts_with('-') {
        return bad("it starts with -");
    }
    if name == "@" || name == "HEAD" {
        return bad("it is reserved");
    }
    if name
        .chars()
        .any(|c| c.is_control() || c == ' ' || "~^:?*[\\".contains(c))
    {
        return bad("it contains a space or one of ~ ^ : ? * [ \\");
    }
    if name.contains("..") || name.contains("@{") || name.contains("//") {
        return bad("it contains .., @{ or //");
    }
    if name.starts_with('/') || name.ends_with('/') || name.ends_with('.') {
        return bad("it starts or ends with / or ends with .");
    }
    if name
        .split('/')
        .any(|part| part.starts_with('.') || part.ends_with(".lock"))
    {
        return bad("a part starts with . or ends with .lock");
    }
    Ok(())
}

/// The paths git lists when it refuses to switch because they would be overwritten.
///
/// Git's wording is translated, but it always lists the paths one per line, indented with a
/// tab, so this works in every language. Paths are kept as printed (repo-relative).
pub fn overwritten(stderr: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in stderr.lines() {
        let Some(path) = line.strip_prefix('\t') else {
            continue;
        };
        let path = path.trim_end();
        if path.is_empty() || out.iter().any(|p| p == path) {
            continue;
        }
        out.push(path.to_string());
        if out.len() >= MAX_LISTED {
            break;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordinary_names_pass() {
        for name in ["main", "feature/x", "origin/fix-1", "v1.2", "a_b", "ünï"] {
            assert!(check_name(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn hostile_names_fail() {
        let long = "a".repeat(MAX_BRANCH + 1);
        for name in [
            "",
            "-f",
            "--force",
            "@",
            "HEAD",
            "a b",
            "a..b",
            "a~1",
            "a^",
            "a:b",
            "a?",
            "a*",
            "a[",
            "a\\b",
            "a@{1}",
            "/a",
            "a/",
            "a//b",
            "a.",
            ".a",
            "x/.a",
            "a.lock",
            "x/a.lock/y",
            "a\nb",
            "a\0b",
            &long,
        ] {
            assert!(check_name(name).is_err(), "{name:?}");
        }
    }

    #[test]
    fn refusals_list_the_tab_indented_paths() {
        let stderr = "error: Your local changes to the following files would be overwritten by checkout:\n\ta.txt\n\tdir/b c.txt\nPlease commit your changes or stash them before you switch branches.\nerror: The following untracked working tree files would be overwritten by checkout:\n\tnew.txt\n\ta.txt\nAborting\n";
        assert_eq!(overwritten(stderr), ["a.txt", "dir/b c.txt", "new.txt"]);
        // Translated wording, same layout.
        let nl = "fout: Je lokale wijzigingen aan de volgende bestanden zouden worden overschreven:\n\tx.rs\nAfbreken\n";
        assert_eq!(overwritten(nl), ["x.rs"]);
        assert!(overwritten("fatal: invalid reference: nope\n").is_empty());
    }
}
