use std::time::{Duration, Instant};

use super::*;
use serde_json::json;

/// Lines of text; `slow` never ends until it is stopped.
#[derive(Clone, Debug)]
struct Lines {
    text: Arc<Vec<String>>,
    slow: bool,
    ended: Arc<AtomicBool>,
}

fn lines(text: &[&str]) -> Lines {
    Lines {
        text: Arc::new(text.iter().map(|l| (*l).to_string()).collect()),
        slow: false,
        ended: Arc::default(),
    }
}

impl Source for Lines {
    type Place = (usize, Range<usize>);
    type Extra = ();

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.text, &other.text)
    }

    fn search(&self, pattern: &Pattern, out: &mut Collector<Self::Place>) -> Result<(), String> {
        while self.slow && !out.stopped() {
            std::thread::sleep(Duration::from_millis(1));
        }
        out.over_rows(self.text.len());
        for (row, line) in self.text.iter().enumerate() {
            for m in pattern.matches(line) {
                out.push(row, (row, m.range()), line, m.range());
            }
        }
        self.ended.store(true, Ordering::Relaxed);
        Ok(())
    }
}

fn asked(source: &Lines, params: Params) -> Find<Lines> {
    let mut find = Find::default();
    find.show();
    ask(&mut find, params);
    settle(&mut find, source);
    find
}

fn ask(find: &mut Find<Lines>, params: Params) {
    let object = checked(&params, true).expect("valid");
    find.set(object).expect("set");
}

fn settle(find: &mut Find<Lines>, source: &Lines) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        find.prepare(Some(source.clone()));
        if !find.busy {
            return;
        }
        assert!(Instant::now() < deadline, "the search did not end");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn rows(find: &Find<Lines>) -> Vec<usize> {
    find.matches
        .as_ref()
        .map(|m| m.hits.iter().map(|h| h.0).collect())
        .unwrap_or_default()
}

#[test]
fn options_decide_what_matches() {
    let text = lines(&["Été été étés", "a.b axb", "JAVA_OPTS OPTSX"]);
    let count = |params: Params| asked(&text, params).total();
    assert_eq!(count(json!({"query": "été"})), 3);
    assert_eq!(count(json!({"query": "été", "case_sensitive": true})), 2);
    assert_eq!(count(json!({"query": "été", "whole_word": true})), 2);
    assert_eq!(count(json!({"query": "a.b"})), 1, "plain text by default");
    assert_eq!(count(json!({"query": "a.b", "regex": true})), 2);
    assert_eq!(count(json!({"query": "OPTS", "whole_word": true})), 1);
    assert_eq!(
        count(json!({"query": "^", "regex": true})),
        0,
        "empty matches are no matches"
    );
    let none = asked(&text, json!({"query": ""}));
    assert!(none.matches.is_none() && none.error.is_none());
}

#[test]
fn bad_patterns_are_reported_and_a_good_one_recovers() {
    let text = lines(&["x (y"]);
    let mut find = asked(&text, json!({"query": "(", "regex": true}));
    assert_eq!(
        find.error.as_deref(),
        Some("Invalid search pattern: unclosed group")
    );
    assert!(find.matches.is_none() && find.step(false).is_err());
    ask(
        &mut find,
        json!({"query": "(\\w{900}){900}", "regex": true}),
    );
    settle(&mut find, &text);
    assert!(find.error.is_some(), "too large a pattern");
    ask(&mut find, json!({"query": "(", "regex": false}));
    settle(&mut find, &text);
    assert_eq!((find.total(), &find.error), (1, &None));
}

#[test]
fn parameters_are_used_or_refused() {
    for bad in [
        json!([]),
        json!("x"),
        json!({"pane": -1}),
        json!({"query": 4}),
        json!({"query": "x".repeat(MAX_QUERY + 1)}),
        json!({"query": "x", "regex": 1}),
        json!({"query": "x", "fuzzy": true}),
    ] {
        assert!(checked(&bad, true).is_err(), "{bad}");
    }
    assert!(checked(&json!({"query": "x"}), false).is_err());
    let mut find = Find::<Lines>::default();
    assert!(find.set(None).is_err());
    assert!(find.close().is_err(), "not open");
}

#[test]
fn stepping_wraps_around() {
    let text = lines(&["x", "", "x", "x"]);
    let mut find = asked(&text, json!({"query": "x"}));
    assert_eq!(rows(&find), [0, 2, 3]);
    find.step(true).expect("previous");
    assert_eq!(find.current, 2);
    find.step(false).expect("next");
    assert_eq!(find.current, 0);
    find.close().expect("open");
    assert!(find.step(false).is_err(), "closed");
}

#[test]
fn matches_past_the_listed_window_are_reached() {
    let n = MAX_MATCHES * 2 + 5;
    let text = Lines {
        text: Arc::new(vec!["x".into(); n]),
        slow: false,
        ended: Arc::default(),
    };
    let mut find = asked(&text, json!({"query": "x"}));
    let shown = |f: &Find<Lines>| {
        let m = f.matches.as_ref().expect("matches");
        (f.current_index(), m.hits.get(f.current).map(|h| h.0))
    };
    assert_eq!((find.total(), shown(&find)), (n, (0, Some(0))));
    let m = find.matches.as_ref().expect("matches");
    assert!(m.capped && m.hits.len() == MAX_MATCHES);
    assert_eq!(m.buckets.iter().sum::<u32>() as usize, n);
    find.step(true).expect("previous");
    settle(&mut find, &text);
    assert_eq!(shown(&find), (n - 1, Some(n - 1)));
    find.step(false).expect("next");
    settle(&mut find, &text);
    assert_eq!(shown(&find), (0, Some(0)));
    find.current = MAX_MATCHES - 1;
    find.step(false).expect("next");
    settle(&mut find, &text);
    assert_eq!(shown(&find), (MAX_MATCHES, Some(MAX_MATCHES)));
}

#[test]
fn a_step_back_into_the_list_drops_the_window_asked_for() {
    let text = Lines {
        text: Arc::new(vec!["x".into(); MAX_MATCHES + 5]),
        slow: false,
        ended: Arc::default(),
    };
    let mut find = asked(&text, json!({"query": "x"}));
    find.step(true).expect("to the last, not listed yet");
    find.step(false).expect("next of the current one");
    settle(&mut find, &text);
    assert_eq!(find.current_index(), 1);
}

#[test]
fn another_text_drops_the_matches_at_once_and_stops_the_search() {
    let mut slow = lines(&["old old"]);
    slow.slow = true;
    let new = lines(&["new", "old"]);
    let mut find = Find::default();
    find.show();
    ask(&mut find, json!({"query": "old"}));
    find.prepare(Some(slow.clone()));
    assert!(find.busy);
    settle(&mut find, &new);
    assert!(slow.ended.load(Ordering::Relaxed), "the old search ended");
    assert_eq!(rows(&find), [1], "only matches of the new text");
    let newer = lines(&["", "", "old"]);
    find.prepare(Some(newer.clone()));
    assert!(find.matches.is_none(), "gone before the search is done");
    settle(&mut find, &newer);
    assert_eq!(rows(&find), [2]);
}

#[test]
fn a_stopped_search_never_counts_even_when_asked_again() {
    let mut text = lines(&["ab"]);
    text.slow = true;
    let mut find = Find::default();
    find.show();
    ask(&mut find, json!({"query": "a"}));
    find.prepare(Some(text.clone()));
    ask(&mut find, json!({"query": "ab"}));
    find.prepare(Some(text.clone()));
    // Back to the first query while its stopped search may still run.
    ask(&mut find, json!({"query": "a"}));
    text.slow = false;
    settle(&mut find, &text);
    assert_eq!(find.total(), 1);
}

#[test]
fn closing_stops_the_search() {
    let mut text = lines(&["a"]);
    text.slow = true;
    let mut find = Find::default();
    find.show();
    ask(&mut find, json!({"query": "a"}));
    find.prepare(Some(text.clone()));
    find.close().expect("open");
    settle(&mut find, &text);
    assert!(text.ended.load(Ordering::Relaxed) && find.matches.is_none());
}

#[test]
fn the_word_around_a_match_is_whole_bounded_and_clean() {
    let row = "ld.so  ldapsearch\tldconfig";
    let at = row.find("searc").expect("there");
    assert_eq!(word_around(row, at..at + 5), "ldapsearch");
    assert_eq!(word_around("no such file", 1..5), "no such");
    assert_eq!(word_around("a\u{1b}b\u{202e}cd x", 0..1), "abcd");
    assert_eq!(word_around("\u{e9}t\u{e9}", 2..3), "\u{e9}t\u{e9}");
    assert_eq!(word_around("\u{e9}", 1..2), "", "not a character boundary");
    assert_eq!(word_around("ab", 5..9), "");
    let long = "x".repeat(10_000);
    assert_eq!(word_around(&long, 5000..5001).len(), 2 * WORD_SIDE + 1);
    assert_eq!(word_around(&long, 0..10_000).len(), WORD_MAX);

    let source = lines(&["one needle-a", "needle-b two"]);
    let mut find = asked(&source, json!({"query": "needle"}));
    assert_eq!(find.current_word(), "needle-a");
    find.step(false).expect("next");
    assert_eq!(find.current_word(), "needle-b");
    ask(&mut find, json!({"query": "nothing"}));
    settle(&mut find, &source);
    assert_eq!(find.current_word(), "");
}
