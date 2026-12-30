//! The Activity panel (jobs, recent messages, hints, updates, minimised searches) and the
//! status-bar indicator. Read-only over the session; every button dispatches a command id.

use egui::{Context, Id, RichText, Ui};
use fm_engine::{OpState, Session};
use serde_json::json;

use crate::theme::Tokens;

fn open_id() -> Id {
    Id::NULL.with("fm-jobs-open")
}

/// A new message opens the panel for this long; hovering it keeps it open.
const MESSAGE_SHOWN: std::time::Duration = std::time::Duration::from_secs(5);
/// A one-time hint has buttons to read and choose from, so it stays longer.
const HINT_SHOWN: std::time::Duration = std::time::Duration::from_secs(15);

fn shown_for(s: &Session) -> std::time::Duration {
    if s.messages.newest_is_hint() {
        HINT_SHOWN
    } else {
        MESSAGE_SHOWN
    }
}

fn until_id() -> Id {
    Id::NULL.with("fm-jobs-until")
}

fn seen_id() -> Id {
    Id::NULL.with("fm-jobs-seen-pushes")
}

/// Whether a suggestion was shown last frame: a new one reopens the panel once.
fn suggestion_id() -> Id {
    Id::NULL.with("fm-jobs-suggestion")
}

fn message_deadline(ctx: &Context) -> Option<std::time::Instant> {
    ctx.data(|d| d.get_temp::<std::time::Instant>(until_id()))
}

/// Explicit visibility overrides automatic opening for jobs, failures, updates and new
/// messages (which close again by themselves).
pub fn panel_visible(ctx: &Context, s: &Session) -> bool {
    ctx.data(|d| d.get_temp::<bool>(open_id()))
        .unwrap_or_else(|| {
            message_deadline(ctx).is_some_and(|t| std::time::Instant::now() < t)
                || crate::updates::available(s)
                || crate::firewall_card::available(s)
                || s.search
                    .as_ref()
                    .is_some_and(|x| x.minimized && x.status().running)
                || s.fileops.jobs().iter().any(|j| {
                    !j.state.is_finished()
                        || matches!(j.state, OpState::Failed(_))
                        || j.summary.as_ref().is_some_and(|x| x.failed_count > 0)
                })
        })
}

/// `12.3 MiB/s · 45 s left`; empty until a rate is known.
pub fn rate_text(bytes_per_sec: Option<f64>, eta_secs: Option<u64>) -> String {
    let Some(rate) = bytes_per_sec else {
        return String::new();
    };
    let speed = format!("{}/s", crate::listing::human_size(rate.max(0.0) as u64));
    match eta_secs {
        Some(s) if s >= 3600 => format!("{speed} · {}h {}m left", s / 3600, (s % 3600) / 60),
        Some(s) if s >= 60 => format!("{speed} · {}m {}s left", s / 60, s % 60),
        Some(s) => format!("{speed} · {s} s left"),
        None => speed,
    }
}

/// Status-bar text for running jobs, e.g. `2 jobs · 41%`; empty when idle.
pub fn indicator_text(s: &Session) -> String {
    let running: Vec<_> = s
        .fileops
        .jobs()
        .iter()
        .filter(|j| j.state.is_running())
        .collect();
    let syncs = crate::sync::activity(s);
    let syncs_running = syncs.iter().filter(|x| x.running).count();
    if syncs_running > 0 && running.len() + syncs_running > 1 {
        return format!("{} jobs", running.len() + syncs_running);
    }
    if running.is_empty() && !s.search.as_ref().is_some_and(|x| x.status().running) {
        if let Some(x) = syncs.iter().find(|x| x.running) {
            return match x.fraction {
                Some(f) => format!("Sync {} · {:.0}%", x.name, f * 100.0),
                None => format!("Sync {} · {}", x.name, x.text),
            };
        }
        let attention: Vec<_> = syncs.iter().filter(|x| x.attention).collect();
        match attention.as_slice() {
            [] => {}
            [one] if one.held => return format!("Sync {} needs your approval", one.name),
            [one] => return format!("Sync {}: {}", one.name, one.text),
            many => return format!("{} syncs need attention", many.len()),
        }
        if let Some(x) = syncs.iter().find(|x| x.confirming) {
            return format!("Sync {}: waiting for Start syncing", x.name);
        }
        let watching: Vec<_> = syncs.iter().filter(|x| x.watching).collect();
        let jobs_attention = s.fileops.jobs().iter().any(|j| {
            matches!(j.state, OpState::Failed(_))
                || j.summary.as_ref().is_some_and(|x| x.failed_count > 0)
        });
        if !crate::updates::available(s) && !jobs_attention {
            match watching.as_slice() {
                [] => {}
                [one] => return format!("Syncing {} · {}", one.name, one.text),
                many => return format!("{} syncs watching", many.len()),
            }
        }
    }
    if let Some(status) = s
        .search
        .as_ref()
        .map(fm_engine::search_cmds::Search::status)
        .filter(|status| status.running)
    {
        return match running.len() {
            0 => format!("Finding files · {} found", status.found),
            n => format!("{} jobs", n + 1),
        };
    }
    match running.as_slice() {
        [] if crate::updates::available(s) => "Update available".into(),
        [] => {
            let failed = s
                .fileops
                .jobs()
                .iter()
                .filter(|j| {
                    matches!(j.state, OpState::Failed(_))
                        || j.summary.as_ref().is_some_and(|x| x.failed_count > 0)
                })
                .count();
            match failed {
                0 if crate::firewall_card::available(s) => "Suggestion".into(),
                0 => String::new(),
                1 => "1 job needs attention".into(),
                n => format!("{n} jobs need attention"),
            }
        }
        [one] => {
            let mut text = match one.progress.bytes.fraction() {
                Some(f) => format!("{} · {:.0}%", one.label, f * 100.0),
                None => one.label.clone(),
            };
            if one.files_to_answer() > 0 {
                text = format!("{text} · {}", need_answer(one.files_to_answer()));
            }
            text
        }
        many => format!("{} jobs", many.len()),
    }
}

/// `3 done, 1 failed`: only what happened.
fn result_text(done: u64, skipped: u64, failed: usize) -> String {
    let mut text = format!("{done} done");
    for (count, what) in [(skipped, "skipped"), (failed as u64, "failed")] {
        if count > 0 {
            text.push_str(&format!(", {count} {what}"));
        }
    }
    text
}

/// `12 s ago`, `5 min ago`, `2 h ago`.
fn age_text(secs: u64) -> String {
    match secs {
        0..60 => format!("{secs} s ago"),
        60..3600 => format!("{} min ago", secs / 60),
        _ => format!("{} h ago", secs / 3600),
    }
}

/// Shown wherever a job waits for an answer; choosing it shows the question.
const WAITING: &str = "Waiting for your answer";

/// `3 files need your answer`: existing files a copy or move set aside.
fn need_answer(files: usize) -> String {
    match files {
        1 => "1 file needs your answer".into(),
        n => format!("{n} files need your answer"),
    }
}

/// The clickable indicator; toggles the panel, or shows the question a job waits on.
pub fn indicator(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    if s.question_waiting() {
        let jobs = s.fileops.jobs().iter();
        let files: usize = jobs
            .filter(|j| j.state == OpState::Waiting)
            .map(fm_engine::OpJob::files_to_answer)
            .sum();
        let text = match files {
            0 => WAITING.to_string(),
            1 => format!("{WAITING}: 1 file"),
            n => format!("{WAITING}: {n} files"),
        };
        let text = RichText::new(text)
            .color(tokens.warning)
            .font(tokens.font());
        if ui
            .add(egui::Button::new(text).frame(false))
            .on_hover_text("A file job needs your answer to go on; show the question now")
            .clicked()
        {
            s.dispatch_or_notice("job.question.show", &serde_json::Value::Null);
        }
        return;
    }
    let text = indicator_text(s);
    if text.is_empty() {
        return;
    }
    if ui
        .add(
            egui::Button::new(
                RichText::new(text)
                    .color(tokens.accent_text)
                    .font(tokens.font()),
            )
            .frame(false),
        )
        .on_hover_text("Show or hide the running jobs")
        .clicked()
    {
        s.dispatch_or_notice("dock.jobs", &serde_json::Value::Null);
    }
}

/// What the Jobs button of the dock marks, also while the dock is collapsed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Mark {
    Busy,
    Attention,
}

pub(crate) fn mark(s: &Session) -> Option<Mark> {
    let syncs = crate::sync::activity(s);
    let attention = !s.messages.is_empty()
        || s.fileops.jobs().iter().any(|j| {
            matches!(j.state, OpState::Failed(_))
                || j.summary.as_ref().is_some_and(|x| x.failed_count > 0)
        })
        || syncs.iter().any(|x| x.attention);
    let busy = s.fileops.running() > 0
        || syncs.iter().any(|x| x.running || x.confirming)
        || crate::firewall_card::available(s);
    if attention {
        Some(Mark::Attention)
    } else {
        busy.then_some(Mark::Busy)
    }
}

/// Whether the dock has the jobs on screen, so that no window is needed.
fn in_dock(s: &Session) -> bool {
    s.layout.dock.showing() == Some(fm_layout::DockTool::Jobs) && !s.media_fullscreen_active()
}

/// The jobs and messages inside the dock.
pub(crate) fn docked(ui: &mut Ui, s: &mut Session, tokens: &Tokens) {
    let ctx = ui.ctx().clone();
    contents(&ctx, s, tokens, Some(ui));
}

/// The panel as a bottom-right window, unless the dock shows it. Call once per frame.
pub fn show(ctx: &Context, s: &mut Session, tokens: &Tokens) {
    if s.drain_notices() {
        ctx.request_repaint();
    }
    let pushes = s.messages.pushes();
    if ctx.data(|d| d.get_temp::<u64>(seen_id())) != Some(pushes) {
        // First frame after startup or a new message: show it, even if the panel was closed.
        let fresh = ctx.data(|d| d.get_temp::<u64>(seen_id())).is_some();
        ctx.data_mut(|d| d.insert_temp(seen_id(), pushes));
        if fresh && !s.messages.is_empty() {
            ctx.data_mut(|d| {
                d.remove_temp::<bool>(open_id());
                d.insert_temp(until_id(), std::time::Instant::now() + shown_for(s));
            });
        }
    }
    let suggesting = crate::firewall_card::available(s);
    if ctx.data(|d| d.get_temp::<bool>(suggestion_id())) != Some(suggesting) {
        ctx.data_mut(|d| {
            d.insert_temp(suggestion_id(), suggesting);
            if suggesting {
                d.remove_temp::<bool>(open_id());
            }
        });
    }
    if let Some(left) = message_deadline(ctx)
        .map(|t| t.saturating_duration_since(std::time::Instant::now()))
        .filter(|left| !left.is_zero())
    {
        ctx.request_repaint_after(left);
    }
    if in_dock(s) {
        // Collapsing the dock hides them: the window comes back for something new only.
        ctx.data_mut(|d| d.insert_temp(open_id(), false));
        return;
    }
    if panel_visible(ctx, s) {
        contents(ctx, s, tokens, None);
    }
}

/// The cards, in `host` or in a window of their own.
fn contents(ctx: &Context, s: &mut Session, tokens: &Tokens, host: Option<&mut Ui>) {
    let docked = host.is_some();
    struct Row {
        id: u64,
        label: String,
        running: bool,
        fraction: Option<f64>,
        current: String,
        rate: String,
        status: String,
        failures: Vec<(String, String)>,
        /// Failures beyond those listed here (the Console lists them all).
        more_failed: usize,
        left_out: Vec<(String, String)>,
        retry: bool,
        /// The job needs an answer to go on.
        waiting: bool,
    }
    let password_wanted = s.archives.password_ask.is_some();
    let rows: Vec<Row> = s
        .fileops
        .jobs()
        .iter()
        .map(|j| {
            let left_out = j
                .summary
                .as_ref()
                .map(|sum| sum.left_out.clone())
                .unwrap_or_default();
            let more_failed = j
                .summary
                .as_ref()
                .map_or(0, |sum| sum.failed_count.saturating_sub(sum.failed.len()));
            let (status, failures) = match (&j.state, &j.summary) {
                (OpState::Failed(msg), _) => (format!("Failed: {msg}"), Vec::new()),
                (OpState::Cancelled, _) => ("Cancelled".to_string(), Vec::new()),
                _ if j.files_to_answer() > 0 => {
                    let mut text = need_answer(j.files_to_answer());
                    if j.conflict
                        .as_ref()
                        .is_some_and(|c| c.changed_from.is_some())
                    {
                        text.push_str(" again: changed while waiting, so not overwritten");
                    }
                    (text, Vec::new())
                }
                (_, Some(sum)) => (
                    result_text(sum.done, sum.skipped, sum.failed_count),
                    sum.failed.clone(),
                ),
                _ => (String::new(), Vec::new()),
            };
            Row {
                id: j.id,
                label: j.label.clone(),
                running: !j.state.is_finished(),
                fraction: j.progress.bytes.fraction().or(j.progress.items.fraction()),
                current: j.progress.current.clone(),
                rate: if j.state.is_running() {
                    rate_text(
                        j.speed.bytes_per_sec(),
                        j.speed
                            .eta_secs(j.progress.bytes.total.saturating_sub(j.progress.bytes.done)),
                    )
                } else {
                    String::new()
                },
                status,
                failures,
                more_failed,
                left_out,
                retry: j.can_retry(),
                waiting: if !j.state.is_finished() {
                    j.conflict.is_some() || j.question.is_some()
                } else {
                    password_wanted
                        && matches!(&j.state, OpState::Failed(m)
                            if fm_engine::archive_cmds::is_password_message(m))
                },
            }
        })
        .collect();
    // A minimised Find Files search is listed like a job.
    let search_row = s.search.as_ref().filter(|x| x.minimized).map(|x| {
        let status = x.status();
        let saved = fm_engine::search_cmds::SavedSearch {
            root: x
                .query
                .root
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default(),
            name: x.query.name.clone(),
            content: x.query.content.clone(),
            hidden: x.query.hidden,
        };
        (
            format!("Find {}", saved.label()),
            crate::search::status_line(&status, x.for_text()),
            status.running,
        )
    });
    if search_row.as_ref().is_some_and(|row| row.2) {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    let sync_lines = crate::sync::activity(s);
    if sync_lines.iter().any(|x| x.running) {
        ctx.request_repaint_after(std::time::Duration::from_millis(200));
    }
    let mut sync_action: Option<(&'static str, serde_json::Value)> = None;
    let mut search_action: Option<&'static str> = None;
    let mut cancel = Vec::new();
    let mut dismiss = Vec::new();
    let mut retry = Vec::new();
    let mut show_question: Option<serde_json::Value> = None;
    struct Line {
        id: u64,
        text: String,
        age: u64,
        hint: bool,
        info: bool,
        /// Button labels and whether each only dismisses; empty once one was used.
        actions: Vec<(String, bool)>,
    }
    let messages: Vec<Line> = s
        .messages
        .recent()
        .map(|m| Line {
            id: m.id,
            text: m.text.clone(),
            age: m.at.elapsed().as_secs(),
            hint: m.hint.is_some(),
            info: m.info,
            actions: if m.spent {
                Vec::new()
            } else {
                m.actions
                    .iter()
                    .map(|a| {
                        let dismiss = a.commands.iter().all(|(id, _)| id == "hint.dismiss");
                        (a.label.clone(), dismiss)
                    })
                    .collect()
            },
        })
        .collect();
    let mut message_action: Option<(u64, usize)> = None;
    let mut clear_all = false;
    let mut message_dismiss: Option<u64> = None;
    let anything_to_clear = !messages.is_empty()
        || rows.iter().any(|r| !r.running)
        || sync_lines
            .iter()
            .any(|l| !l.watching && !l.running && !l.confirming)
        || search_row.as_ref().is_some_and(|r| !r.2);
    let mut open = true;
    // While the pointer is over the panel it keeps its height: it is anchored at the bottom,
    // so shrinking (Clear all, a dismissed card) would move every card above under the pointer.
    let hold_id = Id::NULL.with("fm-jobs-hold");
    let held: Option<f32> = ctx.data(|d| d.get_temp(hold_id)).filter(|_| !docked);
    let mut content_h = 0.0_f32;
    let cards = |ui: &mut Ui| {
        use crate::activity_card::{self as card, Row as Entry, State};
        if docked {
            // Clear of the scroll bar.
            ui.set_width((ui.available_width() - 10.0).max(0.0));
        } else {
            crate::dialog_style::apply(ui, tokens);
            ui.set_width(420.0);
        }
        if let Some(h) = held {
            ui.set_min_height(h);
        }
        ui.spacing_mut().item_spacing.y = 0.0;
        if crate::updates::available(s) {
            crate::updates::show(ui, s, tokens);
        }
        crate::firewall_card::show(ui, s, tokens);
        if rows.is_empty()
            && search_row.is_none()
            && sync_lines.is_empty()
            && messages.is_empty()
            && !crate::updates::available(s)
            && !crate::firewall_card::available(s)
        {
            crate::dialog_style::hint(ui, tokens, "No jobs or messages");
        }
        // What runs comes first; what ended follows, under its own heading.
        for ended in [false, true] {
            if ended && anything_to_clear {
                ui.add_space(6.0);
                egui::Sides::new().show(
                    ui,
                    |ui| {
                        ui.label(RichText::new("Recent").color(tokens.text_muted));
                    },
                    |ui| {
                        if card::quiet(ui, tokens, "Clear all")
                            .on_hover_text(
                                "Remove every finished job, message and report; running work keeps going",
                            )
                            .clicked()
                        {
                            clear_all = true;
                        }
                    },
                );
            }
            for line in &sync_lines {
                let closable = !line.watching && !line.running && !line.confirming;
                if closable != ended {
                    continue;
                }
                let what = if line.watching {
                    "Keeping in sync"
                } else {
                    "Sync"
                };
                let heading = format!("{what}: {}", line.name);
                let entry = Entry {
                    live: line.running,
                    progress: line.fraction,
                    actions: true,
                    body: !line.detail.is_empty(),
                    ..Entry::new(
                        if line.held {
                            State::Waiting
                        } else if line.attention {
                            State::Error
                        } else if line.watching {
                            State::Syncing(line.running)
                        } else if line.running {
                            State::Busy
                        } else if line.confirming {
                            State::Waiting
                        } else {
                            State::Info
                        },
                        &heading,
                        &line.text,
                    )
                };
                let mut closed = false;
                card::row(
                    ui,
                    tokens,
                    &entry,
                    closable.then_some(&mut closed),
                    |ui| {
                        let (show, tip) = if line.held {
                            ("Review", "See the changes and approve them")
                        } else {
                            ("Show", "Open the Synchronize Folders window")
                        };
                        if card::secondary(ui, show).on_hover_text(tip).clicked() {
                            sync_action = Some(("sync.restore", json!({ "id": line.id })));
                        }
                        if line.confirming
                            && card::secondary(ui, "Cancel")
                                .on_hover_text("Don't start keeping these folders in sync")
                                .clicked()
                        {
                            sync_action = Some(("sync.watch.cancel", json!({ "id": line.id })));
                        }
                        if line.watching && card::secondary(ui, "Stop syncing").clicked() {
                            sync_action = Some(("sync.watch.stop", json!({ "id": line.id })));
                        }
                        if line.running && card::secondary(ui, "Cancel").clicked() {
                            sync_action = Some(("sync.cancel", json!({ "id": line.id })));
                        }
                    },
                    |ui| card::detail(ui, tokens, &line.detail, None),
                );
                if closed {
                    sync_action = Some(("sync.close", serde_json::Value::Null));
                }
            }
            if let Some((label, status, running)) = &search_row
                && *running != ended
            {
                let entry = Entry {
                    live: true,
                    actions: true,
                    ..Entry::new(
                        if *running { State::Busy } else { State::Info },
                        label,
                        status,
                    )
                };
                let mut closed = false;
                card::row(
                    ui,
                    tokens,
                    &entry,
                    ended.then_some(&mut closed),
                    |ui| {
                        if card::secondary(ui, "Show")
                            .on_hover_text("Open the Find Files window")
                            .clicked()
                        {
                            search_action = Some("search.restore");
                        }
                        if *running
                            && card::secondary(ui, "Stop")
                                .on_hover_text("Stop searching")
                                .clicked()
                        {
                            search_action = Some("search.stop");
                        }
                    },
                    |_| {},
                );
                if closed {
                    search_action = Some("search.close");
                }
            }
            if ended && !messages.is_empty() {
                let mut list = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for line in &messages {
                        let (state, heading) = if line.hint {
                            (State::Info, "Tip")
                        } else if line.info {
                            (State::Info, "Info")
                        } else {
                            (State::Error, "Error")
                        };
                        let main: Vec<_> = line
                            .actions
                            .iter()
                            .enumerate()
                            .filter(|(_, (_, dismiss))| !dismiss)
                            .collect();
                        let age = age_text(line.age);
                        let entry = Entry {
                            meta: &age,
                            actions: !main.is_empty(),
                            ..Entry::new(state, heading, &line.text)
                        };
                        let mut closed = false;
                        card::row(
                            ui,
                            tokens,
                            &entry,
                            Some(&mut closed),
                            |ui| {
                                for (n, (index, (label, _))) in main.iter().enumerate() {
                                    let response = if n == 0 {
                                        card::primary(ui, tokens, label, true)
                                    } else {
                                        card::secondary(ui, label)
                                    };
                                    if response.on_hover_text(label.as_str()).clicked() {
                                        message_action = Some((line.id, *index));
                                    }
                                }
                            },
                            |_| {},
                        );
                        if closed {
                            // A tip's own dismiss action also remembers that it was seen.
                            match line.actions.iter().position(|(_, dismiss)| *dismiss) {
                                Some(index) => message_action = Some((line.id, index)),
                                None => message_dismiss = Some(line.id),
                            }
                        }
                    }
                };
                if docked {
                    list(ui);
                } else {
                    egui::ScrollArea::vertical()
                        .max_height(260.0)
                        .id_salt("fm-jobs-messages")
                        .show(ui, list);
                }
            }
            for row in rows.iter().filter(|row| row.running != ended) {
                let failed = row.status.starts_with("Failed")
                    || !row.failures.is_empty()
                    || row.more_failed > 0;
                let state = if row.waiting {
                    State::Waiting
                } else if row.running {
                    State::Busy
                } else if failed {
                    State::Error
                } else if row.status == "Cancelled" {
                    State::Stopped
                } else {
                    State::Done
                };
                let answered = row.running && row.status.is_empty();
                let entry = Entry {
                    live: answered,
                    progress: row.fraction.filter(|_| row.running).map(|f| f as f32),
                    meta: &row.rate,
                    actions: row.running || row.waiting || row.retry,
                    body: !ended && row.waiting && !row.status.is_empty()
                        || ended
                            && (row.more_failed > 0
                                || !row.failures.is_empty()
                                || !row.left_out.is_empty()),
                    ..Entry::new(
                        state,
                        &row.label,
                        if answered { &row.current } else { &row.status },
                    )
                };
                let mut closed = false;
                card::row(
                    ui,
                    tokens,
                    &entry,
                    ended.then_some(&mut closed),
                    |ui| {
                        if row.waiting
                            && card::primary(ui, tokens, WAITING, true)
                                .on_hover_text("Show the question this job needs an answer to")
                                .clicked()
                        {
                            // A password question belongs to a job that has ended: none to name.
                            show_question = Some(if row.running {
                                json!({"job": row.id})
                            } else {
                                serde_json::Value::Null
                            });
                        }
                        if row.running {
                            let tip = if row.waiting && !row.status.is_empty() {
                                "Leave these files alone; what was copied stays"
                            } else {
                                "Stop this job"
                            };
                            if card::secondary(ui, "Cancel").on_hover_text(tip).clicked() {
                                cancel.push(row.id);
                            }
                        }
                        if row.retry
                            && card::secondary(ui, "Retry")
                                .on_hover_text("Run the items that failed again")
                                .clicked()
                        {
                            retry.push(row.id);
                        }
                    },
                    |ui| {
                        if row.running {
                            card::detail(ui, tokens, "Everything else is done.", None);
                        }
                        for (item, err) in &row.failures {
                            card::detail(ui, tokens, &format!("{item}: {err}"), Some(tokens.error));
                        }
                        if row.more_failed > 0 {
                            let more = format!(
                                "… and {} more failed: the Console lists them all",
                                row.more_failed
                            );
                            card::detail(ui, tokens, &more, Some(tokens.error));
                        }
                        for (item, why) in &row.left_out {
                            card::detail(ui, tokens, &format!("Left out {item}: {why}"), None);
                        }
                    },
                );
                if closed {
                    dismiss.push(row.id);
                }
            }
        }
        content_h = ui.min_rect().height();
    };
    let shown = match host {
        Some(ui) => {
            egui::ScrollArea::vertical()
                .id_salt("fm-jobs-docked")
                .auto_shrink([false, false])
                .show(ui, cards);
            None
        }
        None => {
            let home = ctx.content_rect().right_bottom() + egui::vec2(-8.0, -32.0);
            crate::dialog_style::panel_at(
                ctx,
                tokens,
                "Activity",
                &mut open,
                egui::Align2::RIGHT_BOTTOM,
                home,
            )
            .id(Id::NULL.with("fm-jobs-panel"))
            .show(ctx, cards)
        }
    };
    if !open {
        ctx.data_mut(|d| d.insert_temp(open_id(), false));
    }
    let pointer_over = shown
        .as_ref()
        .is_some_and(|r| r.response.hovered() || r.response.contains_pointer());
    if pointer_over {
        let keep = held.unwrap_or(0.0).max(content_h);
        ctx.data_mut(|d| d.insert_temp(hold_id, keep));
    } else if held.is_some() {
        ctx.data_mut(|d| d.remove_temp::<f32>(hold_id));
        ctx.request_repaint();
    }
    if pointer_over && message_deadline(ctx).is_some() {
        let keep = shown_for(s);
        ctx.data_mut(|d| d.insert_temp(until_id(), std::time::Instant::now() + keep));
    }
    if let Some(params) = show_question {
        s.dispatch_or_notice("job.question.show", &params);
    }
    if let Some((id, index)) = message_action
        && let Some(commands) = s.messages.use_action(id, index)
    {
        // An action may be several commands (e.g. set a preference, then play), in order.
        for (command, params) in commands {
            s.dispatch_or_notice(&command, &params);
        }
    }
    if let Some(id) = message_dismiss {
        s.dispatch_or_notice("messages.dismiss", &json!({ "id": id }));
    }
    if clear_all {
        s.dispatch_or_notice("messages.clear", &serde_json::Value::Null);
        for row in rows.iter().filter(|r| !r.running) {
            dismiss.push(row.id);
        }
        if sync_lines
            .iter()
            .any(|l| !l.watching && !l.running && !l.confirming)
        {
            sync_action = Some(("sync.close", serde_json::Value::Null));
        }
        if search_row.as_ref().is_some_and(|r| !r.2) {
            search_action = Some("search.close");
        }
    }
    for id in cancel {
        s.dispatch_or_notice("job.cancel", &json!({"job": id}));
    }
    for id in retry {
        s.dispatch_or_notice("job.retry", &json!({"job": id}));
    }
    for id in dismiss {
        s.dispatch_or_notice("job.dismiss", &json!({"job": id}));
    }
    if let Some((id, params)) = sync_action {
        s.dispatch_or_notice(id, &params);
    }
    if let Some(id) = search_action {
        s.dispatch_or_notice(id, &serde_json::Value::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn idle_session_has_no_indicator_or_panel() {
        let s = Session::default();
        assert!(indicator_text(&s).is_empty());
        assert!(!panel_visible(&Context::default(), &s));
    }

    #[test]
    fn only_available_undismissed_updates_open_the_jobs_panel() {
        use fm_engine::updates::UpdateStatus;
        let ctx = Context::default();
        let mut s = Session::new().expect("session");
        s.updates.visible = true;
        for status in [
            UpdateStatus::Idle,
            UpdateStatus::Checking,
            UpdateStatus::UpToDate,
            UpdateStatus::Failed("offline".into()),
        ] {
            s.updates.status = status;
            assert!(!panel_visible(&ctx, &s));
            assert!(indicator_text(&s).is_empty());
        }
        s.updates.status = UpdateStatus::Available {
            version: "0.2.0".into(),
            url: String::new(),
        };
        assert!(panel_visible(&ctx, &s));
        assert_eq!(indicator_text(&s), "Update available");
        s.dispatch("app.updates.dismiss", &serde_json::Value::Null)
            .expect("dismiss");
        assert!(!panel_visible(&ctx, &s));
        assert!(indicator_text(&s).is_empty());
    }

    #[test]
    fn dismissing_an_update_keeps_file_jobs_visible_and_cancellable() {
        let ctx = Context::default();
        let mut s = Session::new().expect("session");
        s.backends
            .register(std::sync::Arc::new(fm_testkit::MemFs::new()));
        let job = s
            .submit_op(fm_engine::OpRequest::Mkdir {
                parent: fm_vfs::VfsUri::root_file(),
                name: "test-folder".into(),
            })
            .expect("submit");
        s.updates.visible = true;
        s.updates.status = fm_engine::updates::UpdateStatus::Available {
            version: "0.2.0".into(),
            url: String::new(),
        };
        assert!(panel_visible(&ctx, &s));
        let before = indicator_text(&s);
        assert!(before.contains("test-folder"), "{before}");
        s.dispatch("app.updates.dismiss", &serde_json::Value::Null)
            .expect("dismiss update");
        assert!(panel_visible(&ctx, &s), "file job still needs the panel");
        assert_eq!(indicator_text(&s), before);
        assert!(s.fileops.get(job).is_some());
        s.dispatch("job.cancel", &json!({"job": job}))
            .expect("cancel file job");
    }

    #[test]
    fn new_messages_open_the_panel_briefly_and_stay_reachable() {
        let ctx = Context::default();
        let tokens = Tokens::dark();
        let mut s = Session::new().expect("session");
        let frame = |ctx: &Context, s: &mut Session| {
            let mut out = ctx.run_ui(Default::default(), |ui| show(ui.ctx(), s, &tokens));
            out.textures_delta.clear();
        };
        frame(&ctx, &mut s);
        assert!(!panel_visible(&ctx, &s));
        s.notice = Some("Cannot open it".into());
        frame(&ctx, &mut s);
        assert!(s.notice.is_none());
        assert!(panel_visible(&ctx, &s));
        assert!(
            indicator_text(&s).is_empty(),
            "messages live behind the icon"
        );
        let past = std::time::Instant::now() - std::time::Duration::from_secs(1);
        ctx.data_mut(|d| d.insert_temp(until_id(), past));
        assert!(!panel_visible(&ctx, &s), "closes by itself");
        assert_eq!(s.messages.len(), 1);
        assert_eq!(mark(&s), Some(Mark::Attention), "the Jobs button says so");
        // The dock shows them instead of the window, and collapsing it brings no window back.
        s.dispatch("dock.jobs", &serde_json::Value::Null)
            .expect("dock");
        s.notice = Some("Something else".into());
        frame(&ctx, &mut s);
        assert!(!panel_visible(&ctx, &s));
        s.dispatch("dock.jobs", &serde_json::Value::Null)
            .expect("collapse");
        frame(&ctx, &mut s);
        assert!(!panel_visible(&ctx, &s));
        assert_eq!(mark(&s), Some(Mark::Attention), "still marked");
        s.notice = Some("New".into());
        frame(&ctx, &mut s);
        assert!(panel_visible(&ctx, &s), "a new message shows itself");
    }

    /// In the wide dock an entry is one line over the full width, with what runs first and the
    /// dismiss crosses in one column at the right end; in a narrow place nothing is lost.
    #[test]
    fn docked_jobs_are_full_width_rows_in_both_themes() {
        use egui_kittest::kittest::Queryable;
        for (tokens, width) in [
            (Tokens::dark(), 1400.0),
            (Tokens::light(), 1400.0),
            (Tokens::dark(), 460.0),
        ] {
            let mut s = Session::new().expect("session");
            s.backends
                .register(std::sync::Arc::new(fm_testkit::MemFs::new()));
            let mkdir = |s: &mut Session, name: &str| {
                s.submit_op(fm_engine::OpRequest::Mkdir {
                    parent: fm_vfs::VfsUri::root_file(),
                    name: name.into(),
                })
                .expect("submit")
            };
            let done = mkdir(&mut s, "holiday");
            let limit = std::time::Instant::now() + std::time::Duration::from_secs(10);
            while s.fileops.get(done).is_some_and(|j| !j.state.is_finished()) {
                assert!(std::time::Instant::now() < limit, "job never ended");
                std::thread::sleep(std::time::Duration::from_millis(5));
                s.poll();
            }
            s.notice = Some("Cannot open notes.txt: it was moved or deleted".into());
            s.drain_notices();
            // Not polled again: it stays as it was submitted, still to run.
            mkdir(&mut s, "photos");
            let mut h = egui_kittest::Harness::builder()
                .with_size(egui::vec2(width, 260.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        ui.ctx().set_theme(if tokens.dark {
                            egui::Theme::Dark
                        } else {
                            egui::Theme::Light
                        });
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        ui.painter()
                            .rect_filled(ui.ctx().content_rect(), 0.0, tokens.bg);
                        docked(ui, s, &tokens);
                    },
                    s,
                );
            h.run_steps(3);
            let running = h.get_by_label_contains("photos").rect();
            let recent = h.get_by_label("Recent").rect();
            let ended = h.get_by_label_contains("holiday").rect();
            assert!(running.bottom() < recent.top() && recent.bottom() < ended.top());
            let result = h.get_by_label("1 done").rect();
            assert!((result.center().y - ended.center().y).abs() < 1.0);
            let crosses: Vec<_> = h
                .get_all_by_label("Dismiss this entry")
                .map(|n| n.rect())
                .collect();
            assert_eq!(crosses.len(), 2);
            for cross in &crosses {
                assert!(
                    cross.right() > width - 30.0 && cross.right() <= width,
                    "{cross}"
                );
                assert!(cross.width() >= crate::theme::MIN_TARGET);
            }
            let text = h.get_by_label("Cannot open notes.txt: it was moved or deleted");
            assert!(text.rect().right() <= width);
            let error = h.get_by_label("Error").rect();
            assert_eq!(
                text.rect().center().y - error.center().y < 1.0,
                width > 1000.0
            );
            if let (Ok(dir), Ok(image)) = (std::env::var("FM_LOOK"), h.render()) {
                let look = if tokens.dark { "dark" } else { "light" };
                let _ = image.save(format!("{dir}/jobs_{look}_{width}.png"));
            }
            h.get_all_by_label("Dismiss this entry")
                .last()
                .expect("cross")
                .click();
            h.run_steps(3);
            assert!(h.query_by_label_contains("holiday").is_none());
        }
    }

    #[test]
    fn results_and_ages_say_only_what_matters() {
        assert_eq!(result_text(1, 0, 0), "1 done");
        assert_eq!(result_text(3, 2, 1), "3 done, 2 skipped, 1 failed");
        assert_eq!(result_text(0, 0, 4), "0 done, 4 failed");
        assert_eq!(age_text(59), "59 s ago");
        assert_eq!(age_text(125), "2 min ago");
        assert_eq!(age_text(7300), "2 h ago");
    }

    #[test]
    fn rate_text_formats_speed_and_eta() {
        assert_eq!(rate_text(None, Some(5)), "");
        assert_eq!(rate_text(Some(2_097_152.0), None), "2.0 MiB/s");
        assert_eq!(rate_text(Some(1024.0), Some(45)), "1.0 KiB/s · 45 s left");
        assert_eq!(rate_text(Some(1024.0), Some(125)), "1.0 KiB/s · 2m 5s left");
        assert_eq!(
            rate_text(Some(1024.0), Some(7300)),
            "1.0 KiB/s · 2h 1m left"
        );
    }
}
