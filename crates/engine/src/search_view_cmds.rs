//! Sorting and filtering the Find Files results, as in a Files pane: in memory, over what
//! the search found, never a new walk.

use std::time::Instant;

use fm_layout::{SortDir, SortKey, SortSpec};
use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::glob::MAX_PATTERN_LEN;
use crate::registry::{CommandSpec, Params};
use crate::session::Session;

fn search(s: &mut Session) -> Result<&mut crate::search_cmds::Search, FmError> {
    s.search
        .as_mut()
        .ok_or_else(|| FmError::InvalidParams("no search is open".to_string()))
}

fn direction(value: Option<&Params>) -> Result<Option<SortDir>, FmError> {
    match value {
        None => Ok(None),
        Some(v) => match v.as_str() {
            Some("asc") => Ok(Some(SortDir::Asc)),
            Some("desc") => Ok(Some(SortDir::Desc)),
            _ => Err(FmError::InvalidParams(
                "dir must be \"asc\" or \"desc\"".to_string(),
            )),
        },
    }
}

fn sort_by_matches(s: &mut Session, dir: Option<&Params>) -> Result<(), FmError> {
    let dir = direction(dir)?;
    let search = search(s)?;
    if !search.for_text() {
        return Err(FmError::Unsupported(
            "only a search for text counts matches",
        ));
    }
    let dir = dir.unwrap_or(match search.by_matches {
        Some(SortDir::Asc) => SortDir::Desc,
        _ => SortDir::Asc,
    });
    search.sort = None;
    search.by_matches = Some(dir);
    search.refresh_view(Instant::now());
    Ok(())
}

fn run_sort(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let map = object(params)?;
    let key = match map.and_then(|m| m.get("key")).and_then(|v| v.as_str()) {
        Some("name") => Some(SortKey::Name),
        Some("size") => Some(SortKey::Size),
        Some("modified") => Some(SortKey::Mtime),
        Some("matches") => return sort_by_matches(s, map.and_then(|m| m.get("dir"))),
        Some("found") => None,
        _ => {
            return Err(FmError::InvalidParams(
                "key must be \"name\", \"size\", \"modified\", \"matches\" or \"found\""
                    .to_string(),
            ));
        }
    };
    let dir = direction(map.and_then(|m| m.get("dir")))?;
    let search = search(s)?;
    search.by_matches = None;
    search.sort = key.map(|key| {
        // Without a direction: the sorted column turns around, another starts ascending.
        let dir = dir.unwrap_or(match &search.sort {
            Some(old) if old.key == key => match old.dir {
                SortDir::Asc => SortDir::Desc,
                SortDir::Desc => SortDir::Asc,
            },
            _ => SortDir::Asc,
        });
        SortSpec {
            key,
            dir,
            dirs_first: true,
        }
    });
    search.refresh_view(Instant::now());
    Ok(())
}

fn run_filter(s: &mut Session, params: &Params) -> Result<(), FmError> {
    let text = object(params)?
        .and_then(|m| m.get("text"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| FmError::InvalidParams("text must be a string".to_string()))?;
    if text.len() > MAX_PATTERN_LEN {
        return Err(FmError::InvalidParams("the filter is too long".to_string()));
    }
    let search = search(s)?;
    search.filter = text.to_string();
    search.refresh_view(Instant::now());
    Ok(())
}

/// `search.sort {key, dir?}` — sort the results by name, size, date or number of matches, or back to the
/// order they were found in.
pub fn sort() -> CommandSpec {
    CommandSpec {
        id: "search.sort",
        label: "Sort Search Results",
        menu: &["File", "Find Files…", "Sort Results"],
        shortcut: None,
        params: "{key: \"name\"|\"size\"|\"modified\"|\"matches\"|\"found\", dir?: \"asc\"|\"desc\"} (no dir: the sorted column turns around)",
        enabled: |s| s.search.is_some(),
        run: run_sort,
    }
}

/// `search.filter {text}` — list only the results whose name matches, as the Files pane's
/// quick filter does (`*.rs; read*`); empty text lists them all.
pub fn filter() -> CommandSpec {
    CommandSpec {
        id: "search.filter",
        label: "Filter Search Results",
        menu: &["File", "Find Files…", "Filter Results"],
        shortcut: None,
        params: "{text: string}",
        enabled: |s| s.search.is_some(),
        run: run_filter,
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![sort(), filter()]
}

#[cfg(test)]
mod tests {
    use fm_vfs::VfsUri;
    use serde_json::json;

    use crate::session::Session;

    fn names(s: &Session) -> Vec<String> {
        let search = s.search.as_ref().expect("search");
        (0..search.shown())
            .filter_map(|i| search.result(i))
            .map(|e| e.name)
            .collect()
    }

    /// A finished search over files of known sizes and dates.
    fn searched() -> (Session, tempfile::TempDir) {
        let dir = tempfile::tempdir().expect("tmp");
        let files = [
            ("b.txt", 300, 20),
            ("a10.txt", 10, 30),
            ("a9.txt", 2000, 10),
        ];
        for (name, size, age) in files {
            let path = dir.path().join(name);
            std::fs::write(&path, vec![b'x'; size]).expect("write");
            let t = std::time::SystemTime::now() - std::time::Duration::from_secs(age * 3600);
            std::fs::File::options()
                .write(true)
                .open(&path)
                .and_then(|f| f.set_modified(t))
                .expect("mtime");
        }
        let mut s = Session::new().expect("session");
        let root = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        s.dispatch(
            "search.start",
            &json!({"root": root.to_string(), "name": "*.txt"}),
        )
        .expect("start");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while s.search.as_ref().is_some_and(|x| x.status().running) {
            assert!(std::time::Instant::now() < deadline, "search timed out");
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        s.poll();
        (s, dir)
    }

    #[test]
    fn results_sort_by_name_size_and_date_and_turn_around() {
        let (mut s, _dir) = searched();
        assert_eq!(names(&s).len(), 3);
        s.dispatch("search.sort", &json!({"key": "name"}))
            .expect("name");
        assert_eq!(names(&s), ["a9.txt", "a10.txt", "b.txt"], "natural order");
        s.dispatch("search.sort", &json!({"key": "name"}))
            .expect("again");
        assert_eq!(names(&s), ["b.txt", "a10.txt", "a9.txt"], "clicked twice");
        s.dispatch("search.sort", &json!({"key": "size"}))
            .expect("size");
        assert_eq!(names(&s), ["a10.txt", "b.txt", "a9.txt"]);
        s.dispatch("search.sort", &json!({"key": "modified", "dir": "desc"}))
            .expect("date");
        assert_eq!(names(&s), ["a9.txt", "b.txt", "a10.txt"], "newest first");
        s.dispatch("search.sort", &json!({"key": "found"}))
            .expect("found");
        assert!(s.search.as_ref().is_some_and(|x| x.sort.is_none()));
    }

    #[test]
    fn a_search_for_text_counts_and_sorts_by_matches() {
        let dir = tempfile::tempdir().expect("tmp");
        for (name, body) in [
            ("two.txt", "ab AB".to_string()),
            ("many.txt", "ab ".repeat(1500)),
            ("one.txt", "xabx".to_string()),
            ("limit.txt", "ab ".repeat(1000)),
            ("none.txt", "a b".to_string()),
        ] {
            std::fs::write(dir.path().join(name), body).expect("write");
        }
        let mut s = Session::new().expect("session");
        let wait = |s: &mut Session| {
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while s.search.as_ref().is_some_and(|x| x.status().running) {
                assert!(std::time::Instant::now() < deadline, "search timed out");
                std::thread::sleep(std::time::Duration::from_millis(5));
            }
            s.poll();
        };
        let root = dir.path().to_string_lossy().to_string();
        s.dispatch("search.start", &json!({"root": root, "content": "ab"}))
            .expect("start");
        wait(&mut s);
        for want in [
            ["1 one.txt", "2 two.txt", "1000 limit.txt", "1000+ many.txt"],
            ["1000+ many.txt", "1000 limit.txt", "2 two.txt", "1 one.txt"],
        ] {
            s.dispatch("search.sort", &json!({"key": "matches"}))
                .expect("sort");
            let search = s.search.as_ref().expect("search");
            let rows: Vec<String> = (0..search.shown())
                .filter_map(|i| search.row(i))
                .map(|(e, hits)| format!("{} {}", hits.expect("counted"), e.name))
                .collect();
            assert_eq!(rows, want);
        }
        assert!(
            s.dispatch("search.sort", &json!({"key": "matches", "dir": 1}))
                .is_err()
        );
        // Another column takes over; a search by name has no numbers.
        s.dispatch("search.sort", &json!({"key": "name"}))
            .expect("name");
        assert_eq!(names(&s).first().map(String::as_str), Some("limit.txt"));
        s.dispatch("search.sort", &json!({"key": "matches"}))
            .expect("matches");
        s.dispatch("search.start", &json!({"root": root, "name": "*.txt"}))
            .expect("start");
        wait(&mut s);
        assert_eq!(names(&s).len(), 5);
        assert!(
            s.dispatch("search.sort", &json!({"key": "matches"}))
                .is_err()
        );
    }

    #[test]
    fn the_filter_narrows_the_results_and_a_new_search_clears_it() {
        let (mut s, dir) = searched();
        s.dispatch("search.sort", &json!({"key": "name"}))
            .expect("name");
        s.dispatch("search.filter", &json!({"text": "a*"}))
            .expect("filter");
        assert_eq!(names(&s), ["a9.txt", "a10.txt"]);
        s.dispatch("search.filter", &json!({"text": "B"}))
            .expect("filter");
        assert_eq!(names(&s), ["b.txt"], "case-insensitive substring");
        s.dispatch("search.filter", &json!({"text": "zzz"}))
            .expect("filter");
        assert!(names(&s).is_empty());
        s.dispatch("search.filter", &json!({"text": ""}))
            .expect("clear");
        assert_eq!(names(&s).len(), 3);
        s.dispatch("search.filter", &json!({"text": "b"}))
            .expect("filter");
        let root = VfsUri::parse(&dir.path().to_string_lossy()).expect("uri");
        s.dispatch(
            "search.start",
            &json!({"root": root.to_string(), "name": "*.txt"}),
        )
        .expect("again");
        let search = s.search.as_ref().expect("search");
        assert!(search.filter.is_empty(), "a new search clears the filter");
        assert!(search.sort.is_some(), "and keeps the sort");
    }

    #[test]
    fn bad_params_are_errors() {
        let mut s = Session::new().expect("session");
        assert!(
            s.dispatch("search.sort", &json!({"key": "name"})).is_err(),
            "no search"
        );
        s.dispatch("search.open", &json!({"root": "/"}))
            .expect("open");
        for bad in [
            json!(null),
            json!({}),
            json!({"key": 3}),
            json!({"key": "colour"}),
            json!({"key": "name", "dir": "up"}),
        ] {
            assert!(s.dispatch("search.sort", &bad).is_err(), "{bad}");
        }
        for bad in [
            json!(null),
            json!({}),
            json!({"text": 1}),
            json!({"text": "x".repeat(super::MAX_PATTERN_LEN + 1)}),
        ] {
            assert!(s.dispatch("search.filter", &bad).is_err(), "{bad}");
        }
    }
}
