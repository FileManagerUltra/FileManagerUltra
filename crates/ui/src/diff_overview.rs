//! The change overview beside a text diff: a narrow strip that stands for the whole file,
//! with a mark where each change is (added, removed or changed), the current change
//! outlined, the visible part shaded and, while Find is open, a tick at every match. A click
//! or drag scrolls there.

use std::ops::Range;
use std::sync::Arc;

use egui::{Rect, Ui};
use fm_engine::diff_cmds::{DiffModel, Outcome, Row, Tag};
use fm_engine::diff_find_cmds::{DiffFind, Hit};
use fm_layout::PaneId;

use crate::diff::unified_len;
use crate::diff_wrap::WrapLayout;
use crate::overview_strip;
pub(crate) use crate::overview_strip::{GAP, WIDTH};
use crate::theme::Tokens;

/// What a change block holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Added,
    Removed,
    Changed,
}

/// One change block: its rows (side by side) and its lines in the unified list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub rows: Range<usize>,
    pub lines: Range<usize>,
    pub kind: Kind,
}

/// The change blocks of `model`, in order: one per entry of `model.changes`.
pub(crate) fn marks(model: &DiffModel) -> Vec<Mark> {
    let rows = &model.rows;
    let mut out = Vec::with_capacity(model.changes.len());
    let (mut i, mut at) = (0, 0);
    while let Some(row) = rows.get(i) {
        if row.tag == Tag::Equal {
            at += unified_len(row);
            i += 1;
            continue;
        }
        let (start, line) = (i, at);
        let (mut added, mut removed) = (false, false);
        while let Some(r) = rows.get(i).filter(|r| r.tag != Tag::Equal) {
            match r.tag {
                Tag::Insert => added = true,
                Tag::Delete => removed = true,
                _ => (added, removed) = (true, true),
            }
            at += unified_len(r);
            i += 1;
        }
        let kind = match (added, removed) {
            (true, false) => Kind::Added,
            (false, true) => Kind::Removed,
            _ => Kind::Changed,
        };
        out.push(Mark {
            rows: start..i,
            lines: line..at,
            kind,
        });
    }
    out
}

/// The change to make current after the view was scrolled by hand, given each mark's
/// `(top, bottom)` in content coordinates and the visible `(top, bottom)`. The current change
/// stays while any of it is in view; otherwise the change in view nearest the middle wins,
/// and with none in view the last one above the view (the first when none is above), so
/// Next Change goes on from where the user is.
pub(crate) fn follow(spans: &[(f32, f32)], (top, bottom): (f32, f32), current: usize) -> usize {
    let visible = |(t, b): (f32, f32)| b > top && t < bottom;
    if spans.get(current).is_some_and(|s| visible(*s)) {
        return current;
    }
    let middle = (top + bottom) / 2.0;
    let distance = |(t, b): (f32, f32)| {
        if (t..=b).contains(&middle) {
            0.0
        } else {
            (t - middle).abs().min((b - middle).abs())
        }
    };
    let in_view = spans
        .iter()
        .enumerate()
        .filter(|(_, s)| visible(**s))
        .min_by(|a, b| distance(*a.1).total_cmp(&distance(*b.1)))
        .map(|(i, _)| i);
    in_view
        .or_else(|| spans.iter().rposition(|(t, _)| *t < top))
        .unwrap_or(0)
}

/// The first unified-list line of every row, plus the total at the end.
pub(crate) fn unified_starts(rows: &[Row]) -> Vec<usize> {
    let mut out = Vec::with_capacity(rows.len() + 1);
    let mut at = 0;
    out.push(at);
    for row in rows {
        at += unified_len(row);
        out.push(at);
    }
    out
}

/// The shown line a Find match sits on: its row side by side; in the unified list the
/// row's first line, or its second for the new side of a changed row.
pub(crate) fn hit_line(hit: &Hit, rows: &[Row], starts: &[usize], unified: bool) -> usize {
    if !unified {
        return hit.row;
    }
    let second = hit.right && rows.get(hit.row).is_some_and(|r| r.tag == Tag::Replace);
    starts.get(hit.row).copied().unwrap_or(0) + usize::from(second)
}

/// The shown lines with a match: of every listed match, or, when there are more than are
/// listed, from the search's count of all of them per part of the diff.
fn tick_lines(find: &DiffFind, rows: &[Row], starts: &[usize], unified: bool) -> Vec<usize> {
    let Some(found) = &find.matches else {
        return Vec::new();
    };
    if !found.capped {
        let line = |hit| hit_line(hit, rows, starts, unified);
        return found.hits.iter().map(line).collect();
    }
    let parts = found.buckets.len().max(1);
    let filled = found.buckets.iter().enumerate().filter(|(_, n)| **n > 0);
    filled
        .map(|(part, _)| {
            // The first row counted in this part.
            let row = (part * rows.len()).div_ceil(parts);
            if unified {
                starts.get(row).copied().unwrap_or(0)
            } else {
                row
            }
        })
        .collect()
}

/// How the diff's scroll area was laid out this frame.
pub(crate) struct Overview {
    pub layout: Arc<WrapLayout>,
    pub unified: bool,
    pub row_h: f32,
    /// The scroll area on screen.
    pub view: Rect,
    pub offset: f32,
    /// The user moved the view this frame (wheel, scroll bar, the strip), not a jump.
    pub scrolled: bool,
    /// Where the diff remembers the change it last jumped to.
    pub seen: egui::Id,
}

/// After a hand scroll: the change in view that should become current, if it differs.
pub(crate) fn followed(
    ui: &Ui,
    pane: PaneId,
    document: &Arc<Outcome>,
    o: &Overview,
    current: usize,
) -> Option<usize> {
    let Outcome::Text(model) = document.as_ref() else {
        return None;
    };
    if !o.scrolled {
        return None;
    }
    let index = cached(ui, pane, document, model);
    let marks = &index.marks;
    let y = |line: usize| o.layout.start(line) as f32 * o.row_h;
    let spans: Vec<(f32, f32)> = marks
        .iter()
        .map(|m| {
            let r = if o.unified { &m.lines } else { &m.rows };
            (y(r.start), y(r.end))
        })
        .collect();
    let view = (o.offset, o.offset + o.view.height());
    let next = follow(&spans, view, current);
    (next != current && next < spans.len()).then_some(next)
}

/// What the strip needs from a document, worked out once.
pub(crate) struct Index {
    pub marks: Vec<Mark>,
    pub starts: Vec<usize>,
}

#[derive(Clone)]
struct Cache {
    document: Arc<Outcome>,
    index: Arc<Index>,
}

/// The strip's id for `pane`.
fn strip_id(pane: PaneId) -> egui::Id {
    egui::Id::NULL.with(("diff-strip", pane))
}

/// The scroll offset the strip asked for, taken by the diff on its next frame.
pub(crate) fn take_jump(ui: &Ui, pane: PaneId) -> Option<f32> {
    overview_strip::take_jump(ui, strip_id(pane))
}

fn cached(ui: &Ui, pane: PaneId, document: &Arc<Outcome>, model: &DiffModel) -> Arc<Index> {
    let id = egui::Id::NULL.with(("diff-overview", pane));
    let hit: Option<Cache> = ui.ctx().data(|d| d.get_temp(id));
    if let Some(c) = hit.filter(|c| Arc::ptr_eq(&c.document, document)) {
        return c.index;
    }
    let index = Arc::new(Index {
        marks: marks(model),
        starts: unified_starts(&model.rows),
    });
    ui.ctx().data_mut(|d| {
        d.insert_temp(
            id,
            Cache {
                document: document.clone(),
                index: index.clone(),
            },
        );
    });
    index
}

pub(crate) const TIP: &str = "Where the changes (and, while Find is open, its matches) are in the whole file. Click or drag to go there";

/// Draw the strip at `x`, beside the scroll area, and scroll on a click or drag.
pub(crate) fn show(
    ui: &mut Ui,
    pane: PaneId,
    document: &Arc<Outcome>,
    o: &Overview,
    (x, current): (f32, usize),
    find: Option<&DiffFind>,
    tokens: &Tokens,
) {
    let Outcome::Text(model) = document.as_ref() else {
        return;
    };
    let index = cached(ui, pane, document, model);
    let y = |line: usize| o.layout.start(line) as f32 * o.row_h;
    let span = |m: &Mark| {
        let r = if o.unified { &m.lines } else { &m.rows };
        (y(r.start), y(r.end))
    };
    let colour = |kind: Kind| match kind {
        Kind::Added => tokens.git_added,
        Kind::Removed => tokens.git_removed,
        Kind::Changed => tokens.git_modified,
    };
    let tick = |hit: &Hit| y(hit_line(hit, &model.rows, &index.starts, o.unified));
    let marks = overview_strip::Marks {
        bands: index
            .marks
            .iter()
            .map(|m| {
                let (top, bottom) = span(m);
                (top, bottom, colour(m.kind))
            })
            .collect(),
        outline: index.marks.get(current).map(span),
        ticks: find.map_or_else(Vec::new, |f| {
            tick_lines(f, &model.rows, &index.starts, o.unified)
                .into_iter()
                .map(y)
                .collect()
        }),
        current: find.and_then(|f| f.current_hit()).map(tick),
    };
    let count = index.marks.len();
    let matches = find
        .map(|f| {
            let n = f.total();
            format!(" and {n} Find match{}", if n == 1 { "" } else { "es" })
        })
        .unwrap_or_default();
    let name = format!(
        "Change overview: {count} change{}{matches}. Next Change and Previous Change step \
         through them",
        if count == 1 { "" } else { "s" }
    );
    let view = overview_strip::View::pixels(o.view, o.offset, o.layout.total() as f32 * o.row_h);
    overview_strip::show(ui, strip_id(pane), x, view, &marks, (&name, TIP), tokens);
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_engine::diff_cmds::{Line, Row};

    fn row(tag: Tag) -> Row {
        let line = || Line {
            no: 1,
            text: String::new(),
            marks: Vec::new(),
        };
        Row {
            left: (tag != Tag::Insert).then(line),
            right: (tag != Tag::Delete).then(line),
            tag,
        }
    }

    #[test]
    fn each_change_block_is_one_mark_of_its_kind() {
        use Tag::*;
        let tags = [
            Equal, Insert, Insert, Equal, Delete, Equal, Replace, Insert, Equal, Delete, Insert,
        ];
        let rows: Vec<Row> = tags.iter().copied().map(row).collect();
        let model = DiffModel {
            rows,
            changes: vec![1, 4, 6, 9],
            added: 0,
            removed: 0,
        };
        let m = marks(&model);
        assert_eq!(m.len(), model.changes.len());
        let starts: Vec<usize> = m.iter().map(|m| m.rows.start).collect();
        assert_eq!(starts, model.changes);
        let kinds: Vec<Kind> = m.iter().map(|m| m.kind).collect();
        assert_eq!(
            kinds,
            [Kind::Added, Kind::Removed, Kind::Changed, Kind::Changed]
        );
        assert_eq!(m[0].rows, 1..3);
        // Unified: the Replace row takes two lines.
        assert_eq!(m[2].lines, 6..9);
        assert_eq!(m[3].lines, 10..12);
    }

    #[test]
    fn the_current_change_follows_a_hand_scroll() {
        let spans = [(0.0, 10.0), (200.0, 220.0), (260.0, 270.0), (900.0, 950.0)];
        // Still partly in view: it stays.
        assert_eq!(follow(&spans, (5.0, 105.0), 0), 0);
        // Scrolled out: the visible change nearest the middle.
        assert_eq!(follow(&spans, (190.0, 290.0), 0), 1);
        assert_eq!(follow(&spans, (220.0, 320.0), 0), 2);
        // None in view: the last one above, so Next goes on below.
        assert_eq!(follow(&spans, (400.0, 500.0), 0), 2);
        assert_eq!(follow(&spans, (400.0, 500.0), 3), 2);
        // Above the first: the first.
        let late = [(500.0, 510.0)];
        assert_eq!(follow(&late, (0.0, 100.0), 0), 0);
        assert_eq!(follow(&[], (0.0, 100.0), 0), 0);
    }

    #[test]
    fn find_matches_land_on_their_shown_line() {
        use Tag::*;
        let rows: Vec<Row> = [Equal, Replace, Insert, Equal]
            .into_iter()
            .map(row)
            .collect();
        let starts = unified_starts(&rows);
        assert_eq!(starts, [0, 1, 3, 4, 5]);
        let hit = |row, right| Hit {
            row,
            right,
            bytes: 0..1,
        };
        assert_eq!(hit_line(&hit(1, true), &rows, &starts, false), 1);
        assert_eq!(hit_line(&hit(1, false), &rows, &starts, true), 1);
        assert_eq!(hit_line(&hit(1, true), &rows, &starts, true), 2);
        assert_eq!(hit_line(&hit(2, true), &rows, &starts, true), 3);
        assert_eq!(hit_line(&hit(3, false), &rows, &starts, true), 4);
        // A stale hit past the end stays on the strip.
        assert_eq!(hit_line(&hit(99, false), &rows, &starts, true), 0);
    }

    #[test]
    fn more_matches_than_are_listed_still_all_have_a_tick() {
        use fm_engine::find::{BUCKETS, Matches};
        let rows = vec![row(Tag::Replace); BUCKETS * 2];
        let starts = unified_starts(&rows);
        let mut buckets = vec![0; BUCKETS];
        buckets[0] = 3;
        buckets[BUCKETS - 1] = 1;
        let mut find = DiffFind::default();
        find.matches = Some(Arc::new(Matches {
            capped: true,
            total: 4,
            buckets,
            ..Matches::default()
        }));
        let last = (BUCKETS - 1) * 2;
        assert_eq!(tick_lines(&find, &rows, &starts, false), [0, last]);
        assert_eq!(tick_lines(&find, &rows, &starts, true), [0, last * 2]);
    }

    #[test]
    fn no_changes_no_marks() {
        let model = DiffModel {
            rows: vec![row(Tag::Equal); 5],
            ..Default::default()
        };
        assert!(marks(&model).is_empty());
    }
}
