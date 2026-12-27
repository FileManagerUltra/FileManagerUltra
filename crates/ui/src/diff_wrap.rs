//! Soft wrapping for the diff view: where a long line breaks, and where every shown line sits
//! once some lines take more than one visual line.
//!
//! Breaks are computed here, from the font's advance widths, rather than by egui's galley
//! wrapping: the diff needs the height of every line to scroll and virtualize, and laying out
//! every galley would defeat that. Painting, hit testing and selection all use the same break
//! offsets, so a caret column maps to exactly one visual line. With wrapping off the layout is
//! the identity (one visual line per shown line) and the same code paths apply.

use egui::{FontId, Ui};
use fm_engine::diff_cmds::{Row, Tag};

/// Whether a line may break after `c` (when that falls in the last third of the line).
fn opportunity(c: char) -> bool {
    c.is_whitespace() || (c.is_ascii_punctuation() && c != '_')
}

/// Walks `text` and calls `on_break(i)` for every character index `i` that starts a new visual
/// line when the text is wrapped at `width`. A break goes after whitespace or punctuation when
/// one falls in the last third of the line, otherwise between characters; a character wider
/// than `width` gets a visual line of its own. A non-positive or non-finite `width` never
/// breaks.
fn walk(
    text: &str,
    width: f32,
    mut advance: impl FnMut(char) -> f32,
    mut on_break: impl FnMut(usize),
) {
    if !width.is_finite() || width <= 0.0 {
        return;
    }
    let soft = width * 2.0 / 3.0;
    // Width of the current visual line, where it starts, and the last place it may break
    // (the character index after the opportunity and the width up to there).
    let mut x = 0.0_f32;
    let mut start = 0_usize;
    let mut opp: Option<(usize, f32)> = None;
    for (i, c) in text.chars().enumerate() {
        let w = advance(c);
        let w = if w.is_finite() { w.max(0.0) } else { 0.0 };
        if x + w > width && i > start {
            match opp.filter(|&(at, at_x)| at > start && at_x >= soft) {
                Some((at, at_x)) => {
                    on_break(at);
                    start = at;
                    x = (x - at_x).max(0.0);
                }
                None => {
                    on_break(i);
                    start = i;
                    x = 0.0;
                }
            }
            opp = None;
            // The carried-over word plus this character can still overflow.
            if x + w > width && i > start {
                on_break(i);
                start = i;
                x = 0.0;
            }
        }
        x += w;
        if opportunity(c) {
            opp = Some((i + 1, x));
        }
    }
}

/// Character indices where each visual line after the first starts.
pub(crate) fn breaks_with(text: &str, width: f32, advance: impl FnMut(char) -> f32) -> Vec<usize> {
    let mut out = Vec::new();
    walk(text, width, advance, |i| out.push(i));
    out
}

/// How many visual lines `text` takes when wrapped at `width` (at least one).
pub(crate) fn count_with(text: &str, width: f32, advance: impl FnMut(char) -> f32) -> usize {
    let mut n = 1_usize;
    walk(text, width, advance, |_| n = n.saturating_add(1));
    n
}

/// The character range of visual line `k` of a line `chars` long with `breaks`.
pub(crate) fn segment(breaks: &[usize], chars: usize, k: usize) -> std::ops::Range<usize> {
    let from = if k == 0 {
        0
    } else {
        breaks.get(k - 1).copied().unwrap_or(chars)
    };
    let to = breaks.get(k).copied().unwrap_or(chars);
    from.min(chars)..to.min(chars).max(from.min(chars))
}

/// The visual line of a line with `breaks` that holds character `col`.
pub(crate) fn segment_of(breaks: &[usize], col: usize) -> usize {
    breaks.partition_point(|&b| b <= col)
}

/// Where every shown line starts, in visual lines. A shown line is a row in the split view and
/// a list line in the unified one; its height is the number of visual lines it wraps to (in the
/// split view, the taller of its two sides).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WrapLayout {
    lines: usize,
    /// `lines + 1` prefix sums, or `None` for the identity layout.
    starts: Option<Vec<usize>>,
}

impl WrapLayout {
    /// One visual line per shown line (wrapping off).
    pub(crate) fn identity(lines: usize) -> Self {
        Self {
            lines,
            starts: None,
        }
    }

    /// A layout from the visual-line count of each shown line (a zero counts as one).
    pub(crate) fn from_counts(counts: impl IntoIterator<Item = usize>) -> Self {
        let mut starts = vec![0_usize];
        let mut at = 0_usize;
        for n in counts {
            at = at.saturating_add(n.max(1));
            starts.push(at);
        }
        Self {
            lines: starts.len() - 1,
            starts: Some(starts),
        }
    }

    /// Shown lines.
    pub(crate) fn lines(&self) -> usize {
        self.lines
    }

    /// Visual lines in all.
    pub(crate) fn total(&self) -> usize {
        self.start(self.lines)
    }

    /// The first visual line of shown line `line` (`lines()` gives the total).
    pub(crate) fn start(&self, line: usize) -> usize {
        let line = line.min(self.lines);
        match &self.starts {
            None => line,
            Some(s) => s.get(line).copied().unwrap_or(0),
        }
    }

    /// Visual lines taken by shown line `line`.
    pub(crate) fn count(&self, line: usize) -> usize {
        if line >= self.lines {
            return 1;
        }
        self.start(line + 1).saturating_sub(self.start(line)).max(1)
    }

    /// The shown line holding visual line `sub`, and which of its visual lines that is. Past
    /// the end gives the last visual line of the last shown line.
    pub(crate) fn line_at(&self, sub: usize) -> (usize, usize) {
        if self.lines == 0 {
            return (0, 0);
        }
        let line = match &self.starts {
            None => sub.min(self.lines - 1),
            Some(s) => s
                .partition_point(|&x| x <= sub)
                .saturating_sub(1)
                .min(self.lines - 1),
        };
        let k = sub
            .saturating_sub(self.start(line))
            .min(self.count(line) - 1);
        (line, k)
    }
}

/// The lines shown for `row`, in order, with whether each is the right (new) side: one in the
/// split view's terms per side, and the unified list's lines for the unified view.
pub(crate) fn unified_parts(row: &Row) -> [(Option<&str>, bool); 2] {
    let left = row.left.as_ref().map(|l| l.text.as_str());
    let right = row.right.as_ref().map(|l| l.text.as_str());
    match row.tag {
        Tag::Equal | Tag::Delete => [(left, false), (None, false)],
        Tag::Insert => [(right, true), (None, false)],
        Tag::Replace => [(left, false), (right, true)],
    }
}

/// The layout of `rows` with each line's visual-line count from `count`.
pub(crate) fn build(
    rows: &[Row],
    unified: bool,
    mut count: impl FnMut(&str) -> usize,
) -> WrapLayout {
    if unified {
        let mut counts = Vec::with_capacity(rows.len());
        for row in rows {
            let n = crate::diff::unified_len(row);
            for (part, _) in unified_parts(row).into_iter().take(n) {
                counts.push(part.map_or(1, &mut count));
            }
        }
        WrapLayout::from_counts(counts)
    } else {
        WrapLayout::from_counts(rows.iter().map(|row| {
            let left = row.left.as_ref().map_or(1, |l| count(&l.text));
            let right = row.right.as_ref().map_or(1, |l| count(&l.text));
            left.max(right)
        }))
    }
}

/// Measures text in the diff's monospace font for wrapping at a column width.
#[derive(Clone)]
pub(crate) struct Measure {
    font: FontId,
    /// Advance widths of the ASCII characters, looked up without the font lock's cost.
    ascii: [f32; 128],
    width: f32,
}

impl Measure {
    pub(crate) fn new(ui: &Ui, font: &FontId, width: f32) -> Self {
        let mut ascii = [0.0_f32; 128];
        ui.fonts_mut(|f| {
            for (c, w) in (0_u8..128).zip(ascii.iter_mut()) {
                *w = f.glyph_width(font, char::from(c));
            }
        });
        Self {
            font: font.clone(),
            ascii,
            width,
        }
    }

    /// Visual-line breaks of `text`.
    pub(crate) fn breaks(&self, ui: &Ui, text: &str) -> Vec<usize> {
        ui.fonts_mut(|f| {
            breaks_with(text, self.width, |c| match self.ascii.get(c as usize) {
                Some(w) => *w,
                None => f.glyph_width(&self.font, c),
            })
        })
    }

    /// The wrap layout of `rows`, measured in one pass.
    pub(crate) fn layout(&self, ui: &Ui, rows: &[Row], unified: bool) -> WrapLayout {
        ui.fonts_mut(|f| {
            // No printable ASCII character is wider than this: most lines clearly fit.
            let widest = self.ascii.iter().skip(32).fold(1.0_f32, |a, b| a.max(*b));
            build(rows, unified, |text| {
                if text.len() as f32 * widest <= self.width
                    && text.bytes().all(|b| (32..127).contains(&b))
                {
                    return 1;
                }
                count_with(text, self.width, |c| match self.ascii.get(c as usize) {
                    Some(w) => *w,
                    None => f.glyph_width(&self.font, c),
                })
            })
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_engine::diff_cmds::Row;

    /// Every character one unit wide, CJK two, combining marks zero, tabs four.
    fn unit(c: char) -> f32 {
        match c {
            '\t' => 4.0,
            '\u{0300}'..='\u{036F}' => 0.0,
            '\u{3000}'..='\u{9FFF}' => 2.0,
            _ => 1.0,
        }
    }

    fn wrap(text: &str, width: f32) -> Vec<String> {
        let chars: Vec<char> = text.chars().collect();
        let b = breaks_with(text, width, unit);
        (0..=b.len())
            .map(|k| {
                let r = segment(&b, chars.len(), k);
                chars.get(r).unwrap_or_default().iter().collect()
            })
            .collect()
    }

    #[test]
    fn short_and_empty_lines_do_not_break() {
        assert_eq!(wrap("", 10.0), vec![""]);
        assert_eq!(wrap("0123456789", 10.0), vec!["0123456789"]);
        assert_eq!(count_with("0123456789", 10.0, unit), 1);
    }

    #[test]
    fn breaks_after_a_space_in_the_last_third() {
        assert_eq!(wrap("aaaaaaa bbbbbb", 10.0), vec!["aaaaaaa ", "bbbbbb"]);
        assert_eq!(count_with("aaaaaaa bbbbbb", 10.0, unit), 2);
    }

    #[test]
    fn breaks_mid_word_when_the_space_is_too_early() {
        // The space sits at 2 of 10: breaking there would waste most of the line.
        assert_eq!(wrap("a bbbbbbbbbbbb", 10.0), vec!["a bbbbbbbb", "bbbb"]);
    }

    #[test]
    fn breaks_after_punctuation() {
        assert_eq!(
            wrap("path/to/some/file.txt", 10.0),
            vec!["path/to/", "some/file.", "txt"]
        );
    }

    #[test]
    fn underscores_stay_inside_identifiers() {
        assert_eq!(wrap("abcdefgh_ij", 10.0), vec!["abcdefgh_i", "j"]);
    }

    #[test]
    fn long_runs_without_opportunities_break_hard() {
        assert_eq!(
            wrap(&"x".repeat(25), 10.0),
            vec!["x".repeat(10), "x".repeat(10), "x".repeat(5)]
        );
    }

    #[test]
    fn tabs_wide_and_zero_width_characters_count_their_width() {
        assert_eq!(wrap("\t\tabcd", 10.0), vec!["\t\t", "abcd"]);
        // Five CJK characters are ten units; a sixth wraps.
        assert_eq!(wrap("一二三四五六", 10.0), vec!["一二三四五", "六"]);
        // A combining accent stays with its letter and takes no room.
        let accented = "e\u{0301}".repeat(10);
        assert_eq!(count_with(&accented, 10.0, unit), 1);
    }

    #[test]
    fn a_character_wider_than_the_column_gets_its_own_line() {
        assert_eq!(wrap("a一b", 1.5), vec!["a", "一", "b"]);
        assert_eq!(wrap("一一", 1.0), vec!["一", "一"]);
    }

    #[test]
    fn no_width_or_bad_input_never_breaks() {
        for w in [0.0, -1.0, f32::NAN, f32::INFINITY] {
            assert_eq!(count_with("long line of text", w, unit), 1);
        }
        assert_eq!(count_with("abc", 10.0, |_| f32::NAN), 1);
    }

    #[test]
    fn hostile_long_line_is_linear_and_bounded() {
        let line = "y ".repeat(1 << 20);
        let started = std::time::Instant::now();
        let n = count_with(&line, 80.0, unit);
        assert!(n > 20_000 && n < 40_000, "{n}");
        assert!(started.elapsed() < std::time::Duration::from_secs(2));
    }

    /// Both sides at the 2 MiB cap: the whole layout pass stays well inside a frame budget in
    /// release builds (the bound here is loose for unoptimized test builds).
    #[test]
    fn a_two_mebibyte_diff_lays_out_quickly() {
        let text = "let value = some_function(argument, another_argument); // comment ".repeat(3);
        let rows: Vec<Row> = (0..(2 << 20) / text.len())
            .map(|_| row(Some(&text), Some(&text), Tag::Equal))
            .collect();
        let started = std::time::Instant::now();
        let layout = build(&rows, false, |t| count_with(t, 80.0, unit));
        assert_eq!(layout.lines(), rows.len());
        assert!(layout.total() > rows.len());
        assert!(
            started.elapsed() < std::time::Duration::from_secs(3),
            "{:?}",
            started.elapsed()
        );
    }

    #[test]
    fn segment_lookup() {
        let b = [3, 7];
        assert_eq!(segment(&b, 9, 0), 0..3);
        assert_eq!(segment(&b, 9, 1), 3..7);
        assert_eq!(segment(&b, 9, 2), 7..9);
        assert_eq!(segment(&b, 9, 5), 9..9);
        assert_eq!(segment_of(&b, 0), 0);
        assert_eq!(segment_of(&b, 3), 1);
        assert_eq!(segment_of(&b, 8), 2);
        assert_eq!(segment_of(&[], 4), 0);
    }

    #[test]
    fn layout_prefix_sums_and_lookups() {
        let l = WrapLayout::from_counts([1, 3, 0, 2]);
        assert_eq!(l.lines(), 4);
        assert_eq!(l.total(), 7);
        assert_eq!(
            (0..4).map(|i| l.start(i)).collect::<Vec<_>>(),
            vec![0, 1, 4, 5]
        );
        assert_eq!(l.count(1), 3);
        assert_eq!(l.count(2), 1);
        assert_eq!(l.count(99), 1);
        assert_eq!(l.line_at(0), (0, 0));
        assert_eq!(l.line_at(2), (1, 1));
        assert_eq!(l.line_at(4), (2, 0));
        assert_eq!(l.line_at(6), (3, 1));
        assert_eq!(l.line_at(1000), (3, 1));
        assert_eq!(WrapLayout::from_counts([]).line_at(5), (0, 0));
        assert_eq!(WrapLayout::from_counts([]).total(), 0);
    }

    #[test]
    fn identity_layout_matches_counts_of_one() {
        let id = WrapLayout::identity(5);
        let ones = WrapLayout::from_counts([1; 5]);
        for sub in 0..8 {
            assert_eq!(id.line_at(sub), ones.line_at(sub));
        }
        for line in 0..=5 {
            assert_eq!(id.start(line), ones.start(line));
            assert_eq!(id.count(line), ones.count(line));
        }
    }

    fn row(left: Option<&str>, right: Option<&str>, tag: Tag) -> Row {
        let line = |t: &str| fm_engine::diff_cmds::Line {
            no: 1,
            text: t.to_string(),
            marks: Vec::new(),
        };
        Row {
            left: left.map(line),
            right: right.map(line),
            tag,
        }
    }

    #[test]
    fn split_rows_take_the_taller_side_and_unified_lines_their_own() {
        let rows = [
            row(Some("short"), Some("short"), Tag::Equal),
            row(Some(&"x".repeat(25)), Some("tiny"), Tag::Replace),
            row(None, Some(&"z".repeat(15)), Tag::Insert),
        ];
        let count = |t: &str| count_with(t, 10.0, unit);
        let split = build(&rows, false, count);
        assert_eq!(split.lines(), 3);
        assert_eq!((split.count(0), split.count(1), split.count(2)), (1, 3, 2));
        let unified = build(&rows, true, count);
        // Equal, then Replace as two lines (old, new), then Insert.
        assert_eq!(unified.lines(), 4);
        assert_eq!(
            (0..4).map(|i| unified.count(i)).collect::<Vec<_>>(),
            vec![1, 3, 1, 2]
        );
    }
}
