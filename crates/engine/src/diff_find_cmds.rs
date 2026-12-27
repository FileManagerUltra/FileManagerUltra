//! Find inside a Content pane's Diff view. The `content.find.*` commands (Ctrl+F, F3) act on the
//! diff while it is shown; the searching itself is [`crate::find`].

use std::{ops::Range, sync::Arc};

use fm_layout::PaneId;
use fm_vfs::FmError;
use serde_json::Map;

use crate::{
    Params, Session,
    diff_cmds::{DiffStatus, Outcome, Row, Tag},
    find::{Collector, Find, Pattern, Source},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hit {
    pub row: usize,
    /// Match is on the right (changed) side of the row.
    pub right: bool,
    pub bytes: Range<usize>,
}

/// A finished comparison, as Find searches it.
#[derive(Clone)]
pub struct DiffText(Arc<Outcome>);

impl std::fmt::Debug for DiffText {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DiffText").finish_non_exhaustive()
    }
}

pub type DiffFind = Find<DiffText>;

pub(crate) fn active(s: &Session, pane: PaneId) -> bool {
    s.pane_diff(pane).is_some_and(|d| d.active)
}

fn focused_active(s: &Session) -> bool {
    s.content_pane(&Params::Null)
        .is_ok_and(|pane| active(s, pane))
}

pub(crate) fn available(s: &Session) -> bool {
    focused_active(s)
}

pub(crate) fn can_navigate(s: &Session) -> bool {
    s.content_pane(&Params::Null).is_ok_and(|pane| {
        s.diffs
            .finds
            .get(&pane)
            .is_some_and(|f| active(s, pane) && f.can_step())
    })
}

pub(crate) fn can_close(s: &Session) -> bool {
    s.content_pane(&Params::Null).is_ok_and(|pane| {
        s.diffs
            .finds
            .get(&pane)
            .is_some_and(|f| active(s, pane) && f.open)
    })
}

fn lines(row: &Row) -> [Option<(bool, &str)>; 2] {
    let left = row.left.as_ref().map(|l| (false, l.text.as_str()));
    let right = row.right.as_ref().map(|l| (true, l.text.as_str()));
    match row.tag {
        // Identical on both sides: count it once.
        Tag::Equal => [right.or(left), None],
        _ => [left, right],
    }
}

impl Source for DiffText {
    type Place = Hit;
    type Extra = ();

    fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    fn search(&self, pattern: &Pattern, out: &mut Collector<Hit>) -> Result<(), String> {
        let Outcome::Text(model) = &*self.0 else {
            return Ok(());
        };
        out.over_rows(model.rows.len());
        for (row, r) in model.rows.iter().enumerate() {
            if out.stopped() {
                break;
            }
            for (right, text) in lines(r).into_iter().flatten() {
                for m in pattern.matches(text) {
                    out.push(
                        row,
                        Hit {
                            row,
                            right,
                            bytes: m.range(),
                        },
                        text,
                        m.range(),
                    );
                }
            }
        }
        Ok(())
    }
}

/// Keeps the pane's search up to date with the comparison it shows.
pub fn prepare(s: &mut Session, pane: PaneId) {
    let text = match s.diff_view(pane).map(|v| &v.status) {
        Some(DiffStatus::Ready(o)) => Some(DiffText(o.clone())),
        _ => None,
    };
    if let Some(find) = s.diffs.finds.get_mut(&pane) {
        find.prepare(text);
    }
}

/// Takes finished searches of the panes in this workspace; `true` when one ended.
pub(crate) fn pump(s: &mut Session) -> bool {
    let panes: Vec<PaneId> = s
        .diffs
        .finds
        .iter()
        .filter(|(pane, f)| f.busy && s.layout.states.contains_key(*pane))
        .map(|(pane, _)| *pane)
        .collect();
    let mut ended = false;
    for pane in panes {
        prepare(s, pane);
        ended |= s.diffs.finds.get(&pane).is_some_and(|f| !f.busy);
    }
    ended
}

/// A search runs in a pane of this workspace.
pub(crate) fn busy(s: &Session) -> bool {
    s.diffs
        .finds
        .iter()
        .any(|(pane, f)| f.busy && s.layout.states.contains_key(pane))
}

/// `object` holds parameters [`crate::find::checked`] accepted.
pub(crate) fn change(
    s: &mut Session,
    pane: PaneId,
    object: Option<&Map<String, Params>>,
    mode: &str,
) -> Result<(), FmError> {
    let find = s.diffs.finds.entry(pane).or_default();
    match mode {
        "open" => {
            find.show();
            Ok(())
        }
        "close" => find.close(),
        "set" => find.set(object),
        _ => find.step(mode != "next"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_git::diff::Line;
    use serde_json::json;

    fn row(left: Option<&str>, right: Option<&str>, tag: Tag) -> Row {
        let line = |t: &str| Line {
            no: 1,
            text: t.into(),
            marks: Vec::new(),
        };
        Row {
            left: left.map(line),
            right: right.map(line),
            tag,
        }
    }

    fn found(rows: &[Row], params: Params) -> Vec<(usize, bool)> {
        let mut find = DiffFind::default();
        let object = crate::find::checked(&params, true).expect("valid");
        find.set(object).expect("set");
        let text = DiffText(Arc::new(Outcome::Text(crate::diff_cmds::DiffModel {
            rows: rows.to_vec(),
            changes: Vec::new(),
            added: 0,
            removed: 0,
        })));
        crate::find::search(&text, &find.options, 0, Arc::default())
            .expect("search")
            .hits
            .iter()
            .map(|h| (h.row, h.right))
            .collect()
    }

    #[test]
    fn matches_each_visible_line_once_with_every_option() {
        let rows = vec![
            row(Some("Été"), Some("Été"), Tag::Equal),
            row(Some("old foo"), Some("new FOO"), Tag::Replace),
            row(None, Some("foo_bar foods"), Tag::Insert),
        ];
        let all = found(&rows, json!({"query": "foo"}));
        assert_eq!(all, [(1, false), (1, true), (2, true), (2, true)]);
        let case = found(&rows, json!({"query": "foo", "case_sensitive": true}));
        assert_eq!(case, [(1, false), (2, true), (2, true)]);
        let words = found(&rows, json!({"query": "foo", "whole_word": true}));
        assert_eq!(words, [(1, false), (1, true), (2, true)]);
        let regex = found(&rows, json!({"query": "(old|new) f", "regex": true}));
        assert_eq!(regex, [(1, false), (1, true)]);
        assert_eq!(found(&rows, json!({"query": "été"})), [(0, true)]);
        assert!(found(&rows, json!({"query": "a.c("})).is_empty());
    }
}
