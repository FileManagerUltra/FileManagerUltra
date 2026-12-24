//! The Git pane (capability `git-commit`): changes grouped as Staged, Changes and
//! Unversioned Files with selection checkboxes, and the commit box beneath.
//!
//! Everything it does is a command (`git.check`, `git.stage`, `git.commit`, …); the pane
//! only draws what `fm-engine` holds and dispatches ids.

use std::collections::HashSet;
use std::time::Duration;

use egui::{
    Align, Align2, FontId, Layout, Rect, RichText, Role, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use fm_engine::Session;
use fm_engine::git::{Change, Mark, RepoStatus};
use fm_engine::git_panel::{
    Confirm, Group, IgnoredPath, Outcome, RepoPanel, Target, Visible, rule_source, rule_text,
};
use fm_layout::PaneId;
use serde_json::{Value, json};

use crate::kit::{self, Glyph};
use crate::notice_banner::NoticeBanner;
use crate::theme::Tokens;

type Cmds = Vec<(&'static str, Value)>;

/// One line of the tree.
enum Row<'a> {
    Header {
        group: Group,
        /// Rows shown (all of them without a filter).
        count: usize,
        /// Rows in the group, filtered or not.
        total: usize,
        checked: usize,
        collapsed: bool,
    },
    Dir {
        group: Group,
        path: &'a str,
        depth: usize,
        lo: usize,
        hi: usize,
        collapsed: bool,
    },
    File {
        group: Group,
        change: &'a Change,
        depth: usize,
    },
}

/// How many of a set of rows are checked.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Tri {
    None,
    Some,
    All,
}

impl Tri {
    fn of(checked: usize, total: usize) -> Self {
        match checked {
            0 => Tri::None,
            n if n >= total => Tri::All,
            _ => Tri::Some,
        }
    }
}

fn folded_id(pane: PaneId) -> egui::Id {
    egui::Id::NULL.with(("git-folded-dirs", pane))
}

fn last_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The rows each group shows, per [`Group::index`]: the quick filter's, or all of them.
type Shown<'a> = [&'a [u32]; 5];

fn shown<'a>(panel: Option<&'a RepoPanel>, visible: Option<&'a Visible>) -> Shown<'a> {
    let mut ids: Shown<'a> = [&[]; 5];
    for group in Group::ALL {
        if let Some(slot) = ids.get_mut(group.index()) {
            *slot = match visible {
                Some(v) => v.get(group.index()).map_or(&[][..], Vec::as_slice),
                None => panel.map_or(&[][..], |p| p.group(group)),
            };
        }
    }
    ids
}

fn ids_of<'a>(shown: &Shown<'a>, group: Group) -> &'a [u32] {
    shown.get(group.index()).copied().unwrap_or_default()
}

/// Flatten the groups into rows, folded groups and folders contributing only their header.
/// Only the rows in `shown` appear (a quick filter's); a group without any is left out.
fn build_rows<'a>(
    status: &'a RepoStatus,
    panel: Option<&RepoPanel>,
    shown: &Shown<'_>,
    folded_groups: [bool; 5],
    folded_dirs: &HashSet<(usize, String)>,
) -> Vec<Row<'a>> {
    let mut rows = Vec::new();
    for group in Group::ALL {
        let ids = ids_of(shown, group);
        if ids.is_empty() {
            continue;
        }
        let entries = group.entries(status);
        let at = |i: usize| ids.get(i).and_then(|c| entries.get(*c as usize));
        let checked = panel.map_or(0, |p| {
            ids.iter()
                .filter_map(|c| entries.get(*c as usize))
                .filter(|c| p.is_checked(group, &c.path))
                .count()
        });
        let collapsed = folded_groups.get(group.index()).copied().unwrap_or(false);
        rows.push(Row::Header {
            group,
            count: ids.len(),
            total: panel.map_or(0, |p| p.group(group).len()),
            checked,
            collapsed,
        });
        if collapsed {
            continue;
        }
        let mut stack: Vec<&str> = Vec::new();
        let mut i = 0;
        'files: while let Some(change) = at(i) {
            let path: &str = &change.path;
            while let Some(top) = stack.last() {
                let inside = path.starts_with(top)
                    && path.as_bytes().get(top.len()).is_some_and(|b| *b == b'/');
                if inside {
                    break;
                }
                stack.pop();
            }
            for (pos, _) in path.match_indices('/') {
                let Some(dir) = path.get(..pos) else { continue };
                if stack.last().is_some_and(|top| top.len() >= dir.len()) {
                    continue;
                }
                let mut hi = i;
                while at(hi).is_some_and(|c| {
                    c.path.starts_with(dir)
                        && c.path.as_bytes().get(dir.len()).is_some_and(|b| *b == b'/')
                }) {
                    hi += 1;
                }
                let collapsed = folded_dirs.contains(&(group.index(), dir.to_string()));
                rows.push(Row::Dir {
                    group,
                    path: dir,
                    depth: stack.len(),
                    lo: i,
                    hi,
                    collapsed,
                });
                stack.push(dir);
                if collapsed {
                    i = hi;
                    continue 'files;
                }
            }
            rows.push(Row::File {
                group,
                change,
                depth: stack.len(),
            });
            i += 1;
        }
    }
    rows
}

/// Where a renamed row came from: its old name when it stayed in its folder, else its old
/// path from the repository root (`/LICENSE`), so a move never reads as a rename to itself.
fn rename_source_text(path: &str, from: &str) -> String {
    let folder = |p: &str| p.rsplit_once('/').map_or("", |(dir, _)| dir).to_string();
    if folder(path) == folder(from) {
        last_name(from).to_string()
    } else {
        format!("/{from}")
    }
}

/// Render the pane body. Call only for `PaneKind::Git`.
pub fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) {
    let root = match s.git_panel_target(pane) {
        Target::Repo(root) => root,
        other => {
            empty_state(ui, tokens, &other);
            return;
        }
    };
    let Some(status) = s.git_panel_status(&root) else {
        ui.label(tokens.muted(match s.git_panel_error(&root) {
            Some(e) => format!("Could not read the repository: {e}"),
            None => "Reading the repository…".to_string(),
        }));
        return;
    };

    // Per `Group::index`: the three saved flags, Conflicts never, Ignored until opened.
    let folded_groups = s
        .layout
        .state(pane)
        .map_or([false, false, false, false, true], |state| {
            let [a, b, c] = state.git.collapsed;
            [a, b, c, false, !state.git.ignored_open]
        });
    let pinned = s
        .layout
        .state(pane)
        .is_some_and(|state| state.git.pinned.is_some());
    let mut folded_dirs: HashSet<(usize, String)> = ui
        .data_mut(|d| d.get_temp(folded_id(pane)))
        .unwrap_or_default();

    let filter = s.layout.state(pane).and_then(|st| st.git.filter.clone());
    let filter_focus = s.layout.state(pane).is_some_and(|st| st.git.filter_focus);
    let visible = s.git_panel_visible(&root, filter.as_deref());
    let block = s.git_commit_block(&root);
    let write_block = s.git_write_block(&root);
    let git_missing = s.git_panel.available() == Some(false);
    let console_open = s.console.open;
    let panel = s.git_panel.get(&root);
    let mut message = panel.map(|p| p.message.clone()).unwrap_or_default();
    let message_before = message.clone();
    let mut cmds: Cmds = Vec::new();
    let mut toggled_dirs: Vec<(usize, String)> = Vec::new();
    let repo = root.to_string_lossy().to_string();
    let shown_ids = shown(panel, visible.as_ref());
    let hidden_checked = match (panel, &visible) {
        (Some(p), Some(v)) => p.checked_hidden(&status, v),
        _ => 0,
    };

    let staged_checked = panel.map_or(0, |p| p.checked_paths(true).len());
    let loose_checked = panel.map_or(0, |p| p.checked_paths(false).len());
    let unversioned_checked = panel.map_or(0, |p| {
        let entries = Group::Unversioned.entries(&status);
        p.group(Group::Unversioned)
            .iter()
            .filter_map(|c| entries.get(*c as usize))
            .filter(|c| p.is_checked(Group::Unversioned, &c.path))
            .count()
    });

    let branch_rect = toolbar(
        ui,
        tokens,
        &mut cmds,
        &status,
        pane,
        pinned,
        (staged_checked, loose_checked, unversioned_checked),
        write_block.as_deref(),
        &repo,
    );
    if let (Some(below), Some(p)) = (branch_rect, panel.filter(|p| p.picker)) {
        branch_picker(
            ui,
            tokens,
            p,
            status.branch.as_deref(),
            below,
            &repo,
            &mut cmds,
        );
    }
    if git_missing {
        ui.label(
            RichText::new(
                "git was not found, so changes are read-only. Install git and press Refresh.",
            )
            .color(tokens.warning)
            .font(tokens.font()),
        );
    }
    switch_question(ui, tokens, panel, &repo, &mut cmds);
    stage_ignored_question(ui, tokens, panel, &root, &repo, &mut cmds);
    let mut filter_text = filter.clone();
    let filter_out = filter_text.as_mut().map(|text| {
        let shown_rows: usize = shown_ids.iter().map(|ids| ids.len()).sum();
        crate::quick_filter::bar(
            ui,
            tokens,
            egui::Id::NULL.with(("fm-git-filter", pane)),
            text,
            filter_focus,
            visible.is_some().then_some(shown_rows),
            &crate::quick_filter::Labels {
                hint: "part of a path, or * ? [a-z]",
                tip: "Show only changes whose path matches. Plain text matches anywhere in the \
                      path, folders included; wildcards: * any text (across folders), ? one \
                      character, [a-z] a range; separate alternatives with ;. Checked files \
                      stay checked while hidden.",
            },
        )
    });
    ui.separator();
    let conflicts = panel.map_or(0, |p| p.group(Group::Conflicts).len());
    if conflicts > 0 {
        let text = if conflicts == 1 {
            "1 file has conflicts. Edit it, then stage it to mark it resolved.".to_string()
        } else {
            format!(
                "{conflicts} files have conflicts. Edit them, then stage them to mark them resolved."
            )
        };
        NoticeBanner::new(tokens, tokens.warning, &text).show(ui, |_| {});
    }

    ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
        // In a short pane the message gives up lines (down to one) so the tree keeps two rows.
        // What the box needs besides its lines is measured each frame.
        let line = ui.fonts_mut(|f| f.row_height(&tokens.font()));
        let rest_id = egui::Id::NULL.with(("git-commit-rest", pane));
        let rest = ui
            .data(|d| d.get_temp::<f32>(rest_id))
            .unwrap_or(4.0 * line);
        // Two rows, plus the separator and padding around the tree.
        let tree = 2.0 * tokens.row_height + tokens.padding + 2.0 * ui.spacing().item_spacing.y;
        let room = ui.available_height() - rest - tree;
        let lines = (1..=MESSAGE_LINES)
            .rev()
            .find(|n| f32::from(*n) * line <= room)
            .unwrap_or(1);
        let before = ui.available_height();
        commit_box(
            ui,
            tokens,
            panel,
            &mut message,
            (block.as_deref(), hidden_checked, lines),
            &repo,
            &mut cmds,
        );
        busy_strip(ui, tokens, panel, console_open, &repo, &mut cmds);
        let measured = before - ui.available_height() - f32::from(lines) * line;
        if (measured - rest).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(rest_id, measured));
            ui.ctx().request_repaint();
        }
        ui.separator();
        ui.with_layout(Layout::top_down(Align::Min), |ui| {
            let rows = build_rows(&status, panel, &shown_ids, folded_groups, &folded_dirs);
            let changes = rows.iter().any(|row| match row {
                Row::Header { group, .. } => *group != Group::Ignored,
                _ => false,
            });
            if visible.is_some() && rows.is_empty() {
                ui.add_space(tokens.padding);
                ui.label(tokens.muted("No changes match the filter."));
                return;
            }
            if !changes && visible.is_none() {
                ui.add_space(tokens.padding);
                ui.label(tokens.muted("No changes."));
                if rows.is_empty() {
                    return;
                }
            }
            let row_h = tokens.row_height;
            // Only the room left above the commit box: egui's default minimum (64 px) would
            // run the rows over Amend and the message in a short pane.
            let room = ui.available_height().max(0.0);
            let place = egui::Id::NULL.with(("git-top-row", pane));
            let pitch = row_h + ui.spacing().item_spacing.y;
            let area = egui::ScrollArea::vertical()
                .id_salt(("git-rows", pane))
                .auto_shrink([false, false])
                .min_scrolled_height(0.0)
                .max_height(room);
            let output = crate::scrollkit::keep_top_row(ui, area, place, pitch).show_rows(
                ui,
                row_h,
                rows.len(),
                |ui, range| {
                    for row in rows.get(range).unwrap_or_default() {
                        paint_row(
                            ui,
                            tokens,
                            &status,
                            panel,
                            (&shown_ids, visible.is_some()),
                            row,
                            pane,
                            &repo,
                            &mut cmds,
                            &mut toggled_dirs,
                        );
                    }
                },
            );
            crate::scrollkit::remember_top_row(ui, place, pitch, &output);
        });
    });

    for key in toggled_dirs {
        if !folded_dirs.remove(&key) {
            folded_dirs.insert(key);
        }
    }
    ui.data_mut(|d| d.insert_temp(folded_id(pane), folded_dirs));
    if message != message_before {
        *s.git_panel.message_mut(&root) = message;
    }
    filter_commands(ui, s, pane, filter, filter_text, filter_out);
    for (id, params) in cmds {
        s.dispatch_or_notice(id, &params);
    }
}

/// Dispatch what the filter bar reported, or open the filter when the user types into the
/// focused pane (not into its commit message or a dialog); Esc in the pane clears it.
fn filter_commands(
    ui: &Ui,
    s: &mut Session,
    pane: PaneId,
    before: Option<String>,
    text: Option<String>,
    out: Option<crate::quick_filter::Outcome>,
) {
    if let Some(state) = s.layout.state_mut(pane) {
        state.git.filter_focus = false;
    }
    if let Some(out) = out {
        if out.clear || out.changed || out.back {
            let _ = s.layout.focus_pane(pane);
        }
        if out.clear {
            s.dispatch_or_notice("view.filter.clear", &Value::Null);
            return;
        }
        if out.changed {
            s.dispatch_or_notice("view.filter", &json!({ "text": text.unwrap_or_default() }));
            return;
        }
    }
    let keyboard_free = s.layout.focused() == pane
        && !ui.ctx().text_edit_focused()
        && !crate::dialog_style::dialog_open(ui.ctx());
    if !keyboard_free {
        return;
    }
    if before.is_some() && ui.input(|i| i.key_pressed(egui::Key::Escape)) {
        s.dispatch_or_notice("view.filter.clear", &Value::Null);
        return;
    }
    let typed = crate::quick_filter::typed(ui);
    if typed.is_empty() || (before.is_none() && typed.trim().is_empty()) {
        return;
    }
    let mut text = before.unwrap_or_default();
    text.push_str(&typed);
    s.dispatch_or_notice("view.filter", &json!({"text": text, "focus": true}));
}

/// The question when local changes are in the way of a switch, under the toolbar (a
/// wrapping banner needs a top-down layout).
fn switch_question(
    ui: &mut Ui,
    tokens: &Tokens,
    panel: Option<&RepoPanel>,
    repo: &str,
    cmds: &mut Cmds,
) {
    let Some(Confirm::SwitchStash {
        branch,
        create,
        files,
    }) = panel.and_then(|p| p.confirm.as_ref())
    else {
        return;
    };
    const SHOWN: usize = 5;
    let mut list = files
        .iter()
        .take(SHOWN)
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(", ");
    if files.len() > SHOWN {
        list.push_str(&format!(" and {} more", files.len() - SHOWN));
    }
    let text = format!(
        "Switching to {branch} would overwrite your changes to {list}. Stash them, switch, and put them back on {branch}?"
    );
    NoticeBanner::new(tokens, tokens.warning, &text).show(ui, |ui| {
                if kit::primary(
                    ui,
                    true,
                    Glyph::Swap,
                    "Stash and switch",
                    "Stash your changes (new files too), switch, then put them back. Nothing is discarded; if they conflict, they stay in the stash too.",
                )
                .clicked()
                {
                    cmds.push((
                        "git.switch",
                        json!({"repo": repo, "branch": branch, "create": create, "stash": true}),
                    ));
                }
                if kit::cancel(ui, "Cancel", "Stay on this branch").clicked() {
                    cmds.push(("git.dismiss", json!({"repo": repo})));
                }
            });
}

/// The question when ignored files are about to be staged: which rule ignores each, why
/// git leaves such files out, and Stage anyway (`git add -f`) or Cancel.
fn stage_ignored_question(
    ui: &mut Ui,
    tokens: &Tokens,
    panel: Option<&RepoPanel>,
    root: &std::path::Path,
    repo: &str,
    cmds: &mut Cmds,
) {
    let Some(Confirm::StageIgnored { paths, ignored }) = panel.and_then(|p| p.confirm.as_ref())
    else {
        return;
    };
    let text = stage_ignored_text(root, paths.len(), ignored);
    NoticeBanner::new(tokens, tokens.warning, &text).show(ui, |ui| {
        if kit::primary(
            ui,
            true,
            Glyph::Plus,
            "Stage anyway",
            "Stage them although they are ignored (git add -f)",
        )
        .clicked()
        {
            cmds.push((
                "git.stage",
                json!({"repo": repo, "paths": paths, "force": true}),
            ));
        }
        if kit::cancel(ui, "Cancel", "Leave them unstaged").clicked() {
            cmds.push(("git.dismiss", json!({"repo": repo})));
        }
    });
}

/// The words of [`stage_ignored_question`]: `total` paths are about to be staged, `ignored`
/// of them are ignored.
fn stage_ignored_text(root: &std::path::Path, total: usize, ignored: &[IgnoredPath]) -> String {
    const SHOWN: usize = 3;
    let why = |item: &IgnoredPath| match &item.rule {
        Some(rule) => match rule_source(root, rule) {
            Some(file) => format!("the rule {} in {file} (line {})", rule.pattern, rule.line),
            None => format!("the rule {}", rule.pattern),
        },
        None => "one of its ignore rules".to_string(),
    };
    let name = |item: &IgnoredPath| {
        if item.folder {
            format!("{}/", item.path)
        } else {
            item.path.clone()
        }
    };
    let mut text = match ignored {
        [one] => format!("Git ignores {}: {}.", name(one), why(one)),
        many => {
            let mut list: Vec<String> = many
                .iter()
                .take(SHOWN)
                .map(|item| format!("{}: {}", name(item), why(item)))
                .collect();
            if many.len() > SHOWN {
                list.push(format!("{} more", many.len() - SHOWN));
            }
            format!(
                "Git ignores {} of these files ({}).",
                many.len(),
                list.join("; ")
            )
        }
    };
    text.push_str(
        " Ignored files are left out on purpose, such as local settings, build output or secrets.",
    );
    if ignored.iter().any(|item| item.folder) {
        text.push_str(" Staging an ignored folder stages everything inside it.");
    }
    let others = total.saturating_sub(ignored.len());
    if others > 0 {
        text.push_str(&format!(
            " The other {} checked are staged with them.",
            if others == 1 {
                "file".to_string()
            } else {
                format!("{others} files")
            }
        ));
    }
    text.push_str(if ignored.len() == 1 {
        " Stage it anyway?"
    } else {
        " Stage them anyway?"
    });
    text
}

/// The branch picker under the branch button: picking a branch switches to it, the
/// "New branch" row creates one at HEAD.
fn branch_picker(
    ui: &mut Ui,
    tokens: &Tokens,
    panel: &RepoPanel,
    current: Option<&str>,
    below: Rect,
    repo: &str,
    cmds: &mut Cmds,
) {
    use crate::ref_picker::{Picked, Picker};
    let shown = Picker {
        salt: egui::Id::NULL.with(("git-branch-picker", repo)),
        below,
        hint: "Search branches or type a new branch name",
        refs: panel.refs.as_deref(),
        error: panel.refs_error.as_deref(),
        selected: current.unwrap_or(""),
        head: false,
        tags: false,
        new_branch: true,
        row_tip: "Switch to this branch",
        from: current,
    }
    .show(ui, tokens);
    match shown.picked {
        Some(Picked::Name(name) | Picked::Typed(name)) => {
            cmds.push(("git.switch", json!({"repo": repo, "branch": name})));
        }
        Some(Picked::NewBranch(name)) => {
            cmds.push((
                "git.switch",
                json!({"repo": repo, "branch": name, "create": true}),
            ));
        }
        Some(Picked::Head) | None => {}
    }
    if shown.close {
        cmds.push(("git.branches", json!({"repo": repo, "open": false})));
    }
}

fn empty_state(ui: &mut Ui, tokens: &Tokens, target: &Target) {
    let text = match target {
        Target::Disabled => "Git is switched off in Preferences.",
        Target::NoFolder => "Open a folder in a Files pane to see its Git changes.",
        Target::Remote => "Git changes are only shown for folders on this computer.",
        Target::Pending => "Looking for a repository…",
        Target::NotRepo => "This folder is not in a Git repository.",
        Target::Repo(_) => return,
    };
    ui.add_space(tokens.padding);
    ui.label(tokens.muted(text));
}

/// The branch name as a button that opens the branch picker (`git.branches`); disabled,
/// with the reason, while switching cannot run. Right-click copies the name.
fn branch_button(
    ui: &mut Ui,
    tokens: &Tokens,
    cmds: &mut Cmds,
    status: &RepoStatus,
    branch: &str,
    write_block: Option<&str>,
    repo: &str,
) -> Rect {
    let block = write_block.map(str::to_string).or_else(|| {
        status
            .state
            .label()
            .map(|l| format!("Cannot switch branch: {l}"))
    });
    let icon = ui.spacing().interact_size.y;
    let room = (ui.available_width() - icon).max(24.0);
    let text =
        egui::WidgetText::from(RichText::new(format!("      {branch}   ")).font(tokens.font()))
            .into_galley(
                ui,
                Some(egui::TextWrapMode::Extend),
                f32::INFINITY,
                egui::TextStyle::Button,
            )
            .size()
            .x;
    let width = (text + ui.spacing().button_padding.x * 2.0).min(room + icon);
    let button = ui
        .add_enabled(
            block.is_none(),
            egui::Button::new(
                RichText::new(format!("      {branch}"))
                    .color(tokens.accent_text)
                    .font(tokens.font()),
            )
            .truncate()
            .right_text("   ")
            .min_size(vec2(width, 0.0)),
        )
        .on_hover_text(format!("{branch}\nSwitch to another branch or create one"))
        .on_disabled_hover_text(format!("{branch}\n{}", block.as_deref().unwrap_or("")));
    let enabled = block.is_none();
    button.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, format!("Branch {branch}")));
    let color = ui.style().interact(&button).fg_stroke.color;
    let c = pos2(
        button.rect.left() + ui.spacing().button_padding.x + icon * 0.35,
        button.rect.center().y,
    );
    crate::pane_switcher::paint_kind(ui.painter(), fm_layout::PaneKind::Git, c, icon * 0.6, color);
    crate::pane::paint_dropdown_triangle(ui, &button);
    if button.clicked() {
        cmds.push(("git.branches", json!({"repo": repo})));
    }
    button.context_menu(|ui| {
        if ui.button("Copy branch name").clicked() {
            ui.ctx().copy_text(branch.to_string());
            ui.close();
        }
    });
    button.rect
}

#[allow(clippy::too_many_arguments)]
fn toolbar(
    ui: &mut Ui,
    tokens: &Tokens,
    cmds: &mut Cmds,
    status: &RepoStatus,
    pane: PaneId,
    pinned: bool,
    (staged_checked, loose_checked, unversioned_checked): (usize, usize, usize),
    write_block: Option<&str>,
    repo: &str,
) -> Option<Rect> {
    let mut branch_rect = None;
    ui.horizontal(|ui| {
        let branch = status.branch.as_deref().unwrap_or("(no branch)");
        let state = status.state.label();
        let changed = format!("{} changed", status.changed());
        let font = tokens.font();
        let text_w = |text: &str| {
            ui.painter()
                .layout_no_wrap(text.to_owned(), font.clone(), tokens.accent_text)
                .size()
                .x
        };
        let gap = ui.spacing().item_spacing.x;
        // Room the icons, the state and the count keep, so a long branch name shrinks instead.
        let reserved = 3.0 * (ui.spacing().interact_size.y.max(24.0) + gap)
            + text_w(&changed)
            + state.map_or(0.0, |t| text_w(t) + gap)
            + 2.0 * gap;
        let room = (ui.available_width() - reserved).max(24.0);
        ui.allocate_ui_with_layout(
            vec2(room, ui.spacing().interact_size.y),
            Layout::left_to_right(Align::Center),
            |ui| {
                branch_rect = Some(branch_button(
                    ui,
                    tokens,
                    cmds,
                    status,
                    branch,
                    write_block,
                    repo,
                ));
            },
        );
        if let Some(state) = state {
            ui.label(
                RichText::new(state)
                    .color(tokens.warning)
                    .font(tokens.font()),
            );
        }
        ui.label(tokens.muted(changed));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit::icon_only(ui, true, Glyph::Refresh, "Refresh the changes").clicked() {
                cmds.push(("git.refresh", json!({})));
            }
            // Upright pin: pinned to this repository; tilted pin: follows the Files panes.
            let (name, tip) = if pinned {
                (
                    "Pinned to this repository",
                    "Pinned to this repository. Click to follow the Files panes again",
                )
            } else {
                (
                    "Follows the Files panes",
                    "Follows the folder in the Files panes. Click to pin this repository",
                )
            };
            if kit::pin(ui, true, pinned, name, tip).clicked() {
                cmds.push(("git.pin", json!({"pane": pane})));
            }
        });
    });
    // Wraps in a narrow pane rather than pushing the pane wider than its room.
    ui.horizontal_wrapped(|ui| {
        let idle = write_block.is_none();
        let blocked = write_block.unwrap_or("");
        let add_tip = if !idle {
            blocked
        } else if unversioned_checked == 0 {
            "Tick files under Unversioned Files first"
        } else {
            "Put the ticked unversioned files under version control without staging them: they move to Changes"
        };
        if kit::button_enabled(
            ui,
            idle && unversioned_checked > 0,
            Glyph::Eye,
            "Add",
            add_tip,
        )
        .clicked()
        {
            cmds.push(("git.add", json!({"repo": repo})));
        }
        let ignore_tip = if !idle {
            blocked
        } else if unversioned_checked == 0 {
            "Tick files under Unversioned Files first"
        } else {
            "Add the ticked unversioned files to the nearest .gitignore so git stops listing them"
        };
        if kit::button_enabled(
            ui,
            idle && unversioned_checked > 0,
            Glyph::Cross,
            "Ignore",
            ignore_tip,
        )
        .clicked()
        {
            cmds.push(("git.ignore", json!({"repo": repo})));
        }
        let stage_tip = if !idle {
            blocked
        } else if loose_checked == 0 {
            "Tick files under Changes or Unversioned Files first"
        } else {
            "Stage the ticked files so they are part of the next commit"
        };
        if kit::button_enabled(
            ui,
            idle && loose_checked > 0,
            Glyph::Plus,
            "Stage",
            stage_tip,
        )
        .clicked()
        {
            cmds.push(("git.stage", json!({"repo": repo})));
        }
        let unstage_tip = if !idle {
            blocked
        } else if staged_checked == 0 {
            "Tick files under Staged first"
        } else {
            "Take the ticked files out of the next commit; their edits stay"
        };
        if kit::button_enabled(
            ui,
            idle && staged_checked > 0,
            Glyph::Minus,
            "Unstage",
            unstage_tip,
        )
        .clicked()
        {
            cmds.push(("git.unstage", json!({"repo": repo})));
        }
        let any = staged_checked + loose_checked > 0;
        let rollback_tip = if !idle {
            blocked
        } else if !any {
            "Tick the files to discard first"
        } else {
            "Discard the changes of the ticked files (asks first)"
        };
        if kit::danger(ui, idle && any, Glyph::Restore, "Roll Back", rollback_tip).clicked() {
            cmds.push(("git.rollback", json!({"repo": repo})));
        }
    });
    branch_rect
}

fn busy_strip(
    ui: &mut Ui,
    tokens: &Tokens,
    panel: Option<&RepoPanel>,
    console_open: bool,
    repo: &str,
    cmds: &mut Cmds,
) {
    let Some(panel) = panel else {
        return;
    };
    let Some(op) = panel.busy else {
        return;
    };
    ui.ctx().request_repaint_after(Duration::from_millis(500));
    // Bottom-up: the live line first, so it sits under the header row.
    let live = panel.live_line();
    let shown = live
        .clone()
        .unwrap_or_else(|| "Waiting for output…".to_string());
    let line = ui.add(
        egui::Label::new(
            RichText::new(shown)
                .font(FontId::monospace(tokens.font_size * 0.9))
                .color(tokens.text_muted),
        )
        .truncate(),
    );
    if let Some(full) = live {
        line.on_hover_text(full);
    }
    ui.horizontal(|ui| {
        let size = ui.text_style_height(&egui::TextStyle::Body);
        ui.add(crate::spinner::Spinner::new().size(size));
        let secs = panel.busy_since.map_or(0, |t| t.elapsed().as_secs());
        let what = if panel.cancelling {
            "Cancelling".to_string()
        } else {
            op.label().to_string()
        };
        ui.label(
            RichText::new(format!("{what}… {}:{:02}", secs / 60, secs % 60))
                .color(tokens.text)
                .font(tokens.font()),
        );
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if kit::danger(
                ui,
                !panel.cancelling,
                Glyph::Cross,
                "Cancel",
                "Stop git and the hooks it started; nothing is committed or pushed",
            )
            .clicked()
            {
                cmds.push(("git.cancel", json!({"repo": repo})));
            }
            if !console_open
                && kit::button(
                    ui,
                    Glyph::Info,
                    "Output",
                    "Show everything git and its hooks print, in the Console",
                )
                .clicked()
            {
                cmds.push(("console.toggle", Value::Null));
            }
        });
    });
}

#[allow(clippy::too_many_arguments)]
/// The commit area's note while a quick filter hides checked files.
fn hidden_note(n: usize) -> String {
    if n == 1 {
        "1 checked file is hidden by the filter".to_string()
    } else {
        format!("{n} checked files are hidden by the filter")
    }
}

/// Lines of the commit message when the pane has room.
const MESSAGE_LINES: u8 = 4;

fn commit_box(
    ui: &mut Ui,
    tokens: &Tokens,
    panel: Option<&RepoPanel>,
    message: &mut String,
    // Why Commit is off, if it is; checked files the quick filter hides; message lines.
    (block, hidden_checked, lines): (Option<&str>, usize, u8),
    repo: &str,
    cmds: &mut Cmds,
) {
    let busy = panel.and_then(|p| p.busy);
    // Bottom-up: the first widget added sits at the very bottom.
    ui.horizontal(|ui| {
        let tip = |what: &str| block.map_or(what.to_string(), str::to_string);
        let ready = block.is_none();
        if kit::primary(
            ui,
            ready,
            Glyph::Check,
            "Commit",
            &tip("Commit the staged changes with this message"),
        )
        .clicked()
        {
            cmds.push(("git.commit", json!({"repo": repo})));
        }
        if kit::button_enabled(
            ui,
            ready,
            Glyph::Up,
            "Commit and Push",
            &tip("Commit, then push the branch (never forced)"),
        )
        .clicked()
        {
            cmds.push(("git.commit_push", json!({"repo": repo})));
        }
    });
    if hidden_checked > 0 {
        // Above the buttons: what a commit includes that the filter does not show.
        ui.label(tokens.muted(hidden_note(hidden_checked)));
    }
    let edit = egui::TextEdit::multiline(message)
        .hint_text("Commit message")
        .desired_rows(usize::from(lines))
        .desired_width(f32::INFINITY)
        .font(tokens.font());
    let response = ui.add_enabled(busy.is_none(), edit);
    response.widget_info(|| WidgetInfo::labeled(Role::MultilineTextInput, true, "Commit message"));
    if response.has_focus()
        && block.is_none()
        && ui.input(|i| i.modifiers.command && i.key_pressed(egui::Key::Enter))
    {
        cmds.push(("git.commit", json!({"repo": repo})));
    }
    let amend = panel.is_some_and(|p| p.amend);
    let mut ticked = amend;
    let amend_box = ui.add_enabled(
        busy.is_none(),
        egui::Checkbox::new(&mut ticked, "Amend last commit"),
    );
    if amend_box.changed() {
        cmds.push(("git.amend", json!({"repo": repo, "on": ticked})));
    }
    if amend && panel.is_some_and(|p| p.head_pushed) {
        ui.label(
            RichText::new("That commit was already pushed. Amending it would need a force push, which is never done here.")
                .color(tokens.warning)
                .font(tokens.font()),
        );
    }
    notices(ui, tokens, panel, repo, cmds);
}

fn notices(ui: &mut Ui, tokens: &Tokens, panel: Option<&RepoPanel>, repo: &str, cmds: &mut Cmds) {
    let Some(panel) = panel else { return };
    match &panel.confirm {
        Some(Confirm::Rollback(paths)) => {
            let text = format!(
                "Discard the changes to {} file{}? New files go to the trash.",
                paths.len(),
                if paths.len() == 1 { "" } else { "s" }
            );
            NoticeBanner::new(tokens, tokens.error, &text).show(ui, |ui| {
                if kit::danger(
                    ui,
                    true,
                    Glyph::Check,
                    "Discard",
                    "Yes, discard these changes; edits are lost",
                )
                .clicked()
                {
                    cmds.push((
                        "git.rollback",
                        json!({"repo": repo, "paths": paths, "confirm": true}),
                    ));
                }
                if kit::cancel(ui, "Cancel", "Keep the changes").clicked() {
                    cmds.push(("git.dismiss", json!({"repo": repo})));
                }
            });
        }
        Some(Confirm::Upstream { remote, branch }) => {
            let text = format!("{branch} is not on {remote} yet. Push it and track it there?");
            NoticeBanner::new(tokens, tokens.warning, &text).show(ui, |ui| {
                if kit::primary(
                    ui,
                    true,
                    Glyph::Up,
                    "Push",
                    "Create the branch on the remote and push",
                )
                .clicked()
                {
                    cmds.push(("git.push", json!({"repo": repo, "set_upstream": true})));
                }
                if kit::cancel(ui, "Cancel", "Do not push").clicked() {
                    cmds.push(("git.dismiss", json!({"repo": repo})));
                }
            });
        }
        // Shown under the toolbar instead (`switch_question`, `stage_ignored_question`).
        Some(Confirm::SwitchStash { .. } | Confirm::StageIgnored { .. }) => return,
        None => {}
    }
    if let Some(outcome) = &panel.outcome {
        message_bar(ui, tokens, outcome, repo, cmds);
    }
}

/// How long a result stays visible; failures linger so the text can be read.
fn shown_for(ok: bool) -> Duration {
    Duration::from_secs(if ok { 3 } else { 8 })
}

/// One tinted line with the last result, gone after a few seconds. Clicking it dismisses it
/// at once; the full text is in the tooltip and the Console.
fn message_bar(ui: &mut Ui, tokens: &Tokens, outcome: &Outcome, repo: &str, cmds: &mut Cmds) {
    let left = shown_for(outcome.ok).saturating_sub(outcome.at.elapsed());
    if left.is_zero() {
        return;
    }
    ui.ctx().request_repaint_after(left);
    let color = if outcome.ok {
        tokens.success
    } else {
        tokens.error
    };
    let first = outcome.text.lines().next().unwrap_or_default();
    let response = NoticeBanner::new(tokens, color, first)
        .one_line()
        .clickable()
        .tooltip(format!("{}\n\nClick to hide", outcome.text))
        .show(ui, |_| {});
    if response.clicked() {
        cmds.push(("git.dismiss", json!({"repo": repo})));
    }
}

fn tri_box(
    ui: &mut Ui,
    tokens: &Tokens,
    rect: Rect,
    id: egui::Id,
    state: Tri,
    name: &str,
) -> egui::Response {
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            Role::CheckBox,
            true,
            state == Tri::All,
            format!("Select {name}"),
        )
    });
    let side = (rect.height().min(tokens.row_unit()) * 0.66).min(rect.width());
    let square = Rect::from_center_size(rect.center(), vec2(side, side));
    let painter = ui.painter();
    let on = state != Tri::None;
    painter.rect(
        square,
        2.0,
        if on { tokens.accent } else { tokens.panel },
        Stroke::new(
            1.0,
            if response.hovered() {
                tokens.accent
            } else {
                tokens.text_muted
            },
        ),
        egui::StrokeKind::Inside,
    );
    if on {
        let glyph = if state == Tri::All {
            Glyph::Check
        } else {
            Glyph::Minus
        };
        kit::paint(painter, glyph, square.center(), side * 0.8, tokens.bg);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &mut Ui,
    tokens: &Tokens,
    status: &RepoStatus,
    panel: Option<&RepoPanel>,
    (shown_ids, filtering): (&Shown<'_>, bool),
    row: &Row<'_>,
    pane: PaneId,
    repo: &str,
    cmds: &mut Cmds,
    toggled_dirs: &mut Vec<(usize, String)>,
) {
    let row_h = tokens.row_height;
    let indent = tokens.row_unit() * 0.9;
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), row_h), Sense::click());
    let (group, depth, key) = match row {
        Row::Header { group, .. } => (*group, 0, group.key().to_string()),
        Row::Dir {
            group, path, depth, ..
        } => (*group, *depth + 1, format!("{}/{path}", group.key())),
        Row::File {
            group,
            change,
            depth,
        } => (
            *group,
            *depth + 1,
            format!("{}/{}", group.key(), change.path),
        ),
    };
    let selected = matches!(row, Row::File { group, change, .. }
        if panel.and_then(|p| p.selected.as_ref())
            .is_some_and(|(staged, path)| *staged == group.is_staged() && **path == *change.path));
    if selected {
        ui.painter().rect_filled(rect, 0.0, tokens.selection_bg);
    } else if resp.hovered() || resp.contains_pointer() {
        ui.painter().rect_filled(rect, 0.0, tokens.hover_bg);
    }
    let fg = if selected {
        tokens.selection_text
    } else {
        tokens.text
    };
    let x = rect.left() + 4.0 + depth as f32 * indent;
    let arrow_rect = Rect::from_min_size(pos2(x, rect.top()), vec2(indent, row_h));
    let box_rect = Rect::from_min_size(pos2(x + indent, rect.top()), vec2(row_h, row_h));
    let label_x = box_rect.right() + 4.0;
    let box_id = ui.scope_id().with(("git-box", pane, &key));

    let fold_arrow = |ui: &Ui, collapsed: bool| {
        let c = arrow_rect.center();
        let r = tokens.row_unit() * 0.16;
        let points = if collapsed {
            vec![
                pos2(c.x - r, c.y - r * 1.4),
                pos2(c.x + r * 1.2, c.y),
                pos2(c.x - r, c.y + r * 1.4),
            ]
        } else {
            vec![
                pos2(c.x - r * 1.4, c.y - r),
                pos2(c.x + r * 1.4, c.y - r),
                pos2(c.x, c.y + r * 1.2),
            ]
        };
        ui.painter()
            .add(egui::Shape::convex_polygon(points, fg, Stroke::NONE));
    };
    let text_at = |ui: &Ui, x: f32, text: &str, color: egui::Color32| {
        ui.painter().text(
            pos2(x, rect.center().y),
            Align2::LEFT_CENTER,
            text,
            tokens.font(),
            color,
        )
    };
    let in_arrow = |r: &egui::Response| {
        r.interact_pointer_pos()
            .is_some_and(|p| arrow_rect.contains(p))
    };
    // The rows on screen: a checkbox counts and toggles only these (the quick filter's).
    let ids = ids_of(shown_ids, group);
    let entries = group.entries(status);
    let checked_in = |lo: usize, hi: usize| {
        let mut paths = Vec::new();
        let mut checked = 0;
        for change in ids
            .get(lo..hi)
            .unwrap_or_default()
            .iter()
            .filter_map(|c| entries.get(*c as usize))
        {
            paths.push(change.path.to_string());
            if panel.is_some_and(|p| p.is_checked(group, &change.path)) {
                checked += 1;
            }
        }
        (paths, checked)
    };

    match row {
        Row::Header {
            count,
            total,
            checked,
            collapsed,
            ..
        } => {
            // While filtering, the header (and its accessible name) says how many match.
            let counted = if filtering {
                format!("{count} of {total}")
            } else {
                format!("{count}")
            };
            let name = if filtering {
                format!("{}, {counted}", group.label())
            } else {
                group.label().to_string()
            };
            resp.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, &name));
            fold_arrow(ui, *collapsed);
            let state = Tri::of(*checked, *count);
            let bx = tri_box(ui, tokens, box_rect, box_id, state, group.label());
            let end = text_at(ui, label_x, group.label(), fg).right();
            text_at(ui, end + 8.0, &counted, tokens.text_muted);
            if bx.clicked() {
                let paths: Vec<String> = ids
                    .iter()
                    .filter_map(|c| entries.get(*c as usize))
                    .map(|c| c.path.to_string())
                    .collect();
                cmds.push((
                    "git.check",
                    json!({"repo": repo, "group": group.key(), "paths": paths, "on": state != Tri::All}),
                ));
            } else if resp.clicked() && group != Group::Conflicts {
                cmds.push(("git.collapse", json!({"group": group.key(), "pane": pane})));
            }
        }
        Row::Dir {
            path,
            lo,
            hi,
            collapsed,
            ..
        } => {
            resp.widget_info(|| WidgetInfo::labeled(Role::TreeItem, true, *path));
            fold_arrow(ui, *collapsed);
            let (paths, checked) = checked_in(*lo, *hi);
            let state = Tri::of(checked, paths.len());
            let bx = tri_box(ui, tokens, box_rect, box_id, state, path);
            let name = format!("{}/", last_name(path));
            text_at(ui, label_x, &name, fg);
            let add = if group == Group::Unversioned {
                paths.as_slice()
            } else {
                &[]
            };
            row_menu(&resp, repo, path, add, cmds);
            let reveal = reveal_button(ui, tokens, rect, box_id, false);
            if bx.clicked() {
                cmds.push((
                    "git.check",
                    json!({"repo": repo, "group": group.key(), "paths": paths, "on": state != Tri::All}),
                ));
            } else if reveal {
                cmds.push(("git.reveal", json!({"repo": repo, "path": *path})));
            } else if resp.clicked() {
                toggled_dirs.push((group.index(), path.to_string()));
            }
        }
        Row::File { change, .. } => {
            resp.widget_info(|| {
                WidgetInfo::selected(Role::TreeItem, true, selected, change.path.to_string())
            });
            let on = panel.is_some_and(|p| p.is_checked(group, &change.path));
            let bx = tri_box(
                ui,
                tokens,
                box_rect,
                box_id,
                if on { Tri::All } else { Tri::None },
                &change.path,
            );
            let mark = if group.is_staged() {
                change.staged
            } else {
                change.unstaged
            };
            let mut x = label_x;
            if let Some(mark) = mark {
                text_at(ui, x, &mark.letter().to_string(), tokens.git(mark));
                x += tokens.font_size * 1.4;
            }
            let name = if change.folder {
                format!("{}/", last_name(&change.path))
            } else {
                last_name(&change.path).to_string()
            };
            let tint = match mark {
                Some(Mark::Untracked) | None => fg,
                Some(m) if !selected => tokens.git(m),
                Some(_) => fg,
            };
            let end = text_at(ui, x, &name, tint).right();
            if let Some(from) = &change.from {
                text_at(
                    ui,
                    end + 8.0,
                    &format!("← {}", rename_source_text(&change.path, from)),
                    tokens.text_muted,
                );
            }
            let rule = (group == Group::Ignored)
                .then(|| status.ignore_rule(&change.path))
                .flatten()
                .map(|rule| rule_text(&status.root, rule));
            if let Some(rule) = &rule {
                text_at(ui, end + 12.0, rule, tokens.text_muted);
            }
            let add = if group == Group::Unversioned {
                vec![change.path.to_string()]
            } else {
                Vec::new()
            };
            row_menu(&resp, repo, &change.path, &add, cmds);
            let reveal = reveal_button(ui, tokens, rect, box_id, selected);
            if bx.clicked() {
                cmds.push((
                    "git.check",
                    json!({"repo": repo, "group": group.key(), "paths": [change.path.to_string()], "on": !on}),
                ));
            } else if reveal || resp.double_clicked() {
                cmds.push((
                    "git.reveal",
                    json!({"repo": repo, "path": change.path.to_string()}),
                ));
            } else if (resp.clicked() && !in_arrow(&resp)) || resp.secondary_clicked() {
                cmds.push((
                    "git.select",
                    json!({"repo": repo, "group": group.key(), "path": change.path.to_string()}),
                ));
            }
            resp.on_hover_text(match (mark, &rule) {
                (Some(_), Some(rule)) => format!("Ignored by {rule} · {}", change.path),
                (Some(m), None) => format!("{} · {}", crate::git_marks::describe(m), change.path),
                (None, _) => change.path.to_string(),
            });
        }
    }
}

/// The "Show in Files" button at the end of a file or folder row, shown while the row is
/// hovered or selected. True when it was clicked.
fn reveal_button(ui: &mut Ui, tokens: &Tokens, row: Rect, id: egui::Id, selected: bool) -> bool {
    if !selected && !ui.rect_contains_pointer(row) {
        return false;
    }
    let side = row.height();
    let at = Rect::from_min_size(pos2(row.right() - side - 4.0, row.top()), vec2(side, side));
    let resp = ui.interact(at, id.with("reveal"), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Show in Files"));
    let color = if resp.hovered() {
        tokens.accent
    } else if selected {
        tokens.selection_text
    } else {
        tokens.text_muted
    };
    kit::paint(ui.painter(), Glyph::Folder, at.center(), side * 0.7, color);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text("Show in Files (double-click the row)")
        .clicked()
}

/// The right-click menu of a file or folder row: jump to it, or copy how to reach it.
/// `add` holds the unversioned files the row stands for (empty when it is not unversioned).
fn row_menu(resp: &egui::Response, repo: &str, path: &str, add: &[String], cmds: &mut Cmds) {
    let full = std::path::Path::new(repo)
        .join(path.trim_end_matches('/'))
        .to_string_lossy()
        .to_string();
    resp.context_menu(|ui| {
        let mut item = |ui: &mut Ui, label: &str, tip: &str, cmd: (&'static str, Value)| {
            if ui.button(label).on_hover_text(tip).clicked() {
                cmds.push(cmd);
                ui.close();
            }
        };
        item(
            ui,
            "Show in Files",
            "Open its folder in the Files pane and select it",
            ("git.reveal", json!({"repo": repo, "path": path})),
        );
        if !add.is_empty() {
            item(
                ui,
                "Add to Git",
                "Put it under version control without staging it: it moves to Changes",
                ("git.add", json!({"repo": repo, "paths": add})),
            );
            item(
                ui,
                "Add to .gitignore",
                "Add a rule for it to the nearest .gitignore so git stops listing it",
                ("git.ignore", json!({"repo": repo, "paths": [path]})),
            );
        }
        ui.separator();
        item(
            ui,
            "Copy Name",
            "Copy the file or folder name",
            ("file.copy_name", json!({"sources": [full]})),
        );
        item(
            ui,
            "Copy Relative Path",
            "Copy the path from the repository root, as git names it",
            ("git.copy_path", json!({"repo": repo, "path": path})),
        );
        item(
            ui,
            "Copy Full Path",
            "Copy the full path on this computer",
            ("file.copy_path", json!({"sources": [full]})),
        );
    });
}

#[cfg(test)]
mod tests {
    use super::rename_source_text;

    #[test]
    fn a_rename_shows_the_old_name_and_a_move_its_path_from_the_root() {
        assert_eq!(rename_source_text("src/new.rs", "src/old.rs"), "old.rs");
        assert_eq!(rename_source_text("b.txt", "a.txt"), "a.txt");
        assert_eq!(rename_source_text("docs/LICENSE", "LICENSE"), "/LICENSE");
        assert_eq!(
            rename_source_text("LICENSE", "docs/LICENSE"),
            "/docs/LICENSE"
        );
    }
}
