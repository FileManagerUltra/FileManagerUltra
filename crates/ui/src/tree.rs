//! Lazy file tree: children are read from the engine's [`fm_engine::DirCache`]
//! for expanded nodes only. Expand/collapse mutates the pane's [`fm_layout::TreeState`]
//! (pure view state); opening an entry is returned to the caller, which dispatches
//! `nav.open`.

use egui::{Key, Ui};
use fm_engine::{DirState, Session};
use fm_layout::PaneId;
use fm_vfs::VfsUri;

use crate::theme::Tokens;

/// Hard cap on rendered rows: a hostile tree (many expanded huge dirs) must not
/// blow the frame budget.
const MAX_ROWS: usize = 10_000;

#[derive(Clone, Debug, PartialEq)]
enum RowState {
    Ready,
    Loading,
    Failed,
}

#[derive(Clone, Debug)]
struct Row {
    uri: VfsUri,
    name: String,
    depth: usize,
    is_dir: bool,
    expanded: bool,
    state: RowState,
    /// The row this one hangs under (an archive's root hangs under its file's folder).
    parent: Option<VfsUri>,
    /// For an archive's root: the archive file it stands for.
    container: Option<VfsUri>,
}

/// One pending row of the walk.
struct Pending {
    name: String,
    uri: VfsUri,
    depth: usize,
    parent: Option<VfsUri>,
    container: Option<VfsUri>,
}

/// Flatten the expanded portion of the tree, reading only from the cache.
///
/// Depth-first **pre-order**: a directory's children are emitted immediately
/// after the directory itself, so the flat list nests exactly like the tree.
/// An explicit stack (never recursion) keeps deeply nested trees off the call
/// stack and bounds the walk by [`MAX_ROWS`].
fn root_label(s: &Session, root: &VfsUri) -> String {
    if root.scheme() == fm_vfs::Scheme::Mtp {
        s.volumes
            .phone_name(root)
            .unwrap_or_else(|| "Phone".to_string())
    } else if root.scheme() == fm_vfs::Scheme::Network {
        "Network".to_string()
    } else if root.scheme() == fm_vfs::Scheme::Servers {
        "Servers".to_string()
    } else if root.is_drive_list() {
        "This PC".to_string()
    } else {
        root.file_name().unwrap_or("/").to_string()
    }
}

fn collect_rows(s: &Session, pane: PaneId, root: &VfsUri) -> Vec<Row> {
    let open = s
        .layout
        .state(pane)
        .map(|p| fm_engine::archive_cmds::open_containers(&p.location))
        .unwrap_or_default();
    let expanded = |uri: &VfsUri| {
        s.layout
            .state(pane)
            .is_some_and(|state| state.tree.is_expanded(uri))
    };
    let mut rows: Vec<Row> = Vec::new();
    // Children are pushed in reverse so the LIFO pop visits siblings in sorted order,
    // each one before its own children.
    let mut stack = vec![Pending {
        name: root_label(s, root),
        uri: root.clone(),
        depth: 0,
        parent: None,
        container: None,
    }];
    while let Some(Pending {
        name,
        uri,
        depth,
        parent,
        container,
    }) = stack.pop()
    {
        if rows.len() >= MAX_ROWS {
            break;
        }
        // The root is always expanded (see `TreeState::new`); every other node
        // only once the user expanded it.
        let is_expanded = depth == 0 || expanded(&uri);
        let dir_state = s.dirs.state(&uri);
        let state = match dir_state {
            DirState::Ready { .. } => RowState::Ready,
            DirState::Failed { .. } => RowState::Failed,
            DirState::Loading { .. } => RowState::Loading,
            // Never read: an expanded node is waiting on its first read, a
            // collapsed one is just a plain arrow.
            DirState::Absent if is_expanded => RowState::Loading,
            DirState::Absent => RowState::Ready,
        };
        rows.push(Row {
            uri: uri.clone(),
            name,
            depth,
            is_dir: true,
            expanded: is_expanded,
            state,
            parent,
            container,
        });
        if !is_expanded {
            continue;
        }
        let DirState::Ready { entries, .. } = dir_state else {
            continue;
        };
        // Folders and the archives opened this session (until closed), which expand like
        // folders; other archive files stay out of the tree.
        // Preferences can show every archive file instead.
        let archive = |e: &fm_vfs::Entry| {
            e.is_file()
                && (open.contains(&e.uri)
                    || s.archives.is_opened(&e.uri)
                    || s.prefs.archives_in_tree
                        && s.prefs.archives_browse
                        && fm_engine::archive_cmds::is_archive_name(&e.name)
                        // A split archive shows once, as its first part.
                        && !fm_engine::archive_cmds::is_later_part(&e.name))
        };
        let mut children: Vec<&fm_vfs::Entry> = entries
            .iter()
            .filter(|e| e.is_dir_like() || archive(e))
            .filter(|e| s.show_hidden || !fm_engine::is_hidden(e))
            .collect();
        // Archives sort among the folders by name, so they are found where expected.
        children.sort_by_key(|e| e.name.to_lowercase());
        for e in children.into_iter().rev() {
            if rows.len() + stack.len() >= MAX_ROWS {
                break;
            }
            let (child, container) = if archive(e) {
                match fm_engine::archive_cmds::tree_root(&e.uri) {
                    Some(root) => (root, Some(e.uri.clone())),
                    None => continue,
                }
            } else {
                (e.uri.clone(), None)
            };
            stack.push(Pending {
                name: e.display_name().to_string(),
                uri: child,
                depth: depth + 1,
                parent: Some(uri.clone()),
                container,
            });
        }
    }
    rows
}

/// Keyboard handling for a focused row (`Right` expands, `Left` collapses,
/// `Enter` opens).
fn handle_key(row: &Row, key: Key) -> KeyOutcome {
    match key {
        // `Right` on an expanded-but-failed node re-submits its read (the spec
        // requires the node to stay expandable for retry).
        Key::ArrowRight if row.is_dir && (!row.expanded || row.state == RowState::Failed) => {
            KeyOutcome::Expand(row.uri.clone())
        }
        // Collapse the node (when open) and move the cursor to its parent.
        Key::ArrowLeft if row.depth == 0 => KeyOutcome::CollapseAll,
        Key::ArrowLeft => {
            let collapse = (row.is_dir && row.expanded).then(|| row.uri.clone());
            let focus = if row.depth > 0 {
                row.parent.clone()
            } else {
                None
            };
            if collapse.is_none() && focus.is_none() {
                KeyOutcome::None
            } else {
                KeyOutcome::Left { collapse, focus }
            }
        }
        Key::Enter if row.is_dir => KeyOutcome::Open(row.uri.clone()),
        _ => KeyOutcome::None,
    }
}

/// Expand a node and submit its one cached read: the engine dedups in-flight
/// and fresh reads, so a node is read exactly once per expand (spec
/// `file-tree`). A failure (no backend for the scheme) is recorded so the row
/// shows the error affordance instead of spinning.
fn expand_node(s: &mut Session, pane: PaneId, uri: &VfsUri) {
    if let Some(state) = s.layout.state_mut(pane) {
        state.tree.expand(uri.clone());
    }
    if let Err(err) = s.ensure_read(uri.clone()) {
        s.dirs.set_failed(uri, err.to_string());
    }
}

#[derive(Debug, PartialEq)]
enum KeyOutcome {
    None,
    Expand(VfsUri),
    Left {
        collapse: Option<VfsUri>,
        focus: Option<VfsUri>,
    },
    Open(VfsUri),
    /// `Left` on the root folds every directory below it.
    CollapseAll,
}

/// What a screen reader hears about the folder the target button pointed out.
const POINTED: &str = "selected in the file list, not opened";

/// Render the tree for one pane. Returns the uri to open (`nav.open`), if the
/// user activated an entry.
pub fn show(ui: &mut Ui, s: &mut Session, pane: PaneId, tokens: &Tokens) -> Option<VfsUri> {
    let (root, location, mut remembered, saved_scroll, stale, reveal) = {
        let state = s.layout.state(pane)?;
        // A refresh or watcher invalidation drops cached entries without
        // touching `expanded`. Re-submit reads for those nodes, or the
        // expanded subtree under the re-read directory stays empty until the
        // user re-clicks it. `ensure_read` dedups in-flight/fresh slots, so
        // each node is read exactly once per invalidation.
        let stale: Vec<VfsUri> = state
            .tree
            .expanded()
            .filter(|uri| matches!(s.dirs.state(uri), DirState::Absent))
            .cloned()
            .collect();
        (
            state.tree.root.clone(),
            state.location.clone(),
            state.tree.focused.clone(),
            state.tree.scroll,
            stale,
            state.tree.reveal,
        )
    };
    for uri in stale {
        if let Err(err) = s.ensure_read(uri.clone()) {
            s.dirs.set_failed(&uri, err.to_string());
        }
    }
    let rows = collect_rows(s, pane, &root);
    let marked = s
        .tree_mark(pane)
        .filter(|uri| rows.iter().any(|r| r.uri == *uri));
    // egui drops keyboard focus the moment a widget stops rendering (its
    // dead-mans switch) — which happens to every child row while a refresh
    // re-reads the directory. `remembered` is the pane-state copy of the
    // focused node, used to re-focus the row once it is back.
    let egui_focused = ui.ctx().memory(|m| m.focused());
    let tree_active = s.layout.state(pane).is_some_and(|p| p.tree.active);

    let mut open: Option<VfsUri> = None;
    let mut expand: Vec<VfsUri> = Vec::new();
    let mut collapse: Vec<VfsUri> = Vec::new();
    let mut open_key: Option<VfsUri> = None;
    let mut collapse_all = false;
    let mut move_focus_to: Option<VfsUri> = None;

    let mut revealed = false;
    let mut scroll_focus_done = false;
    let scroll_focus = s.layout.state(pane).is_some_and(|p| p.tree.scroll_focus);
    let saved_servers = rows
        .first()
        .is_some_and(|r| r.uri.scheme() == fm_vfs::Scheme::Servers);
    let max_chars = ((ui.available_width() / (tokens.font_size * 0.55)).max(8.0)) as usize;
    let area = egui::ScrollArea::both()
        .id_salt(format!("fm-tree-{pane}"))
        .min_scrolled_height(0.0)
        .auto_shrink([false, true])
        .vertical_scroll_offset(saved_scroll);
    let place = egui::Id::NULL.with(("fm-tree-top", pane));
    let pitch = tokens.row_height + ui.spacing().item_spacing.y;
    let output = crate::scrollkit::keep_top_row(ui, area, place, pitch).show(ui, |ui| {
        ui.spacing_mut().interact_size.y = tokens.row_height;
        for row in &rows {
            let selected = row.uri == location;
            let pointed = marked.as_ref() == Some(&row.uri);
            let indent = row.depth as f32 * (tokens.font_size + tokens.padding);
            ui.horizontal(|ui| {
                ui.add_space(indent);
                let label = match row.state {
                    RowState::Ready => ellipsize(&row.name, max_chars.saturating_sub(row.depth)),
                    RowState::Loading => format!("{} …", ellipsize(&row.name, max_chars)),
                    RowState::Failed => format!("{} !", ellipsize(&row.name, max_chars)),
                };
                let marks = crate::git_marks::Marks::peek(s, &row.uri);
                let mark = marks.mark(&row.uri);
                let unsaved = unsaved_changes(s, row);
                let mut text = egui::RichText::new(format!("   {label}"));
                if !selected && unsaved.is_some() {
                    // An opened archive with staged changes: the editing colour, as in
                    // the file list and the editor.
                    text = text.color(tokens.editing);
                } else if !selected && row.uri.scheme() == fm_vfs::Scheme::Archive {
                    // Archives and everything inside them in their own colour.
                    text = text.color(tokens.archive);
                } else if !selected && let Some(tint) = marks.tint_of(mark, tokens) {
                    text = text.color(tint);
                }
                // As high as the rows of the file list.
                ui.spacing_mut().button_padding.y = 0.0;
                let mut response = ui.add(
                    egui::Button::selectable(selected, text)
                        .min_size(egui::vec2(0.0, tokens.row_height))
                        .sense(egui::Sense::click_and_drag()),
                );
                if let Some(n) = unsaved {
                    let noun = if n == 1 { "change" } else { "changes" };
                    response = response.on_hover_text(format!(
                        "{n} unsaved {noun}: right-click › Close Archive, or Save in the \
                             bar inside the archive"
                    ));
                }
                if pointed {
                    // Only pointed out: the folder the pane is in stays the selected one.
                    ui.painter().rect_stroke(
                        response.rect,
                        2.0,
                        egui::Stroke::new(2.0, tokens.accent),
                        egui::StrokeKind::Inside,
                    );
                    // The path every row describes itself with, and why this one stands out.
                    let path = fm_engine::item_cmds::display_path(&row.uri);
                    ui.ctx().accesskit_node_builder(response.id, |node| {
                        node.set_description(format!("{path} ({POINTED})"));
                    });
                }
                if reveal && (pointed || (selected && marked.is_none())) {
                    response.scroll_to_me(Some(egui::Align::Center));
                    revealed = true;
                }
                if row.is_dir {
                    paint_chevron(ui, response.rect, row.expanded, selected, tokens);
                }
                if let Some(m) = mark
                    && marks.gutter
                    && row.is_dir
                    && m != fm_engine::git::Mark::Ignored
                {
                    let d = tokens.font_size * 0.5;
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot.center(), d * 0.4, tokens.git(m));
                }
                if unsaved.is_some() {
                    let d = tokens.font_size * 0.5;
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot.center(), d * 0.45, tokens.editing);
                }
                if is_connected_host(s, &row.uri) {
                    // Beside the name, never over it.
                    let d = tokens.font_size * 0.6;
                    let (dot, _) = ui.allocate_exact_size(egui::vec2(d, d), egui::Sense::hover());
                    ui.painter()
                        .circle_filled(dot.center(), d * 0.5, tokens.success);
                }
                if response.drag_started() {
                    response.dnd_set_drag_payload(crate::dnd::DragPayload {
                        sources: vec![row.container.clone().unwrap_or_else(|| row.uri.clone())],
                        origin: pane,
                    });
                }
                // A folder takes the drop into it; a writable archive's row has the items
                // added to the archive file.
                let drop_dest = match &row.container {
                    None if row.is_dir => Some(row.uri.clone()),
                    Some(file) if s.is_archive_drop_target(file) => Some(file.clone()),
                    _ => None,
                };
                if let Some(dest) = drop_dest {
                    crate::dnd::register_zone(ui.ctx(), response.rect, dest, crate::dnd::ZONE_ROW);
                }
                // egui turns Enter on a focused button into a click; Enter must only open.
                let has_keys = response.has_focus() && !crate::dialog_style::dialog_open(ui.ctx());
                let enter = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                let clicked = response.clicked() && !enter;
                let arrow_clicked = clicked
                    && response
                        .interact_pointer_pos()
                        .is_some_and(|pos| pos.x < response.rect.left() + chevron_width(tokens));
                if clicked {
                    response.request_focus();
                }
                if clicked && let Some(state) = s.layout.state_mut(pane) {
                    state.tree.active = true;
                }
                if response.has_focus()
                    && !tree_active
                    && let Some(state) = s.layout.state_mut(pane)
                {
                    state.tree.active = true;
                }
                if clicked || response.has_focus() {
                    // Focus moved to this node — remember it (pane state is
                    // what survives the rows disappearing during a reload).
                    if remembered.as_ref() != Some(&row.uri) {
                        if !clicked {
                            // Keyboard moved focus here: keep the row on screen.
                            response.scroll_to_me(None);
                        }
                        remembered = Some(row.uri.clone());
                        if let Some(state) = s.layout.state_mut(pane) {
                            state.tree.focused = remembered.clone();
                        }
                    }
                } else if tree_active
                    && egui_focused.is_none()
                    && remembered.as_ref() == Some(&row.uri)
                {
                    // Focus was dropped while this row was gone: take it back.
                    response.request_focus();
                    if scroll_focus {
                        response.scroll_to_me(None);
                        scroll_focus_done = true;
                    }
                }
                response
                    .clone()
                    .on_hover_text(fm_engine::item_cmds::display_path(
                        row.container.as_ref().unwrap_or(&row.uri),
                    ));
                if has_keys {
                    // Left/Right belong to expand/collapse; without the lock egui moves
                    // widget focus sideways (into the listing) before we see the key.
                    ui.memory_mut(|m| {
                        m.set_focus_lock_filter(
                            response.id,
                            egui::EventFilter {
                                horizontal_arrows: true,
                                ..Default::default()
                            },
                        );
                    });
                    ui.input(|i| {
                        for key in [Key::ArrowRight, Key::ArrowLeft, Key::Enter] {
                            if !i.key_pressed(key) {
                                continue;
                            }
                            match handle_key(row, key) {
                                KeyOutcome::None => {}
                                KeyOutcome::Expand(uri) => expand.push(uri),
                                KeyOutcome::Left { collapse: c, focus } => {
                                    collapse.extend(c);
                                    if focus.is_some() {
                                        move_focus_to = focus;
                                    }
                                }
                                KeyOutcome::Open(uri) => open_key = Some(uri),
                                KeyOutcome::CollapseAll => collapse_all = true,
                            }
                        }
                    });
                }
                if move_focus_to.is_some() && response.has_focus() {
                    // Dropping egui focus makes the "focus was dropped" branch hand it to
                    // `tree.focused` (the parent) on the next frame.
                    ui.memory_mut(|m| m.surrender_focus(response.id));
                }
                if clicked && row.is_dir {
                    if arrow_clicked && row.expanded {
                        collapse.push(row.uri.clone());
                    } else {
                        expand.push(row.uri.clone());
                    }
                    if !arrow_clicked {
                        // Clicking the folder the pane is already in moves the cursor to
                        // its `.` row, so the Content pane shows the folder, not a file in it.
                        if let Some(state) = s.layout.state_mut(pane)
                            && state.location == row.uri
                        {
                            state.listing.focus_current();
                        }
                        open = Some(row.uri.clone());
                    }
                }
                if response.double_clicked() && !arrow_clicked {
                    open = Some(row.uri.clone());
                }
                if saved_servers
                    && row.depth == 0
                    && ui
                        .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.add_space(tokens.padding);
                            add_server_button(ui, tokens)
                        })
                        .inner
                {
                    let _ = s.layout.focus_pane(pane);
                    s.dispatch_or_notice("servers.add", &serde_json::Value::Null);
                }
                if saved_servers && row.depth == 1 {
                    crate::context_menu::attach_server(
                        &response, s, &row.name, &row.uri, &mut open,
                    );
                } else if row.uri.scheme() != fm_vfs::Scheme::Servers
                    && row.uri.scheme() != fm_vfs::Scheme::Network
                {
                    crate::context_menu::attach_folder(&response, s, pane, Some(&row.uri));
                    if response.secondary_clicked() {
                        remembered = Some(row.uri.clone());
                    }
                }
            });
        }
    });
    crate::scrollkit::remember_top_row(ui, place, pitch, &output);

    // Persist the scroll offset — but never the value egui clamped while the
    // rows were missing: a refresh shrinks the tree to the root for a few
    // frames, and saving that would pin the tree to the top afterwards.
    // A failed node (permission denied, gone) is settled and keeps its place, so it must not
    // block persisting: otherwise the saved offset is forced back every frame.
    // A reveal just scrolled the node into view: keep that offset even while other rows load.
    if (revealed || rows.iter().all(|r| r.state != RowState::Loading))
        && let Some(state) = s.layout.state_mut(pane)
    {
        state.tree.scroll = output.state.clamped_offset().y;
    }

    if (revealed || rows.iter().all(|r| r.state == RowState::Ready))
        && let Some(state) = s.layout.state_mut(pane)
    {
        state.tree.reveal = false;
    }
    if scroll_focus_done && let Some(state) = s.layout.state_mut(pane) {
        state.tree.scroll_focus = false;
    }
    if let Some(parent) = move_focus_to
        && let Some(state) = s.layout.state_mut(pane)
    {
        state.tree.focused = Some(parent);
        state.tree.scroll_focus = true;
    }
    for uri in expand {
        expand_node(s, pane, &uri);
    }
    if let Some(state) = s.layout.state_mut(pane).filter(|_| collapse_all) {
        state.tree.collapse_all();
    }
    for uri in &collapse {
        if let Some(state) = s.layout.state_mut(pane) {
            state.tree.collapse(uri);
            // The focused row is about to vanish with its parent: keep focus on the parent
            // so Right can expand it again.
            if state
                .tree
                .focused
                .as_ref()
                .is_some_and(|f| uri.is_ancestor_of(f))
            {
                state.tree.focused = Some(uri.clone());
            }
        }
    }
    open.or(open_key)
}

/// The number of staged changes when `row` is an opened archive's own row with unsaved
/// changes (its folders are not marked), else `None`.
fn unsaved_changes(s: &Session, row: &Row) -> Option<usize> {
    row.container.as_ref()?;
    let fs = s.archives.for_uri(&row.uri)?.opened()?;
    fs.is_dirty().then(|| fs.changes().len())
}

/// Disclosure triangle (right when collapsed, down when expanded) painted at the row's left.
/// A server row (`smb://host/`, `sftp://host/`) with a live connection: shown with a green dot.
fn is_connected_host(s: &Session, uri: &VfsUri) -> bool {
    matches!(uri.scheme(), fm_vfs::Scheme::Smb | fm_vfs::Scheme::Sftp)
        && uri.path_str() == "/"
        && s.remote.state(uri.scheme(), uri.authority())
            == Some(&fm_engine::remote::ConnState::Ready)
}

/// The "+" beside the Servers row, as on the Bookmarks heading: opens the connect popup
/// for a new server. Returns `true` when clicked.
fn add_server_button(ui: &mut Ui, tokens: &Tokens) -> bool {
    let side = tokens.row_unit() * 0.8;
    let (rect, response) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Add saved server"));
    let hot = response.hovered() || response.has_focus();
    let painter = ui.painter();
    if hot {
        painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
    }
    let colour = if hot {
        tokens.accent_text
    } else {
        tokens.text_muted
    };
    let c = rect.center();
    let a = rect.width() * 0.28;
    let stroke = egui::Stroke::new(1.5, colour);
    painter.line_segment([c - egui::vec2(a, 0.0), c + egui::vec2(a, 0.0)], stroke);
    painter.line_segment([c - egui::vec2(0.0, a), c + egui::vec2(0.0, a)], stroke);
    response
        .on_hover_text("Add a saved server: opens Connect to Server with a name filled in")
        .clicked()
}

fn paint_chevron(ui: &Ui, rect: egui::Rect, expanded: bool, selected: bool, tokens: &Tokens) {
    let size = tokens.font_size * 0.35;
    // Clear of the name, which starts after three (narrow) spaces.
    let c = egui::pos2(rect.left() + tokens.padding * 0.35 + size, rect.center().y);
    let pts = if expanded {
        vec![
            c + egui::vec2(-size, -size * 0.5),
            c + egui::vec2(size, -size * 0.5),
            c + egui::vec2(0.0, size * 0.7),
        ]
    } else {
        vec![
            c + egui::vec2(-size * 0.5, -size),
            c + egui::vec2(-size * 0.5, size),
            c + egui::vec2(size * 0.7, 0.0),
        ]
    };
    let color = if selected {
        tokens.selection_text
    } else {
        tokens.text_muted
    };
    ui.painter()
        .add(egui::Shape::convex_polygon(pts, color, egui::Stroke::NONE));
}

fn chevron_width(tokens: &Tokens) -> f32 {
    tokens.padding + tokens.font_size * 0.7
}

/// Truncate to `max_chars` with a horizontal ellipsis (full name is a tooltip).
pub(crate) fn ellipsize(name: &str, max_chars: usize) -> String {
    let count = name.chars().count();
    if count <= max_chars.max(1) {
        return name.to_string();
    }
    let keep = max_chars.max(1).saturating_sub(1);
    let mut out: String = name.chars().take(keep).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_testkit::MemFs;
    use fm_vfs::Vfs;
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    /// Drive `Session::poll` until the cache slot for `uri` settles.
    fn poll_for(s: &mut Session, uri: &VfsUri, until: impl Fn(&DirState) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            s.poll();
            if until(&s.dirs.state(uri)) {
                return;
            }
            assert!(Instant::now() < deadline, "read never settled");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn wait_ready(s: &mut Session, uri: &VfsUri) {
        poll_for(s, uri, DirState::is_ready);
    }

    fn wait_failed(s: &mut Session, uri: &VfsUri) {
        poll_for(s, uri, |state| matches!(state, DirState::Failed { .. }));
    }

    /// `/home/alice/{docs, pics}` with `docs/a.txt`, `/home/alice` read.
    fn session() -> (Session, MemFs) {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/docs").expect("mkdirs");
        mem.mkdirs_str("/home/alice/pics").expect("mkdirs");
        mem.put_str("/home/alice/docs/a.txt", b"a").expect("put");
        s.backends.register(Arc::new(mem.clone()));
        let home = VfsUri::parse("/home/alice").expect("uri");
        s.layout.state_mut(1).expect("pane").location = home.clone();
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);
        (s, mem)
    }

    /// `/home/alice/{docs/deep, pics}` — a grandchild, so nesting is assertable.
    fn nested_session() -> (Session, MemFs) {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/docs/deep").expect("mkdirs");
        mem.mkdirs_str("/home/alice/pics").expect("mkdirs");
        s.backends.register(Arc::new(mem.clone()));
        let home = VfsUri::parse("/home/alice").expect("uri");
        s.layout.state_mut(1).expect("pane").location = home.clone();
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);
        (s, mem)
    }

    #[test]
    fn rows_are_capped_and_ellipsize_is_safe() {
        assert_eq!(ellipsize("short", 20), "short");
        assert!(ellipsize("longer-name", 5).ends_with('…'));
        assert_eq!(ellipsize("anything", 0), "…");
    }

    #[test]
    fn folder_names_only_expand_and_arrows_toggle_without_navigation() {
        use egui_kittest::{Harness, kittest::Queryable};

        for tokens in [Tokens::dark(), Tokens::light()] {
            let (mut s, _) = nested_session();
            s.registry =
                fm_engine::Registry::from_specs(fm_engine::commands::specs()).expect("registry");
            let home = VfsUri::parse("/home/alice").expect("home");
            let docs = home.join("docs").expect("docs");
            let deep = docs.join("deep").expect("deep");
            s.layout.state_mut(1).expect("pane").tree = fm_layout::TreeState::new(home);
            let mut h = Harness::builder()
                .with_size(egui::vec2(500.0, 400.0))
                .build_ui_state(
                    move |ui, s: &mut Session| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        if let Some(uri) = show(ui, s, 1, &tokens) {
                            s.dispatch("nav.open", &serde_json::json!({"uri": uri.to_string()}))
                                .expect("navigate");
                        }
                    },
                    s,
                );
            h.get_by_label("   docs").click();
            h.run();
            wait_ready(h.state_mut(), &docs);
            h.run();
            assert!(
                h.state()
                    .layout
                    .state(1)
                    .expect("pane")
                    .tree
                    .is_expanded(&docs)
            );
            assert_eq!(h.state().layout.state(1).expect("pane").location, docs);
            for _ in 0..3 {
                h.state_mut()
                    .layout
                    .state_mut(1)
                    .expect("pane")
                    .listing
                    .select_only(Some("x"), 2);
                h.get_by_label("   docs").click();
                h.run();
                let listing = &h.state().layout.state(1).expect("pane").listing;
                assert!(
                    listing.on_current && listing.selected_count() == 0,
                    "clicking the open folder puts the cursor on its `.` row"
                );
                assert!(
                    h.state()
                        .layout
                        .state(1)
                        .expect("pane")
                        .tree
                        .is_expanded(&docs)
                );
                h.get_by_label("   deep");
            }
            h.get_by_label("   deep").click();
            h.run();
            wait_ready(h.state_mut(), &deep);
            h.run();
            for expanded in [false, true] {
                let rect = h.get_by_label("   docs").rect();
                let arrow = egui::pos2(rect.left() + 6.0, rect.center().y);
                h.hover_at(arrow);
                h.drag_at(arrow);
                h.run_steps(1);
                h.drop_at(arrow);
                h.run();
                let state = h.state().layout.state(1).expect("pane");
                assert_eq!(state.tree.is_expanded(&docs), expanded);
                assert_eq!(state.location, deep, "arrow must not navigate");
            }
        }
    }

    #[test]
    fn collect_walks_only_expanded_nodes() {
        let (s, _mem) = session();
        let root = VfsUri::parse("/home/alice").expect("uri");
        let rows = collect_rows(&s, 1, &root);
        assert_eq!(rows.len(), 3, "root + two collapsed dirs");
        assert!(rows.iter().all(|r| r.state == RowState::Ready));
        // Expand docs: its child file is not a dir, so still 3 rows but docs expanded flag.
        let (mut s, _mem) = session();
        s.layout
            .state_mut(1)
            .expect("pane")
            .tree
            .expand(VfsUri::parse("/home/alice/docs").expect("uri"));
        let rows = collect_rows(&s, 1, &root);
        assert_eq!(rows.len(), 3, "files are not tree rows");
        assert!(rows.iter().any(|r| r.expanded && r.name == "docs"));
    }

    #[test]
    fn key_outcomes_expand_collapse_open() {
        let uri = VfsUri::parse("/home/alice/docs").expect("uri");
        let row = Row {
            uri: uri.clone(),
            name: "docs".to_string(),
            depth: 1,
            is_dir: true,
            expanded: false,
            state: RowState::Ready,
            parent: uri.parent(),
            container: None,
        };
        assert_eq!(
            handle_key(&row, Key::ArrowRight),
            KeyOutcome::Expand(uri.clone())
        );
        let mut collapsed = row.clone();
        collapsed.expanded = true;
        assert_eq!(
            handle_key(&collapsed, Key::ArrowLeft),
            KeyOutcome::Left {
                collapse: Some(uri.clone()),
                focus: uri.parent()
            }
        );
        assert_eq!(handle_key(&row, Key::Enter), KeyOutcome::Open(uri));
        let mut root = row;
        root.depth = 0;
        assert_eq!(handle_key(&root, Key::ArrowLeft), KeyOutcome::CollapseAll);
        // Left on a collapsed child only moves the cursor to its parent.
        let child = Row {
            uri: VfsUri::parse("/home/alice/docs/a.txt").expect("uri"),
            name: "a.txt".to_string(),
            depth: 2,
            is_dir: false,
            expanded: false,
            state: RowState::Ready,
            parent: VfsUri::parse("/home/alice/docs").ok(),
            container: None,
        };
        assert_eq!(
            handle_key(&child, Key::ArrowLeft),
            KeyOutcome::Left {
                collapse: None,
                focus: VfsUri::parse("/home/alice/docs").ok()
            }
        );
    }

    /// Regression: children must render directly under their parent — the old
    /// walk reversed its own rows, hoisting the deepest nodes to the top and
    /// pushing the root to the bottom.
    #[test]
    fn expanded_children_render_under_their_parent() {
        let (mut s, _mem) = nested_session();
        let home = VfsUri::parse("/home/alice").expect("uri");
        let docs = VfsUri::parse("/home/alice/docs").expect("uri");

        let rows = collect_rows(&s, 1, &home);
        let names: Vec<(&str, usize)> = rows.iter().map(|r| (r.name.as_str(), r.depth)).collect();
        assert_eq!(names, [("alice", 0), ("docs", 1), ("pics", 1)]);

        // Expanding docs (and its cached read) nests `deep` under `docs`,
        // before the sibling `pics` — pre-order, parents before children.
        expand_node(&mut s, 1, &docs);
        wait_ready(&mut s, &docs);
        let rows = collect_rows(&s, 1, &home);
        let names: Vec<(&str, usize)> = rows.iter().map(|r| (r.name.as_str(), r.depth)).collect();
        assert_eq!(names, [("alice", 0), ("docs", 1), ("deep", 2), ("pics", 1)]);
    }

    /// `archive-browsing`: an archive file expands in the tree like a folder, its rows
    /// are its contents, and Left from inside walks back to the archive's own row.
    #[test]
    fn archives_expand_in_the_tree() {
        let tmp = tempfile::tempdir().expect("tmp");
        let base = tmp.path().join("work");
        std::fs::create_dir_all(base.join("project/docs")).expect("mkdir");
        std::fs::write(base.join("project/docs/a.txt"), b"alpha").expect("write");
        std::fs::create_dir(base.join("folder")).expect("mkdir");
        std::fs::create_dir(base.join("zeta")).expect("mkdir");
        let uri = |p: &std::path::Path| VfsUri::parse(p.to_str().expect("utf8")).expect("uri");
        let mut s = Session::new().expect("session");
        s.dispatch(
            "archive.compress",
            &serde_json::json!({
                "sources": [uri(&base.join("project/docs")).to_string()],
                "target": uri(&base.join("site.zip")).to_string(),
                "format": "zip",
            }),
        )
        .expect("compress");
        let deadline = Instant::now() + Duration::from_secs(20);
        while s.fileops.jobs().iter().any(|j| j.state.is_running()) {
            s.poll();
            assert!(Instant::now() < deadline, "compress timed out");
            std::thread::sleep(Duration::from_millis(5));
        }
        std::fs::remove_dir_all(base.join("project")).expect("rm");
        let work = uri(&base);
        s.ensure_read(work.clone()).expect("read");
        wait_ready(&mut s, &work);
        // Archives the pane is not inside stay out of the tree.
        let visible = |s: &Session| -> Vec<String> {
            collect_rows(s, 1, &work)
                .into_iter()
                .map(|r| r.name)
                .collect()
        };
        assert_eq!(visible(&s), ["work", "folder", "zeta"]);
        let root = fm_engine::archive_cmds::tree_root(&uri(&base.join("site.zip"))).expect("root");
        s.layout.state_mut(1).expect("pane").location = root.clone();

        let rows = collect_rows(&s, 1, &work);
        let names: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.depth)).collect();
        assert_eq!(
            names,
            [("work", 0), ("folder", 1), ("site.zip", 1), ("zeta", 1)]
        );
        let zip = rows.get(2).expect("zip row");
        assert_eq!(zip.container, Some(uri(&base.join("site.zip"))));
        assert_eq!(zip.uri, root);

        expand_node(&mut s, 1, &root);
        wait_ready(&mut s, &root);
        let rows = collect_rows(&s, 1, &work);
        let names: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.depth)).collect();
        assert_eq!(
            names,
            [
                ("work", 0),
                ("folder", 1),
                ("site.zip", 1),
                ("docs", 2),
                ("zeta", 1)
            ]
        );
        let docs = rows.get(3).expect("docs");
        assert_eq!(docs.parent.as_ref(), Some(&root));
        assert!(matches!(
            handle_key(docs, Key::ArrowLeft),
            KeyOutcome::Left { focus: Some(f), .. } if f == root
        ));
        assert_eq!(handle_key(zip, Key::Enter), KeyOutcome::Open(root.clone()));

        // Once opened, the archive stays in the tree after leaving it…
        s.poll();
        s.layout.state_mut(1).expect("pane").location = work.clone();
        s.poll();
        assert_eq!(visible(&s), ["work", "folder", "site.zip", "docs", "zeta"]);
        // A change inside marks the archive's own row (not its folders) as unsaved.
        let zip_row = |s: &Session| {
            collect_rows(s, 1, &work)
                .into_iter()
                .find(|r| r.name == "site.zip")
                .expect("zip row")
        };
        assert_eq!(unsaved_changes(&s, &zip_row(&s)), None);
        let vfs = s.backends.require(&root).expect("backend");
        vfs.create_dir(&root.join("drafts").expect("d"))
            .expect("mkdir");
        assert_eq!(unsaved_changes(&s, &zip_row(&s)), Some(1));
        let docs_row = collect_rows(&s, 1, &work)
            .into_iter()
            .find(|r| r.name == "docs")
            .expect("docs row");
        assert_eq!(unsaved_changes(&s, &docs_row), None);
        // …until it is closed (its tree row's "Close Archive", here discarding the change).
        s.dispatch(
            "archive.unmount",
            &serde_json::json!({"uri": root.to_string(), "unsaved": "discard"}),
        )
        .expect("close");
        assert_eq!(visible(&s), ["work", "folder", "zeta"]);
        // Preferences can show every archive as a folder.
        s.dispatch("prefs.archives.tree", &serde_json::json!({"value": true}))
            .expect("pref");
        assert_eq!(visible(&s), ["work", "folder", "site.zip", "zeta"]);
    }

    /// Spec `file-tree`: expanding submits exactly one read — duplicates
    /// (double click, re-expand) dedup against the in-flight/fresh slot.
    #[test]
    fn expanding_reads_each_node_once() {
        let (mut s, _mem) = nested_session();
        let docs = VfsUri::parse("/home/alice/docs").expect("uri");
        assert_eq!(s.dirs.state(&docs), DirState::Absent);

        expand_node(&mut s, 1, &docs);
        let in_flight = s.dirs.state(&docs);
        assert!(matches!(in_flight, DirState::Loading { .. }));
        expand_node(&mut s, 1, &docs);
        assert_eq!(s.dirs.state(&docs), in_flight, "no second read");

        wait_ready(&mut s, &docs);
        let fresh = s.dirs.state(&docs);
        expand_node(&mut s, 1, &docs);
        assert_eq!(s.dirs.state(&docs), fresh, "cached node is not re-read");
    }

    /// Spec `file-tree`: a failed expand shows the error affordance on the row
    /// and the node stays expandable for retry.
    #[test]
    fn expand_failure_shows_an_error_and_stays_retryable() {
        let (mut s, mem) = nested_session();
        let home = VfsUri::parse("/home/alice").expect("uri");
        let pics = VfsUri::parse("/home/alice/pics").expect("uri");
        // The parent already listed it, but it vanishes before the read lands.
        mem.remove(&pics).expect("remove");
        expand_node(&mut s, 1, &pics);
        wait_failed(&mut s, &pics);

        let rows = collect_rows(&s, 1, &home);
        let row = rows.iter().find(|r| r.name == "pics").expect("pics row");
        assert_eq!(row.state, RowState::Failed, "inline error affordance");
        assert!(row.expanded);

        // Right retries instead of being ignored on an already-expanded node.
        assert_eq!(
            handle_key(row, Key::ArrowRight),
            KeyOutcome::Expand(pics.clone())
        );
        expand_node(&mut s, 1, &pics);
        wait_failed(&mut s, &pics);
    }

    /// One headless frame of the tree. A fixed screen rect matters: scroll
    /// offsets only clamp against a real viewport.
    fn run_tree_frame(ctx: &egui::Context, s: &mut Session, pane: PaneId) {
        let tokens = Tokens::dark();
        let mut output = ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(800.0, 600.0),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default()
                    .frame(egui::Frame::NONE)
                    .show(ctx, |ui| {
                        let _ = show(ui, s, pane, &tokens);
                    });
            },
        );
        output.textures_delta.clear();
    }

    /// Regression for "a reload must not change my position": while the
    /// directory re-reads the tree collapses to its root, which makes egui
    /// clamp its persisted scroll offset and drop keyboard focus (dead-mans
    /// switch). Both must come back from the pane's own state.
    #[test]
    fn refresh_keeps_the_tree_scroll_and_focus() {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice").expect("mkdirs");
        for i in 0..60 {
            mem.mkdirs_str(&format!("/home/alice/dir{i:02}"))
                .expect("mkdirs");
        }
        s.backends.register(Arc::new(mem));
        let home = VfsUri::parse("/home/alice").expect("uri");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree = fm_layout::TreeState::new(home.clone());
            pane.location = home.clone();
        }
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);

        let ctx = egui::Context::default();
        run_tree_frame(&ctx, &mut s, 1);
        // Park the tree partway down and remember a node as focused.
        let focused = home.join("dir10").expect("join");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree.scroll = 240.0;
            pane.tree.focused = Some(focused.clone());
            pane.tree.active = true;
        }
        run_tree_frame(&ctx, &mut s, 1);
        let parked = s.layout.state(1).expect("pane").tree.scroll;
        assert!(parked > 100.0, "parked offset round-trips, got {parked}");

        // Refresh: the rows collapse to a loading root for a few frames.
        s.refresh_read(home.clone()).expect("refresh");
        for _ in 0..3 {
            s.poll();
            run_tree_frame(&ctx, &mut s, 1);
        }
        let state = s.layout.state(1).expect("pane");
        assert_eq!(
            state.tree.scroll, parked,
            "loading frames must not write the clamped offset back"
        );
        assert_eq!(
            state.tree.focused.as_ref(),
            Some(&focused),
            "the focused node must not be forgotten"
        );

        // Once the rows are back the offset is restored and focus returns.
        wait_ready(&mut s, &home);
        run_tree_frame(&ctx, &mut s, 1);
        run_tree_frame(&ctx, &mut s, 1);
        let restored = s.layout.state(1).expect("pane").tree.scroll;
        assert!(
            (restored - parked).abs() < 1.0,
            "scroll restored: {restored} vs {parked}"
        );
        assert!(
            ctx.memory(|m| m.focused()).is_some(),
            "tree keyboard focus is restored"
        );
    }

    #[test]
    fn a_phone_shows_in_the_tree_by_its_name() {
        let mut s = Session::default();
        let phone = VfsUri::mtp_root("0123456789abcdef").expect("phone");
        let store = phone.join("Internal shared storage").expect("uri");
        let pane = s.layout.state_mut(1).expect("pane");
        pane.navigate(store);
        let root = pane.tree.root.clone();
        assert_eq!(root, phone);
        let first = |s: &Session| collect_rows(s, 1, &root).first().map(|r| r.name.clone());
        assert_eq!(first(&s).as_deref(), Some("Phone"));
        s.volumes.replace(vec![fm_engine::devices::Device {
            name: "Pixel 7".into(),
            mount: phone,
            filesystem: String::new(),
            total: None,
            free: None,
            identity: "0123456789abcdef".into(),
            removal: fm_engine::devices::Removal::Release,
            image: None,
        }]);
        assert_eq!(first(&s).as_deref(), Some("Pixel 7"));
    }

    /// Navigating to a deep folder scrolls the tree to it, even while rows are still loading.
    #[test]
    fn navigating_scrolls_the_tree_to_the_folder() {
        let mut s = Session::default();
        let mem = MemFs::new();
        for i in 0..60 {
            mem.mkdirs_str(&format!("/d{i:02}")).expect("mkdirs");
        }
        for i in 0..30 {
            mem.mkdirs_str(&format!("/zz/e{i:02}")).expect("mkdirs");
        }
        mem.mkdirs_str("/zz/target").expect("mkdirs");
        s.backends.register(Arc::new(mem));
        let root = VfsUri::parse("/").expect("uri");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree = fm_layout::TreeState::new(root.clone());
            pane.location = root.clone();
        }
        s.submit_read(root.clone()).expect("submit");
        wait_ready(&mut s, &root);
        let ctx = egui::Context::default();
        run_tree_frame(&ctx, &mut s, 1);

        let target = VfsUri::parse("/zz/target").expect("uri");
        s.layout.state_mut(1).expect("pane").navigate(target);
        for _ in 0..40 {
            s.poll();
            run_tree_frame(&ctx, &mut s, 1);
            std::thread::sleep(Duration::from_millis(5));
        }
        let scroll = s.layout.state(1).expect("pane").tree.scroll;
        assert!(scroll > 100.0, "tree scrolled to the folder, got {scroll}");
    }

    /// `Right` expands a node; it must not hand egui focus to a widget beside the tree.
    #[test]
    fn right_arrow_keeps_focus_in_the_tree() {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/a").expect("mkdirs");
        mem.mkdirs_str("/home/alice/b").expect("mkdirs");
        s.backends.register(Arc::new(mem));
        let home = VfsUri::parse("/home/alice").expect("uri");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree = fm_layout::TreeState::new(home.clone());
            pane.location = home.clone();
        }
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);

        let ctx = egui::Context::default();
        let tokens = Tokens::dark();
        let beside = egui::Id::NULL.with("beside-the-tree");
        let frame = |ctx: &egui::Context, s: &mut Session, keys: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events: keys,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui(egui::vec2(200.0, 500.0), |ui| {
                                let _ = show(ui, s, 1, &tokens);
                            });
                            let rect = ui.allocate_space(egui::vec2(100.0, 20.0)).1;
                            ui.interact(rect, beside, egui::Sense::focusable_noninteractive());
                        });
                    });
                },
            );
            out.textures_delta.clear();
        };
        frame(&ctx, &mut s, vec![]);
        let a = home.join("a").expect("join");
        let pane = s.layout.state_mut(1).expect("pane");
        pane.tree.focused = Some(a);
        pane.tree.active = true;
        frame(&ctx, &mut s, vec![]);
        frame(&ctx, &mut s, vec![]);
        assert!(ctx.memory(|m| m.focused()).is_some());
        for _ in 0..2 {
            frame(
                &ctx,
                &mut s,
                vec![egui::Event::Key {
                    key: Key::ArrowRight,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                }],
            );
        }
        assert_ne!(ctx.memory(|m| m.focused()), Some(beside));
    }

    #[test]
    fn a_pointed_out_folder_is_named_and_the_open_one_stays_selected() {
        use egui_kittest::kittest::{NodeT, Queryable};
        let mut s = Session::new().expect("session");
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/a").expect("mkdirs");
        mem.mkdirs_str("/home/alice/b").expect("mkdirs");
        s.backends.register(Arc::new(mem));
        let home = VfsUri::parse("/home/alice").expect("uri");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree = fm_layout::TreeState::new(home.clone());
            pane.location = home.clone();
            pane.listing.on_current = false;
            pane.listing.on_parent = false;
            pane.listing.select_only(Some("b"), 1);
        }
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);
        s.dispatch("pane.reveal", &serde_json::json!({"pane": 1}))
            .expect("reveal");
        for tokens in [Tokens::dark(), Tokens::light()] {
            let mut h = egui_kittest::Harness::new_ui_state(
                |ui, s: &mut Session| {
                    assert!(show(ui, s, 1, &tokens).is_none(), "nothing opens");
                },
                std::mem::take(&mut s),
            );
            h.run_steps(3);
            let about = |name: &str| {
                let node = h.get_by_label_contains(name);
                let node = node.accesskit_node();
                (node.toggled(), node.description())
            };
            let (on, told) = about(" b");
            assert_eq!(on, Some(egui::accesskit::Toggled::False));
            assert!(told.is_some_and(|t| t.contains("/home/alice/b") && t.contains(POINTED)));
            let (on, told) = about(" alice");
            assert_eq!(on, Some(egui::accesskit::Toggled::True));
            assert!(told.is_none_or(|t| !t.contains(POINTED)));
            s = std::mem::take(h.state_mut());
        }
        assert_eq!(s.layout.state(1).expect("pane").location, home);
    }

    #[test]
    fn left_collapses_and_moves_the_cursor_to_the_parent() {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/a/x").expect("mkdirs");
        mem.mkdirs_str("/home/alice/b").expect("mkdirs");
        s.backends.register(Arc::new(mem));
        let home = VfsUri::parse("/home/alice").expect("uri");
        let a = home.join("a").expect("join");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree = fm_layout::TreeState::new(home.clone());
            pane.location = home.clone();
            pane.tree.focused = Some(a.clone());
            pane.tree.active = true;
            pane.tree.expand(a.clone());
        }
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);
        s.submit_read(a.clone()).expect("submit");
        wait_ready(&mut s, &a);
        let ctx = egui::Context::default();
        let key = |k| {
            vec![egui::Event::Key {
                key: k,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }]
        };
        let tokens = Tokens::dark();
        let frame = |s: &mut Session, events: Vec<egui::Event>| {
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = show(ui, s, 1, &tokens);
                    });
                },
            );
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut s, vec![]);
        }
        frame(&mut s, key(Key::ArrowLeft));
        for _ in 0..3 {
            frame(&mut s, vec![]);
        }
        let pane = s.layout.state(1).expect("pane");
        assert!(!pane.tree.is_expanded(&a), "collapsed");
        assert_eq!(pane.tree.focused.as_ref(), Some(&home), "cursor on parent");
    }

    #[test]
    fn left_on_a_leaf_moves_the_cursor_to_its_parent_without_collapsing_it() {
        let mut s = Session::default();
        let mem = MemFs::new();
        mem.mkdirs_str("/home/alice/a/x").expect("mkdirs");
        s.backends.register(Arc::new(mem));
        let home = VfsUri::parse("/home/alice").expect("uri");
        let a = home.join("a").expect("join");
        let x = a.join("x").expect("join");
        {
            let pane = s.layout.state_mut(1).expect("pane");
            pane.tree = fm_layout::TreeState::new(home.clone());
            pane.location = home.clone();
            pane.tree.focused = Some(x);
            pane.tree.active = true;
            pane.tree.expand(a.clone());
        }
        for u in [&home, &a] {
            s.submit_read(u.clone()).expect("submit");
            wait_ready(&mut s, u);
        }
        let ctx = egui::Context::default();
        let tokens = Tokens::dark();
        let frame = |s: &mut Session, k: Option<Key>| {
            let events = k
                .map(|key| egui::Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                })
                .into_iter()
                .collect();
            let mut out = ctx.run_ui(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(800.0, 600.0),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let _ = show(ui, s, 1, &tokens);
                    });
                },
            );
            out.textures_delta.clear();
        };
        for _ in 0..3 {
            frame(&mut s, None);
        }
        frame(&mut s, Some(Key::ArrowLeft));
        for _ in 0..3 {
            frame(&mut s, None);
        }
        let pane = s.layout.state(1).expect("pane");
        assert!(pane.tree.is_expanded(&a), "parent stays open");
        assert_eq!(pane.tree.focused.as_ref(), Some(&a));
    }

    /// Capability `theming`: another line spacing leaves the folder at the top there.
    #[test]
    fn another_line_spacing_keeps_the_top_folder_in_place() {
        let mut s = Session::default();
        let mem = MemFs::new();
        for i in 0..300 {
            mem.mkdirs_str(&format!("/home/alice/dir{i:03}"))
                .expect("mkdirs");
        }
        s.backends.register(Arc::new(mem));
        let home = VfsUri::parse("/home/alice").expect("uri");
        let pane = s.layout.state_mut(1).expect("pane");
        pane.tree = fm_layout::TreeState::new(home.clone());
        pane.location = home.clone();
        s.submit_read(home.clone()).expect("submit");
        wait_ready(&mut s, &home);

        crate::listing::tests::keeps_top_row(
            s,
            |ui, s, tokens| {
                show(ui, s, 1, tokens);
            },
            |s| &mut s.layout.state_mut(1).expect("pane").tree.scroll,
        );
    }
}
