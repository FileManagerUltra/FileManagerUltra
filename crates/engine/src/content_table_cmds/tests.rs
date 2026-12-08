use fm_layout::PaneKind;
use fm_vfs::{Entry, EntryKind, VfsUri};
use serde_json::json;

use crate::content_cmds::{Body, ContentSlot};
use crate::content_table::tests::{open_table, wait};
use crate::content_table::{TableView, ViewStatus};
use crate::{Session, content_table};
use fm_layout::PaneId;

fn session(csv: &[u8]) -> (Session, PaneId) {
    let mut s = Session::new().expect("session");
    let pane = s.layout.focused();
    s.layout.state_mut(pane).expect("pane").kind = PaneKind::Content;
    let slot = s
        .contents
        .slots
        .entry(pane)
        .or_insert_with(ContentSlot::new);
    slot.subject = Some(Entry::new(
        VfsUri::parse("/t/data.csv").expect("uri"),
        EntryKind::File,
    ));
    slot.body = Body::Table(Box::new(open_table(
        csv,
        content_table::CACHE_ROWS as u64 * 1024,
    )));
    (s, pane)
}

fn view(s: &Session, pane: PaneId) -> &TableView {
    s.content_slot(pane)
        .and_then(|slot| slot.table())
        .expect("table")
}

const RATES: &[u8] = b"Code,Country,Rate\nNL-high,NL,21\nNL-low,NL,9\nBE,BE,21\nDE,DE,19\n";

#[test]
fn sort_cycles_and_adds_keys() {
    let (mut s, pane) = session(RATES);
    assert!(s.command_enabled("content.table.sort"));
    s.dispatch("content.table.sort", &json!({"column": 2, "order": "desc"}))
        .expect("sort");
    assert_eq!(view(&s, pane).sort.len(), 1);
    s.dispatch(
        "content.table.sort",
        &json!({"column": 0, "order": "asc", "add": true}),
    )
    .expect("add");
    assert_eq!(view(&s, pane).sort.len(), 2);
    assert!(wait(view(&s, pane), |v| v.view_status() == ViewStatus::Ready));
    s.dispatch(
        "content.table.sort",
        &json!({"column": 2, "order": "none", "add": true}),
    )
    .expect("remove");
    assert_eq!(view(&s, pane).sort.len(), 1);
    s.dispatch("content.table.sort", &json!({"column": 0, "order": "none"}))
        .expect("clear");
    assert!(view(&s, pane).sort.is_empty());
}

#[test]
fn filters_conditions_and_clear() {
    let (mut s, pane) = session(RATES);
    s.dispatch("content.table.filter", &json!({"query": "nl", "column": 1}))
        .expect("filter");
    assert!(wait(view(&s, pane), |v| v.view_status() == ViewStatus::Ready));
    assert_eq!(view(&s, pane).row_count(), 2);
    s.dispatch(
        "content.table.condition.add",
        &json!({"column": 2, "op": "greater", "value": "20"}),
    )
    .expect("condition");
    assert!(wait(view(&s, pane), |v| v.view_status()
        == ViewStatus::Ready
        && v.row_count() == 1));
    s.dispatch("content.table.condition.remove", &json!({"index": 0}))
        .expect("remove");
    assert!(wait(view(&s, pane), |v| v.view_status()
        == ViewStatus::Ready
        && v.row_count() == 2));
    s.dispatch("content.table.filter.clear", &json!({}))
        .expect("clear");
    assert_eq!(view(&s, pane).row_count(), 4);
}

#[test]
fn select_copy_goto_hide_and_record() {
    let (mut s, pane) = session(RATES);
    s.dispatch("content.table.select", &json!({"row": 1, "column": 0}))
        .expect("select");
    s.dispatch("content.table.copy", &json!({"what": "cell"}))
        .expect("copy");
    assert_eq!(s.clipboard_out.take().as_deref(), Some("NL-low"));
    s.dispatch("content.table.copy", &json!({"what": "row"}))
        .expect("copy row");
    assert_eq!(s.clipboard_out.take().as_deref(), Some("NL-low\tNL\t9"));
    s.dispatch("content.table.column.hide", &json!({"column": 1}))
        .expect("hide");
    s.dispatch("content.table.copy", &json!({"what": "header"}))
        .expect("copy header");
    assert_eq!(s.clipboard_out.take().as_deref(), Some("Code\tRate"));
    s.dispatch("content.table.columns.show_all", &json!({}))
        .expect("show");
    assert!(view(&s, pane).hidden.is_empty());
    s.dispatch("content.table.goto", &json!({"row": 4}))
        .expect("goto");
    assert_eq!(view(&s, pane).selected, Some((3, 0)));
    assert_eq!(view(&s, pane).scroll_to.map(|(r, _)| r), Some(3));
    s.dispatch("content.table.record", &json!({}))
        .expect("record");
    assert!(view(&s, pane).record);
    s.dispatch("content.table.record", &json!({"show": false}))
        .expect("record off");
    assert!(!view(&s, pane).record);
}

#[test]
fn the_last_visible_column_cannot_be_hidden() {
    let (mut s, _) = session(b"a,b\n1,2\n");
    s.dispatch("content.table.column.hide", &json!({"column": 0}))
        .expect("hide");
    assert!(
        s.dispatch("content.table.column.hide", &json!({"column": 1}))
            .is_err()
    );
}

#[test]
fn dialect_reads_the_table_again() {
    let (mut s, pane) = session(b"a;b\n1;2\n");
    s.dispatch(
        "content.table.dialect",
        &json!({"delimiter": "comma", "header": "no"}),
    )
    .expect("dialect");
    assert!(matches!(
        s.content_slot(pane).map(|slot| &slot.body),
        Some(Body::Loading)
    ));
}

#[test]
fn bad_parameters_change_nothing() {
    let (mut s, pane) = session(RATES);
    let cases = [
        ("content.table.sort", json!({"column": 3, "order": "asc"})),
        ("content.table.sort", json!({"column": 0, "order": "up"})),
        ("content.table.sort", json!({"column": -1, "order": "asc"})),
        ("content.table.sort", json!({"column": 0})),
        (
            "content.table.sort",
            json!({"column": 0, "order": "asc", "extra": 1}),
        ),
        ("content.table.filter", json!({"query": 5})),
        ("content.table.filter", json!({"query": "x".repeat(5000)})),
        (
            "content.table.filter",
            json!({"query": "([", "regex": true}),
        ),
        ("content.table.filter", json!({"query": "a", "column": 99})),
        (
            "content.table.condition.add",
            json!({"column": 0, "op": "like", "value": "a"}),
        ),
        (
            "content.table.condition.add",
            json!({"column": 0, "op": "equals"}),
        ),
        (
            "content.table.condition.add",
            json!({"column": 9, "op": "empty"}),
        ),
        ("content.table.condition.remove", json!({"index": 0})),
        ("content.table.dialect", json!({"delimiter": ":"})),
        ("content.table.dialect", json!({"header": true})),
        ("content.table.select", json!({"row": 99, "column": 0})),
        ("content.table.select", json!({"row": 0, "column": 99})),
        ("content.table.copy", json!({"what": "everything"})),
        ("content.table.copy", json!({"what": "cell"})),
        ("content.table.goto", json!({"row": 0})),
        ("content.table.goto", json!({"row": 99})),
        ("content.table.column.hide", json!({"column": 99})),
        ("content.table.record", json!({"show": "yes"})),
        ("content.table.columns.show_all", json!([1, 2])),
        ("content.table.filter.clear", json!("x")),
    ];
    for (id, params) in cases {
        assert!(s.dispatch(id, &params).is_err(), "{id} {params}");
    }
    let v = view(&s, pane);
    assert!(v.sort.is_empty() && v.filter.is_empty() && v.selected.is_none());
    assert!(v.hidden.is_empty() && !v.record);
    // Fifteen conditions are fine, the seventeenth is refused.
    for i in 0..16 {
        s.dispatch(
            "content.table.condition.add",
            &json!({"column": 0, "op": "not_contains", "value": format!("v{i}")}),
        )
        .expect("condition");
    }
    assert!(
        s.dispatch(
            "content.table.condition.add",
            &json!({"column": 0, "op": "not_contains", "value": "more"}),
        )
        .is_err()
    );
}

#[test]
fn commands_need_a_table() {
    let mut s = Session::new().expect("session");
    let pane = s.layout.focused();
    s.layout.state_mut(pane).expect("pane").kind = PaneKind::Content;
    assert!(!s.command_enabled("content.table.sort"));
    assert!(
        s.dispatch("content.table.sort", &json!({"column": 0, "order": "asc"}))
            .is_err()
    );
}

fn copied(s: &mut Session, params: serde_json::Value) -> String {
    s.clipboard_out = None;
    s.dispatch("content.table.copy", &params).expect("copy");
    s.clipboard_out.take().expect("clipboard text")
}

#[test]
fn drag_extend_and_whole_selections_copy_as_every_format() {
    let (mut s, pane) = session(RATES);
    s.dispatch("content.table.select", &json!({"row": 1, "column": 0}))
        .expect("select");
    s.dispatch(
        "content.table.select",
        &json!({"row": 3, "column": 1, "extend": true}),
    )
    .expect("extend");
    let sel = view(&s, pane).sel.expect("selection");
    assert_eq!((sel.r0, sel.r1, sel.c0, sel.c1), (1, 3, 0, 1));
    let what = json!({"what": "selection"});
    assert_eq!(copied(&mut s, what), "NL-low\tNL\nBE\tBE\nDE\tDE");
    assert_eq!(
        copied(&mut s, json!({"what": "selection", "format": "csv"})),
        "Code,Country\nNL-low,NL\nBE,BE\nDE,DE"
    );
    let md = copied(&mut s, json!({"what": "selection", "format": "markdown"}));
    assert!(md.starts_with("| Code | Country |\n| --- | --- |\n| NL-low | NL |"));
    let html = copied(
        &mut s,
        json!({"what": "selection", "format": "html", "headers": false}),
    );
    assert!(html.contains("<td>NL-low</td>") && !html.contains("<th>"));

    s.dispatch(
        "content.table.select",
        &json!({"column": 2, "whole": "column"}),
    )
    .expect("column");
    assert_eq!(
        copied(&mut s, json!({"what": "selection", "headers": true})),
        "Rate\n21\n9\n21\n19"
    );
    s.dispatch("content.table.select", &json!({"row": 2, "whole": "row"}))
        .expect("row");
    assert_eq!(copied(&mut s, json!({"what": "selection"})), "BE\tBE\t21");
    s.dispatch("content.table.select", &json!({"whole": "all"}))
        .expect("all");
    let all = copied(&mut s, json!({"what": "selection", "format": "csv"}));
    assert_eq!(all.lines().count(), 5);
    s.dispatch("content.table.column.hide", &json!({"column": 1}))
        .expect("hide");
    assert!(
        copied(&mut s, json!({"what": "selection", "format": "csv"})).starts_with("Code,Rate\n")
    );
}

#[test]
fn a_single_cell_selection_copies_the_raw_value() {
    let (mut s, _) = session(b"a,b\n\"x\ty\",2\n");
    s.dispatch("content.table.select", &json!({"row": 0, "column": 0}))
        .expect("select");
    assert_eq!(copied(&mut s, json!({"what": "selection"})), "x\ty");
    assert_eq!(
        copied(&mut s, json!({"what": "selection", "format": "csv"})),
        "a\nx\ty"
    );
}

#[test]
fn bad_selection_and_copy_parameters_are_refused() {
    let (mut s, pane) = session(RATES);
    for (id, p) in [
        ("content.table.select", json!({"whole": "diagonal"})),
        ("content.table.select", json!({"whole": "row", "row": 99})),
        (
            "content.table.select",
            json!({"whole": "column", "column": 9}),
        ),
        (
            "content.table.select",
            json!({"row": 0, "column": 0, "extend": "yes"}),
        ),
        ("content.table.copy", json!({"what": "selection"})),
        (
            "content.table.copy",
            json!({"what": "cell", "format": "xml"}),
        ),
        ("content.table.copy", json!({"what": "cell", "headers": 1})),
    ] {
        assert!(s.dispatch(id, &p).is_err(), "{id} {p}");
    }
    assert!(view(&s, pane).sel.is_none());
}
