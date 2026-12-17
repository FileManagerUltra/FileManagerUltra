//! Find controls and render-time highlighting over engine-produced match locations.

use std::{ops::Range, sync::Arc};

use egui::{Id, Ui, text::LayoutJob};
use fm_engine::{
    Session,
    content_find_cmds::{MAX_QUERY, Matches, searchable},
};
use fm_layout::PaneId;
use serde_json::json;

use super::{Action, Body};
use crate::kit::{self, Glyph};
use crate::theme::Tokens;

#[derive(Clone)]
struct Frame {
    matches: Arc<Matches>,
    current: usize,
    segment: usize,
    reveal: bool,
    revealed: bool,
    /// Where drawn matches sit on screen this frame: `(match index, y)`.
    seen: Vec<(usize, f32)>,
    /// Views that draw only the rows in sight give their fixed row pitch, so matches out of
    /// sight still have a place (row `n` starts at `n × pitch` in the content).
    rows: Option<f32>,
    /// Wrapped views give where each row starts, in visual lines (`starts[i]` lines above row
    /// `i`, one more entry than rows), and the line height.
    wrapped: Option<(Arc<[u32]>, f32)>,
}

/// One segment's matches as formatted, handed from [`format`] to [`reveal`] with its galley:
/// the current match's bytes when it must be scrolled to, and every match's index and start.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Found {
    active: Option<Range<usize>>,
    hits: Vec<(usize, usize)>,
}

fn frame_id() -> Id {
    Id::NULL.with("pv-find-frame")
}

pub(super) fn begin(ui: &Ui, s: &Session, pane: PaneId) {
    let find = s.content_slot(pane).map(|slot| &slot.find);
    ui.data_mut(|d| {
        d.remove::<Frame>(frame_id());
        if let Some(find) = find.filter(|find| find.open)
            && let Some(matches) = &find.matches
        {
            let last = d.get_temp::<u64>(Id::NULL.with(("pv-find-reveal", pane)));
            d.insert_temp(
                frame_id(),
                Frame {
                    matches: matches.clone(),
                    current: find.current,
                    segment: 0,
                    reveal: last != Some(find.reveal),
                    revealed: false,
                    seen: Vec::new(),
                    rows: None,
                    wrapped: None,
                },
            );
        }
    });
}

pub(super) fn end(ui: &Ui, s: &Session, pane: PaneId) {
    ui.data_mut(|d| {
        if d.get_temp::<Frame>(frame_id())
            .is_some_and(|frame| frame.revealed)
            && let Some(slot) = s.content_slot(pane)
        {
            d.insert_temp(Id::NULL.with(("pv-find-reveal", pane)), slot.find.reveal);
        }
        d.remove::<Frame>(frame_id());
    });
}

pub(super) fn bar(
    ui: &mut Ui,
    s: &Session,
    pane: PaneId,
    tokens: &Tokens,
    actions: &mut Vec<Action>,
) {
    let Some(slot) = s.content_slot(pane) else {
        return;
    };
    if !matches!(&slot.body, Body::Static(p) if searchable(p)) {
        return;
    }
    let find = &slot.find;
    if !find.open {
        return;
    }
    let mut options = find.options.clone();
    ui.horizontal_wrapped(|ui| {
        let query_id = Id::NULL.with(("pv-find-query", pane));
        if ui.memory(|m| m.has_focus(query_id)) {
            for (modifiers, id) in [
                (egui::Modifiers::SHIFT, "content.find.previous"),
                (egui::Modifiers::NONE, "content.find.next"),
            ] {
                if ui.input_mut(|i| i.consume_key(modifiers, egui::Key::Enter)) {
                    actions.push((id, json!({})));
                }
            }
        }
        let response = ui.add(
            egui::TextEdit::singleline(&mut options.query)
                .id(query_id)
                .hint_text("Find in content")
                .desired_width(160.0)
                .char_limit(MAX_QUERY),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Find in content")
        });
        let focus_id = Id::NULL.with(("pv-find-focus", pane));
        if ui.data(|d| d.get_temp::<u64>(focus_id)) != Some(find.focus) {
            response.request_focus();
            ui.data_mut(|d| d.insert_temp(focus_id, find.focus));
        }
        let count = find.total();
        let status = if find.busy && count == 0 {
            "Searching...".into()
        } else if options.query.is_empty() {
            "Loaded content only".into()
        } else if count == 0 {
            "No matches".into()
        } else {
            format!("{} / {}", find.current_index() + 1, count)
        };
        ui.label(tokens.muted(status));
        for (label, id, glyph, tip) in [
            (
                "Previous",
                "content.find.previous",
                Glyph::Up,
                "Go to the previous match",
            ),
            (
                "Next",
                "content.find.next",
                Glyph::Down,
                "Go to the next match",
            ),
        ] {
            if kit::button_enabled(ui, count > 0, glyph, label, tip).clicked() {
                actions.push((id, json!({})));
            }
        }
        ui.checkbox(&mut options.case_sensitive, "Aa")
            .on_hover_text("Match case");
        ui.checkbox(&mut options.whole_word, "Word")
            .on_hover_text("Whole words only (Unicode word boundaries)");
        ui.checkbox(&mut options.regex, ".*")
            .on_hover_text("Use a regular expression");
        if kit::cancel(ui, "Close", "Close find (Escape)").clicked() {
            actions.push(("content.find.close", json!({})));
            response.surrender_focus();
        }
    });
    if options != find.options {
        actions.push((
            "content.find.set",
            json!({
                "query": options.query, "case_sensitive": options.case_sensitive,
                "whole_word": options.whole_word, "regex": options.regex,
            }),
        ));
    }
    if let Some(error) = &find.error {
        ui.colored_label(tokens.error, error);
    }
}

/// A segment the engine counted but the view does not draw as text (a Mermaid diagram).
pub(super) fn skip(ui: &Ui) {
    ui.data_mut(|d| {
        if let Some(mut frame) = d.get_temp::<Frame>(frame_id()) {
            frame.segment += 1;
            d.insert_temp(frame_id(), frame);
        }
    });
}

pub(super) fn set_segment(ui: &Ui, segment: usize) {
    ui.data_mut(|d| {
        if let Some(mut frame) = d.get_temp::<Frame>(frame_id()) {
            frame.segment = segment;
            d.insert_temp(frame_id(), frame);
        }
    });
}

pub(super) fn target_line(ui: &Ui) -> Option<usize> {
    ui.data(|d| d.get_temp::<Frame>(frame_id()))
        .and_then(|frame| {
            frame
                .reveal
                .then(|| frame.matches.hits.get(frame.current).map(|hit| hit.segment))
                .flatten()
        })
}

/// Split syntax sections only at hit boundaries, preserving all other formatting.
pub(super) fn format(ui: &Ui, tokens: &Tokens, mut job: LayoutJob) -> (LayoutJob, Found) {
    let Some(mut frame) = ui.data(|d| d.get_temp::<Frame>(frame_id())) else {
        return (job, Found::default());
    };
    let start = frame
        .matches
        .hits
        .partition_point(|hit| hit.segment < frame.segment);
    let end = frame
        .matches
        .hits
        .partition_point(|hit| hit.segment <= frame.segment);
    let active = frame
        .matches
        .hits
        .get(frame.current)
        .filter(|hit| hit.segment == frame.segment);
    let reveal = if frame.reveal {
        active.map(|hit| hit.bytes.clone())
    } else {
        None
    };
    let hits = frame.matches.hits.get(start..end).unwrap_or_default();
    let found = Found {
        active: reveal,
        hits: hits
            .iter()
            .enumerate()
            .map(|(i, hit)| (start + i, hit.bytes.start))
            .collect(),
    };
    if !hits.is_empty() {
        let mut sections = Vec::new();
        for section in &job.sections {
            let mut cursor = section.byte_range.start;
            let first = hits.partition_point(|hit| hit.bytes.end <= section.byte_range.start.0);
            for hit in hits
                .iter()
                .skip(first)
                .take_while(|hit| hit.bytes.start < section.byte_range.end.0)
            {
                let from = egui::text::ByteIndex(hit.bytes.start).max(section.byte_range.start);
                let to = egui::text::ByteIndex(hit.bytes.end).min(section.byte_range.end);
                if from >= to {
                    continue;
                }
                if cursor < from {
                    let mut before = section.clone();
                    before.byte_range = cursor..from;
                    sections.push(before);
                }
                let mut highlighted = section.clone();
                highlighted.byte_range = from..to;
                let current = active.is_some_and(|active| active.bytes == hit.bytes);
                highlighted.format.background = if current {
                    tokens.accent
                } else {
                    tokens.selection_bg
                };
                highlighted.format.color = if current {
                    tokens.bg
                } else {
                    tokens.selection_text
                };
                sections.push(highlighted);
                cursor = to;
            }
            if cursor < section.byte_range.end {
                let mut after = section.clone();
                after.byte_range = cursor..section.byte_range.end;
                sections.push(after);
            }
        }
        job.sections = sections;
    }
    frame.segment += 1;
    ui.data_mut(|d| d.insert_temp(frame_id(), frame));
    (job, found)
}

/// Note where the segment's matches landed (for the overview strip) and scroll to the
/// current one when Find asked for it.
pub(super) fn reveal(ui: &Ui, rect: egui::Rect, galley: &egui::Galley, found: Found) {
    if found.hits.is_empty() {
        return;
    }
    let at = |byte: usize| {
        let index = galley
            .job
            .text
            .get(..byte)
            .map_or(0, |text| text.chars().count());
        galley
            .pos_from_cursor(egui::text::CCursor::new(index))
            .translate(rect.min.to_vec2())
    };
    let seen: Vec<(usize, f32)> = found
        .hits
        .iter()
        .map(|&(index, byte)| (index, at(byte).top()))
        .collect();
    if let Some(active) = &found.active {
        ui.scroll_to_rect(at(active.start), Some(egui::Align::Center));
    }
    ui.data_mut(|d| {
        if let Some(mut frame) = d.get_temp::<Frame>(frame_id()) {
            frame.revealed |= found.active.is_some();
            frame.seen.extend(seen);
            d.insert_temp(frame_id(), frame);
        }
    });
}

/// A view that draws only the rows in sight, `pitch` apart from the top of its content: so
/// matches out of sight are still placed on the overview strip.
pub(super) fn fixed_rows(ui: &Ui, pitch: f32) {
    ui.data_mut(|d| {
        if let Some(mut frame) = d.get_temp::<Frame>(frame_id()) {
            frame.rows = Some(pitch);
            d.insert_temp(frame_id(), frame);
        }
    });
}

/// A wrapped view drawing only the rows in sight: Find places the others from `starts`.
pub(super) fn wrapped_rows(ui: &Ui, starts: Arc<[u32]>, line: f32) {
    ui.data_mut(|d| {
        if let Some(mut frame) = d.get_temp::<Frame>(frame_id()) {
            frame.wrapped = Some((starts, line));
            d.insert_temp(frame_id(), frame);
        }
    });
}

/// After the body was drawn: every match's place in its scroll content (drawn ones exactly,
/// the others from the fixed row pitch, if any), in match order, the current match's, and
/// how many matches there are. `origin` is the screen y of the content's top, `content` its
/// height. When not every match is listed, the ticks come from the search's histogram of all
/// matches, so matches past the listed window still show.
pub(super) fn placed(ui: &Ui, origin: f32, content: f32) -> Option<(Vec<f32>, Option<f32>, usize)> {
    let frame = ui.data(|d| d.get_temp::<Frame>(frame_id()))?;
    let hits = &frame.matches.hits;
    let total = frame.matches.total.max(hits.len());
    let mut at: Vec<Option<f32>> = vec![None; hits.len()];
    for &(index, y) in &frame.seen {
        if let Some(slot) = at.get_mut(index) {
            *slot = Some(y - origin);
        }
    }
    let row_y = |row: usize| -> Option<f32> {
        if let Some((starts, line)) = &frame.wrapped {
            starts.get(row).map(|s| *s as f32 * line)
        } else {
            frame.rows.map(|pitch| row as f32 * pitch)
        }
    };
    for (slot, hit) in at.iter_mut().zip(hits.iter()) {
        if slot.is_none() {
            *slot = row_y(hit.segment);
        }
    }
    let current = at.get(frame.current).copied().flatten();
    let buckets = &frame.matches.buckets;
    if frame.matches.capped && !buckets.is_empty() {
        let step = content / buckets.len() as f32;
        let rows = frame
            .wrapped
            .as_ref()
            .map(|(starts, _)| starts.len().saturating_sub(1));
        let ticks = buckets
            .iter()
            .enumerate()
            .filter(|(_, n)| **n > 0)
            .map(|(b, _)| match rows {
                Some(rows) => row_y(b * rows / buckets.len()).unwrap_or(b as f32 * step),
                None => b as f32 * step,
            })
            .collect();
        return Some((ticks, current, total));
    }
    Some((at.into_iter().flatten().collect(), current, total))
}

pub(super) fn label(ui: &mut Ui, tokens: &Tokens, job: LayoutJob, wrap: bool) -> egui::Response {
    label_with_galley(ui, tokens, job, wrap).0
}

pub(super) fn label_with_galley(
    ui: &mut Ui,
    tokens: &Tokens,
    job: LayoutJob,
    wrap: bool,
) -> (egui::Response, Arc<egui::Galley>) {
    let width = if wrap {
        ui.available_width()
    } else {
        f32::INFINITY
    };
    label_in(ui, tokens, job, width, wrap)
}

/// A label wrapped at exactly `width` (the job's own break rules).
pub(super) fn label_at(ui: &mut Ui, tokens: &Tokens, job: LayoutJob, width: f32) -> egui::Response {
    label_in(ui, tokens, job, width, true).0
}

fn label_in(
    ui: &mut Ui,
    tokens: &Tokens,
    job: LayoutJob,
    width: f32,
    wrap: bool,
) -> (egui::Response, Arc<egui::Galley>) {
    let (mut job, found) = format(ui, tokens, job);
    job.wrap.max_width = width;
    let galley = ui.fonts_mut(|f| f.layout_job(job));
    let label = egui::Label::new(galley.clone());
    let response = super::keep::label(ui, if wrap { label.wrap() } else { label.extend() });
    reveal(ui, response.rect, &galley, found);
    (response, galley)
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_engine::content_find_cmds::Hit;

    #[test]
    fn highlighting_preserves_unicode_syntax_sections_and_plain_text() {
        for tokens in [Tokens::dark(), Tokens::light()] {
            let ctx = egui::Context::default();
            let mut output = ctx.run_ui(Default::default(), |ui| {
                let mut job = LayoutJob::default();
                for text in ["é ne", "ed", "le tail"] {
                    job.append(
                        text,
                        0.0,
                        egui::TextFormat::simple(egui::FontId::monospace(14.0), tokens.text),
                    );
                }
                ui.data_mut(|d| {
                    d.insert_temp(
                        frame_id(),
                        Frame {
                            matches: Arc::new(Matches {
                                hits: vec![Hit {
                                    segment: 0,
                                    bytes: 3..9,
                                }],
                                total: 1,
                                ..Matches::default()
                            }),
                            current: 0,
                            segment: 0,
                            reveal: true,
                            revealed: false,
                            seen: Vec::new(),
                            rows: None,
                            wrapped: None,
                        },
                    )
                });
                let original = job.text.clone();
                let (job, active) = format(ui, &tokens, job);
                assert_eq!(job.text, original);
                assert_eq!(active.active, Some(3..9));
                assert_eq!(active.hits, [(0, 3)]);
                let highlighted: String = job
                    .sections
                    .iter()
                    .filter(|section| section.format.background == tokens.accent)
                    .filter_map(|section| {
                        job.text
                            .get(section.byte_range.start.0..section.byte_range.end.0)
                    })
                    .collect();
                assert_eq!(highlighted, "needle");
                let combined: String = job
                    .sections
                    .iter()
                    .filter_map(|section| {
                        job.text
                            .get(section.byte_range.start.0..section.byte_range.end.0)
                    })
                    .collect();
                assert_eq!(combined, original);
            });
            output.textures_delta.clear();
        }
    }
}
