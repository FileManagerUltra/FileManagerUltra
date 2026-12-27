//! Read-only document layout over the worker-produced Markdown tree.

use std::collections::HashMap;
use std::sync::Arc;

use egui::text::LayoutJob;
use egui::{Align, FontId, Id, Layout, RichText, ScrollArea, Stroke, TextFormat, Ui, vec2};
use fm_content::markdown::{Alignment, CodeBlock, Grid, Inline, MdBlock, MdDoc, MdImage, Table};
use fm_content::mermaid::{self, Diagram};
use fm_content::thumbs::Thumb;
use fm_engine::md_diagrams::MdDiagramState;
use fm_engine::md_images::MdImageState;
use fm_layout::PaneId;

use super::mermaid_ui::{self, DiagramStates};
use super::{find, paged_scroll, remember_scroll, select_edge_scroll, selection_job};
use crate::{markdown_fonts, theme::Tokens};
use fm_engine::content_cmds::PreviewTop;

/// What the engine knows about each image URL of the document; `None` = not requested yet.
pub(super) type ImageStates = HashMap<String, Option<MdImageState>>;

type Textures = HashMap<usize, (Arc<Thumb>, egui::TextureHandle)>;
type DiagramTextures = HashMap<usize, (Arc<Diagram>, egui::TextureHandle)>;

/// What the engine knows about a document's images and diagrams. `None`: that kind is not
/// drawn here (cards, source view, diagrams turned off).
#[derive(Default)]
pub(super) struct MdInputs {
    pub images: Option<ImageStates>,
    pub diagrams: Option<DiagramStates>,
    /// Mermaid blocks shown as source (code-block indices).
    pub diagram_sources: Vec<usize>,
}

/// What the document needs that the engine has not been asked for yet.
#[derive(Default)]
pub(super) struct MdWants {
    pub images: Vec<String>,
    /// Code-block indices of Mermaid diagrams.
    pub diagrams: Vec<usize>,
    /// A Mermaid block to switch between diagram and source.
    pub toggle: Option<usize>,
    /// A drawn diagram to copy as an image.
    pub copy_image: Option<usize>,
    /// Not Markdown: the shown picture is drawn larger than it was decoded and wants a
    /// sharper decode with this longest side (`content.image.full`).
    pub full_image: Option<u32>,
}

/// Every distinct image URL of the document, in order.
pub(super) fn image_urls(doc: &MdDoc, dark: bool) -> Vec<String> {
    fn walk(blocks: &[MdBlock], dark: bool, out: &mut Vec<String>) {
        for block in blocks {
            match block {
                MdBlock::Images(images) => {
                    for image in images {
                        let url = image.url_for(dark);
                        if !out.iter().any(|u| u == url) {
                            out.push(url.to_string());
                        }
                    }
                }
                MdBlock::Table(t) => {
                    for image in t.images.iter().flatten().flatten() {
                        let url = image.url_for(dark);
                        if !out.iter().any(|u| u == url) {
                            out.push(url.to_string());
                        }
                    }
                }
                MdBlock::Quote(children) | MdBlock::Centered(children) => walk(children, dark, out),
                MdBlock::List { items, .. } => {
                    for item in items {
                        walk(&item.blocks, dark, out);
                    }
                }
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&doc.blocks, dark, &mut out);
    out
}

/// Height of a line of running text `size` points large.
fn body_row(ui: &Ui, tokens: &Tokens, size: f32) -> f32 {
    tokens.text_row(ui, &markdown_fonts::font(ui.ctx(), size, false))
}

fn inline_job(ui: &Ui, tokens: &Tokens, parts: &[Inline], size: f32, strong: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    // Inline code and bold keep the height of the text around them.
    let row_h = body_row(ui, tokens, size);
    for part in parts {
        let font = if part.code {
            FontId::monospace(size * 0.9)
        } else {
            markdown_fonts::font(ui.ctx(), size, strong || part.bold)
        };
        let color = if part.link.is_some() {
            tokens.accent_text
        } else {
            tokens.text
        };
        let mut format = TextFormat::simple(font, color);
        format.italics = part.italic;
        format.line_height = Some(row_h);
        if part.strike {
            format.strikethrough = Stroke::new(1.0, color);
        }
        if part.link.is_some() {
            format.underline = Stroke::new(1.0, color);
        }
        if part.code {
            format.background = tokens.hover_bg;
        }
        job.append(&part.text, 0.0, format);
    }
    if ui.layout().horizontal_align() == Align::Center {
        job.halign = Align::Center;
    }
    selection_job(ui, tokens, job)
}

/// The link under `pointer`, found from the laid-out glyphs so wrapped and mixed-format text
/// hit-tests exactly. `origin` is where the galley's rect starts on screen.
fn link_at<'a>(
    parts: &'a [Inline],
    galley: &egui::Galley,
    origin: egui::Pos2,
    pointer: egui::Pos2,
) -> Option<&'a str> {
    let local = pointer - origin;
    let mut index = 0usize;
    for placed in &galley.rows {
        let row_hit = local.y >= placed.pos.y && local.y < placed.pos.y + placed.row.height();
        for glyph in &placed.row.glyphs {
            let left = placed.pos.x + glyph.pos.x;
            if row_hit && local.x >= left && local.x < left + glyph.advance_width {
                return link_of(parts, index);
            }
            index += 1;
        }
        if placed.ends_with_newline {
            index += 1;
        }
    }
    None
}

fn link_of(parts: &[Inline], mut index: usize) -> Option<&str> {
    for part in parts {
        let len = part.text.chars().count();
        if index < len {
            return part.link.as_deref();
        }
        index -= len;
    }
    None
}

/// Pointing-hand cursor, tooltip and click handling for the link under the pointer.
fn follow_link(
    response: &egui::Response,
    galley: &egui::Galley,
    parts: &[Inline],
    actions: &mut CodeActions,
) {
    let Some(pointer) = response.hover_pos() else {
        return;
    };
    let origin = response.rect.min - galley.rect.min.to_vec2();
    let Some(url) = link_at(parts, galley, origin, pointer) else {
        return;
    };
    response.ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
    egui::Tooltip::always_open(
        response.ctx.clone(),
        response.layer_id,
        response.id.with("link"),
        egui::PopupAnchor::Pointer,
    )
    .show(|ui| {
        ui.label(url);
    });
    if response.clicked() {
        actions.link = Some(url.to_string());
    }
}

fn inline(
    ui: &mut Ui,
    tokens: &Tokens,
    parts: &[Inline],
    size: f32,
    strong: bool,
    actions: &mut CodeActions,
) {
    let (response, galley) = find::label_with_galley(
        ui,
        tokens,
        inline_job(ui, tokens, parts, size, strong),
        true,
    );
    follow_link(&response, &galley, parts, actions);
}

/// Icons of the code and diagram header controls.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Icon {
    /// Two overlapping sheets.
    Copy,
    /// `</>`: show the source code.
    Source,
    /// Three connected boxes: draw the diagram.
    Diagram,
    /// A framed landscape: copy as a picture.
    Image,
}

fn paint_icon(painter: &egui::Painter, rect: egui::Rect, icon: Icon, tokens: &Tokens) {
    let edge = rect.width();
    let stroke = Stroke::new(tokens.border_width.max(1.0), tokens.text);
    let inner = rect.shrink(edge * 0.22);
    let (w, h) = (inner.width(), inner.height());
    let at = |x: f32, y: f32| inner.min + vec2(w * x, h * y);
    match icon {
        Icon::Copy => {
            let shift = edge * 0.16;
            painter.rect_stroke(
                inner
                    .translate(vec2(-shift * 0.4, -shift * 0.4))
                    .shrink(shift * 0.5),
                1.0,
                stroke,
                egui::StrokeKind::Inside,
            );
            painter.rect(
                inner
                    .translate(vec2(shift * 0.4, shift * 0.4))
                    .shrink(shift * 0.5),
                1.0,
                tokens.hover_bg,
                stroke,
                egui::StrokeKind::Inside,
            );
        }
        Icon::Source => {
            painter.add(egui::Shape::line(
                vec![at(0.3, 0.2), at(0.0, 0.5), at(0.3, 0.8)],
                stroke,
            ));
            painter.add(egui::Shape::line(
                vec![at(0.7, 0.2), at(1.0, 0.5), at(0.7, 0.8)],
                stroke,
            ));
            painter.line_segment([at(0.58, 0.12), at(0.42, 0.88)], stroke);
        }
        Icon::Diagram => {
            let node = |cx: f32, cy: f32| {
                egui::Rect::from_center_size(at(cx, cy), vec2(w * 0.36, h * 0.28))
            };
            let (top, left, right) = (node(0.5, 0.14), node(0.18, 0.86), node(0.82, 0.86));
            for n in [top, left, right] {
                painter.rect_stroke(n, 1.0, stroke, egui::StrokeKind::Inside);
            }
            painter.line_segment([top.center_bottom(), left.center_top()], stroke);
            painter.line_segment([top.center_bottom(), right.center_top()], stroke);
        }
        Icon::Image => {
            painter.rect_stroke(inner, 1.0, stroke, egui::StrokeKind::Inside);
            painter.add(egui::Shape::line(
                vec![
                    at(0.1, 0.85),
                    at(0.4, 0.5),
                    at(0.6, 0.7),
                    at(0.75, 0.55),
                    at(0.9, 0.85),
                ],
                stroke,
            ));
            painter.circle_stroke(at(0.7, 0.3), w * 0.1, stroke);
        }
    }
}

/// A translucent icon button of code panels and diagrams (opaque when hovered or focused),
/// with `label` as tooltip and accessible name; true when activated.
fn icon_control(
    ui: &mut Ui,
    tokens: &Tokens,
    rect: egui::Rect,
    id: Id,
    icon: Icon,
    label: &str,
) -> bool {
    let response = ui.interact(rect, id, egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, response.enabled(), label));
    let mut painter = ui.painter().clone();
    painter.multiply_opacity(if response.hovered() || response.has_focus() {
        1.0
    } else {
        0.5
    });
    painter.rect_filled(rect, tokens.corner_radius, tokens.hover_bg);
    paint_icon(&painter, rect, icon, tokens);
    let clicked = response.clicked();
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label);
    clicked
}

/// What was activated in a code or diagram header.
#[derive(Clone, Copy, Default)]
struct HeaderClicks {
    copied: bool,
    toggled: bool,
    image: bool,
}

/// Extra controls of a Mermaid block's header.
#[derive(Clone, Copy, Default)]
struct MermaidControls {
    /// Show source (on a diagram) or Show diagram (on its source).
    toggle: Option<(Icon, &'static str)>,
    copy_image: bool,
}

/// The header row of code panels and diagrams: the language on the left, icon controls on
/// the right (from the right: copy, copy as image, show source/diagram).
fn header_controls(
    ui: &mut Ui,
    tokens: &Tokens,
    header: egui::Rect,
    language: &str,
    copy_label: &str,
    extra: MermaidControls,
    path: Id,
) -> HeaderClicks {
    let edge = header.height();
    let gap = 6.0;
    let mut right = header.right();
    let mut slot = || {
        let rect =
            egui::Rect::from_min_size(egui::pos2(right - edge, header.top()), vec2(edge, edge));
        right -= edge + gap;
        rect
    };
    let mut clicks = HeaderClicks {
        copied: icon_control(
            ui,
            tokens,
            slot(),
            path.with("copy-code"),
            Icon::Copy,
            copy_label,
        ),
        ..HeaderClicks::default()
    };
    if extra.copy_image {
        clicks.image = icon_control(
            ui,
            tokens,
            slot(),
            path.with("copy-image"),
            Icon::Image,
            "Copy diagram as image",
        );
    }
    if let Some((icon, label)) = extra.toggle {
        clicks.toggled = icon_control(ui, tokens, slot(), path.with("toggle-source"), icon, label);
    }
    if !language.is_empty() {
        ui.painter()
            .with_clip_rect(
                egui::Rect::from_min_max(header.min, egui::pos2(right, header.bottom()))
                    .intersect(ui.clip_rect()),
            )
            .text(
                header.left_center(),
                egui::Align2::LEFT_CENTER,
                language,
                markdown_fonts::font(ui.ctx(), tokens.font_size * 0.8, true),
                tokens.text_muted,
            );
    }
    clicks
}

fn code(
    ui: &mut Ui,
    tokens: &Tokens,
    code: &CodeBlock,
    wrap: bool,
    path: Id,
    extra: MermaidControls,
) -> HeaderClicks {
    let mut clicks = HeaderClicks::default();
    egui::Frame::NONE
        .fill(tokens.panel)
        .stroke(Stroke::new(tokens.border_width, tokens.border))
        .corner_radius(tokens.corner_radius)
        .inner_margin(12.0)
        .show(ui, |ui| {
            ui.set_width((ui.available_width()).max(1.0));
            let edge = tokens.font_size * 1.5;
            let (header, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), edge), egui::Sense::hover());
            clicks = header_controls(
                ui,
                tokens,
                header,
                &code.language,
                "Copy code block",
                extra,
                path,
            );
            ui.add_space(4.0);
            let mut job = LayoutJob::default();
            let font = FontId::monospace(tokens.font_size * 0.88);
            let row_h = tokens.text_row(ui, &font);
            let format = |color| TextFormat {
                line_height: Some(row_h),
                ..TextFormat::simple(font.clone(), color)
            };
            for (n, line) in code.text.split('\n').enumerate() {
                if n != 0 {
                    job.append("\n", 0.0, format(tokens.text));
                }
                let highlighted = code.lines.get(n).filter(|spans| {
                    spans.iter().map(|s| s.text.len()).sum::<usize>() == line.len()
                        && spans.iter().map(|s| s.text.as_str()).collect::<String>() == line
                });
                if let Some(spans) = highlighted {
                    for span in spans {
                        job.append(&span.text, 0.0, format(tokens.syntax(span.class)));
                    }
                } else {
                    job.append(line, 0.0, format(tokens.text));
                }
            }
            let job = selection_job(ui, tokens, job);
            if wrap {
                find::label(ui, tokens, job, true);
            } else {
                ScrollArea::horizontal()
                    .id_salt(path.with("code"))
                    .show(ui, |ui| {
                        select_edge_scroll(ui, egui::Vec2b::new(true, false));
                        find::label(ui, tokens, job, false);
                    });
            }
        });
    clicks
}

#[derive(Default)]
struct CodeActions {
    next: usize,
    clicked: Option<usize>,
    link: Option<String>,
    /// `None` in cards without image access: images stay text placeholders.
    images: Option<ImageStates>,
    /// URLs the engine has not been asked for yet.
    want: Vec<String>,
    /// Some image is still loading; repaint soon.
    waiting: bool,
    textures: Textures,
    textures_used: Textures,
    /// `None` where diagrams are not drawn: Mermaid blocks stay code.
    diagrams: Option<DiagramStates>,
    want_diagrams: Vec<usize>,
    /// Mermaid blocks the user switched to their source.
    diagram_sources: Vec<usize>,
    /// The block whose diagram/source button was activated this frame.
    toggled: Option<usize>,
    /// The diagram to copy as an image.
    copy_image: Option<usize>,
    /// Where the document's blocks start on screen, then where the last one ends; `None`
    /// while drawing blocks inside another.
    tops: Option<Vec<f32>>,
    diagram_textures: DiagramTextures,
    diagram_textures_used: DiagramTextures,
}

/// A Mermaid block drawn as a diagram or its placeholder (`true`), or nothing (`false`), in
/// which case the caller draws it as code; a reason line comes first when it failed.
fn mermaid_block(
    ui: &mut Ui,
    tokens: &Tokens,
    c: &CodeBlock,
    index: usize,
    wrap: bool,
    path: Id,
    actions: &mut CodeActions,
) -> bool {
    let Some(states) = actions.diagrams.as_ref() else {
        return false;
    };
    if !mermaid::is_mermaid(&c.language) {
        return false;
    }
    let Some(state) = states.get(&index).cloned() else {
        mermaid_ui::reason(ui, tokens, "too many diagrams in this document");
        return false;
    };
    match state {
        Some(MdDiagramState::Failed(why)) => {
            mermaid_ui::reason(ui, tokens, &why);
            false
        }
        _ if actions.diagram_sources.contains(&index) => {
            let controls = MermaidControls {
                toggle: Some((Icon::Diagram, "Show diagram")),
                copy_image: false,
            };
            let clicks = code(ui, tokens, c, wrap, path, controls);
            if clicks.copied {
                actions.clicked = Some(index);
            }
            if clicks.toggled {
                actions.toggled = Some(index);
            }
            true
        }
        Some(MdDiagramState::Ready(drawn)) => {
            let key = Arc::as_ptr(&drawn) as usize;
            let reused = actions
                .diagram_textures_used
                .get(&key)
                .cloned()
                .or_else(|| actions.diagram_textures.remove(&key));
            let (_, texture) = reused.unwrap_or_else(|| {
                let image = egui::ColorImage::from_rgba_unmultiplied(
                    [drawn.thumb.width as usize, drawn.thumb.height as usize],
                    &drawn.thumb.rgba,
                );
                let texture = ui.ctx().load_texture(
                    format!("pv-mermaid-{key}"),
                    image,
                    egui::TextureOptions::LINEAR,
                );
                (drawn.clone(), texture)
            });
            find::skip(ui);
            let header = mermaid_ui::diagram(ui, tokens, &c.text, &drawn, &texture);
            actions.diagram_textures_used.insert(key, (drawn, texture));
            let controls = MermaidControls {
                toggle: Some((Icon::Source, "Show source")),
                copy_image: true,
            };
            let clicks = header_controls(
                ui,
                tokens,
                header,
                &c.language,
                "Copy diagram source",
                controls,
                path,
            );
            if clicks.copied {
                actions.clicked = Some(index);
            }
            if clicks.image {
                actions.copy_image = Some(index);
            }
            if clicks.toggled {
                actions.toggled = Some(index);
            }
            true
        }
        Some(MdDiagramState::Pending) | None => {
            if state.is_none() && !actions.want_diagrams.contains(&index) {
                actions.want_diagrams.push(index);
            }
            find::skip(ui);
            mermaid_ui::placeholder(ui, tokens, &c.text);
            true
        }
    }
}

/// An image, or the alt-text placeholder explaining why there is none.
fn image(ui: &mut Ui, tokens: &Tokens, img: &MdImage, actions: &mut CodeActions) {
    let url = img.url_for(tokens.dark);
    // Not requested yet: asked for only once its place comes near the view, so a long
    // document with many pictures decodes them as they scroll in.
    let mut unrequested = false;
    let state = match &actions.images {
        None => None,
        Some(states) => match states.get(url) {
            Some(Some(state)) => Some(state.clone()),
            _ => {
                unrequested = true;
                Some(MdImageState::Pending)
            }
        },
    };
    let label = if img.alt.is_empty() {
        "[Image]".to_string()
    } else {
        format!("[Image: {}]", img.alt)
    };
    let hover = if img.title.is_empty() {
        img.alt.clone()
    } else {
        img.title.clone()
    };
    let (response, note) = match state {
        Some(MdImageState::Ready(thumb)) => {
            let key = Arc::as_ptr(&thumb) as usize;
            let reused = actions
                .textures_used
                .get(&key)
                .cloned()
                .or_else(|| actions.textures.remove(&key));
            let (_, tex) = reused.unwrap_or_else(|| {
                let ci = egui::ColorImage::from_rgba_unmultiplied(
                    [thumb.width as usize, thumb.height as usize],
                    &thumb.rgba,
                );
                let tex =
                    ui.ctx()
                        .load_texture(format!("pv-md-{key}"), ci, egui::TextureOptions::LINEAR);
                (thumb.clone(), tex)
            });
            let sense = if img.link.is_some() {
                egui::Sense::click()
            } else {
                egui::Sense::hover()
            };
            let size = image_size(ui, &thumb, img, ui.available_width());
            let response = ui.add(egui::Image::new((tex.id(), size)).sense(sense));
            actions.textures_used.insert(key, (thumb, tex));
            (response, None)
        }
        // A picture inside the document (RTF) says why it is missing in place.
        Some(MdImageState::Failed(why)) if url.starts_with("embedded:") => {
            (reserve(ui, tokens, img, &format!("[{why}]")), None)
        }
        Some(MdImageState::Failed(why)) => (reserve(ui, tokens, img, &label), Some(why)),
        Some(MdImageState::Blocked) => (
            reserve(ui, tokens, img, &label),
            Some("Remote image blocked. Enable it in Preferences > Content.".to_string()),
        ),
        Some(MdImageState::Pending) => {
            actions.waiting = true;
            let response = reserve(ui, tokens, img, &label);
            let near = response.rect.expand2(vec2(0.0, ui.clip_rect().height()));
            if unrequested && ui.is_rect_visible(near) && !actions.want.iter().any(|u| u == url) {
                actions.want.push(url.to_string());
            }
            (response, Some("Loading…".to_string()))
        }
        None => (reserve(ui, tokens, img, &label), None),
    };
    let response = match (note, hover.is_empty()) {
        (Some(note), true) => response.on_hover_text(note),
        (Some(note), false) => response.on_hover_text(format!("{hover}\n{note}")),
        (None, false) => response.on_hover_text(hover),
        (None, true) => response,
    };
    if let Some(link) = &img.link {
        let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
        if response.clicked() {
            actions.link = Some(link.clone());
        }
    }
}

/// The text standing in for an image; when the document gives the picture's size (RTF),
/// a frame of that size, so the layout does not jump once it loads.
fn reserve(ui: &mut Ui, tokens: &Tokens, img: &MdImage, text: &str) -> egui::Response {
    let (Some(w), Some(h)) = (img.width, img.height) else {
        return ui.label(tokens.muted(text));
    };
    let scale = super::content_scale(ui);
    let room = ui.available_width().max(1.0);
    let mut size = vec2(w as f32, h as f32) * scale;
    if size.x > room {
        size *= room / size.x;
    }
    // Never smaller than its text: a tiny picture's reason must stay readable.
    let pad = vec2(8.0, 4.0) * scale;
    let galley = ui.painter().layout(
        text.to_string(),
        FontId::proportional(tokens.font_size * 0.9 * scale),
        tokens.text_muted,
        (size.x.max(room.min(320.0 * scale)) - 2.0 * pad.x).max(8.0),
    );
    let size = size
        .max(galley.size() + 2.0 * pad)
        .min(vec2(room, f32::INFINITY));
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        ui.painter().rect_stroke(
            rect,
            tokens.corner_radius,
            Stroke::new(1.0, tokens.border),
            egui::StrokeKind::Inside,
        );
        let at = rect.center() - galley.size() / 2.0;
        ui.painter()
            .with_clip_rect(rect.intersect(ui.clip_rect()))
            .galley(at, galley, tokens.text_muted);
    }
    response
}

fn has_glyphs(g: &egui::Galley) -> bool {
    g.rows.iter().any(|r| !r.row.glyphs.is_empty())
}

/// On-screen size: the requested HTML width or the natural size, never wider than `room`.
fn image_size(ui: &Ui, thumb: &Thumb, img: &MdImage, room: f32) -> egui::Vec2 {
    let scale = super::content_scale(ui);
    let natural = vec2(thumb.width as f32, thumb.height as f32) * scale;
    let wanted = img.width.map_or(natural.x, |w| w as f32 * scale);
    let fit = (room.max(1.0) / wanted.max(1.0)).min(1.0);
    vec2(wanted, wanted * natural.y / natural.x.max(1.0)) * fit
}

/// Height `image` will occupy in a column `width` wide.
fn image_height(ui: &Ui, tokens: &Tokens, img: &MdImage, width: f32, actions: &CodeActions) -> f32 {
    if let Some(Some(MdImageState::Ready(thumb))) = actions
        .images
        .as_ref()
        .and_then(|s| s.get(img.url_for(tokens.dark)))
    {
        image_size(ui, thumb, img, width).y
    } else {
        body_row(ui, tokens, tokens.font_size)
    }
}

/// One row of images that wraps like text.
fn images(ui: &mut Ui, tokens: &Tokens, row: &[MdImage], actions: &mut CodeActions) {
    if ui.layout().horizontal_align() == Align::Center {
        for img in row {
            image(ui, tokens, img, actions);
        }
        return;
    }
    ui.horizontal_wrapped(|ui| {
        for img in row {
            image(ui, tokens, img, actions);
        }
    });
}

fn table(ui: &mut Ui, tokens: &Tokens, table: &Table, path: Id, actions: &mut CodeActions) {
    if let Some(grid) = &table.grid {
        return grid_table(ui, tokens, table, grid, path, actions);
    }
    let columns = table.alignments.len().max(1);
    let padding = tokens.font_size * 0.5;
    let width = ((ui.available_width() - 2.0) / columns as f32 - padding * 2.0)
        .clamp(tokens.font_size * 9.0, tokens.font_size * 22.0);
    let cell_width = width + padding * 2.0;
    ScrollArea::horizontal()
        .id_salt(path.with("table"))
        .show(ui, |ui| {
            select_edge_scroll(ui, egui::Vec2b::new(true, false));
            ui.spacing_mut().item_spacing.y = 0.0;
            for (n, row) in std::iter::once(&table.header)
                .chain(table.rows.iter())
                .enumerate()
                .skip(usize::from(table.headerless))
            {
                let cells: Vec<_> = (0..columns)
                    .map(|col| {
                        let mut job = inline_job(
                            ui,
                            tokens,
                            row.get(col).map_or(&[], Vec::as_slice),
                            tokens.font_size,
                            n == 0,
                        );
                        job.wrap.max_width = width;
                        job.justify = false;
                        job.halign = match table.alignments.get(col) {
                            Some(Alignment::Center) => Align::Center,
                            Some(Alignment::Right) => Align::RIGHT,
                            _ => Align::LEFT,
                        };
                        let (job, active) = find::format(ui, tokens, job);
                        (ui.fonts_mut(|f| f.layout_job(job)), active)
                    })
                    .collect();
                let no_images: &[Vec<MdImage>] = &[];
                let row_images = table.images.get(n).map_or(no_images, Vec::as_slice);
                let height = cells
                    .iter()
                    .enumerate()
                    .map(|(col, (g, _))| {
                        let pics = row_images.get(col).map_or(&[][..], Vec::as_slice);
                        let text = if pics.is_empty() || has_glyphs(g) {
                            g.size().y
                        } else {
                            0.0
                        };
                        text + pics
                            .iter()
                            .map(|i| {
                                image_height(ui, tokens, i, width, actions)
                                    + ui.spacing().item_spacing.y
                            })
                            .sum::<f32>()
                    })
                    .fold(body_row(ui, tokens, tokens.font_size), f32::max)
                    + padding * 2.0;
                let (rect, _) = ui.allocate_exact_size(
                    vec2(cell_width * columns as f32, height),
                    egui::Sense::hover(),
                );
                let stroke = Stroke::new(tokens.border_width, tokens.border);
                ui.painter().rect(
                    rect,
                    0.0,
                    if n == 0 {
                        tokens.hover_bg
                    } else {
                        tokens.panel
                    },
                    stroke,
                    egui::StrokeKind::Inside,
                );
                for (col, (galley, active)) in cells.into_iter().enumerate() {
                    let left = rect.left() + col as f32 * cell_width;
                    if col > 0 {
                        ui.painter().vline(left, rect.y_range(), stroke);
                    }
                    let cell = egui::Rect::from_min_size(
                        egui::pos2(left + padding, rect.top() + padding),
                        vec2(width, height - padding * 2.0),
                    );
                    let mut child = ui.new_child(
                        egui::UiBuilder::new()
                            .id_salt((path, n, col))
                            .max_rect(cell)
                            .layout(Layout::top_down(galley.job.halign)),
                    );
                    child.set_clip_rect(cell.intersect(ui.clip_rect()));
                    let pics = row_images.get(col).map_or(&[][..], Vec::as_slice);
                    let parts = match n.checked_sub(1) {
                        None => &table.header,
                        Some(row) => table.rows.get(row).unwrap_or(&table.header),
                    };
                    if pics.is_empty() || has_glyphs(&galley) {
                        let response =
                            super::keep::label(&mut child, egui::Label::new(galley.clone()));
                        find::reveal(&child, response.rect, &galley, active);
                        follow_link(
                            &response,
                            &galley,
                            parts.get(col).map_or(&[], Vec::as_slice),
                            actions,
                        );
                    }
                    for pic in pics {
                        image(&mut child, tokens, pic, actions);
                    }
                }
            }
        });
}

/// A table that lays itself out (RTF): column widths from the document, shrunk to fit,
/// cells spanning columns and rows, borders only where the document draws them. Cells are
/// formatted in the same row-by-column order as plain tables, which Find counts on.
fn grid_table(
    ui: &mut Ui,
    tokens: &Tokens,
    table: &Table,
    grid: &Grid,
    path: Id,
    actions: &mut CodeActions,
) {
    let scale = super::content_scale(ui);
    let padding = tokens.font_size * 0.35;
    let natural: f32 = grid.widths.iter().map(|w| *w as f32 * scale).sum();
    let room = (ui.available_width() - 2.0).max(1.0);
    let fit = if natural > room { room / natural } else { 1.0 };
    let mut xs = vec![0.0f32];
    for w in &grid.widths {
        let last = xs.last().copied().unwrap_or(0.0);
        xs.push(last + *w as f32 * scale * fit);
    }
    let edge = |col: usize| xs.get(col.min(xs.len() - 1)).copied().unwrap_or(0.0);
    let columns = table.alignments.len().max(1);
    let rows: Vec<(usize, &Vec<Vec<Inline>>)> = std::iter::once(&table.header)
        .chain(table.rows.iter())
        .enumerate()
        .skip(usize::from(table.headerless))
        .collect();
    let first = usize::from(table.headerless);
    struct Laid {
        n: usize,
        col: usize,
        span: fm_content::markdown::GridCell,
        galley: Arc<egui::Galley>,
        active: find::Found,
        need: f32,
    }
    let no_images: &[Vec<MdImage>] = &[];
    let mut laid = Vec::new();
    for &(n, row) in &rows {
        let row_images = table.images.get(n).map_or(no_images, Vec::as_slice);
        for col in 0..columns {
            let span = grid.cells.get(n).and_then(|r| r.get(col)).copied();
            let width = span.map_or(0.0, |c| {
                edge(usize::from(c.col) + usize::from(c.cols)) - edge(usize::from(c.col))
            });
            let inner = (width - padding * 2.0).max(1.0);
            let mut job = inline_job(
                ui,
                tokens,
                row.get(col).map_or(&[], Vec::as_slice),
                tokens.font_size,
                n == 0 && !table.headerless,
            );
            job.wrap.max_width = inner;
            job.justify = false;
            job.halign = match span.map(|c| c.align) {
                Some(Alignment::Center) => Align::Center,
                Some(Alignment::Right) => Align::RIGHT,
                _ => Align::LEFT,
            };
            let (job, active) = find::format(ui, tokens, job);
            let galley = ui.fonts_mut(|f| f.layout_job(job));
            let Some(span) = span.filter(|c| c.rows > 0) else {
                continue;
            };
            let pics = row_images.get(col).map_or(&[][..], Vec::as_slice);
            let text = if pics.is_empty() || has_glyphs(&galley) {
                galley.size().y
            } else {
                0.0
            };
            let need = text
                + pics
                    .iter()
                    .map(|i| {
                        image_height(ui, tokens, i, inner, actions) + ui.spacing().item_spacing.y
                    })
                    .sum::<f32>()
                + padding * 2.0;
            laid.push(Laid {
                n,
                col,
                span,
                galley,
                active,
                need,
            });
        }
    }
    // Row heights: single-row cells first, then what a merged cell still needs goes to its
    // last row.
    let line = body_row(ui, tokens, tokens.font_size) + padding * 2.0;
    let mut heights = vec![line; rows.len()];
    for cell in laid.iter().filter(|c| c.span.rows == 1) {
        if let Some(h) = heights.get_mut(cell.n - first) {
            *h = h.max(cell.need);
        }
    }
    for cell in laid.iter().filter(|c| c.span.rows > 1) {
        let top = cell.n - first;
        let end = (top + usize::from(cell.span.rows)).min(heights.len());
        let have: f32 = heights.get(top..end).map_or(0.0, |h| h.iter().sum());
        if cell.need > have
            && let Some(h) = end.checked_sub(1).and_then(|last| heights.get_mut(last))
        {
            *h += cell.need - have;
        }
    }
    let mut tops = vec![0.0f32];
    for h in &heights {
        let last = tops.last().copied().unwrap_or(0.0);
        tops.push(last + h);
    }
    let total = vec2(edge(xs.len()), tops.last().copied().unwrap_or(0.0));
    let (rect, _) = ui.allocate_exact_size(total, egui::Sense::hover());
    let stroke = Stroke::new(tokens.border_width, tokens.border);
    if !table.headerless
        && let Some(h) = heights.first()
    {
        let header = egui::Rect::from_min_size(rect.min, vec2(total.x, *h));
        ui.painter().rect_filled(header, 0.0, tokens.hover_bg);
    }
    for cell in laid {
        let top = cell.n - first;
        let end = (top + usize::from(cell.span.rows)).min(heights.len());
        let left = edge(usize::from(cell.span.col));
        let right = edge(usize::from(cell.span.col) + usize::from(cell.span.cols));
        let area = egui::Rect::from_min_max(
            rect.min + vec2(left, tops.get(top).copied().unwrap_or(0.0)),
            rect.min + vec2(right, tops.get(end).copied().unwrap_or(0.0)),
        );
        if cell.span.border {
            ui.painter()
                .rect_stroke(area, 0.0, stroke, egui::StrokeKind::Inside);
        }
        let inner = area.shrink(padding);
        if inner.width() < 1.0 {
            continue;
        }
        let mut child = ui.new_child(
            egui::UiBuilder::new()
                .id_salt((path, cell.n, cell.col))
                .max_rect(inner)
                .layout(Layout::top_down(cell.galley.job.halign)),
        );
        child.set_clip_rect(inner.intersect(ui.clip_rect()));
        let pics = table
            .images
            .get(cell.n)
            .and_then(|r| r.get(cell.col))
            .map_or(&[][..], Vec::as_slice);
        let parts = match cell.n.checked_sub(1) {
            None => &table.header,
            Some(row) => table.rows.get(row).unwrap_or(&table.header),
        };
        if pics.is_empty() || has_glyphs(&cell.galley) {
            let response = super::keep::label(&mut child, egui::Label::new(cell.galley.clone()));
            find::reveal(&child, response.rect, &cell.galley, cell.active);
            follow_link(
                &response,
                &cell.galley,
                parts.get(cell.col).map_or(&[], Vec::as_slice),
                actions,
            );
        }
        for pic in pics {
            image(&mut child, tokens, pic, actions);
        }
    }
}

fn blocks(
    ui: &mut Ui,
    tokens: &Tokens,
    doc: &[MdBlock],
    wrap: bool,
    path: Id,
    actions: &mut CodeActions,
) {
    // Only the document's own blocks are noted, not those inside them.
    let mut tops = actions.tops.take();
    for (n, block) in doc.iter().enumerate() {
        let path = path.with(n);
        if let Some(tops) = &mut tops {
            tops.push(ui.cursor().top());
        }
        match block {
            MdBlock::Heading(level, parts) => {
                ui.add_space(tokens.font_size * if n == 0 { 0.25 } else { 0.9 });
                let scale = match level {
                    1 => 2.0,
                    2 => 1.6,
                    3 => 1.3,
                    _ => 1.1,
                };
                inline(ui, tokens, parts, tokens.font_size * scale, true, actions);
                ui.add_space(tokens.font_size * 0.25);
            }
            MdBlock::Para(parts) => {
                inline(ui, tokens, parts, tokens.font_size, false, actions);
                ui.add_space(tokens.font_size * 0.4);
            }
            MdBlock::Code(c) => {
                let index = actions.next;
                if !mermaid_block(ui, tokens, c, index, wrap, path, actions)
                    && code(ui, tokens, c, wrap, path, MermaidControls::default()).copied
                {
                    actions.clicked = Some(index);
                }
                actions.next += 1;
                ui.add_space(tokens.font_size * 0.5);
            }
            MdBlock::List { start, items } => {
                for (i, item) in items.iter().enumerate() {
                    ui.horizontal_top(|ui| {
                        let marker = start.map_or_else(
                            || "•".into(),
                            |start| format!("{}.", start.saturating_add(i as u64)),
                        );
                        let marker_width = (marker.len() as f32 * tokens.font_size * 0.65)
                            .max(tokens.font_size * 1.4);
                        if let Some(checked) = item.checked {
                            let (rect, response) = ui.allocate_exact_size(
                                vec2(marker_width, body_row(ui, tokens, tokens.font_size)),
                                egui::Sense::hover(),
                            );
                            let rect = egui::Rect::from_center_size(
                                rect.center(),
                                vec2(tokens.font_size * 0.85, tokens.font_size * 0.85),
                            );
                            ui.painter().rect(
                                rect,
                                2.0,
                                if checked { tokens.accent } else { tokens.panel },
                                Stroke::new(tokens.border_width, tokens.border),
                                egui::StrokeKind::Inside,
                            );
                            if checked {
                                let points = vec![
                                    rect.min + rect.size() * vec2(0.2, 0.5),
                                    rect.min + rect.size() * vec2(0.42, 0.72),
                                    rect.min + rect.size() * vec2(0.82, 0.25),
                                ];
                                ui.painter().add(egui::Shape::line(
                                    points,
                                    Stroke::new(1.5, tokens.selection_text),
                                ));
                            }
                            response.widget_info(|| {
                                egui::WidgetInfo::selected(
                                    egui::Role::CheckBox,
                                    false,
                                    checked,
                                    "Read-only task",
                                )
                            });
                        } else {
                            ui.add_sized(
                                vec2(marker_width, body_row(ui, tokens, tokens.font_size)),
                                egui::Label::new(RichText::new(marker).font(markdown_fonts::font(
                                    ui.ctx(),
                                    tokens.font_size,
                                    false,
                                ))),
                            );
                        }
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width().max(1.0));
                            blocks(ui, tokens, &item.blocks, wrap, path.with(i), actions);
                        });
                    });
                }
                ui.add_space(tokens.font_size * 0.3);
            }
            MdBlock::Quote(children) => {
                let out = egui::Frame::NONE
                    .fill(tokens.hover_bg)
                    .inner_margin(12.0)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width().max(1.0));
                        blocks(ui, tokens, children, wrap, path, actions);
                    });
                ui.painter().line_segment(
                    [
                        out.response.rect.left_top(),
                        out.response.rect.left_bottom(),
                    ],
                    Stroke::new(3.0, tokens.accent),
                );
                ui.add_space(tokens.font_size * 0.5);
            }
            MdBlock::Table(t) => {
                table(ui, tokens, t, path, actions);
                ui.add_space(tokens.font_size * 0.6);
            }
            MdBlock::Centered(children) => {
                ui.vertical_centered(|ui| blocks(ui, tokens, children, wrap, path, actions));
            }
            MdBlock::Images(row) => {
                images(ui, tokens, row, actions);
                ui.add_space(tokens.font_size * 0.4);
            }
            MdBlock::Rule => {
                ui.add_space(tokens.font_size * 0.5);
                ui.separator();
                ui.add_space(tokens.font_size * 0.5);
            }
        }
    }
    if let Some(tops) = &mut tops {
        tops.push(ui.cursor().top());
    }
    actions.tops = tops;
}

/// The block at the top of the view and how far into it the view starts, with the line
/// height it was laid out at: when that changes, the same text stays at the top.
#[derive(Clone, Copy)]
struct TopBlock {
    row_h: f32,
    block: usize,
    fraction: f32,
}

impl TopBlock {
    /// Where `offset` falls in blocks starting at `tops` (the last entry is the end).
    fn at(tops: &[f32], offset: f32, row_h: f32) -> Self {
        let block = tops
            .partition_point(|top| *top <= offset)
            .min(tops.len().saturating_sub(1))
            .saturating_sub(1);
        let start = tops.get(block).copied().unwrap_or(0.0);
        let end = tops.get(block + 1).copied().unwrap_or(start);
        Self {
            row_h,
            block,
            // Negative above the first block, in the page's margin.
            fraction: (offset - start) / (end - start).max(1.0),
        }
    }

    /// The offset that shows the same place in blocks laid out anew.
    fn offset(self, tops: &[f32]) -> f32 {
        if self.fraction < 0.0 {
            return 0.0;
        }
        let start = tops.get(self.block).copied().unwrap_or(0.0);
        let end = tops.get(self.block + 1).copied().unwrap_or(start);
        (start + self.fraction * (end - start).max(1.0)).max(0.0)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    ui: &mut Ui,
    pane: PaneId,
    tokens: &Tokens,
    doc: &MdDoc,
    wrap: bool,
    link: &mut Option<String>,
    inputs: MdInputs,
    want: &mut MdWants,
) -> Option<usize> {
    let texture_id = Id::NULL.with(("pv-md-tex", pane));
    let diagram_texture_id = Id::NULL.with(("pv-md-dtex", pane));
    let mut actions = CodeActions {
        images: inputs.images,
        diagrams: inputs.diagrams,
        diagram_sources: inputs.diagram_sources,
        textures: ui
            .ctx()
            .data_mut(|d| d.remove_temp::<Textures>(texture_id))
            .unwrap_or_default(),
        diagram_textures: ui
            .ctx()
            .data_mut(|d| d.remove_temp::<DiagramTextures>(diagram_texture_id))
            .unwrap_or_default(),
        ..CodeActions::default()
    };
    markdown_fonts::install(ui.ctx());
    let mut document_tokens = *tokens;
    document_tokens.font_size *= 1.14;
    let tokens = &document_tokens;
    // Edit mode closed at a line: scroll to the same fraction of the document once its
    // height is known (from the previous frame).
    let goal_id = Id::NULL.with(("pv-md-goal", pane));
    let height_id = Id::NULL.with(("pv-md-height", pane));
    if let Some((line, lines)) =
        ui.data_mut(|d| d.remove_temp::<(usize, usize)>(super::reveal_id(pane)))
    {
        let fraction = line as f32 / lines.max(1) as f32;
        ui.data_mut(|d| d.insert_temp(goal_id, fraction));
    }
    let goal = ui.data(|d| d.get_temp::<f32>(goal_id));
    let known = ui.data(|d| d.get_temp::<f32>(height_id));
    let mut area = paged_scroll(ui, ScrollArea::vertical(), ("pv-md", pane));
    if let (Some(fraction), Some(height)) = (goal, known) {
        area = area.vertical_scroll_offset(fraction * height);
        ui.data_mut(|d| d.remove::<f32>(goal_id));
    } else if goal.is_some() {
        ui.ctx().request_repaint();
    }
    let place_id = Id::NULL.with(("pv-md-place", pane));
    let row_h = body_row(ui, tokens, tokens.font_size);
    let place = ui.data(|d| d.get_temp::<TopBlock>(place_id));
    let moved = goal.is_none() && place.is_some_and(|p| (p.row_h - row_h).abs() > f32::EPSILON);
    let settle_id = place_id.with("offset");
    if let Some(offset) = ui.data_mut(|d| d.remove_temp::<f32>(settle_id))
        && goal.is_none()
    {
        area = area.vertical_scroll_offset(offset);
    }
    actions.tops = Some(Vec::with_capacity(doc.blocks.len() + 1));
    let output = area.auto_shrink(false).show(ui, |ui| {
        let origin = ui.min_rect().top();
        select_edge_scroll(ui, egui::Vec2b::new(false, true));
        let padding = (tokens.font_size * 1.2).min(ui.available_width() * 0.06);
        egui::Frame::NONE.inner_margin(padding).show(ui, |ui| {
            let width = ui.available_width().min(tokens.font_size * 52.0).max(1.0);
            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                ui.allocate_ui_with_layout(vec2(width, 0.0), Layout::top_down(Align::LEFT), |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = 2.0;
                    blocks(
                        ui,
                        tokens,
                        &doc.blocks,
                        wrap,
                        ui.make_persistent_id(("md-doc", pane)),
                        &mut actions,
                    );
                    if doc.truncated {
                        ui.label(tokens.muted("… truncated"));
                    }
                });
            });
        });
        origin
    });
    let origin = output.inner;
    let tops: Vec<f32> = actions
        .tops
        .take()
        .unwrap_or_default()
        .iter()
        .map(|top| top - origin)
        .collect();
    if let Some(place) = place.filter(|_| moved) {
        // Where the text went is known only now: lay the frame out once more, scrolled there.
        ui.data_mut(|d| {
            d.insert_temp(settle_id, place.offset(&tops));
            d.insert_temp(place_id, TopBlock { row_h, ..place });
        });
        ui.ctx().request_discard("line spacing changed");
        ui.ctx().request_repaint();
    } else {
        let offset = output.state.clamped_offset().y;
        ui.data_mut(|d| d.insert_temp(place_id, TopBlock::at(&tops, offset, row_h)));
    }
    remember_scroll(ui, &output);
    // The rendered blocks are not the file's lines: keep the position as a fraction of the
    // document, both ways (capability `text-editor`).
    let height = output.content_size.y.max(1.0);
    ui.data_mut(|d| d.insert_temp(height_id, height));
    if goal.is_none() {
        let fraction = (output.state.clamped_offset().y / height).clamp(0.0, 1.0);
        ui.data_mut(|d| d.insert_temp(super::top_id(pane), PreviewTop::Fraction(fraction)));
    }
    *link = actions.link;
    want.images = std::mem::take(&mut actions.want);
    want.diagrams = std::mem::take(&mut actions.want_diagrams);
    want.toggle = actions.toggled;
    want.copy_image = actions.copy_image;
    if actions.waiting {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(100));
    }
    let used = std::mem::take(&mut actions.textures_used);
    ui.ctx().data_mut(|d| d.insert_temp(texture_id, used));
    crate::frame_cache::touch::<Textures>(ui.ctx(), texture_id);
    let used = std::mem::take(&mut actions.diagram_textures_used);
    ui.ctx()
        .data_mut(|d| d.insert_temp(diagram_texture_id, used));
    crate::frame_cache::touch::<DiagramTextures>(ui.ctx(), diagram_texture_id);
    actions.clicked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_button_is_translucent_until_hovered_and_stays_inside_the_box() {
        use egui_kittest::{Harness, kittest::Queryable};
        for tokens in [Tokens::dark(), Tokens::light()] {
            for language in ["", "rust"] {
                let block = CodeBlock {
                    language: language.into(),
                    text: "content".into(),
                    lines: Vec::new(),
                };
                let mut harness =
                    Harness::builder()
                        .with_size(vec2(320.0, 180.0))
                        .build_ui(move |ui| {
                            crate::theme::apply_to(ui.ctx(), &tokens);
                            code(
                                ui,
                                &tokens,
                                &block,
                                false,
                                Id::NULL.with("test-code"),
                                MermaidControls::default(),
                            );
                        });
                harness.run();
                let rect = harness.get_by_label("Copy code block").rect();
                assert!(rect.right() <= 320.0 && rect.top() >= 0.0);
                assert!(rect.left() > 250.0, "button belongs at the top right");
                let fill = |harness: &Harness<'_, ()>| {
                    harness
                        .output()
                        .shapes
                        .iter()
                        .find_map(|s| match &s.shape {
                            egui::Shape::Rect(shape) if shape.rect == rect => Some(shape.fill),
                            _ => None,
                        })
                        .expect("button background")
                };
                let idle = fill(&harness);
                harness
                    .input_mut()
                    .events
                    .push(egui::Event::PointerMoved(rect.center()));
                harness.run();
                let hovered = fill(&harness);
                assert!(idle.a() < hovered.a());
                assert_eq!(hovered, tokens.hover_bg);
            }
        }
    }

    #[test]
    fn inline_formats_keep_bold_italic_strike_links_and_selection() {
        let ctx = egui::Context::default();
        markdown_fonts::install(&ctx);
        let mut out = ctx.run_ui(Default::default(), |ui| {
            let parts = vec![Inline {
                text: "styled".into(),
                bold: true,
                italic: true,
                strike: true,
                code: false,
                link: Some("https://example.org".into()),
            }];
            let job = inline_job(ui, &Tokens::light(), &parts, 16.0, false);
            let format = &job.sections[0].format;
            assert_ne!(format.font_id.family, egui::FontFamily::Proportional);
            assert!(format.italics);
            assert!(format.strikethrough.width > 0.0 && format.underline.width > 0.0);
            let row = Tokens::light().text_row(ui, &markdown_fonts::font(ui.ctx(), 16.0, false));
            assert_eq!(format.line_height, Some(row));
            ui.data_mut(|d| d.insert_temp(Id::NULL.with("pv-all-selected"), true));
            let selected = inline_job(ui, &Tokens::light(), &parts, 16.0, false);
            assert_eq!(
                selected.sections[0].format.background,
                Tokens::light().selection_bg
            );
        });
        out.textures_delta.clear();
    }

    #[test]
    fn images_request_loading_and_show_placeholder_when_blocked() {
        use egui_kittest::{Harness, kittest::Queryable};
        let doc = MdDoc {
            blocks: fm_content::markdown::parse("![logo](a.png)\n\n![far](https://x.test/b.png)"),
            ..Default::default()
        };
        assert_eq!(
            image_urls(&doc, false),
            vec!["a.png", "https://x.test/b.png"]
        );
        for tokens in [Tokens::dark(), Tokens::light()] {
            let doc = doc.clone();
            let mut harness = Harness::builder()
                .with_size(vec2(600.0, 300.0))
                .build_ui_state(
                    move |ui, want: &mut Vec<String>| {
                        crate::theme::apply_to(ui.ctx(), &tokens);
                        let mut link = None;
                        let mut states = ImageStates::new();
                        states.insert("a.png".into(), None);
                        states.insert("https://x.test/b.png".into(), Some(MdImageState::Blocked));
                        let inputs = MdInputs {
                            images: Some(states),
                            ..MdInputs::default()
                        };
                        let mut wants = MdWants::default();
                        show(ui, 1, &tokens, &doc, true, &mut link, inputs, &mut wants);
                        *want = wants.images;
                    },
                    Vec::new(),
                );
            harness.run();
            assert_eq!(harness.state(), &["a.png".to_string()]);
            harness.get_by_label_contains("far");
        }
    }

    #[test]
    fn selecting_past_the_edge_of_a_wide_code_block_scrolls_it() {
        use egui_kittest::{Harness, kittest::Queryable};
        let source = format!("Intro\n\n```\nstart {} THE-END\n```\n", "word ".repeat(150));
        let doc = MdDoc {
            blocks: fm_content::markdown::parse(&source),
            ..Default::default()
        };
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 300.0))
            .build_ui(move |ui| {
                crate::theme::apply_to(ui.ctx(), &tokens);
                show(
                    ui,
                    1,
                    &tokens,
                    &doc,
                    false,
                    &mut None,
                    MdInputs::default(),
                    &mut MdWants::default(),
                );
            });
        harness.run();
        let code_left = |h: &Harness<'_>| h.get_by_label_contains("THE-END").rect().left();
        let before = code_left(&harness);
        let code = harness.get_by_label_contains("THE-END").rect();
        let start = egui::pos2(code.left() + 40.0, code.center().y);
        harness.event(egui::Event::PointerMoved(start));
        harness.event(egui::Event::PointerButton {
            pos: start,
            button: egui::PointerButton::Primary,
            pressed: true,
            modifiers: Default::default(),
        });
        harness.step();
        for x in [200.0, 400.0, 560.0, 620.0] {
            harness.event(egui::Event::PointerMoved(egui::pos2(x, start.y)));
            harness.step();
        }
        for _ in 0..60 {
            harness.step();
        }
        let after = code_left(&harness);
        assert!(
            after < before - 100.0,
            "the code block scrolls left under the held pointer: {before} → {after}"
        );
        harness.event(egui::Event::PointerButton {
            pos: egui::pos2(620.0, start.y),
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        });
        harness.run_steps(2);
    }

    #[test]
    fn clicking_a_link_reports_its_url_and_plain_text_does_not() {
        use egui_kittest::{Harness, kittest::Queryable};
        let doc = MdDoc {
            blocks: fm_content::markdown::parse(
                "plain words and [the link](https://example.org/x) end\n\n| a | b |\n| - | - |\n| [cell](mailto:a@b.c) | x |",
            ),
            ..Default::default()
        };
        let tokens = Tokens::dark();
        let mut harness = Harness::builder()
            .with_size(vec2(600.0, 300.0))
            .build_ui_state(
                move |ui, got: &mut Vec<String>| {
                    crate::theme::apply_to(ui.ctx(), &tokens);
                    let mut link = None;
                    show(
                        ui,
                        1,
                        &tokens,
                        &doc,
                        true,
                        &mut link,
                        MdInputs::default(),
                        &mut MdWants::default(),
                    );
                    got.extend(link);
                },
                Vec::new(),
            );
        harness.run();
        let click = |harness: &mut Harness<'_, Vec<String>>, pos: egui::Pos2| {
            let events = &mut harness.input_mut().events;
            events.push(egui::Event::PointerMoved(pos));
            for pressed in [true, false] {
                events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                });
            }
            harness.run();
        };
        let para = harness
            .query_all_by_label_contains("plain words")
            .next()
            .expect("paragraph")
            .rect();
        click(&mut harness, para.left_center() + vec2(6.0, 0.0));
        assert!(harness.state().is_empty(), "plain text is not a link");
        click(&mut harness, para.left_center() + vec2(130.0, 0.0));
        assert_eq!(harness.state(), &["https://example.org/x".to_string()]);
        let cell = harness.get_by_label("cell").rect();
        click(&mut harness, cell.center());
        assert_eq!(
            harness.state().last().map(String::as_str),
            Some("mailto:a@b.c")
        );
    }

    #[test]
    fn link_lookup_follows_character_order_across_parts() {
        let parts = vec![
            Inline {
                text: "ab ".into(),
                ..Default::default()
            },
            Inline {
                text: "é\nlink".into(),
                link: Some("https://x.y".into()),
                ..Default::default()
            },
            Inline {
                text: " z".into(),
                ..Default::default()
            },
        ];
        assert_eq!(link_of(&parts, 2), None);
        assert_eq!(link_of(&parts, 3), Some("https://x.y"));
        assert_eq!(link_of(&parts, 8), Some("https://x.y"));
        assert_eq!(link_of(&parts, 9), None);
        assert_eq!(link_of(&parts, 100), None);
    }
}
