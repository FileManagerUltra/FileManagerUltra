//! Unified-diff text (`.patch`) from an aligned [`DiffModel`].

use crate::diff::{DiffModel, Row, Tag};

/// Unchanged lines kept around every change, as in `git diff`.
const CONTEXT: usize = 3;

/// The model as a unified diff, `old` and `new` being the names after `---` and `+++`.
/// Lines end in `\n`; the original line endings are not kept.
pub fn unified(model: &DiffModel, old: &str, new: &str) -> String {
    let mut out = format!("--- {}\n+++ {}\n", header_name(old), header_name(new));
    let rows = &model.rows;
    // Lines of each side consumed before row i.
    let (mut old_before, mut new_before) = (Vec::with_capacity(rows.len() + 1), Vec::new());
    new_before.reserve(rows.len() + 1);
    let (mut o, mut n) = (0usize, 0usize);
    for row in rows {
        old_before.push(o);
        new_before.push(n);
        o += usize::from(row.left.is_some());
        n += usize::from(row.right.is_some());
    }
    old_before.push(o);
    new_before.push(n);

    let mut i = 0;
    while let Some(first) = next_change(rows, i) {
        let start = first.saturating_sub(CONTEXT);
        // Extend while the next change is close enough to share context.
        let mut end = block_end(rows, first);
        while let Some(next) = next_change(rows, end) {
            if next - end > CONTEXT * 2 {
                break;
            }
            end = block_end(rows, next);
        }
        let stop = (end + CONTEXT).min(rows.len());
        let span = |before: &[usize]| {
            let (a, b) = (
                before.get(start).copied().unwrap_or(0),
                before.get(stop).copied().unwrap_or(0),
            );
            (a, b - a)
        };
        let ((old_at, old_len), (new_at, new_len)) = (span(&old_before), span(&new_before));
        // An empty range is addressed by the line before it.
        let at = |at: usize, len: usize| if len == 0 { at } else { at + 1 };
        out.push_str(&format!(
            "@@ -{},{} +{},{} @@\n",
            at(old_at, old_len),
            old_len,
            at(new_at, new_len),
            new_len
        ));
        let mut k = start;
        while k < stop {
            let Some(row) = rows.get(k) else { break };
            if row.tag == Tag::Equal {
                push_line(&mut out, ' ', row.left.as_ref().map(|l| l.text.as_str()));
                k += 1;
                continue;
            }
            let block_stop = block_end(rows, k);
            for row in rows.get(k..block_stop).unwrap_or_default() {
                push_line(&mut out, '-', row.left.as_ref().map(|l| l.text.as_str()));
            }
            for row in rows.get(k..block_stop).unwrap_or_default() {
                push_line(&mut out, '+', row.right.as_ref().map(|l| l.text.as_str()));
            }
            k = block_stop;
        }
        i = stop;
    }
    out
}

fn push_line(out: &mut String, sign: char, text: Option<&str>) {
    if let Some(text) = text {
        out.push(sign);
        out.push_str(text);
        out.push('\n');
    }
}

/// A name safe to put on a header line: no line breaks or tabs.
fn header_name(name: &str) -> String {
    name.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

fn next_change(rows: &[Row], from: usize) -> Option<usize> {
    rows.get(from..)?
        .iter()
        .position(|r| r.tag != Tag::Equal)
        .map(|p| from + p)
}

/// One past the last row of the change block starting at `from`.
fn block_end(rows: &[Row], from: usize) -> usize {
    rows.get(from..)
        .map(|r| r.iter().take_while(|r| r.tag != Tag::Equal).count())
        .map_or(from, |n| from + n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diff::{Content, Outcome, diff};

    fn patch(a: &str, b: &str) -> String {
        let l = Content::Bytes(a.as_bytes().to_vec());
        let r = Content::Bytes(b.as_bytes().to_vec());
        let Ok(Outcome::Text(m)) = diff(&l, &r, false) else {
            return String::new();
        };
        unified(&m, "a/f.txt", "b/f.txt")
    }

    #[test]
    fn one_change_gets_three_lines_of_context() {
        let p = patch("1\n2\n3\n4\n5\n6\n7\n8\n9\n", "1\n2\n3\n4\nX\n6\n7\n8\n9\n");
        assert_eq!(
            p,
            "--- a/f.txt\n+++ b/f.txt\n@@ -2,7 +2,7 @@\n 2\n 3\n 4\n-5\n+X\n 6\n 7\n 8\n"
        );
    }

    #[test]
    fn distant_changes_make_separate_hunks_and_near_ones_merge() {
        let a: String = (1..=30).map(|n| format!("{n}\n")).collect();
        let far = a.replace("\n3\n", "\nA\n").replace("\n28\n", "\nB\n");
        assert_eq!(patch(&a, &far).matches("@@ -").count(), 2);
        let near = a.replace("\n3\n", "\nA\n").replace("\n8\n", "\nB\n");
        assert_eq!(patch(&a, &near).matches("@@ -").count(), 1);
    }

    #[test]
    fn pure_additions_and_removals_address_the_line_before() {
        assert!(patch("", "a\nb\n").contains("@@ -0,0 +1,2 @@\n+a\n+b\n"));
        assert!(patch("a\nb\n", "").contains("@@ -1,2 +0,0 @@\n-a\n-b\n"));
    }

    #[test]
    fn identical_files_have_no_hunks() {
        assert_eq!(patch("a\n", "a\n"), "--- a/f.txt\n+++ b/f.txt\n");
    }

    #[test]
    fn header_names_cannot_inject_lines() {
        let m = DiffModel::default();
        assert_eq!(unified(&m, "a\n+++ x", "b").lines().count(), 2);
    }
}
