//! Read-only shortcut reference, including pane-local keys and binding aliases.

use egui::{Id, RichText, Ui};
use fm_engine::{CommandSpec, Session};

use crate::dialog_style::{hint, section_heading};
use crate::theme::Tokens;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Group {
    Application,
    Workspaces,
    Panes,
    Navigation,
    Selection,
    Operations,
    Content,
    LogsAndDiff,
    Editor,
    Terminal,
    TextAndDialogs,
}

impl Group {
    fn label(self) -> &'static str {
        match self {
            Self::Application => "Application and appearance",
            Self::Workspaces => "Workspace tabs",
            Self::Panes => "Pane layout",
            Self::Navigation => "Files and folder navigation",
            Self::Selection => "File selection and clipboard",
            Self::Operations => "File operations",
            Self::Content => "Content and thumbnails",
            Self::LogsAndDiff => "Logs and diffs",
            Self::Editor => "Text editor",
            Self::Terminal => "Terminal pane",
            Self::TextAndDialogs => "Text fields and dialogs",
        }
    }
}

struct Row {
    group: Group,
    action: &'static str,
    keys: String,
    context: String,
}

fn group(spec: &CommandSpec) -> Group {
    match spec.id {
        "view.content.toggle" => Group::Panes,
        "view.filter" | "view.hidden.toggle" | "bookmark.add" => Group::Navigation,
        id if id.starts_with("view.mode.") => Group::Navigation,
        "edit.undo" => Group::Operations,
        id if id.starts_with("workspace.") => Group::Workspaces,
        id if id.starts_with("pane.") => Group::Panes,
        id if id.starts_with("nav.") => Group::Navigation,
        id if id.starts_with("edit.") || id.starts_with("file.clip_") => Group::Selection,
        id if id.starts_with("file.") || id.starts_with("search.") => Group::Operations,
        id if id.starts_with("content.log.") || id.starts_with("content.diff.") => {
            Group::LogsAndDiff
        }
        id if id.starts_with("content.") => Group::Content,
        id if id.starts_with("term.") => Group::Terminal,
        id if id.starts_with("editor.") => Group::Editor,
        _ => Group::Application,
    }
}

fn context(spec: &CommandSpec) -> &'static str {
    match group(spec) {
        Group::Application if spec.id.starts_with("view.zoom.") => {
            "Interface zoom, in every pane. A pane's own zoom is the zoom button in its header."
        }
        Group::Application => "Application shortcut.",
        Group::Workspaces if spec.id == "workspace.next" || spec.id == "workspace.prev" => {
            "Also in a terminal; dialogs and text fields keep it. Order: Preferences > Workspaces."
        }
        Group::Workspaces => "Outside terminal input and text fields.",
        Group::Panes if spec.id == "pane.swap" => {
            "Outside text fields and terminals; from a terminal use the Panes menu."
        }
        Group::Panes => "Pane layout; dialogs and text fields may own the keyboard.",
        Group::Navigation if spec.id.starts_with("view.mode.") => {
            "Focused Files pane, in every pane and context; the header's view button cycles too."
        }
        Group::Navigation | Group::Selection => "Focused Files pane, outside text fields.",
        Group::Operations if spec.id == "file.mkdir" || spec.id == "file.newfile" => {
            "Files pane; in a diff, F7 and Shift+F7 navigate changes."
        }
        Group::Operations => "Files pane, outside dialogs and text fields.",
        Group::Content if spec.id == "content.find.open" => {
            "Focused Content pane; logs open their existing Filter search."
        }
        Group::Content if spec.id == "content.scale.reset" => {
            "Focused Content pane owns Ctrl+0 for zoom reset; elsewhere it switches to workspace 10."
        }
        Group::Content if spec.id == "content.find.close" => {
            "Close Content Find or log filters; retain applied log filters."
        }
        Group::Content => "Focused Content pane; text fields keep their editing shortcuts.",
        Group::LogsAndDiff if spec.id.starts_with("content.diff.") => {
            "An active diff in the Content pane."
        }
        Group::LogsAndDiff => "Log content.",
        Group::Editor if spec.id == "editor.toggle" => {
            "Files pane: edit the item under the cursor; Content pane: switch preview and Edit mode."
        }
        Group::Editor => "Content pane in Edit mode.",
        Group::Terminal if spec.id == "term.find.open" => {
            "Focused terminal; the shell does not receive this key."
        }
        Group::Terminal if spec.id == "term.find.close" => {
            "Focused terminal while Find is open; otherwise the key goes to the shell."
        }
        Group::Terminal if spec.id.starts_with("term.find.") => {
            "In the Find field; with the terminal focused the key goes to the shell."
        }
        Group::Terminal => "Focused terminal; other control keys belong to the shell.",
        Group::TextAndDialogs => "Focused field or dialog.",
    }
}

fn command_keys(spec: &CommandSpec) -> String {
    match spec.id {
        "file.delete" => "F8 / Delete / Ctrl+Backspace",
        "content.scale.in" => "Ctrl+= / Ctrl++",
        "content.find.next" => "F3 / Enter (in Find)",
        "content.find.previous" => "Shift+F3 / Shift+Enter (in Find)",
        "view.zoom.in" => "Ctrl+Shift++ / Ctrl+Shift+=",
        _ => spec.shortcut.unwrap_or_default(),
    }
    .to_owned()
}

fn rows(s: &Session, mac: bool) -> Vec<Row> {
    let mut rows: Vec<Row> = s
        .registry
        .specs()
        .iter()
        .filter(|spec| spec.shortcut.is_some())
        .map(|spec| Row {
            group: group(spec),
            action: spec.label,
            keys: command_keys(spec),
            context: context(spec).into(),
        })
        .collect();
    for (group, action, keys, context) in [
        (
            Group::Workspaces,
            "Switch workspace",
            "Ctrl+1 through Ctrl+9 / Ctrl+0",
            "Tabs 1-9 and 10, with or without Shift; outside terminals and text fields. In the Content pane, Ctrl+0 resets zoom instead.",
        ),
        (
            Group::Navigation,
            "Move file cursor",
            "Up / Down",
            "Focused file listing.",
        ),
        (
            Group::Navigation,
            "First or last row",
            "Home / End",
            "Focused file listing.",
        ),
        (
            Group::Navigation,
            "Move by one page",
            "PageUp / PageDown",
            "Focused file listing.",
        ),
        (
            Group::Navigation,
            "Open focused item",
            "Enter",
            "File listing or thumbnail grid.",
        ),
        (
            Group::Navigation,
            "Expand folder",
            "Right",
            "Focused folder tree.",
        ),
        (
            Group::Navigation,
            "Collapse folder or go to parent",
            "Left",
            "Folder tree; at the root, collapses all folders.",
        ),
        (
            Group::Navigation,
            "Open tree folder",
            "Enter",
            "Focused folder tree.",
        ),
        (
            Group::Navigation,
            "Move tree cursor",
            "Up / Down",
            "Focused folder tree.",
        ),
        (
            Group::Navigation,
            "Select path suggestion",
            "Up / Down",
            "Location editor.",
        ),
        (
            Group::Navigation,
            "Complete path",
            "Tab",
            "Location editor.",
        ),
        (
            Group::Navigation,
            "Navigate to typed path",
            "Enter",
            "Location editor.",
        ),
        (
            Group::Navigation,
            "Cancel path editing",
            "Escape",
            "Location editor.",
        ),
        (
            Group::Navigation,
            "Clear file filter",
            "Escape",
            "File listing or its quick-filter field.",
        ),
        (
            Group::Navigation,
            "Return from filter to listing",
            "Enter / Down",
            "Quick-filter field; keeps the filter.",
        ),
        (
            Group::Selection,
            "Extend selection",
            "Shift+Up / Shift+Down / Shift+Home / Shift+End / Shift+PageUp / Shift+PageDown",
            "File listing.",
        ),
        (
            Group::Content,
            "Scroll content",
            "Up / Down / Left / Right",
            "Content body; horizontal arrows scroll horizontally.",
        ),
        (
            Group::Content,
            "Page through content",
            "PageUp / PageDown",
            "Content body.",
        ),
        (
            Group::Content,
            "Start or end of content",
            "Home / End",
            "Content body.",
        ),
        (
            Group::Content,
            "Move thumbnail cursor",
            "Up / Down / Left / Right / Home / End / PageUp / PageDown",
            "Thumbnail grid.",
        ),
        (
            Group::Content,
            "Extend thumbnail selection",
            "Shift+Arrow / Shift+Home / Shift+End / Shift+PageUp / Shift+PageDown",
            "Thumbnail grid.",
        ),
        (
            Group::Content,
            "Select all thumbnails",
            "Ctrl+A",
            "Thumbnail grid.",
        ),
        (
            Group::Content,
            "Clear content text selection",
            "Escape",
            "Content body when Find is closed.",
        ),
        (
            Group::Editor,
            "Toggle line comment",
            "Ctrl+/",
            "Languages with line comments.",
        ),
        (
            Group::Editor,
            "Move lines up or down",
            "Alt+Up / Alt+Down",
            "The caret's line or the selected lines.",
        ),
        (
            Group::Editor,
            "Duplicate lines",
            "Alt+Shift+Down",
            "The caret's line or the selected lines.",
        ),
        (
            Group::Editor,
            "Delete lines",
            "Ctrl+Shift+K",
            "The caret's line or the selected lines.",
        ),
        (
            Group::Editor,
            "Indent or outdent",
            "Tab / Shift+Tab",
            "The editor keeps Tab while it has focus; click another pane to leave it.",
        ),
        (
            Group::Terminal,
            "Scroll terminal history",
            "Shift+PageUp / Shift+PageDown",
            "Terminal scrollback.",
        ),
        (
            Group::Terminal,
            "Shell and terminal-program keys",
            "Ctrl+key / Alt+key / Tab / Shift+Tab / Enter / Escape / Backspace / Insert / Delete / Arrow / Home / End / PageUp / PageDown / F1-F12",
            "Forwarded to the shell or running program; behavior depends on that program.",
        ),
        (
            Group::TextAndDialogs,
            "Select, copy, cut and paste text",
            "Ctrl+A / Ctrl+C / Ctrl+X / Ctrl+V",
            "Focused text field; terminal input follows shell rules instead.",
        ),
        (
            Group::TextAndDialogs,
            "Move between controls",
            "Tab / Shift+Tab",
            "Dialogs and text fields; outside these, Tab switches panes.",
        ),
        (
            Group::TextAndDialogs,
            "Confirm form or search",
            "Enter",
            "Where supported by the dialog; not automatic approval of every prompt.",
        ),
        (
            Group::TextAndDialogs,
            "Cancel or close",
            "Escape",
            "Dismiss a dialog or popup without approving its action.",
        ),
    ] {
        rows.push(Row {
            group,
            action,
            keys: keys.into(),
            context: context.into(),
        });
    }
    if mac {
        rows.push(Row {
            group: Group::Terminal,
            action: "Copy terminal selection",
            keys: "Cmd+C".into(),
            context: "macOS terminal clipboard shortcut; Control+C still goes to the shell.".into(),
        });
    }
    for row in &mut rows {
        // Workspace Ctrl+Tab stays Control on macOS (Cmd+Tab is the system app switcher).
        let control_tab = row.keys.ends_with("Tab") && row.group == Group::Workspaces;
        if mac && control_tab {
            row.keys = row.keys.replace("Ctrl+", "Control+");
        } else if mac {
            row.keys = row.keys.replace("Ctrl+", "Cmd+");
            row.context = row.context.replace("Ctrl+", "Cmd+");
            if row.action == "Shell and terminal-program keys" {
                row.keys = row.keys.replace("Cmd+key", "Ctrl+key");
            }
        }
    }
    rows.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.action.cmp(b.action)));
    rows
}

fn matches(row: &Row, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    [row.group.label(), row.action, &row.keys, &row.context]
        .iter()
        .any(|value| value.to_lowercase().contains(&query))
}

pub(super) fn show(ui: &mut Ui, s: &Session, tokens: &Tokens) {
    hint(
        ui,
        tokens,
        "Read-only reference. Shortcuts depend on the focused pane; text fields keep their editing keys.",
    );
    let id = Id::NULL.with("preferences-shortcut-search");
    let mut query = ui.data_mut(|d| d.get_temp::<String>(id).unwrap_or_default());
    ui.add(
        egui::TextEdit::singleline(&mut query)
            .hint_text("Search shortcuts")
            .desired_width(ui.available_width())
            .char_limit(128),
    )
    .widget_info(|| egui::WidgetInfo::labeled(egui::Role::TextInput, true, "Search shortcuts"));
    ui.data_mut(|d| d.insert_temp(id, query.clone()));
    ui.add_space(8.0);
    let rows: Vec<Row> = rows(s, cfg!(target_os = "macos"))
        .into_iter()
        .filter(|row| matches(row, &query))
        .collect();
    for group in rows.chunk_by(|a, b| a.group == b.group) {
        let Some(first) = group.first() else { continue };
        section_heading(ui, tokens, first.group.label());
        let column_width = (ui.available_width() - 16.0).max(0.0) * 0.5;
        egui::Grid::new(("shortcut-reference", first.group.label()))
            .num_columns(2)
            .spacing(egui::vec2(16.0, 12.0))
            .min_col_width(column_width)
            .max_col_width(column_width)
            .show(ui, |ui| {
                for row in group {
                    ui.vertical(|ui| {
                        ui.label(row.action);
                        hint(ui, tokens, &row.context);
                    });
                    ui.label(RichText::new(&row.keys).monospace());
                    ui.end_row();
                }
            });
        ui.add_space(12.0);
    }
    if rows.is_empty() {
        hint(ui, tokens, "No shortcuts match your search.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reference_includes_every_registered_shortcut_even_when_disabled() {
        let s = Session::new().expect("session");
        let rows = rows(&s, false);
        for spec in s
            .registry
            .specs()
            .iter()
            .filter(|spec| spec.shortcut.is_some())
        {
            assert!(
                rows.iter().any(|row| row.action == spec.label
                    && row.keys.contains(spec.shortcut.expect("shortcut"))),
                "{}",
                spec.id
            );
        }
        assert!(rows.iter().any(|row| row.keys.contains("Ctrl+Shift+Tab")));
        assert!(
            rows.iter()
                .any(|row| row.keys.contains("Ctrl+1 through Ctrl+9"))
        );
        assert!(
            rows.iter()
                .any(|row| row.keys.contains("Delete / Ctrl+Backspace"))
        );
        assert!(rows.iter().any(|row| row.group == Group::Terminal));
    }

    #[test]
    fn reference_uses_platform_modifiers_and_searches_actions_keys_and_context() {
        let s = Session::new().expect("session");
        let mac = rows(&s, true);
        assert!(mac.iter().any(|row| row.keys == "Cmd+Q"));
        assert!(mac.iter().any(|row| row.keys == "Control+Tab"));
        assert!(mac.iter().all(|row| !row.keys.contains("Cmd+Tab")));
        assert!(
            mac.iter()
                .any(|row| row.keys == "Cmd+C" && row.group == Group::Terminal)
        );
        assert!(mac.iter().any(|row| row.keys.starts_with("Ctrl+key")));
        assert!(
            mac.iter().any(|row| row.keys == "Cmd+0"
                && row.context.contains("Focused Content pane owns Cmd+0"))
        );
        let rows = rows(&s, false);
        assert!(
            rows.iter().any(|row| row.keys == "Ctrl+0"
                && row.context.contains("Focused Content pane owns Ctrl+0"))
        );
        for query in ["  PASTE  ", "ctrl+q", "scrollback", "workspace tabs"] {
            assert!(rows.iter().any(|row| matches(row, query)), "{query}");
        }
        assert!(!rows.iter().any(|row| matches(row, "not-a-shortcut")));
    }
}
