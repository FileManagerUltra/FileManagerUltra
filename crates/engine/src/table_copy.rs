//! Copying a table selection as TSV, CSV, a Markdown table or an HTML table (change
//! `add-table-preview`). Rows are gathered in chunks across frames, so a selection over a
//! big file never blocks the UI thread; the text is built once everything has arrived.

use std::sync::Arc;
use std::time::{Duration, Instant};

use fm_content::table::Row;

use crate::Session;
use crate::content_table::TableView;

/// Most rows one copy takes.
pub const MAX_COPY_ROWS: u64 = 100_000;
/// Most cells one copy takes.
pub const MAX_COPY_CELLS: u64 = 2_000_000;
/// Most cell bytes one copy takes.
pub const MAX_COPY_BYTES: usize = 32 << 20;
/// Gives up when the rows do not arrive (a dead share, a failed read).
const PATIENCE: Duration = Duration::from_secs(30);
const CHUNK: u64 = 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    Tsv,
    Csv,
    Markdown,
    Html,
    /// Jira and Confluence wiki markup.
    Jira,
}

impl Format {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "tsv" => Self::Tsv,
            "csv" => Self::Csv,
            "markdown" => Self::Markdown,
            "html" => Self::Html,
            "jira" => Self::Jira,
            _ => return None,
        })
    }

    fn label(self) -> &'static str {
        match self {
            Self::Tsv => "TSV",
            Self::Csv => "CSV",
            Self::Markdown => "Markdown",
            Self::Html => "HTML",
            Self::Jira => "Jira table",
        }
    }
}

/// A copy waiting for its rows.
pub(crate) struct PendingCopy {
    format: Format,
    headers: bool,
    /// One cell, copied as it is.
    single: bool,
    cols: Vec<usize>,
    last: u64,
    next: u64,
    got: Vec<Arc<Row>>,
    bytes: usize,
    started: Instant,
}

impl PendingCopy {
    pub(crate) fn new(
        format: Format,
        headers: bool,
        single: bool,
        cols: Vec<usize>,
        first: u64,
        last: u64,
    ) -> Self {
        Self {
            format,
            headers,
            single,
            cols,
            last,
            next: first,
            got: Vec::new(),
            bytes: 0,
            started: Instant::now(),
        }
    }
}

/// How a copy ended up.
pub(crate) enum Step {
    Waiting,
    Done(String, String),
    Failed(String),
}

impl TableView {
    /// Fetch what is available of the pending copy; build the text when it is complete.
    pub(crate) fn advance_copy(&mut self) -> Step {
        let Some(mut p) = self.pending_copy.take() else {
            return Step::Waiting;
        };
        loop {
            if p.next > p.last {
                break;
            }
            let want = (p.last - p.next + 1).min(CHUNK) as usize;
            let rows = self.rows(p.next, want);
            let total = rows.len();
            let ready = rows.iter().take_while(|r| r.is_some()).count();
            for (_, row) in rows.into_iter().take(ready).flatten() {
                p.bytes += p.cols.iter().map(|c| row.cell(*c).len()).sum::<usize>();
                p.got.push(row);
            }
            p.next += ready as u64;
            if p.bytes > MAX_COPY_BYTES {
                return Step::Failed("the selection is too large to copy".into());
            }
            if ready < total {
                if p.started.elapsed() > PATIENCE {
                    return Step::Failed("the rows could not be read in time".into());
                }
                self.pending_copy = Some(p);
                return Step::Waiting;
            }
            if total < want {
                // The view ended before the selection did.
                break;
            }
        }
        let head = p.headers.then(|| {
            p.cols
                .iter()
                .map(|c| self.doc.column_name(*c))
                .collect::<Vec<_>>()
        });
        let numeric = p
            .cols
            .iter()
            .map(|c| self.doc.column_kind(*c).numeric())
            .collect::<Vec<_>>();
        let text = if p.single {
            match (p.got.first(), p.cols.first()) {
                (Some(row), Some(c)) => row.cell(*c).to_string(),
                _ => String::new(),
            }
        } else {
            render(p.format, head.as_deref(), &numeric, &p.cols, &p.got)
        };
        let what = format!(
            "{} row{} × {} column{}",
            p.got.len(),
            if p.got.len() == 1 { "" } else { "s" },
            p.cols.len(),
            if p.cols.len() == 1 { "" } else { "s" },
        );
        let message = if p.single {
            "Copied the cell".to_string()
        } else {
            format!("Copied {what} as {}", p.format.label())
        };
        Step::Done(text, message)
    }
}

impl Session {
    /// Advance the copies waiting for rows; the finished text goes to the clipboard.
    pub(crate) fn pump_table_copies(&mut self) -> bool {
        let mut done = Vec::new();
        for slot in self.contents.slots.values_mut() {
            let Some(view) = slot.table_mut() else {
                continue;
            };
            if view.pending_copy.is_none() {
                continue;
            }
            match view.advance_copy() {
                Step::Waiting => {}
                other => done.push(other),
            }
        }
        let changed = !done.is_empty();
        for step in done {
            match step {
                Step::Done(text, message) => {
                    self.clipboard_out = Some(text);
                    self.info = Some((message, Instant::now()));
                }
                Step::Failed(e) => self.notice = Some(e),
                Step::Waiting => {}
            }
        }
        changed
    }
}

/// Build the text for `rows` and the columns `cols`. `head` holds the column names when
/// they go along (a Markdown table always has them).
pub fn render(
    format: Format,
    head: Option<&[String]>,
    numeric: &[bool],
    cols: &[usize],
    rows: &[Arc<Row>],
) -> String {
    let mut out = String::new();
    match format {
        Format::Tsv => {
            if let Some(h) = head {
                out.push_str(&h.iter().map(|v| tsv(v)).collect::<Vec<_>>().join("\t"));
                out.push('\n');
            }
            for row in rows {
                let line = cols.iter().map(|c| tsv(row.cell(*c))).collect::<Vec<_>>();
                out.push_str(&line.join("\t"));
                out.push('\n');
            }
            out.pop();
        }
        Format::Csv => {
            if let Some(h) = head {
                out.push_str(&h.iter().map(|v| csv(v)).collect::<Vec<_>>().join(","));
                out.push('\n');
            }
            for row in rows {
                let line = cols.iter().map(|c| csv(row.cell(*c))).collect::<Vec<_>>();
                out.push_str(&line.join(","));
                out.push('\n');
            }
            out.pop();
        }
        Format::Markdown => {
            let names: Vec<String> = match head {
                Some(h) => h.to_vec(),
                None => cols.iter().map(|_| String::new()).collect(),
            };
            out.push_str(&md_line(names.iter().map(|v| md(v))));
            out.push('\n');
            out.push_str(&md_line(numeric.iter().map(|n| {
                if *n {
                    "---:".to_string()
                } else {
                    "---".to_string()
                }
            })));
            for row in rows {
                out.push('\n');
                out.push_str(&md_line(cols.iter().map(|c| md(row.cell(*c)))));
            }
        }
        Format::Jira => {
            if let Some(h) = head {
                out.push_str("||");
                out.push_str(&h.iter().map(|v| jira(v)).collect::<Vec<_>>().join("||"));
                out.push_str("||\n");
            }
            for row in rows {
                out.push('|');
                out.push_str(
                    &cols
                        .iter()
                        .map(|c| jira(row.cell(*c)))
                        .collect::<Vec<_>>()
                        .join("|"),
                );
                out.push_str("|\n");
            }
            out.pop();
        }
        Format::Html => {
            out.push_str("<table>\n");
            if let Some(h) = head {
                out.push_str("  <thead>\n    <tr>");
                for v in h {
                    out.push_str(&format!("<th>{}</th>", html(v)));
                }
                out.push_str("</tr>\n  </thead>\n");
            }
            out.push_str("  <tbody>\n");
            for row in rows {
                out.push_str("    <tr>");
                for c in cols {
                    out.push_str(&format!("<td>{}</td>", html(row.cell(*c))));
                }
                out.push_str("</tr>\n");
            }
            out.push_str("  </tbody>\n</table>");
        }
    }
    out
}

/// A tab or line break inside a value would break the row, so it becomes a space.
fn tsv(v: &str) -> String {
    v.replace(['\t', '\n', '\r'], " ")
}

/// RFC 4180: quote a value holding a comma, a quote or a line break; double its quotes.
fn csv(v: &str) -> String {
    if v.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", v.replace('"', "\"\""))
    } else {
        v.to_string()
    }
}

fn md(v: &str) -> String {
    v.replace('\\', "\\\\")
        .replace('|', "\\|")
        .replace("\r\n", "<br>")
        .replace(['\n', '\r'], "<br>")
}

/// Wiki markup: pipes and braces/brackets are escaped, line breaks become `\\`, and an
/// empty cell needs a space to stay a cell.
fn jira(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for ch in v.chars() {
        match ch {
            '|' | '{' | '}' | '[' | ']' => {
                out.push('\\');
                out.push(ch);
            }
            '\r' => {}
            '\n' => out.push_str("\\\\ "),
            c => out.push(c),
        }
    }
    if out.trim().is_empty() {
        " ".into()
    } else {
        out
    }
}

fn md_line(cells: impl Iterator<Item = String>) -> String {
    let cells: Vec<String> = cells.collect();
    format!("| {} |", cells.join(" | "))
}

fn html(v: &str) -> String {
    let mut out = String::with_capacity(v.len());
    for ch in v.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            '\r' => {}
            '\n' => out.push_str("<br>"),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(cells: &[&str]) -> Arc<Row> {
        Arc::new(Row {
            cells: cells.iter().map(|c| (*c).into()).collect(),
            cut: Vec::new(),
        })
    }

    fn sample() -> Vec<Arc<Row>> {
        vec![
            row(&["a,b", "say \"hi\"", "1"]),
            row(&["x|y", "two\nlines", "<b>&</b>"]),
        ]
    }

    fn head() -> Vec<String> {
        vec!["Name".into(), "Note".into(), "N".into()]
    }

    #[test]
    fn csv_quotes_commas_quotes_and_line_breaks() {
        let t = render(
            Format::Csv,
            Some(&head()),
            &[false; 3],
            &[0, 1, 2],
            &sample(),
        );
        assert_eq!(
            t,
            "Name,Note,N\n\"a,b\",\"say \"\"hi\"\"\",1\nx|y,\"two\nlines\",<b>&</b>"
        );
    }

    #[test]
    fn tsv_flattens_tabs_and_line_breaks() {
        let t = render(Format::Tsv, None, &[false; 3], &[1, 2], &sample());
        assert_eq!(t, "say \"hi\"\t1\ntwo lines\t<b>&</b>");
    }

    #[test]
    fn markdown_escapes_pipes_and_aligns_numbers() {
        let t = render(
            Format::Markdown,
            Some(&head()),
            &[false, false, true],
            &[0, 1, 2],
            &sample(),
        );
        assert_eq!(
            t,
            "| Name | Note | N |\n| --- | --- | ---: |\n| a,b | say \"hi\" | 1 |\n| x\\|y | two<br>lines | <b>&</b> |"
        );
    }

    #[test]
    fn jira_uses_header_bars_and_escapes() {
        let t = render(
            Format::Jira,
            Some(&head()),
            &[false; 3],
            &[0, 1, 2],
            &sample(),
        );
        assert_eq!(
            t,
            "||Name||Note||N||\n|a,b|say \"hi\"|1|\n|x\\|y|two\\\\ lines|<b>&</b>|"
        );
        let blank = vec![row(&["", "{x}"])];
        assert_eq!(
            render(Format::Jira, None, &[false; 2], &[0, 1], &blank),
            "| |\\{x\\}|"
        );
    }

    #[test]
    fn html_escapes_markup() {
        let t = render(Format::Html, Some(&head()), &[false; 3], &[0, 2], &sample());
        assert!(t.starts_with("<table>\n  <thead>\n    <tr><th>Name</th><th>Note</th>"));
        assert!(t.contains("<td>&lt;b&gt;&amp;&lt;/b&gt;</td>"));
        assert!(!t.contains("<td><b>"));
        assert!(t.ends_with("</table>"));
    }

    #[test]
    fn html_neutralises_script_and_attribute_breakouts() {
        let rows = vec![row(&["<script>alert(1)</script>", "\" onload=\"x"])];
        let t = render(Format::Html, None, &[false; 2], &[0, 1], &rows);
        assert!(!t.contains("<script>"));
        assert!(!t.contains("\" onload"));
    }

    #[test]
    fn empty_selection_renders_without_panicking() {
        for f in [
            Format::Tsv,
            Format::Csv,
            Format::Markdown,
            Format::Html,
            Format::Jira,
        ] {
            let _ = render(f, None, &[], &[], &[]);
        }
    }
}
