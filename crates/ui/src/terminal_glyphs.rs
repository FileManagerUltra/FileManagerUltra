//! Box-drawing (U+2500–U+257F) and block-element (U+2580–U+259F) characters, drawn by the app
//! so they fill their cell exactly and join their neighbours at any line spacing and zoom
//! (capability `terminal-pane`, "Rendering"). The geometry is pure integer pixel arithmetic so
//! it can be tested without egui; [`paint`] turns it into shapes.

use egui::{Color32, Painter, Pos2, Rect, Shape, Stroke, epaint::QuadraticBezierShape, pos2};

/// How heavy one arm of a box-drawing character is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Weight {
    None,
    Light,
    Heavy,
    Double,
}

/// Up, down, left, right.
pub type Arms = [Weight; 4];

const UP: usize = 0;
const DOWN: usize = 1;
const LEFT: usize = 2;
const RIGHT: usize = 3;

/// `udlr` weights (0 none, 1 light, 2 heavy, 3 double) of U+2500..=U+257F. Dashed forms are
/// drawn solid; the rounded corners (U+256D–U+2570) are light and get an arc; the diagonals
/// (U+2571–U+2573) are special-cased.
const BOX: [&str; 128] = [
    "0011", "0022", "1100", "2200", "0011", "0022", "1100", "2200", "0011", "0022", "1100", "2200",
    "0101", "0102", "0201", "0202", // 2500
    "0110", "0120", "0210", "0220", "1001", "1002", "2001", "2002", "1010", "1020", "2010", "2020",
    "1101", "1102", "2101", "1201", // 2510
    "2201", "2102", "1202", "2202", "1110", "1120", "2110", "1210", "2210", "2120", "1220", "2220",
    "0111", "0121", "0112", "0122", // 2520
    "0211", "0221", "0212", "0222", "1011", "1021", "1012", "1022", "2011", "2021", "2012", "2022",
    "1111", "1121", "1112", "1122", // 2530
    "2111", "1211", "2211", "2121", "2112", "1221", "1212", "2122", "1222", "2221", "2212", "2222",
    "0011", "0022", "1100", "2200", // 2540
    "0033", "3300", "0103", "0301", "0303", "0130", "0310", "0330", "1003", "3001", "3003", "1030",
    "3010", "3030", "1103", "3301", // 2550
    "3303", "1130", "3310", "3330", "0133", "0311", "0333", "1033", "3011", "3033", "1133", "3311",
    "3333", "0101", "0110", "1010", // 2560
    "1001", "0000", "0000", "0000", "0010", "1000", "0001", "0100", "0020", "2000", "0002", "0200",
    "0012", "1200", "0021", "2100", // 2570
];

const ROUNDED: std::ops::RangeInclusive<u32> = 0x256D..=0x2570;
const DIAGONALS: std::ops::RangeInclusive<u32> = 0x2571..=0x2573;
const BOX_RANGE: std::ops::RangeInclusive<u32> = 0x2500..=0x257F;
const BLOCK_RANGE: std::ops::RangeInclusive<u32> = 0x2580..=0x259F;

/// The arms of box-drawing character `c`, or `None` for anything else (and the diagonals).
pub fn box_arms(c: char) -> Option<Arms> {
    let code = u32::from(c);
    if !BOX_RANGE.contains(&code) || DIAGONALS.contains(&code) {
        return None;
    }
    let spec = BOX.get((code - 0x2500) as usize)?;
    let mut arms = [Weight::None; 4];
    for (arm, digit) in arms.iter_mut().zip(spec.bytes()) {
        *arm = match digit {
            b'1' => Weight::Light,
            b'2' => Weight::Heavy,
            b'3' => Weight::Double,
            _ => Weight::None,
        };
    }
    Some(arms)
}

/// Whether the app draws `c` itself (every code point in both ranges).
pub fn is_drawn(c: char) -> bool {
    let code = u32::from(c);
    BOX_RANGE.contains(&code) || BLOCK_RANGE.contains(&code)
}

/// A half-open rectangle of physical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PxRect {
    pub x0: i32,
    pub y0: i32,
    pub x1: i32,
    pub y1: i32,
}

impl PxRect {
    fn width(self) -> i32 {
        self.x1 - self.x0
    }
    fn height(self) -> i32 {
        self.y1 - self.y0
    }
}

/// One piece of a character.
#[derive(Clone, Debug, PartialEq)]
pub enum Part {
    Fill(PxRect),
    /// A quadratic curve (rounded corners), pixel coordinates.
    Curve {
        from: (f32, f32),
        ctrl: (f32, f32),
        to: (f32, f32),
        width: f32,
    },
    /// A straight stroke (diagonals).
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
    },
}

/// What to paint for one character: the parts in the foreground colour at `alpha` (shades).
#[derive(Clone, Debug, PartialEq)]
pub struct Drawing {
    pub parts: Vec<Part>,
    pub alpha: f32,
}

/// Stroke offsets `(from, to)` of one arm relative to the centre line, across the arm.
/// Light is one stroke wide, heavy two, double two strokes with a stroke-wide gap.
fn bands(weight: Weight, t: i32) -> Vec<(i32, i32)> {
    match weight {
        Weight::None => Vec::new(),
        Weight::Light => {
            let lo = -(t / 2);
            vec![(lo, lo + t)]
        }
        Weight::Heavy => vec![(-t, t)],
        Weight::Double => {
            let lo = -(3 * t / 2);
            vec![(lo, lo + t), (lo + 2 * t, lo + 3 * t)]
        }
    }
}

/// How far past the centre (towards the opposite edge) the band `k` of arm `arm` reaches so
/// that it meets the other arms: flush for straight lines, around the corner for corners,
/// through the gap for single lines landing on double ones, and concentric (elbow to elbow)
/// for double-on-double.
fn reach(arm: usize, k: usize, all: &[Vec<(i32, i32)>; 4], arms: &Arms) -> i32 {
    let opposite = arm ^ 1;
    let (perp_lo, perp_hi) = if arm < LEFT {
        (LEFT, RIGHT)
    } else {
        (UP, DOWN)
    };
    let low_side = arm.is_multiple_of(2);
    let exists = |a: usize| arms.get(a).is_some_and(|w| *w != Weight::None);
    let bands_of = |a: usize| all.get(a).map_or(&[][..], Vec::as_slice);
    let own = bands_of(arm);
    // The distance a band of this arm must cover to the far edge of `bands`.
    let far = |list: &mut dyn Iterator<Item = &(i32, i32)>| -> i32 {
        if low_side {
            list.map(|b| b.1).max().unwrap_or(0)
        } else {
            list.map(|b| -b.0).max().unwrap_or(0)
        }
    };
    let last = own.len().saturating_sub(1);
    // Double lines turn into double lines of the neighbouring arm: this band's elbow
    // partner is that arm's band nearest to this arm.
    for (perp, edge) in [(perp_lo, 0), (perp_hi, last)] {
        if own.len() == 2 && k == edge && exists(perp) {
            let partner = bands_of(perp);
            if partner.len() == 2 {
                let nearest = if low_side {
                    partner.first()
                } else {
                    partner.last()
                };
                if let Some(b) = nearest {
                    return if low_side { b.1 } else { -b.0 };
                }
            }
        }
    }
    if exists(opposite) {
        return 0;
    }
    match (exists(perp_lo), exists(perp_hi)) {
        (true, true) => far(&mut bands_of(perp_lo).iter().chain(bands_of(perp_hi))),
        (true, false) => far(&mut bands_of(perp_lo).iter()),
        (false, true) => far(&mut bands_of(perp_hi).iter()),
        (false, false) => 0,
    }
}

fn box_parts(arms: &Arms, cell: PxRect, t: i32, rounded: bool) -> Vec<Part> {
    let cx = cell.x0 + cell.width() / 2;
    let cy = cell.y0 + cell.height() / 2;
    let all: [Vec<(i32, i32)>; 4] = [
        bands(arms[UP], t),
        bands(arms[DOWN], t),
        bands(arms[LEFT], t),
        bands(arms[RIGHT], t),
    ];
    let radius = (cell.width().min(cell.height()) / 2).max(2 * t);
    let mut parts = Vec::new();
    for arm in [UP, DOWN, LEFT, RIGHT] {
        let Some(list) = all.get(arm) else { continue };
        for (k, &(lo, hi)) in list.iter().enumerate() {
            let mut r = if rounded {
                radius
            } else {
                reach(arm, k, &all, arms)
            };
            if rounded {
                // Rounded corners keep their straight arms short of the arc.
                r = -r;
            }
            let rect = match arm {
                UP => PxRect {
                    x0: cx + lo,
                    x1: cx + hi,
                    y0: cell.y0,
                    y1: cy + r,
                },
                DOWN => PxRect {
                    x0: cx + lo,
                    x1: cx + hi,
                    y0: cy - r,
                    y1: cell.y1,
                },
                LEFT => PxRect {
                    y0: cy + lo,
                    y1: cy + hi,
                    x0: cell.x0,
                    x1: cx + r,
                },
                _ => PxRect {
                    y0: cy + lo,
                    y1: cy + hi,
                    x0: cx - r,
                    x1: cell.x1,
                },
            };
            if rect.x1 > rect.x0 && rect.y1 > rect.y0 {
                parts.push(Part::Fill(rect));
            }
        }
    }
    if rounded {
        // Two light arms at right angles: join their ends with a quarter arc.
        let vertical = if arms[UP] == Weight::None { 1.0 } else { -1.0 };
        let horizontal = if arms[LEFT] == Weight::None {
            1.0
        } else {
            -1.0
        };
        let centre = (-(t / 2)) as f32 + t as f32 / 2.0;
        let (fx, fy) = (cx as f32 + centre, cy as f32 + centre);
        let r = radius as f32;
        parts.push(Part::Curve {
            from: (fx, fy + vertical * r),
            ctrl: (fx, fy),
            to: (fx + horizontal * r, fy),
            width: t as f32,
        });
    }
    parts
}

/// Block elements as rectangles in eighths of the cell: `(x0, y0, x1, y1)`.
fn block_eighths(code: u32) -> Option<(Vec<[i32; 4]>, f32)> {
    let quadrant = |bits: u8| -> Vec<[i32; 4]> {
        // Bit 0 upper left, 1 upper right, 2 lower left, 3 lower right.
        [
            (0, [0, 0, 4, 4]),
            (1, [4, 0, 8, 4]),
            (2, [0, 4, 4, 8]),
            (3, [4, 4, 8, 8]),
        ]
        .into_iter()
        .filter(|(bit, _)| bits >> bit & 1 == 1)
        .map(|(_, rect)| rect)
        .collect()
    };
    let n = (code - 0x2580) as i32;
    Some(match code {
        0x2580 => (vec![[0, 0, 8, 4]], 1.0),
        0x2581..=0x2588 => (vec![[0, 8 - n, 8, 8]], 1.0),
        0x2589..=0x258F => (vec![[0, 0, 8 - (n - 8), 8]], 1.0),
        0x2590 => (vec![[4, 0, 8, 8]], 1.0),
        0x2591 => (vec![[0, 0, 8, 8]], 0.25),
        0x2592 => (vec![[0, 0, 8, 8]], 0.5),
        0x2593 => (vec![[0, 0, 8, 8]], 0.75),
        0x2594 => (vec![[0, 0, 8, 1]], 1.0),
        0x2595 => (vec![[7, 0, 8, 8]], 1.0),
        0x2596 => (quadrant(0b0100), 1.0),
        0x2597 => (quadrant(0b1000), 1.0),
        0x2598 => (quadrant(0b0001), 1.0),
        0x2599 => (quadrant(0b1101), 1.0),
        0x259A => (quadrant(0b1001), 1.0),
        0x259B => (quadrant(0b0111), 1.0),
        0x259C => (quadrant(0b1011), 1.0),
        0x259D => (quadrant(0b0010), 1.0),
        0x259E => (quadrant(0b0110), 1.0),
        0x259F => (quadrant(0b1110), 1.0),
        _ => return None,
    })
}

/// The drawing of `text` (exactly one character) in `cell`, with `t` the light stroke width
/// in pixels, or `None` when the font draws it.
pub fn drawing(text: &str, cell: PxRect, t: i32) -> Option<Drawing> {
    let mut chars = text.chars();
    let c = chars.next()?;
    if chars.next().is_some() || !is_drawn(c) || cell.width() < 1 || cell.height() < 1 {
        return None;
    }
    let code = u32::from(c);
    let t = t.max(1);
    if BLOCK_RANGE.contains(&code) {
        let (rects, alpha) = block_eighths(code)?;
        let at = |origin: i32, size: i32, eighths: i32| origin + (size * eighths + 4) / 8;
        let parts = rects
            .into_iter()
            .map(|[x0, y0, x1, y1]| {
                Part::Fill(PxRect {
                    x0: at(cell.x0, cell.width(), x0),
                    y0: at(cell.y0, cell.height(), y0),
                    x1: at(cell.x0, cell.width(), x1),
                    y1: at(cell.y0, cell.height(), y1),
                })
            })
            .collect();
        return Some(Drawing { parts, alpha });
    }
    if DIAGONALS.contains(&code) {
        let (l, r) = (cell.x0 as f32, cell.x1 as f32);
        let (top, bottom) = (cell.y0 as f32, cell.y1 as f32);
        let mut parts = Vec::new();
        let width = t as f32;
        if code != 0x2572 {
            parts.push(Part::Line {
                from: (l, bottom),
                to: (r, top),
                width,
            });
        }
        if code != 0x2571 {
            parts.push(Part::Line {
                from: (l, top),
                to: (r, bottom),
                width,
            });
        }
        return Some(Drawing { parts, alpha: 1.0 });
    }
    let arms = box_arms(c)?;
    Some(Drawing {
        parts: box_parts(&arms, cell, t, ROUNDED.contains(&code)),
        alpha: 1.0,
    })
}

/// Paint `text` in `rect` (points) when the app draws it; returns whether it did. Edges are
/// snapped to physical pixels so neighbouring cells share them exactly.
pub fn paint(painter: &Painter, rect: Rect, text: &str, color: Color32) -> bool {
    let ppp = painter.ctx().pixels_per_point();
    let px = |v: f32| (v * ppp).round() as i32;
    let cell = PxRect {
        x0: px(rect.left()),
        y0: px(rect.top()),
        x1: px(rect.right()),
        y1: px(rect.bottom()),
    };
    let t = ((rect.width() * ppp) / 8.0).round().max(1.0) as i32;
    let Some(drawing) = drawing(text, cell, t) else {
        return false;
    };
    let color = if drawing.alpha < 1.0 {
        color.gamma_multiply(drawing.alpha)
    } else {
        color
    };
    let pt = |x: f32, y: f32| -> Pos2 { pos2(x / ppp, y / ppp) };
    for part in &drawing.parts {
        match part {
            Part::Fill(r) => {
                let rect =
                    Rect::from_min_max(pt(r.x0 as f32, r.y0 as f32), pt(r.x1 as f32, r.y1 as f32));
                painter.rect_filled(rect, 0.0, color);
            }
            Part::Curve {
                from,
                ctrl,
                to,
                width,
            } => {
                painter.add(Shape::QuadraticBezier(
                    QuadraticBezierShape::from_points_stroke(
                        [pt(from.0, from.1), pt(ctrl.0, ctrl.1), pt(to.0, to.1)],
                        false,
                        Color32::TRANSPARENT,
                        Stroke::new(width / ppp, color),
                    ),
                ));
            }
            Part::Line { from, to, width } => {
                painter.line_segment(
                    [pt(from.0, from.1), pt(to.0, to.1)],
                    Stroke::new(width / ppp, color),
                );
            }
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    const CELL: PxRect = PxRect {
        x0: 0,
        y0: 0,
        x1: 16,
        y1: 32,
    };

    /// Rasterise the filled parts into rows of `#`/`.` (curves and lines are ignored).
    fn art(c: char, cell: PxRect, t: i32) -> Vec<String> {
        let drawing = drawing(&c.to_string(), cell, t).expect("drawn");
        let mut rows = vec![vec![b'.'; cell.width() as usize]; cell.height() as usize];
        for part in &drawing.parts {
            if let Part::Fill(r) = part {
                for y in r.y0.max(cell.y0)..r.y1.min(cell.y1) {
                    for x in r.x0.max(cell.x0)..r.x1.min(cell.x1) {
                        rows[(y - cell.y0) as usize][(x - cell.x0) as usize] = b'#';
                    }
                }
            }
        }
        rows.into_iter()
            .map(|r| String::from_utf8_lossy(&r).into_owned())
            .collect()
    }

    fn row(c: char, y: i32) -> Vec<bool> {
        art(c, CELL, 2)
            .get(y as usize)
            .map(|r| r.bytes().map(|b| b == b'#').collect())
            .unwrap_or_default()
    }

    #[test]
    fn every_code_point_is_drawn_or_deliberately_left_to_the_font() {
        for code in 0x2500..=0x259F_u32 {
            let c = char::from_u32(code).expect("char");
            assert!(is_drawn(c));
            let d = drawing(&c.to_string(), CELL, 2);
            assert!(
                d.as_ref().is_some_and(|d| !d.parts.is_empty()),
                "U+{code:04X} {c}"
            );
        }
        for c in [
            'a',
            ' ',
            '\u{25A0}',
            '\u{24FF}',
            '\u{2800}',
            '\u{E0B0}',
            '\u{1FB00}',
        ] {
            assert!(
                drawing(&c.to_string(), CELL, 2).is_none(),
                "{c:?} stays with the font"
            );
        }
        assert!(
            drawing("─\u{301}", CELL, 2).is_none(),
            "combining marks use the font"
        );
        assert!(drawing("──", CELL, 2).is_none());
        assert!(drawing("", CELL, 2).is_none());
    }

    #[test]
    fn arm_weights_of_samples() {
        use Weight::{Double as D, Heavy as H, Light as L, None as N};
        assert_eq!(box_arms('╔'), Some([N, D, N, D]));
        assert_eq!(box_arms('┿'), Some([L, L, H, H]));
        assert_eq!(box_arms('╭'), Some([N, L, N, L]));
        assert_eq!(box_arms('┃'), Some([H, H, N, N]));
        assert_eq!(box_arms('╬'), Some([D, D, D, D]));
        assert_eq!(box_arms('╼'), Some([N, N, L, H]));
        assert_eq!(box_arms('┌'), Some([N, L, N, L]));
        assert_eq!(box_arms('┼'), Some([L; 4]));
        assert_eq!(box_arms('x'), None);
        assert_eq!(box_arms('╱'), None);
    }

    #[test]
    fn light_corner_is_exact() {
        let corner = art('└', CELL, 2);
        // The vertical stroke runs from the top into the horizontal one, which runs to the edge.
        assert_eq!(corner[0], ".......##.......");
        assert_eq!(corner[14], ".......##.......");
        assert_eq!(corner[15], ".......#########");
        assert_eq!(corner[16], ".......#########");
        assert_eq!(corner[17], "................");
    }

    #[test]
    fn double_corner_leaves_the_gap_between_concentric_lines() {
        let corner = art('╔', CELL, 2);
        assert_eq!(corner[12], "................");
        // Outer elbow first, then the inner line one stroke further in.
        assert_eq!(corner[13], ".....###########");
        assert_eq!(corner[15], ".....##.........");
        assert_eq!(corner[17], ".....##..#######");
        assert_eq!(corner[19], ".....##..##.....");
    }

    #[test]
    fn neighbouring_cells_meet_exactly() {
        let right = |c| {
            art(c, CELL, 2)
                .iter()
                .map(|r| r.ends_with('#'))
                .collect::<Vec<_>>()
        };
        let left = |c| {
            art(c, CELL, 2)
                .iter()
                .map(|r| r.starts_with('#'))
                .collect::<Vec<_>>()
        };
        for (a, b) in [
            ('─', '┐'),
            ('━', '┓'),
            ('═', '╗'),
            ('╔', '═'),
            ('┬', '─'),
            ('╦', '═'),
            ('╬', '═'),
            ('╠', '╣'),
        ] {
            assert_eq!(right(a), left(b), "{a}{b}");
        }
        let bottom = |c| art(c, CELL, 2).last().cloned().unwrap_or_default();
        let top = |c| art(c, CELL, 2).first().cloned().unwrap_or_default();
        for (a, b) in [
            ('┌', '│'),
            ('╔', '║'),
            ('┏', '┃'),
            ('├', '│'),
            ('╠', '║'),
            ('╬', '║'),
            ('│', '└'),
        ] {
            assert_eq!(bottom(a), top(b), "{a}/{b}");
        }
    }

    #[test]
    fn heavy_is_twice_and_double_has_a_stroke_wide_gap() {
        let t = 2;
        let width = |c: char| row(c, 0).iter().filter(|b| **b).count();
        assert_eq!(width('│') as i32, t);
        assert_eq!(width('┃') as i32, 2 * t);
        assert_eq!(width('║') as i32, 2 * t);
        assert_eq!(art('║', CELL, t).remove(0), ".....##..##.....");
    }

    #[test]
    fn t_junctions_and_crosses_have_no_stray_gaps() {
        // ┴: the horizontal runs edge to edge in one piece.
        let tee = art('┴', CELL, 2);
        assert!(tee[15].chars().all(|c| c == '#'));
        // ╬: both lines stay concentric around an open centre.
        let cross = art('╬', CELL, 2);
        assert_eq!(cross[0], ".....##..##.....");
        assert_eq!(cross[13], "#######..#######");
        assert_eq!(cross[15], "................");
    }

    #[test]
    fn rounded_corners_are_light_arms_and_an_arc() {
        let d = drawing("╭", CELL, 2).expect("drawn");
        assert!(d.parts.iter().any(|p| matches!(p, Part::Curve { .. })));
        let fills = d
            .parts
            .iter()
            .filter(|p| matches!(p, Part::Fill(_)))
            .count();
        assert!(fills >= 1, "the long arm stays");
        // The arc ends on the cell edges, so the next cell's line continues it.
        let Some(Part::Curve { from, to, .. }) =
            d.parts.iter().find(|p| matches!(p, Part::Curve { .. }))
        else {
            panic!("arc");
        };
        assert_eq!(to.0, CELL.x1 as f32);
        assert_eq!(from.0, 8.0);
    }

    #[test]
    fn double_lines_are_seam_free_at_fractional_scaling() {
        for ppp in [1.25_f32, 1.5, 1.75] {
            let (cw, ch) = (8.4_f32, 18.0_f32);
            let snap = |v: f32| (v * ppp).round() as i32;
            let cell = |col: f32, row: f32| PxRect {
                x0: snap(col * cw),
                y0: snap(row * ch),
                x1: snap((col + 1.0) * cw),
                y1: snap((row + 1.0) * ch),
            };
            let t = ((cw * ppp) / 8.0).round().max(1.0) as i32;
            let fills = |c: char, cell: PxRect| -> Vec<PxRect> {
                drawing(&c.to_string(), cell, t)
                    .expect("drawn")
                    .parts
                    .into_iter()
                    .filter_map(|p| if let Part::Fill(r) = p { Some(r) } else { None })
                    .collect()
            };
            // The same bands leave the right edge of one cell and enter the next.
            let left = fills('╗', cell(0.0, 0.0));
            let right = fills('═', cell(1.0, 0.0));
            let edge = cell(0.0, 0.0).x1;
            let ys = |rects: &[PxRect], at: i32| {
                let mut v: Vec<_> = rects
                    .iter()
                    .filter(|r| r.x0 == at || r.x1 == at)
                    .map(|r| (r.y0, r.y1))
                    .collect();
                v.sort_unstable();
                v
            };
            let mut a: Vec<_> = left
                .iter()
                .filter(|r| r.x0 == cell(0.0, 0.0).x0 && r.x1 <= edge)
                .map(|r| (r.y0, r.y1))
                .collect();
            a.sort_unstable();
            assert_eq!(a, ys(&right, edge), "ppp {ppp}");
            // And vertically: the bands leaving the bottom enter the top of the next row.
            let top = fills('║', cell(0.0, 1.0));
            let above = fills('╔', cell(0.0, 0.0));
            let seam = cell(0.0, 0.0).y1;
            let xs = |rects: &[PxRect], at: i32| {
                let mut v: Vec<_> = rects
                    .iter()
                    .filter(|r| r.y0 == at || r.y1 == at)
                    .map(|r| (r.x0, r.x1))
                    .collect();
                v.sort_unstable();
                v
            };
            assert_eq!(xs(&above, seam), xs(&top, seam), "ppp {ppp}");
        }
    }

    #[test]
    fn block_rectangles() {
        let rects = |c: char| -> Vec<PxRect> {
            drawing(&c.to_string(), CELL, 2)
                .expect("drawn")
                .parts
                .into_iter()
                .filter_map(|p| if let Part::Fill(r) = p { Some(r) } else { None })
                .collect()
        };
        assert_eq!(
            rects('▄'),
            [PxRect {
                x0: 0,
                y0: 16,
                x1: 16,
                y1: 32
            }]
        );
        assert_eq!(
            rects('▐'),
            [PxRect {
                x0: 8,
                y0: 0,
                x1: 16,
                y1: 32
            }]
        );
        assert_eq!(
            rects('█'),
            [PxRect {
                x0: 0,
                y0: 0,
                x1: 16,
                y1: 32
            }]
        );
        assert_eq!(
            rects('▏'),
            [PxRect {
                x0: 0,
                y0: 0,
                x1: 2,
                y1: 32
            }]
        );
        assert_eq!(
            rects('▉'),
            [PxRect {
                x0: 0,
                y0: 0,
                x1: 14,
                y1: 32
            }]
        );
        assert_eq!(
            rects('▚'),
            [
                PxRect {
                    x0: 0,
                    y0: 0,
                    x1: 8,
                    y1: 16
                },
                PxRect {
                    x0: 8,
                    y0: 16,
                    x1: 16,
                    y1: 32
                }
            ]
        );
        let shade = drawing("▒", CELL, 2).expect("drawn");
        assert_eq!(shade.alpha, 0.5);
        assert_eq!(drawing("░", CELL, 2).map(|d| d.alpha), Some(0.25));
        assert_eq!(drawing("▓", CELL, 2).map(|d| d.alpha), Some(0.75));
    }

    #[test]
    fn blocks_in_neighbouring_cells_share_pixel_edges_at_fractional_sizes() {
        // 8.4-point cells at 1.25 pixels per point, snapped the way `paint` does.
        let ppp = 1.25_f32;
        let snap = |v: f32| (v * ppp).round() as i32;
        let left = PxRect {
            x0: snap(0.0),
            y0: 0,
            x1: snap(8.4),
            y1: 24,
        };
        let right = PxRect {
            x0: snap(8.4),
            y0: 0,
            x1: snap(16.8),
            y1: 24,
        };
        let x1 = |cell| match drawing("█", cell, 1).expect("drawn").parts.first() {
            Some(Part::Fill(r)) => (r.x0, r.x1),
            _ => (0, 0),
        };
        assert_eq!(x1(left).1, x1(right).0);
        // Quadrant halves of one cell meet without overlap or gap.
        let cell = PxRect {
            x0: 0,
            y0: 0,
            x1: 11,
            y1: 25,
        };
        let parts = drawing("▚", cell, 1).expect("drawn").parts;
        let (Some(Part::Fill(a)), Some(Part::Fill(b))) = (parts.first(), parts.get(1)) else {
            panic!("two quadrants");
        };
        assert_eq!((a.x1, a.y1), (b.x0, b.y0));
    }
}
