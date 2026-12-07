//! The branch picker shared by the Diff view (compare with a revision) and the Git pane
//! (check out a branch): a search box, then Recent, Local, Remote and optionally Tags, with
//! `feature/x` style names folded into folders. It only reports what was picked; the caller
//! dispatches the command.

use egui::{Rect, RichText, ScrollArea, Ui, vec2};
use fm_engine::git::refs::Refs;

use crate::theme::Tokens;

/// What the user chose.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// A listed branch or tag.
    Name(String),
    /// Text typed into the search box and confirmed with Enter.
    Typed(String),
    /// The "HEAD (last commit)" row.
    Head,
    /// The "New branch" row, with the typed name.
    NewBranch(String),
}

/// How a picker looks and what it offers.
pub struct Picker<'a> {
    /// Distinguishes this picker's state (search text, folds, size) from others.
    pub salt: egui::Id,
    /// The button it drops down from.
    pub below: Rect,
    pub hint: &'a str,
    /// `None` while the list is loading.
    pub refs: Option<&'a Refs>,
    /// Why the list could not be read.
    pub error: Option<&'a str>,
    /// Highlighted as the current choice.
    pub selected: &'a str,
    /// Show a "HEAD (last commit)" row first.
    pub head: bool,
    pub tags: bool,
    /// Offer "New branch" for a typed name that is not listed.
    pub new_branch: bool,
    /// Tooltip of a branch row.
    pub row_tip: &'a str,
    /// Name of the current branch for the "New branch … from" text.
    pub from: Option<&'a str>,
}

/// The outcome of one frame.
#[derive(Debug, Default)]
pub struct Shown {
    pub picked: Option<Picked>,
    /// Escape, a click outside or a pick: the caller closes the picker.
    pub close: bool,
}

impl Picker<'_> {
    pub fn show(self, ui: &mut Ui, tokens: &Tokens) -> Shown {
        let search_id = self.salt.with("q");
        let seen_id = self.salt.with("seen");
        let mut query: String = ui.data(|d| d.get_temp(search_id)).unwrap_or_default();
        let mut picked: Option<Picked> = None;
        let mut close = ui.input(|i| i.key_pressed(egui::Key::Escape));
        let below = self.below;
        let area = egui::Area::new(self.salt.with("area"))
            .order(egui::Order::Foreground)
            .fixed_pos(below.left_bottom() + vec2(0.0, 2.0))
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    // Drag the bottom-right corner to resize; the size is remembered.
                    let screen = ui.ctx().content_rect();
                    let max = vec2(
                        (screen.right() - below.left() - 8.0).max(320.0),
                        (screen.bottom() - below.bottom() - 12.0).max(200.0),
                    );
                    egui::Resize::default()
                        .id_salt(self.salt.with("size"))
                        .default_size(vec2(520.0_f32.min(max.x), 460.0_f32.min(max.y)))
                        .min_size(vec2(300.0, 180.0))
                        .max_size(max)
                        .with_stroke(false)
                        .show(ui, |ui| {
                            self.body(ui, tokens, &mut query, &mut picked, seen_id);
                        });
                });
            });
        ui.data_mut(|d| d.insert_temp(search_id, query));
        let outside = ui.input(|i| i.pointer.any_pressed())
            && ui
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|p| !area.response.rect.contains(p) && !below.contains(p));
        close |= outside || picked.is_some();
        if close {
            ui.data_mut(|d| {
                d.remove::<bool>(seen_id);
                d.remove::<String>(search_id);
            });
        }
        Shown { picked, close }
    }

    fn body(
        &self,
        ui: &mut Ui,
        tokens: &Tokens,
        query: &mut String,
        picked: &mut Option<Picked>,
        seen_id: egui::Id,
    ) {
        let search = ui.add(
            egui::TextEdit::singleline(query)
                .hint_text(self.hint)
                .desired_width(f32::INFINITY),
        );
        if !search.has_focus() && !ui.data(|d| d.get_temp::<bool>(seen_id).unwrap_or(false)) {
            search.request_focus();
        }
        ui.data_mut(|d| d.insert_temp(seen_id, true));
        let typed = query.trim().to_string();
        let listed = self.refs.is_some_and(|r| {
            r.local
                .iter()
                .chain(&r.remote)
                .chain(r.tags.iter().filter(|_| self.tags))
                .any(|n| *n == typed)
        });
        let can_create = self.new_branch
            && !typed.is_empty()
            && !listed
            && fm_engine::git::branch::check_name(&typed).is_ok();
        if search.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) && !typed.is_empty()
        {
            *picked = if listed || !self.new_branch {
                Some(Picked::Typed(typed.clone()))
            } else if can_create {
                Some(Picked::NewBranch(typed.clone()))
            } else {
                None
            };
        }
        ui.add_space(4.0);
        if can_create {
            let text = match self.from {
                Some(from) => format!("+ New branch \"{typed}\" from {from}"),
                None => format!("+ New branch \"{typed}\""),
            };
            if ui
                .selectable_label(false, RichText::new(text).color(tokens.accent_text))
                .on_hover_text("Create this branch at the current commit and switch to it (Enter)")
                .clicked()
            {
                *picked = Some(Picked::NewBranch(typed.clone()));
            }
        } else if self.new_branch
            && !typed.is_empty()
            && !listed
            && let Err(e) = fm_engine::git::branch::check_name(&typed)
        {
            ui.label(RichText::new(e.to_string()).color(tokens.text_muted));
        }
        let q = typed.to_lowercase();
        let Some(refs) = self.refs else {
            let text = match self.error {
                Some(e) => format!("Could not list the branches: {e}"),
                None => "Loading…".to_string(),
            };
            ui.label(RichText::new(text).color(tokens.text_muted));
            return;
        };
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                if self.head
                    && (q.is_empty() || "head".contains(&q))
                    && ui
                        .selectable_label(self.selected == "HEAD", "HEAD (last commit)")
                        .on_hover_text("Compare with the last commit")
                        .clicked()
                {
                    *picked = Some(Picked::Head);
                }
                let mut sections: Vec<(&str, &[String])> = vec![
                    ("Recent", &refs.recent),
                    ("Local", &refs.local),
                    ("Remote", &refs.remote),
                ];
                if self.tags {
                    sections.push(("Tags", &refs.tags));
                }
                for (title, names) in sections {
                    let shown: Vec<&str> = names
                        .iter()
                        .map(String::as_str)
                        .filter(|n| q.is_empty() || n.to_lowercase().contains(&q))
                        .collect();
                    if shown.is_empty() {
                        continue;
                    }
                    let open = (!q.is_empty() || title == "Recent").then_some(true);
                    egui::CollapsingHeader::new(RichText::new(title).strong())
                        .id_salt(self.salt.with(("sec", title)))
                        .default_open(title == "Recent" || title == "Local")
                        .open(open)
                        .show(ui, |ui| {
                            self.names_tree(
                                ui,
                                title,
                                &shown,
                                refs.current.as_deref(),
                                tokens,
                                picked,
                            );
                        });
                }
                if refs.truncated {
                    ui.label(
                        RichText::new("List truncated; type a name and press Enter.")
                            .color(tokens.text_muted),
                    );
                }
            });
    }

    /// Names grouped by their first `/` segment into collapsible folders (one level, like
    /// branch prefixes `feature/` and `bugfix/`); the rest are leaves.
    fn names_tree(
        &self,
        ui: &mut Ui,
        section: &str,
        names: &[&str],
        current: Option<&str>,
        tokens: &Tokens,
        picked: &mut Option<Picked>,
    ) {
        let mut folders: std::collections::BTreeMap<&str, Vec<&str>> =
            std::collections::BTreeMap::new();
        let mut leaves: Vec<&str> = Vec::new();
        for name in names {
            match name.split_once('/') {
                Some((head, _)) if section != "Remote" || name.matches('/').count() > 1 => {
                    folders.entry(head).or_default().push(name);
                }
                _ => leaves.push(name),
            }
        }
        let leaf = |ui: &mut Ui, name: &str, picked: &mut Option<Picked>| {
            let star = current == Some(name);
            let text = if star {
                format!("* {name}")
            } else {
                name.to_string()
            };
            let label = if star {
                RichText::new(text).color(tokens.accent)
            } else {
                RichText::new(text)
            };
            let tip = if star && self.new_branch {
                "The branch you are on"
            } else {
                self.row_tip
            };
            if ui
                .selectable_label(self.selected == name, label)
                .on_hover_text(tip)
                .clicked()
            {
                *picked = Some(Picked::Name(name.to_string()));
            }
        };
        for name in &leaves {
            leaf(ui, name, picked);
        }
        for (folder, members) in folders {
            egui::CollapsingHeader::new(folder)
                .id_salt(self.salt.with(("folder", section, folder)))
                .default_open(false)
                .show(ui, |ui| {
                    for name in members {
                        leaf(ui, name, picked);
                    }
                });
        }
    }
}
