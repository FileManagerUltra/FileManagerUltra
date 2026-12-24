use fm_term::Emulator;
use serde_json::json;

use super::*;
use crate::find::Options;

fn source(e: &Emulator, copy: &mut TextCopy, anchor: Anchor) -> TermSource {
    let text = copy.advance(e, Duration::from_secs(60)).expect("copied");
    TermSource {
        text: Arc::new(text),
        anchor,
    }
}

fn options(query: &str) -> Options {
    Options {
        query: query.into(),
        ..Options::default()
    }
}

fn finding(query: &str) -> Find<TermSource> {
    let mut find = Find::default();
    find.show();
    find.options = options(query);
    find
}

fn settle(find: &mut Find<TermSource>, source: &TermSource) {
    for _ in 0..2_000 {
        find.prepare(Some(source.clone()));
        if !find.busy {
            return;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    panic!("search timed out");
}

const END: Anchor = Anchor::Place((u64::MAX, 0));

#[test]
fn a_wrapped_match_is_found_with_its_rows() {
    let mut e = Emulator::new(4, 10);
    e.feed(b"1234567 error[E0599]\r\n");
    let source = source(&e, &mut TextCopy::default(), END);
    let found =
        crate::find::search(&source, &options("error[E0599]"), 0, Arc::default()).expect("search");
    let hit = Hit {
        start: (0, 8),
        end: (1, 10),
    };
    assert_eq!(found.hits, [hit]);
}

#[test]
fn more_output_keeps_the_current_match_and_does_not_scroll() {
    let mut e = Emulator::with_scrollback(5, 20, 5_000);
    let mut copy = TextCopy::default();
    e.feed("a WARN\r\nother\r\n".repeat(30).as_bytes());
    let mut find = finding("WARN");
    settle(&mut find, &source(&e, &mut copy, END));
    assert_eq!((find.current_index(), find.total()), (29, 30), "the newest");
    find.step(true).expect("previous");
    let (reveal, at) = (find.reveal, find.current_hit().cloned().expect("hit"));

    // The history is full: the oldest matches go while new ones come.
    e.feed("x WARN\r\n".repeat(4_990).as_bytes());
    let next = source(&e, &mut copy, Anchor::Place(at.start));
    find.prepare(Some(next.clone()));
    assert_eq!(find.total(), 30, "shown until the new output is searched");
    settle(&mut find, &next);
    assert!(find.total() > 4_990);
    assert_eq!(find.current_hit(), Some(&at));
    assert_eq!(find.reveal, reveal, "nothing scrolls");

    // Rows are renumbered by a resize; the same match stays current.
    let index = find.current_index();
    e.resize(5, 40);
    let wide = source(&e, &mut copy, Anchor::Index(index));
    settle(&mut find, &wide);
    assert_eq!((find.current_index(), find.reveal), (index, reveal));
}

#[test]
fn past_the_listed_matches_the_newest_is_still_current() {
    let mut e = Emulator::with_scrollback(5, 20, 20_000);
    e.feed("hit\r\n".repeat(15_000).as_bytes());
    let mut find = finding("hit");
    settle(&mut find, &source(&e, &mut TextCopy::default(), END));
    assert_eq!((find.current_index(), find.total()), (14_999, 15_000));
    assert_eq!(find.current_hit().map(|h| h.start.0), Some(14_999));
}

fn terminal_session() -> (Session, PaneId) {
    let mut s = Session::new().expect("session");
    let pane = s.layout.focused();
    s.layout.state_mut(pane).expect("pane").kind = PaneKind::Terminal;
    (s, pane)
}

#[test]
fn bad_params_and_other_panes_are_errors() {
    let (mut s, pane) = terminal_session();
    let commands = ["open", "close", "set", "next", "previous"].map(|c| format!("term.find.{c}"));
    for id in &commands {
        assert!(
            s.dispatch(id, &json!({"query": "x"})).is_err(),
            "no shell: {id}"
        );
    }
    s.ensure_terminal(pane).expect("shell");
    for params in [
        json!([]),
        json!({"pane": "x"}),
        json!({"pane": 9999}),
        json!({"odd": 1}),
    ] {
        for id in &commands {
            assert!(s.dispatch(id, &params).is_err(), "{id} {params}");
        }
    }
    let long = "x".repeat(crate::find::MAX_QUERY + 1);
    for params in [json!({}), json!({"query": 1}), json!({"query": long})] {
        assert!(s.dispatch("term.find.set", &params).is_err(), "{params}");
    }
    assert!(
        s.dispatch("term.find.close", &Params::Null).is_err(),
        "not open"
    );
    s.dispatch("term.find.open", &Params::Null).expect("open");
    assert!(
        s.dispatch("term.find.next", &Params::Null).is_err(),
        "no matches"
    );
    s.dispatch("term.find.close", &Params::Null).expect("close");
    assert!(s.terminal_find(pane).is_none());
    s.dispatch("term.find.open", &Params::Null).expect("open");
    s.drop_terminal(pane);
    assert!(s.term_finds.is_empty(), "gone with the terminal");
}
