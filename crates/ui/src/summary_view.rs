//! The totals of a folder or a selection: size and counts, the largest subfolders, file
//! statistics and file types. Shown by the Storage page of Properties and by Content panes.
//!
//! Selecting a subfolder only shows what is known about it; the Files pane moves when "Show
//! in Files" is pressed.

use egui::{Align2, FontId, Id, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use fm_content::DirDoc;
use fm_engine::inspection::Summary;
use fm_vfs::VfsUri;

use crate::kit::Glyph;
use crate::listing::{format_mtime, human_size};
use crate::tab_strip::quiet_icon;
use crate::theme::{MIN_TARGET, Tokens};

/// Subfolders listed before "Show all".
const FIRST: usize = 12;
/// File types listed.
const TYPES_SHOWN: usize = 40;

/// What the user asked for.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Act {
    Recursive(bool),
    Refresh,
    Stop,
    /// Show this item in the Files pane.
    Show(VfsUri),
}

pub(crate) struct View<'a> {
    /// Keeps the sort order and the selected row apart from other views.
    pub id: Id,
    /// The totals so far, if any.
    pub summary: Option<&'a Summary>,
    pub recursive: bool,
    /// Counting has not finished.
    pub counting: bool,
    /// Counting waits for a file job on the same server.
    pub paused: bool,
    /// Why there are no totals.
    pub failed: Option<&'a str>,
    /// Several items are summed up, not the inside of one folder.
    pub several: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SortBy {
    Name,
    #[default]
    Size,
    Files,
}

#[derive(Clone, Debug, Default)]
struct State {
    by: SortBy,
    /// The other way round than the column's usual order (names A–Z, numbers largest first).
    reversed: bool,
    all: bool,
    selected: Option<String>,
}

fn font(tokens: &Tokens) -> FontId {
    FontId::proportional(tokens.font_size + 1.0)
}

/// `part` of `total` as a percentage; `None` when either is zero: that says nothing.
pub(crate) fn percent(part: u64, total: u64) -> Option<String> {
    if part == 0 || total == 0 {
        return None;
    }
    let exact = part as f64 * 100.0 / total as f64;
    Some(if exact < 1.0 {
        "<1%".into()
    } else if part < total && exact > 99.0 {
        ">99%".into()
    } else {
        format!("{exact:.0}%")
    })
}

/// `1 file`, `2,048 files`.
pub(crate) fn counted(n: u64, one: &str, many: &str) -> String {
    format!("{} {}", group_digits(n), if n == 1 { one } else { many })
}

/// `1234567` → `1,234,567`.
pub(crate) fn group_digits(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `87,432 files · 19,062 folders`, and other things only when there are any.
pub(crate) fn counts(files: u64, dirs: u64, other: u64) -> String {
    let mut out = format!(
        "{} · {}",
        counted(files, "file", "files"),
        counted(dirs, "folder", "folders")
    );
    if other > 0 {
        out.push_str(&format!(" · {} other", group_digits(other)));
    }
    out
}

pub(crate) fn show(ui: &mut Ui, tokens: &Tokens, view: &View<'_>) -> Option<Act> {
    let mut act = None;
    controls(ui, tokens, view, &mut act);
    ui.add_space(tokens.padding);
    if let Some(why) = view.failed {
        ui.add(
            egui::Label::new(
                RichText::new(format!("This could not be read: {why}")).color(tokens.error),
            )
            .wrap(),
        );
        let again = crate::kit::button(ui, Glyph::Refresh, "Try again", "Read it again");
        crate::find_bar::note_button(ui, &again);
        if again.clicked() {
            act = Some(Act::Refresh);
        }
        return act;
    }
    let Some(summary) = view.summary else {
        if view.counting {
            counting(ui, tokens, view.paused, "Counting…");
        } else {
            crate::dialog_style::hint(ui, tokens, "Nothing was counted.");
        }
        return act;
    };
    let doc = &*summary.doc;
    totals(ui, tokens, view, doc);
    ui.add_space(tokens.padding);
    subfolders(ui, tokens, view, summary, &mut act);
    ui.add_space(tokens.padding);
    section(ui, tokens, view.id.with("stats"), "File statistics", |ui| {
        statistics(ui, tokens, summary, &mut act);
    });
    section(ui, tokens, view.id.with("types"), "File types", |ui| {
        types(ui, tokens, view.id, doc);
    });
    act
}

/// Include subfolders at the left; Refresh, or Stop while counting, at the right. Without
/// room for both the button goes to a line of its own.
fn controls(ui: &mut Ui, tokens: &Tokens, view: &View<'_>, act: &mut Option<Act>) {
    let check = |ui: &mut Ui, act: &mut Option<Act>| {
        let mut on = view.recursive;
        let check = ui.checkbox(&mut on, "Include subfolders").on_hover_text(
            "Count everything inside subfolders too. The Files pane stays as it is.",
        );
        crate::find_bar::note_button(ui, &check);
        if check.changed() {
            *act = Some(Act::Recursive(on));
        }
    };
    let button = |ui: &mut Ui, act: &mut Option<Act>| {
        let (glyph, label, tip, wanted) = if view.counting {
            (
                Glyph::Cross,
                "Stop",
                "Stop counting and keep the totals so far",
                Act::Stop,
            )
        } else {
            (
                Glyph::Refresh,
                "Refresh",
                "Count again. Slow counts are kept and shown again until you refresh.",
                Act::Refresh,
            )
        };
        let button = crate::kit::button(ui, glyph, label, tip);
        crate::find_bar::note_button(ui, &button);
        if button.clicked() {
            *act = Some(wanted);
        }
    };
    if ui.available_width() >= tokens.font_size * 21.0 {
        ui.horizontal(|ui| {
            check(ui, act);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                button(ui, act);
            });
        });
    } else {
        check(ui, act);
        button(ui, act);
    }
}

/// Why a count on a server stands still.
pub(crate) const PAUSED: &str = "Paused while a job runs on this server";

fn counting(ui: &mut Ui, tokens: &Tokens, paused: bool, text: &str) {
    if paused {
        crate::dialog_style::hint(ui, tokens, PAUSED);
    } else {
        ui.horizontal(|ui| {
            ui.add(crate::spinner::Spinner::new());
            crate::dialog_style::hint(ui, tokens, text);
        });
    }
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(300));
}

/// The total, and in words how complete it is.
fn totals(ui: &mut Ui, tokens: &Tokens, view: &View<'_>, doc: &DirDoc) {
    ui.add(
        egui::Label::new(
            RichText::new(human_size(doc.bytes))
                .size(tokens.font_size * 1.9)
                .strong()
                .color(tokens.text),
        )
        .wrap(),
    )
    .on_hover_text(format!("{} bytes", group_digits(doc.bytes)));
    ui.label(
        RichText::new(counts(doc.files as u64, doc.dirs as u64, doc.other as u64))
            .color(tokens.text),
    );
    if view.counting {
        counting(ui, tokens, view.paused, "Still counting; totals so far");
    }
    status(ui, tokens, doc);
}

fn status(ui: &mut Ui, tokens: &Tokens, doc: &DirDoc) {
    let warn = |ui: &mut Ui, text: String| {
        ui.add(egui::Label::new(RichText::new(text).color(tokens.warning)).wrap());
    };
    if doc.stopped {
        warn(
            ui,
            "Stopped: these are the totals so far. Refresh counts everything.".into(),
        );
    }
    if doc.unreadable > 0 {
        warn(
            ui,
            format!(
                "{} could not be read and is not in the totals. Refresh tries again.",
                counted(doc.unreadable as u64, "folder", "folders")
            ),
        );
    }
    if doc.truncated {
        warn(
            ui,
            if doc.recursive {
                "There is too much to count: the totals only cover what was counted before \
                 the limit."
            } else {
                "Only the first entries were counted."
            }
            .into(),
        );
    }
    if doc.outdated {
        warn(
            ui,
            "Changed since it was counted. Refresh counts again.".into(),
        );
    }
    if doc.hidden > 0 {
        crate::dialog_style::hint(
            ui,
            tokens,
            format!("{} hidden", group_digits(doc.hidden as u64)),
        );
    }
    if doc.other_filesystems > 0 {
        crate::dialog_style::hint(
            ui,
            tokens,
            format!(
                "{} on other drives not counted",
                counted(doc.other_filesystems as u64, "folder", "folders")
            ),
        );
    }
    if let Some(at) = doc.scanned_at {
        crate::dialog_style::hint(ui, tokens, format!("Counted at {}", format_mtime(at)));
    }
}

/// The names of `doc`'s subfolders in the chosen order.
fn ordered<'a>(doc: &'a DirDoc, state: &State) -> Vec<(&'a str, usize, u64)> {
    let mut rows: Vec<(&str, usize, u64)> = doc
        .subdirs
        .iter()
        .map(|(name, (files, bytes))| (name.as_str(), *files, *bytes))
        .collect();
    // The map is in name order, which the stable sort keeps for equal numbers.
    match state.by {
        SortBy::Name => {}
        SortBy::Size => rows.sort_by_key(|(_, _, bytes)| std::cmp::Reverse(*bytes)),
        SortBy::Files => rows.sort_by_key(|(_, files, _)| std::cmp::Reverse(*files)),
    }
    if state.reversed {
        rows.reverse();
    }
    rows
}

fn subfolders(
    ui: &mut Ui,
    tokens: &Tokens,
    view: &View<'_>,
    summary: &Summary,
    act: &mut Option<Act>,
) {
    let doc = &*summary.doc;
    let title = if view.several {
        "Selected folders"
    } else {
        "Subfolders"
    };
    if doc.subdirs.is_empty() {
        crate::dialog_style::section_heading(ui, tokens, title);
        let text = if doc.dirs == 0 {
            "No subfolders"
        } else if view.recursive {
            "Not counted yet"
        } else {
            "Include subfolders to see how big each one is."
        };
        crate::dialog_style::hint(ui, tokens, text);
        return;
    }
    let key = view.id.with("rows");
    let mut state: State = ui.data(|d| d.get_temp(key)).unwrap_or_default();
    let number = |text: &str| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), font(tokens), tokens.text)
            .size()
            .x
    };
    let gap = tokens.padding * 2.0;
    let files_w = number("1,000,000").max(number("Files") + tokens.font_size * 1.4) + gap;
    let size_w = number("1000.0 MiB").max(number("Size") + tokens.font_size * 1.4) + gap;
    header(ui, tokens, key, title, &mut state, size_w, files_w);
    let rows = ordered(doc, &state);
    let shown = if state.all { rows.len() } else { FIRST };
    for &(name, files, bytes) in rows.iter().take(shown) {
        let selected = state.selected.as_deref() == Some(name);
        let uri = summary.locate(name);
        // Drives in This PC read `C:`, not `C:/`.
        let drive = uri.as_ref().is_some_and(VfsUri::is_drive_root);
        let label = if drive {
            name.to_string()
        } else {
            format!("{name}/")
        };
        let row = Row {
            label: &label,
            files,
            bytes,
            total: doc.bytes,
            selected,
        };
        if row.show(ui, tokens, size_w, files_w).clicked() {
            state.selected = (!selected).then(|| name.to_string());
        }
        if selected && let Some(uri) = uri {
            ui.horizontal_wrapped(|ui| {
                ui.add_space(gap);
                if quiet_icon(ui, tokens, Glyph::Target, &format!("Show {name} in Files")).clicked()
                {
                    *act = Some(Act::Show(uri.clone()));
                }
                let average = bytes.checked_div(files as u64).map_or_else(
                    || "No files".to_string(),
                    |average| format!("Average file {}", human_size(average)),
                );
                crate::dialog_style::hint(ui, tokens, average);
            });
        }
    }
    if rows.len() > FIRST {
        let label = if state.all {
            format!("Show the first {FIRST}")
        } else {
            format!("Show all {}", group_digits(rows.len() as u64))
        };
        let more = ui.button(label);
        crate::find_bar::note_button(ui, &more);
        if more.clicked() {
            state.all = !state.all;
        }
    }
    if rows.len() >= fm_content::SUBDIRS_MAX {
        crate::dialog_style::hint(
            ui,
            tokens,
            "There are more subfolders than can be listed; the totals count them all.",
        );
    }
    ui.data_mut(|d| d.insert_temp(key, state));
}

/// The clickable column titles.
fn header(
    ui: &mut Ui,
    tokens: &Tokens,
    key: Id,
    title: &str,
    state: &mut State,
    size_w: f32,
    files_w: f32,
) {
    let height = MIN_TARGET.max(tokens.font_size + 8.0);
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let files = rect.with_min_x((rect.right() - files_w).max(rect.left()));
    let size = rect
        .with_max_x(files.left())
        .with_min_x((files.left() - size_w).max(rect.left()));
    let name = rect.with_max_x(size.left());
    for (by, text, area) in [
        (SortBy::Name, title, name),
        (SortBy::Size, "Size", size),
        (SortBy::Files, "Files", files),
    ] {
        let on = state.by == by;
        let response = ui.interact(area, key.with(("sort", text)), Sense::click());
        crate::find_bar::note_button(ui, &response);
        let down = (by != SortBy::Name) != state.reversed;
        let color = if on || response.hovered() {
            tokens.text
        } else {
            tokens.text_muted
        };
        let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
        // The arrow stands on the inner side, so the titles stay above their numbers.
        let half = tokens.font_size * 0.3;
        let (anchor, at) = if by == SortBy::Name {
            (Align2::LEFT_CENTER, area.left_center())
        } else {
            (Align2::RIGHT_CENTER, area.right_center())
        };
        let words = painter.text(at, anchor, text, font(tokens), color);
        if on {
            let x = if by == SortBy::Name {
                words.right() + half * 2.5
            } else {
                words.left() - half * 2.5
            };
            let dir = if down {
                fm_layout::SortDir::Desc
            } else {
                fm_layout::SortDir::Asc
            };
            crate::listing::paint_sort_arrow(
                &painter,
                egui::pos2(x, area.center().y),
                half,
                dir,
                tokens,
            );
        }
        focus_ring(ui, tokens, &response);
        let order = match (on, down) {
            (true, true) => "sorted, descending",
            (true, false) => "sorted, ascending",
            _ => "not sorted by this",
        };
        let what = text.to_lowercase();
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Button, true, format!("Sort by {what}, {order}"))
        });
        if response.clicked() {
            state.reversed = on && !state.reversed;
            state.by = by;
        }
    }
    ui.painter().hline(
        rect.x_range(),
        rect.bottom(),
        Stroke::new(tokens.border_width, tokens.border),
    );
}

fn focus_ring(ui: &Ui, tokens: &Tokens, response: &egui::Response) {
    if response.has_focus() {
        ui.painter().rect_stroke(
            response.rect,
            tokens.corner_radius,
            Stroke::new(2.0, tokens.accent_text),
            StrokeKind::Inside,
        );
    }
}

struct Row<'a> {
    label: &'a str,
    files: usize,
    bytes: u64,
    total: u64,
    selected: bool,
}

impl Row<'_> {
    /// Name, size and files on one line, the bar and its percentage under it.
    fn show(&self, ui: &mut Ui, tokens: &Tokens, size_w: f32, files_w: f32) -> egui::Response {
        let line = tokens.font_size * 1.35;
        let bar_h = (tokens.font_size * 0.4).max(4.0);
        let pad = tokens.padding * 0.75;
        let share = percent(self.bytes, self.total);
        let height = (line + bar_h * 2.0 + pad * 2.0).max(MIN_TARGET);
        let (rect, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
        crate::find_bar::note_button(ui, &response);
        let size = human_size(self.bytes);
        let files = group_digits(self.files as u64);
        if ui.is_rect_visible(rect) {
            let painter = ui.painter();
            let (text, muted) = if self.selected {
                painter.rect_filled(rect, tokens.corner_radius, tokens.selection_bg);
                (tokens.selection_text, tokens.selection_text)
            } else {
                if response.hovered() {
                    painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
                }
                (tokens.text, tokens.text_muted)
            };
            let inner = rect.shrink2(vec2(pad.min(4.0), pad));
            let y = inner.top() + line / 2.0;
            let files_left = rect.right() - files_w;
            let font = font(tokens);
            let name = egui::Rect::from_min_max(
                inner.left_top(),
                egui::pos2((files_left - size_w).max(inner.left()), inner.top() + line),
            );
            crate::listing::paint_cell(painter, name, self.label, font.clone(), text, false);
            painter.text(
                egui::pos2(files_left, y),
                Align2::RIGHT_CENTER,
                &size,
                font.clone(),
                text,
            );
            painter.text(
                egui::pos2(rect.right() - pad.min(4.0), y),
                Align2::RIGHT_CENTER,
                &files,
                font,
                muted,
            );
            if let Some(share) = &share {
                let middle = inner.bottom() - bar_h;
                painter.text(
                    egui::pos2(rect.right() - pad.min(4.0), middle),
                    Align2::RIGHT_CENTER,
                    share,
                    FontId::proportional(tokens.font_size - 1.0),
                    muted,
                );
                let track = egui::Rect::from_min_max(
                    egui::pos2(inner.left(), middle - bar_h / 2.0),
                    egui::pos2(files_left.max(inner.left()), middle + bar_h / 2.0),
                );
                painter.rect_filled(track, bar_h / 2.0, tokens.border);
                let fraction = (self.bytes as f64 / self.total.max(1) as f64).clamp(0.0, 1.0);
                let filled = track.with_max_x(track.left() + track.width() * fraction as f32);
                painter.rect_filled(filled, bar_h / 2.0, tokens.accent);
            }
        }
        focus_ring(ui, tokens, &response);
        let mut name = format!(
            "{}, {size}, {}",
            self.label,
            counted(self.files as u64, "file", "files")
        );
        if let Some(share) = share {
            name.push_str(&format!(", {share}"));
        }
        response.widget_info(|| {
            egui::WidgetInfo::selected(egui::Role::Button, true, self.selected, &name)
        });
        response.on_hover_text(self.label)
    }
}

/// A section that starts collapsed.
fn section(ui: &mut Ui, tokens: &Tokens, id: Id, title: &str, body: impl FnOnce(&mut Ui)) {
    let out = egui::CollapsingHeader::new(RichText::new(title).strong().color(tokens.text))
        .id_salt(id)
        .default_open(false)
        .show(ui, body);
    crate::find_bar::note_button(ui, &out.header_response);
    let open = out.openness > 0.5;
    ui.ctx()
        .accesskit_node_builder(out.header_response.id, |node| node.set_expanded(open));
}

fn statistics(ui: &mut Ui, tokens: &Tokens, summary: &Summary, act: &mut Option<Act>) {
    let doc = &*summary.doc;
    let Some(average) = doc.bytes.checked_div(doc.files as u64) else {
        crate::dialog_style::hint(ui, tokens, "No files");
        return;
    };
    ui.label(RichText::new(format!("Average file: {}", human_size(average))).color(tokens.text));
    let time = |t: &(String, std::time::SystemTime)| (t.0.clone(), format_mtime(t.1));
    let rows = [
        (
            "Largest",
            doc.largest
                .as_ref()
                .map(|(n, b)| (n.clone(), human_size(*b))),
        ),
        ("Newest", doc.newest.as_ref().map(time)),
        ("Oldest", doc.oldest.as_ref().map(time)),
    ];
    for (what, found) in rows {
        let Some((name, value)) = found else {
            continue;
        };
        ui.horizontal(|ui| {
            if let Some(uri) = summary.locate(&name)
                && quiet_icon(
                    ui,
                    tokens,
                    Glyph::Target,
                    &format!("Show the {} file in Files", what.to_lowercase()),
                )
                .clicked()
            {
                *act = Some(Act::Show(uri));
            }
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.spacing_mut().interact_size.y = 0.0;
                crate::dialog_style::hint(ui, tokens, format!("{what}: {value}"));
                ui.add(egui::Label::new(RichText::new(name).color(tokens.text)).wrap());
            });
        });
    }
}

/// A file type in words: `.txt`, or what the special keys stand for.
fn type_words(kind: &str) -> String {
    match kind {
        "" => "No extension".into(),
        fm_content::OTHER_TYPES => "Other types".into(),
        ext => format!(".{ext}"),
    }
}

fn types(ui: &mut Ui, tokens: &Tokens, id: Id, doc: &DirDoc) {
    if doc.types.is_empty() {
        crate::dialog_style::hint(ui, tokens, "No files");
        return;
    }
    let mut rows: Vec<(&String, &(usize, u64))> = doc.types.iter().collect();
    rows.sort_by_key(|(_, (_, bytes))| std::cmp::Reverse(*bytes));
    egui::Grid::new(id.with("types-grid"))
        .num_columns(3)
        .min_row_height(tokens.font_size + 4.0)
        .spacing([tokens.padding * 3.0, tokens.padding * 0.75])
        .show(ui, |ui| {
            for title in ["Type", "Size", "Files"] {
                crate::dialog_style::hint(ui, tokens, title);
            }
            ui.end_row();
            for (kind, (files, bytes)) in rows.iter().take(TYPES_SHOWN) {
                ui.label(type_words(kind));
                ui.label(human_size(*bytes));
                ui.label(group_digits(*files as u64));
                ui.end_row();
            }
        });
    if rows.len() > TYPES_SHOWN {
        crate::dialog_style::hint(
            ui,
            tokens,
            format!("and {} more types", rows.len() - TYPES_SHOWN),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};
    use std::sync::Arc;

    const GIB: u64 = 1 << 30;

    fn summary(recursive: bool) -> Summary {
        let mut doc = DirDoc::empty(recursive);
        doc.files = 87_432;
        doc.dirs = 19_062;
        doc.bytes = 46 * GIB;
        if recursive {
            for (name, files, bytes) in [
                ("Archive", 5, 40 * GIB),
                ("many", 80_000, 5 * GIB),
                ("tiny", 1, 10),
                ("empty", 0, 0),
            ] {
                doc.subdirs.insert(name.into(), (files, bytes));
            }
        }
        doc.largest = Some(("Archive/disk.img".into(), 30 * GIB));
        doc.types.insert("img".into(), (1, 30 * GIB));
        doc.types.insert(String::new(), (3, 5));
        Summary::of_folder(VfsUri::parse("/home/me").expect("uri"), Arc::new(doc))
    }

    struct Ctx {
        summary: Option<Summary>,
        recursive: bool,
        counting: bool,
        paused: bool,
        failed: Option<String>,
        act: Option<Act>,
    }

    fn harness(state: Ctx) -> Harness<'static, Ctx> {
        let tokens = Tokens::dark();
        let mut h = Harness::builder()
            .with_size(vec2(460.0, 900.0))
            .build_ui_state(
                move |ui, c: &mut Ctx| {
                    let view = View {
                        id: Id::NULL.with("test-summary"),
                        summary: c.summary.as_ref(),
                        recursive: c.recursive,
                        counting: c.counting,
                        paused: c.paused,
                        failed: c.failed.as_deref(),
                        several: false,
                    };
                    if let Some(act) = show(ui, &tokens, &view) {
                        c.act = Some(act);
                    }
                },
                state,
            );
        h.run();
        h
    }

    fn ready() -> Ctx {
        Ctx {
            summary: Some(summary(true)),
            recursive: true,
            counting: false,
            paused: false,
            failed: None,
            act: None,
        }
    }

    #[test]
    fn percentages_only_where_they_mean_something() {
        assert_eq!(percent(0, 0), None);
        assert_eq!(percent(5, 0), None);
        assert_eq!(percent(0, 10), None);
        assert_eq!(percent(1, 1000).as_deref(), Some("<1%"));
        assert_eq!(percent(401, 464).as_deref(), Some("86%"));
        assert_eq!(percent(999, 1000).as_deref(), Some(">99%"));
        assert_eq!(percent(10, 10).as_deref(), Some("100%"));
        assert_eq!(percent(u64::MAX, u64::MAX).as_deref(), Some("100%"));
    }

    #[test]
    fn counts_use_the_singular_for_one_and_group_digits() {
        assert_eq!(counted(1, "folder", "folders"), "1 folder");
        assert_eq!(counted(0, "file", "files"), "0 files");
        assert_eq!(counts(2048, 1, 0), "2,048 files · 1 folder");
        assert_eq!(counts(1, 0, 2), "1 file · 0 folders · 2 other");
        assert_eq!(group_digits(999), "999");
        assert_eq!(group_digits(1_234_567), "1,234,567");
    }

    #[test]
    fn the_table_sorts_by_each_column_and_back() {
        let doc = summary(true).doc;
        let names = |by, reversed| -> Vec<String> {
            ordered(
                &doc,
                &State {
                    by,
                    reversed,
                    ..State::default()
                },
            )
            .iter()
            .map(|(n, _, _)| n.to_string())
            .collect()
        };
        assert_eq!(
            names(SortBy::Size, false),
            ["Archive", "many", "tiny", "empty"]
        );
        assert_eq!(
            names(SortBy::Files, false),
            ["many", "Archive", "tiny", "empty"]
        );
        assert_eq!(
            names(SortBy::Name, false),
            ["Archive", "empty", "many", "tiny"]
        );
        assert_eq!(
            names(SortBy::Name, true),
            ["tiny", "many", "empty", "Archive"]
        );
        let mut h = harness(ready());
        h.get_by_label_contains("Sort by files").click();
        h.run();
        h.get_by_label("Sort by files, sorted, descending");
        let first = h.get_by_label_contains("many/, ").rect().top();
        assert!(first < h.get_by_label_contains("Archive/, ").rect().top());
    }

    #[test]
    fn selecting_a_subfolder_shows_it_and_only_the_button_leaves() {
        let mut h = harness(ready());
        h.get_by_label("Archive/, 40.0 GiB, 5 files, 87%").click();
        h.run();
        assert_eq!(h.state().act, None, "nothing moves yet");
        let row = h.get_by_label("Archive/, 40.0 GiB, 5 files, 87%");
        assert!(
            row.accesskit_node().is_selected() == Some(true)
                || row.accesskit_node().toggled().is_some()
        );
        h.get_by_label("Average file 8.0 GiB");
        h.get_by_label("Show Archive in Files").click();
        h.run();
        assert_eq!(
            h.state().act,
            Some(Act::Show(VfsUri::parse("/home/me/Archive").expect("uri")))
        );
    }

    #[test]
    fn statistics_and_types_start_collapsed() {
        let mut h = harness(ready());
        assert!(h.query_by_label(".img").is_none());
        assert!(h.query_by_label("Archive/disk.img").is_none());
        h.get_by_label("File types").click();
        h.run();
        h.get_by_label(".img");
        h.get_by_label("No extension");
        h.get_by_label("File statistics").click();
        h.run();
        h.get_by_label("Archive/disk.img");
        h.get_by_label("Show the largest file in Files").click();
        h.run();
        assert_eq!(
            h.state().act,
            Some(Act::Show(
                VfsUri::parse("/home/me/Archive/disk.img").expect("uri")
            ))
        );
    }

    #[test]
    fn a_folder_that_cannot_be_read_offers_to_try_again_instead_of_zero() {
        let mut h = harness(Ctx {
            summary: None,
            failed: Some("permission denied".into()),
            ..ready()
        });
        h.get_by_label_contains("permission denied");
        assert!(h.query_by_label("0 B").is_none());
        h.get_by_label("Try again").click();
        h.run();
        assert_eq!(h.state().act, Some(Act::Refresh));
    }

    #[test]
    fn counting_can_be_stopped_and_the_scope_changed() {
        let mut h = harness(Ctx {
            summary: Some(summary(false)),
            recursive: false,
            ..ready()
        });
        h.get_by_label("Include subfolders to see how big each one is.");
        h.get_by_label("Include subfolders").click();
        h.run();
        assert_eq!(h.state().act, Some(Act::Recursive(true)));
        h.state_mut().counting = true;
        // The spinner keeps moving.
        h.run_steps(3);
        h.get_by_label("Still counting; totals so far");
        h.get_by_label("Stop").click();
        h.run_steps(3);
        assert_eq!(h.state().act, Some(Act::Stop));
    }

    /// Capability `remote-connections`: a paused count says why, keeps its totals and can
    /// still be stopped.
    #[test]
    fn a_paused_count_says_so_with_and_without_totals() {
        for summary in [Some(summary(true)), None] {
            let totals = summary.is_some();
            let mut h = harness(Ctx {
                summary,
                counting: true,
                paused: true,
                ..ready()
            });
            h.run_steps(3);
            h.get_by_label(PAUSED);
            assert!(h.query_by_label("Still counting; totals so far").is_none());
            assert!(h.query_by_label("Counting…").is_none());
            assert_eq!(h.query_by_label("File statistics").is_some(), totals);
            h.get_by_label("Stop").click();
            h.run_steps(3);
            assert_eq!(h.state().act, Some(Act::Stop));
        }
    }

    /// Capability `content-pane`: a kept folder scan says when it was made, that it changed
    /// since and what it left out, and Refresh works with mouse and keyboard.
    #[test]
    fn a_kept_scan_says_its_age_and_what_is_missing() {
        let with = |change: &dyn Fn(&mut DirDoc)| {
            let mut doc = summary(true).doc.without_items();
            change(&mut doc);
            Some(Summary::of_folder(
                VfsUri::parse("/home/me").expect("uri"),
                Arc::new(doc),
            ))
        };
        let mut h = harness(Ctx {
            summary: with(&|doc| {
                doc.scanned_at = Some(std::time::SystemTime::now());
                doc.other_filesystems = 2;
            }),
            ..ready()
        });
        h.get_by_label_contains("Counted at ");
        h.get_by_label("2 folders on other drives not counted");
        assert!(h.query_by_label_contains("Changed since").is_none());
        h.get_by_label("Refresh").focus();
        h.run();
        h.key_press(egui::Key::Enter);
        h.run();
        assert_eq!(h.state_mut().act.take(), Some(Act::Refresh));
        h.state_mut().summary = with(&|doc| {
            doc.outdated = true;
            doc.stopped = true;
            doc.unreadable = 1;
            doc.truncated = true;
        });
        h.run();
        for part in [
            "Changed since",
            "Stopped:",
            "1 folder could not be read",
            "too much",
        ] {
            h.get_by_label_contains(part);
        }
    }
}
