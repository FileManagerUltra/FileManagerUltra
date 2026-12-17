//! Whole-document text selection for bounded, already-loaded previews.

use std::sync::Arc;

use fm_content::{Content, TextDoc};
use fm_layout::{PaneId, PaneKind};
use fm_vfs::FmError;

use crate::{CommandSpec, Params, Session, content_cmds::Body};

#[derive(Debug)]
pub struct TextSelection {
    pane: PaneId,
    document: Arc<Content>,
    pretty: bool,
}

fn document(s: &Session) -> Option<(PaneId, &Arc<Content>, bool)> {
    let pane = s.layout.focused();
    if s.pane_kind(pane) != Some(PaneKind::Content) {
        return None;
    }
    let slot = s.content_slot(pane)?;
    let Body::Static(p) = &slot.body else {
        return None;
    };
    matches!(
        &**p,
        Content::Text(_) | Content::Structured(_) | Content::Markdown(_)
    )
    .then_some((pane, p, slot.pretty || slot.source))
}

pub fn selected(s: &Session, pane: PaneId) -> bool {
    s.content_text_selection.as_ref().is_some_and(|selection| {
        document(s).is_some_and(|(current, p, pretty)| {
            current == pane
                && selection.pane == pane
                && Arc::ptr_eq(p, &selection.document)
                && pretty == selection.pretty
        })
    })
}

fn plain_text(d: &TextDoc) -> String {
    d.lines
        .iter()
        .map(|line| {
            line.iter()
                .map(|span| span.text.as_str())
                .collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn contents(p: &Content, pretty: bool) -> Result<String, FmError> {
    Ok(match p {
        Content::Text(d) => plain_text(d),
        Content::Structured(d) => plain_text(if pretty {
            d.pretty.as_ref().unwrap_or(&d.raw)
        } else {
            &d.raw
        }),
        Content::Markdown(d) if pretty => plain_text(&d.source),
        Content::Markdown(d) => fm_content::markdown::plain_text(&d.blocks),
        _ => return Err(FmError::Unsupported("no text preview")),
    })
}

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec {
            id: "content.text.select_all",
            label: "Select All Content Text",
            menu: &["Content", "Select All Text"],
            shortcut: Some("Ctrl+A"),
            params: "none",
            enabled: |s| document(s).is_some() || crate::pdf_view_cmds::pdf_focused(s),
            run: |s, params| {
                if !params.is_null() {
                    return Err(FmError::InvalidParams("no parameters expected".into()));
                }
                if crate::pdf_view_cmds::pdf_focused(s) {
                    return crate::pdf_view_cmds::select_all(s, s.layout.focused());
                }

                let (pane, p, pretty) =
                    document(s).ok_or(FmError::Unsupported("no text preview"))?;
                s.content_text_selection = Some(TextSelection {
                    pane,
                    document: p.clone(),
                    pretty,
                });
                Ok(())
            },
        },
        CommandSpec {
            id: "content.text.copy",
            label: "Copy Selected Content Text",
            menu: &["Content", "Copy Text"],
            shortcut: Some("Ctrl+C"),
            params: "none",
            enabled: |s| {
                let pane = s.layout.focused();
                selected(s, pane)
                    || (crate::pdf_view_cmds::pdf_focused(s)
                        && s.pdf_view(pane).is_some_and(|v| v.selection.is_some()))
            },
            run: |s, params: &Params| {
                if !params.is_null() {
                    return Err(FmError::InvalidParams("no parameters expected".into()));
                }
                if crate::pdf_view_cmds::pdf_focused(s) {
                    return crate::pdf_view_cmds::copy(s, s.layout.focused());
                }
                if !selected(s, s.layout.focused()) {
                    return Err(FmError::Unsupported("no content text selection"));
                }
                let (pane, p, pretty) =
                    document(s).ok_or(FmError::Unsupported("no text preview"))?;
                // The preview keeps only part of a large file and clips long lines: copy the
                // file itself whenever the preview is its text.
                let file = crate::content_text_copy::from_file(p, pretty).and_then(|format| {
                    s.content_slot(pane)
                        .and_then(|slot| slot.subject.clone())
                        .filter(|e| e.kind == fm_vfs::EntryKind::File)
                        .map(|entry| (entry, format))
                });
                if let Some((entry, format)) = file {
                    return s.copy_file_text(&entry, format);
                }
                let text = contents(p, pretty)?;
                s.clipboard_out = Some(text);
                Ok(())
            },
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::content_cmds::ContentSlot;
    use fm_content::{Class, Span};

    fn text(lines: &[&str]) -> Content {
        Content::Text(TextDoc {
            lines: lines
                .iter()
                .map(|text| {
                    vec![Span {
                        text: (*text).into(),
                        class: Class::Plain,
                    }]
                })
                .collect(),
            lang: "text".into(),
            truncated: false,
            total_bytes: 0,
        })
    }

    #[test]
    fn selects_and_copies_all_rows_and_rejects_stale_content() {
        let mut s = Session::new().expect("session");
        assert!(
            s.dispatch("content.text.select_all", &Params::Null)
                .is_err()
        );
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Content;
        let mut slot = ContentSlot::new();
        let lines: Vec<String> = (0..100).map(|n| format!("row-{n:03} 漢")).collect();
        let refs: Vec<&str> = lines.iter().map(String::as_str).collect();
        slot.body = Body::Static(Arc::new(text(&refs)));
        s.contents.slots.insert(pane, slot);
        assert!(s.dispatch("content.text.copy", &Params::Null).is_err());
        s.dispatch("content.text.select_all", &Params::Null)
            .expect("select");
        s.dispatch("content.text.copy", &Params::Null)
            .expect("copy");
        assert_eq!(s.clipboard_out.take().expect("clipboard"), lines.join("\n"));
        s.contents.slots.get_mut(&pane).expect("slot").pretty = true;
        assert!(!selected(&s, pane));
        assert!(s.dispatch("content.text.copy", &Params::Null).is_err());
        s.contents.slots.get_mut(&pane).expect("slot").pretty = false;
        s.contents.slots.get_mut(&pane).expect("slot").body =
            Body::Static(Arc::new(text(&["new"])));
        assert!(!selected(&s, pane));
        assert!(s.dispatch("content.text.copy", &Params::Null).is_err());
        for id in ["content.text.select_all", "content.text.copy"] {
            for bad in [
                serde_json::json!({}),
                serde_json::json!("x"),
                serde_json::json!([1]),
            ] {
                assert!(s.dispatch(id, &bad).is_err());
            }
        }
    }

    #[test]
    fn markdown_and_structured_copy_match_displayed_content() {
        let md = Content::Markdown(fm_content::markdown::MdDoc {
            blocks: fm_content::markdown::parse(
                "# Title\n\nHello **world**.\n\n```rs\nlet x = 1;\n```",
            ),
            source: Default::default(),
            truncated: false,
            total_bytes: 0,
        });
        assert_eq!(
            contents(&md, false).expect("markdown"),
            "Title\nHello world.\nlet x = 1;"
        );
        let Content::Markdown(mut doc) = md else {
            panic!("markdown")
        };
        doc.source = TextDoc {
            lines: vec![vec![Span {
                text: "# Title".into(),
                class: Class::Plain,
            }]],
            ..Default::default()
        };
        assert_eq!(
            contents(&Content::Markdown(doc), true).expect("source"),
            "# Title"
        );
        let Content::Text(raw) = text(&["{\"a\":1}"]) else {
            panic!("text")
        };
        let Content::Text(pretty) = text(&["{", "  \"a\": 1", "}"]) else {
            panic!("text")
        };
        let structured = Content::Structured(fm_content::StructDoc {
            format: fm_content::Format::Json,
            raw,
            pretty: Ok(pretty),
            pretty_note: None,
        });
        assert_eq!(contents(&structured, false).expect("raw"), "{\"a\":1}");
        assert_eq!(
            contents(&structured, true).expect("pretty"),
            "{\n  \"a\": 1\n}"
        );
    }

    #[test]
    fn rich_markdown_copy_preserves_tasks_tables_and_nested_blocks() {
        let mut s = Session::new().expect("session");
        let pane = s.layout.focused();
        s.layout.state_mut(pane).expect("pane").kind = PaneKind::Content;
        let mut slot = ContentSlot::new();
        slot.body = Body::Static(Arc::new(Content::Markdown(fm_content::markdown::MdDoc {
            blocks: fm_content::markdown::parse(
                "- [x] **done**\n  - nested\n- [ ] pending\n\n> quoted\n\n| A | B |\n| - | - |\n| `one` | ~~two~~ |\n\n```rs\nlet x = 1;\n```",
            ),
            source: Default::default(),
            truncated: false,
            total_bytes: 0,
        })));
        s.contents.slots.insert(pane, slot);
        s.dispatch("content.text.select_all", &Params::Null)
            .expect("select");
        s.dispatch("content.scale.in", &Params::Null)
            .expect("zoom keeps selection");
        s.dispatch("content.text.copy", &Params::Null)
            .expect("copy");
        assert_eq!(
            s.clipboard_out.take().expect("clipboard"),
            "[x] done\n  • nested\n[ ] pending\nquoted\nA\tB\none\ttwo\nlet x = 1;"
        );
    }
}
