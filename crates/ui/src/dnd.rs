//! Drag & drop UI: the payload, drop-zone registration and the hover feedback. The UI only
//! *reports* `(sources, destination, modifiers)`; the engine's `resolve_drop` decides what
//! happens (architecture §8) and the drop is dispatched as `dnd.drop`.

use egui::{Context, CursorIcon, DragAndDrop, Id, Key, LayerId, Order, Pos2, Rect};
use fm_engine::{DropAction, DropModifiers, DropOrigin, DropResolution, Session};
use fm_layout::PaneId;
use fm_vfs::VfsUri;
use serde_json::{Value, json};

use crate::theme::Tokens;

/// What a drag carries: the rows being dragged and the pane they came from.
#[derive(Clone, Debug, PartialEq)]
pub struct DragPayload {
    pub sources: Vec<VfsUri>,
    pub origin: PaneId,
}

/// Priority of a zone: a specific row beats the pane's background.
pub const ZONE_BACKGROUND: u8 = 1;
pub const ZONE_ROW: u8 = 2;

#[derive(Clone, Debug)]
pub(crate) struct Zone {
    pub rect: Rect,
    pub dest: VfsUri,
    pub priority: u8,
}

#[derive(Clone, Default)]
struct Zones(Vec<Zone>);

fn zones_id() -> Id {
    Id::NULL.with("fm-drop-zones")
}

/// Declare `rect` as a drop target for `dest` for this frame.
pub fn register_zone(ctx: &Context, rect: Rect, dest: VfsUri, priority: u8) {
    note_os_zone(ctx, rect, &dest, priority);
    if !DragAndDrop::has_payload_of_type::<DragPayload>(ctx) {
        return;
    }
    ctx.data_mut(|d| {
        d.get_temp_mut_or_default::<Zones>(zones_id()).0.push(Zone {
            rect,
            dest,
            priority,
        })
    });
}

/// The panes of the frame being drawn and of the one before. Only what was on screen counts:
/// a pane of another workspace, or one that was closed, must not catch a drop.
#[derive(Clone, Default)]
struct PaneRects {
    pass: u64,
    current: Vec<(PaneId, Rect)>,
    last: Vec<(PaneId, Rect)>,
}

/// Remember where a pane was drawn this frame, so OS file drops can find the pane under the
/// pointer.
pub fn note_pane(ctx: &Context, pane: PaneId, rect: Rect) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let rects = d.get_temp_mut_or_default::<PaneRects>(Id::NULL.with("fm-pane-rects"));
        if rects.pass != pass {
            rects.last = std::mem::take(&mut rects.current);
            rects.pass = pass;
        }
        rects.current.retain(|(p, _)| *p != pane);
        rects.current.push((pane, rect));
    });
}

/// Drop zones of the frame being drawn and of the one before. Files dropped from another
/// application arrive before the panes draw, so they are matched against the last complete
/// frame: a folder row (or tree node, place) under the pointer takes them, like an in-app
/// drop.
#[derive(Clone, Default)]
struct OsZones {
    pass: u64,
    current: Vec<Zone>,
    last: Vec<Zone>,
}

/// Rows drawn per frame are bounded by the screen; this caps a runaway caller.
const MAX_OS_ZONES: usize = 4096;

fn os_zones_id() -> Id {
    Id::NULL.with("fm-os-drop-zones")
}

fn note_os_zone(ctx: &Context, rect: Rect, dest: &VfsUri, priority: u8) {
    let pass = ctx.cumulative_pass_nr();
    ctx.data_mut(|d| {
        let zones = d.get_temp_mut_or_default::<OsZones>(os_zones_id());
        if zones.pass != pass {
            zones.last = std::mem::take(&mut zones.current);
            zones.pass = pass;
        }
        if zones.current.len() < MAX_OS_ZONES {
            zones.current.push(Zone {
                rect,
                dest: dest.clone(),
                priority,
            });
        }
    });
}

/// Where files dropped from another application at `pos` go: the folder (or archive) row,
/// tree node or place under it, else the folder the pane shows. `None` outside every zone.
pub fn os_drop_dest(ctx: &Context, pos: Pos2) -> Option<VfsUri> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| {
        let zones = d.get_temp::<OsZones>(os_zones_id())?;
        // Still in the frame that drew `current`: the complete one is `last`.
        let complete = if zones.pass == pass {
            &zones.last
        } else {
            &zones.current
        };
        pick_zone(complete, pos).map(|z| z.dest.clone())
    })
}

/// The pane drawn under `pos` in the last complete frame.
pub fn pane_at(ctx: &Context, pos: Pos2) -> Option<PaneId> {
    let pass = ctx.cumulative_pass_nr();
    ctx.data(|d| {
        let rects = d.get_temp::<PaneRects>(Id::NULL.with("fm-pane-rects"))?;
        let complete = if rects.pass == pass {
            &rects.last
        } else {
            &rects.current
        };
        let mut found = complete.iter().filter(|(_, rect)| rect.contains(pos));
        found.next().map(|(pane, _)| *pane)
    })
}

fn take_zones(ctx: &Context) -> Vec<Zone> {
    ctx.data_mut(|d| std::mem::take(&mut d.get_temp_mut_or_default::<Zones>(zones_id()).0))
}

/// The most specific zone under `pos` (later registrations win ties).
pub(crate) fn pick_zone(zones: &[Zone], pos: Pos2) -> Option<&Zone> {
    zones
        .iter()
        .rev()
        .filter(|z| z.rect.contains(pos))
        .max_by_key(|z| z.priority)
}

/// The payload for dragging the row `name`: the whole selection when the row is part of
/// it, otherwise just that row.
pub fn payload_for(s: &Session, pane: PaneId, name: &str, uri: &VfsUri) -> DragPayload {
    let sources = s
        .layout
        .state(pane)
        .filter(|st| st.listing.is_selected(name))
        .map(|_| fm_engine::file_cmds::selection_uris(s, pane))
        .filter(|v| !v.is_empty())
        .unwrap_or_else(|| vec![uri.clone()]);
    DragPayload {
        sources,
        origin: pane,
    }
}

/// `Copy 12 items` / `Move 1 item`.
pub fn badge_text(action: DropAction, count: usize) -> String {
    let verb = match action {
        DropAction::Copy => "Copy",
        DropAction::Move => "Move",
        DropAction::Add => "Add",
    };
    if count == 1 {
        format!("{verb} 1 item")
    } else {
        format!("{verb} {count} items")
    }
}

fn paint_feedback(ctx: &Context, rect: Rect, pos: Pos2, text: &str, tokens: &Tokens) {
    let layer = LayerId::new(Order::Foreground, Id::NULL.with("fm-drop-outline"));
    ctx.layer_painter(layer).rect_stroke(
        rect.shrink(1.0),
        tokens.corner_radius,
        egui::Stroke::new(tokens.border_width.max(2.0), tokens.accent),
        egui::StrokeKind::Inside,
    );
    egui::Area::new(Id::NULL.with("fm-drop-badge"))
        .order(Order::Tooltip)
        .fixed_pos(pos + egui::vec2(14.0, 14.0))
        .interactable(false)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(tokens.panel)
                .stroke(egui::Stroke::new(tokens.border_width, tokens.accent))
                .corner_radius(tokens.corner_radius)
                .inner_margin(egui::Margin::symmetric(8, 4))
                .show(ui, |ui| {
                    ui.label(
                        egui::RichText::new(text)
                            .color(tokens.text)
                            .font(tokens.font()),
                    );
                });
        });
}

/// Resolve and draw the hovered drop target of one pane, and dispatch `dnd.drop` on
/// release. Call once at the end of each pane's frame, after its rows registered zones.
pub fn finish(ctx: &Context, s: &mut Session, pane_rect: Rect, tokens: &Tokens) {
    let zones = take_zones(ctx);
    let Some(payload) = DragAndDrop::payload::<DragPayload>(ctx) else {
        return;
    };
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        DragAndDrop::clear_payload(ctx);
        return;
    }
    let Some(pos) = ctx.pointer_interact_pos() else {
        return;
    };
    let Some(zone) = pick_zone(&zones, pos) else {
        if pane_rect.contains(pos) {
            ctx.set_cursor_icon(CursorIcon::NoDrop);
        }
        return;
    };
    let (mods, released) = ctx.input(|i| {
        (
            DropModifiers {
                ctrl: i.modifiers.ctrl,
                shift: i.modifiers.shift,
            },
            i.pointer.any_released(),
        )
    });
    let dest = zone.dest.clone();
    let rect = zone.rect;
    match s.preview_drop(&payload.sources, &dest, mods, DropOrigin::Internal) {
        DropResolution::Do(action) => {
            paint_feedback(
                ctx,
                rect,
                pos,
                &badge_text(action, payload.sources.len()),
                tokens,
            );
            if released && DragAndDrop::take_payload::<DragPayload>(ctx).is_some() {
                let sources: Vec<String> = payload.sources.iter().map(|u| u.to_string()).collect();
                s.dispatch_or_notice(
                    "dnd.drop",
                    &json!({
                        "sources": sources,
                        "dest": dest.to_string(),
                        "ctrl": mods.ctrl,
                        "shift": mods.shift,
                    }),
                );
            }
        }
        DropResolution::NoDrop(_) => ctx.set_cursor_icon(CursorIcon::NoDrop),
    }
}

/// A terminal pane accepts dragged files by pasting their paths. Call once per frame for a
/// Terminal pane instead of [`finish`]; it never decides anything beyond "paste these".
pub fn finish_terminal(ctx: &Context, s: &mut Session, pane: PaneId, rect: Rect, tokens: &Tokens) {
    let Some(payload) = DragAndDrop::payload::<DragPayload>(ctx) else {
        return;
    };
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        DragAndDrop::clear_payload(ctx);
        return;
    }
    let Some(pos) = ctx.pointer_interact_pos().filter(|p| rect.contains(*p)) else {
        return;
    };
    let count = payload.sources.len();
    let text = if count == 1 {
        "Paste path".to_string()
    } else {
        format!("Paste {count} paths")
    };
    paint_feedback(ctx, rect, pos, &text, tokens);
    let released = ctx.input(|i| i.pointer.any_released());
    if released && DragAndDrop::take_payload::<DragPayload>(ctx).is_some() {
        let paths: Vec<String> = payload.sources.iter().map(|u| u.to_string()).collect();
        s.dispatch_or_notice("term.drop_paths", &json!({"paths": paths, "pane": pane}));
    }
}

/// Like `Response::dnd_release_payload`, but leaves a payload of another type alone (egui's
/// `take_payload` discards it even when the type does not match).
pub fn release_payload<P: std::any::Any + Send + Sync>(
    response: &egui::Response,
) -> Option<std::sync::Arc<P>> {
    if DragAndDrop::has_payload_of_type::<P>(&response.ctx) {
        response.dnd_release_payload::<P>()
    } else {
        None
    }
}

/// Media drops enqueue paths; copy/move modifiers never change files.
pub fn finish_media(ctx: &Context, s: &mut Session, rect: Rect, tokens: &Tokens) {
    // Set by a playlist folder header under the pointer this frame.
    let group: Option<u32> = ctx.data_mut(|d| d.remove_temp(crate::media::drop_group_id()));
    let slot: Option<Value> = ctx.data_mut(|d| d.remove_temp(crate::media::drop_slot_id()));
    // Set by the Media pane while the pointer is over the player: a drop there plays.
    let play = ctx
        .data_mut(|d| d.remove_temp::<bool>(crate::media::drop_play_id()))
        .unwrap_or(false);
    let Some(payload) = DragAndDrop::payload::<DragPayload>(ctx) else {
        return;
    };
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        DragAndDrop::clear_payload(ctx);
        return;
    }
    let Some(pos) = ctx.pointer_interact_pos().filter(|pos| rect.contains(*pos)) else {
        return;
    };
    if !s.command_enabled("media.drop") {
        ctx.set_cursor_icon(CursorIcon::NoDrop);
        return;
    }
    let refused = !play && slot == Some(Value::Null);
    // Outline the zone the drop lands in: the player or the playlist.
    let zone_of = |id: Id| {
        ctx.data(|d| d.get_temp::<Rect>(id))
            .map_or(rect, |zone| zone.intersect(rect))
    };
    if refused {
        ctx.set_cursor_icon(CursorIcon::NoDrop);
    } else if play {
        paint_feedback(
            ctx,
            zone_of(crate::media::player_rect_id()),
            pos,
            "Play now",
            tokens,
        );
    } else {
        let zone = zone_of(crate::media::playlist_rect_id());
        paint_feedback(ctx, zone, pos, "Add to playlist", tokens);
    }
    if ctx.input(|i| i.pointer.any_released())
        && DragAndDrop::take_payload::<DragPayload>(ctx).is_some()
        && !refused
    {
        let paths: Vec<String> = payload.sources.iter().map(VfsUri::to_string).collect();
        let mut params = match group {
            _ if play => json!({"uris": paths, "play": true}),
            Some(group) => json!({"uris": paths, "group": group}),
            None => json!({"uris": paths}),
        };
        if let (false, Some(Value::Object(place)), Some(map)) = (play, slot, params.as_object_mut())
        {
            map.extend(place);
        }
        // The pane the files were dropped on takes the focus, so the new rows can be used.
        if let Some(pane) = pane_at(ctx, pos) {
            let _ = s.layout.focus_pane(pane);
        }
        s.dispatch_or_notice("media.drop", &params);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn u(s: &str) -> VfsUri {
        VfsUri::parse(s).expect("uri")
    }

    fn zone(x0: f32, x1: f32, dest: &str, priority: u8) -> Zone {
        Zone {
            rect: Rect::from_min_max(Pos2::new(x0, 0.0), Pos2::new(x1, 10.0)),
            dest: u(dest),
            priority,
        }
    }

    /// Files from another application land in the folder row under the pointer, matched
    /// against the last complete frame; outside every zone nothing is chosen.
    #[test]
    fn os_drops_pick_the_folder_row_of_the_last_frame() {
        let ctx = Context::default();
        let uri = |p: &str| VfsUri::parse(p).expect("uri");
        let frame = |ctx: &Context| {
            let mut out = ctx.run_ui(egui::RawInput::default(), |ui| {
                let ctx = ui.ctx();
                let pane = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(400.0, 300.0));
                register_zone(ctx, pane, uri("/home/u"), ZONE_BACKGROUND);
                let row = Rect::from_min_max(egui::pos2(0.0, 40.0), egui::pos2(400.0, 60.0));
                register_zone(ctx, row, uri("/home/u/photos"), ZONE_ROW);
            });
            // No renderer here: drop the font-atlas delta on purpose.
            out.textures_delta.clear();
        };
        frame(&ctx);
        frame(&ctx);
        // Between frames (as when the app handles a drop before drawing).
        assert_eq!(
            os_drop_dest(&ctx, egui::pos2(10.0, 50.0)),
            Some(uri("/home/u/photos"))
        );
        assert_eq!(
            os_drop_dest(&ctx, egui::pos2(10.0, 200.0)),
            Some(uri("/home/u"))
        );
        assert_eq!(os_drop_dest(&ctx, egui::pos2(900.0, 900.0)), None);
    }

    #[test]
    fn badge_text_pluralises() {
        assert_eq!(badge_text(DropAction::Copy, 12), "Copy 12 items");
        assert_eq!(badge_text(DropAction::Move, 3), "Move 3 items");
        assert_eq!(badge_text(DropAction::Move, 1), "Move 1 item");
    }

    #[test]
    fn rows_beat_the_background() {
        let zones = [
            zone(0.0, 100.0, "/bg", ZONE_BACKGROUND),
            zone(10.0, 50.0, "/row", ZONE_ROW),
        ];
        assert_eq!(
            pick_zone(&zones, Pos2::new(20.0, 5.0)).map(|z| z.dest.clone()),
            Some(u("/row"))
        );
        assert_eq!(
            pick_zone(&zones, Pos2::new(80.0, 5.0)).map(|z| z.dest.clone()),
            Some(u("/bg"))
        );
        assert!(pick_zone(&zones, Pos2::new(200.0, 5.0)).is_none());
    }

    #[test]
    fn dragging_a_selected_row_carries_the_selection() {
        let mut s = Session::default();
        let loc = u("/d");
        s.layout.state_mut(1).expect("pane").location = loc;
        {
            let listing = &mut s.layout.state_mut(1).expect("pane").listing;
            listing.select_only(Some("a"), 0);
            listing.toggle("b", 1);
            listing.toggle("c", 2);
        }
        let p = payload_for(&s, 1, "b", &u("/d/b"));
        assert_eq!(p.sources.len(), 3);
        // An unselected row is carried alone.
        let p = payload_for(&s, 1, "z", &u("/d/z"));
        assert_eq!(p.sources, vec![u("/d/z")]);
        assert_eq!(p.origin, 1);
    }

    #[test]
    fn media_drop_enqueues_once_ignores_copy_move_modifiers_and_escape_cancels() {
        for cancel in [false, true] {
            let ctx = Context::default();
            let mut s = Session::new().expect("session");
            s.backends
                .register(std::sync::Arc::new(fm_testkit::MemFs::new()));
            let tokens = Tokens::dark();
            let rect = Rect::from_min_size(Pos2::ZERO, egui::vec2(400.0, 300.0));
            let pos = rect.center();
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events: vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                |_| {},
            );
            output.textures_delta.clear();
            DragAndDrop::set_payload(
                &ctx,
                DragPayload {
                    sources: vec![u("/music/song.mp3")],
                    origin: 1,
                },
            );
            let mut events = vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: egui::Modifiers::CTRL | egui::Modifiers::SHIFT,
            }];
            if cancel {
                events.push(egui::Event::Key {
                    key: Key::Escape,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers: egui::Modifiers::NONE,
                });
            }
            let mut output = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| {
                    finish_media(ctx, &mut s, rect, &tokens);
                    finish_media(ctx, &mut s, rect, &tokens);
                },
            );
            output.textures_delta.clear();
            assert!(!DragAndDrop::has_payload_of_type::<DragPayload>(&ctx));
            assert_eq!(
                s.command_enabled("media.drop"),
                cancel,
                "a noncancelled drop submits one import"
            );
            assert!(s.fileops.jobs().is_empty(), "never copy or move files");
        }
    }
}
