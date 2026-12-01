//! File-kind glyphs for listing rows: a folder or a page whose motif and colour say what the
//! file is. Painted shapes only; the colours are semantic tokens (`Tokens::kind`).

use egui::{Color32, Painter, Pos2, Shape, Stroke, pos2};

/// One colour per kind, readable on `bg`, `panel`, `hover_bg` and `selection_bg`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KindColors {
    pub folder: Color32,
    pub image: Color32,
    pub audio: Color32,
    pub video: Color32,
    pub code: Color32,
    pub document: Color32,
    pub data: Color32,
    pub archive: Color32,
    pub other: Color32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Folder,
    Image,
    Audio,
    Video,
    Code,
    Document,
    Data,
    Archive,
    Other,
}

impl KindColors {
    pub fn of(&self, kind: Kind) -> Color32 {
        match kind {
            Kind::Folder => self.folder,
            Kind::Image => self.image,
            Kind::Audio => self.audio,
            Kind::Video => self.video,
            Kind::Code => self.code,
            Kind::Document => self.document,
            Kind::Data => self.data,
            Kind::Archive => self.archive,
            Kind::Other => self.other,
        }
    }
}

/// The kind of a file name, from its extension (case-insensitive).
pub fn kind_of_name(name: &str) -> Kind {
    let Some((_, ext)) = name.rsplit_once('.') else {
        return Kind::Other;
    };
    match ext.to_ascii_lowercase().as_str() {
        "png" | "jpg" | "jpeg" | "gif" | "webp" | "bmp" | "svg" | "tif" | "tiff" | "ico"
        | "heic" | "avif" | "raw" => Kind::Image,
        "mp3" | "flac" | "ogg" | "oga" | "wav" | "m4a" | "opus" | "aac" | "wma" | "aiff" => {
            Kind::Audio
        }
        "mp4" | "mkv" | "webm" | "mov" | "avi" | "m4v" | "wmv" | "flv" | "mpg" | "mpeg" => {
            Kind::Video
        }
        "rs" | "py" | "js" | "ts" | "tsx" | "jsx" | "c" | "h" | "cpp" | "hpp" | "cc" | "java"
        | "go" | "sh" | "bash" | "zsh" | "toml" | "json" | "yaml" | "yml" | "html" | "css"
        | "xml" | "sql" | "lua" | "rb" | "php" | "cs" | "kt" | "swift" | "mjs" | "ps1" => {
            Kind::Code
        }
        "txt" | "md" | "markdown" | "pdf" | "doc" | "docx" | "odt" | "rtf" | "epub" | "log"
        | "tex" | "rst" => Kind::Document,
        "zip" | "7z" | "rar" | "tar" | "gz" | "tgz" | "bz2" | "xz" | "zst" | "jar" | "iso"
        | "cab" => Kind::Archive,
        "csv" | "tsv" | "xlsx" | "xls" | "ods" | "db" | "sqlite" | "parquet" | "ndjson" => {
            Kind::Data
        }
        _ => Kind::Other,
    }
}

/// A closed outline with its corners rounded by `r` (quadratic easing, so it stays smooth at any size).
fn rounded(points: &[Pos2], r: f32) -> Vec<Pos2> {
    let n = points.len();
    let mut out = Vec::with_capacity(n * 6);
    for i in 0..n {
        let (Some(&prev), Some(&cur), Some(&next)) = (
            points.get((i + n - 1) % n),
            points.get(i),
            points.get((i + 1) % n),
        ) else {
            continue;
        };
        let towards = |to: Pos2| {
            let d = to - cur;
            let len = d.length().max(0.001);
            cur + d * (r.min(len * 0.5) / len)
        };
        let (from, to) = (towards(prev), towards(next));
        for step in 0..=4 {
            let t = step as f32 / 4.0;
            let u = 1.0 - t;
            out.push(pos2(
                u * u * from.x + 2.0 * u * t * cur.x + t * t * to.x,
                u * u * from.y + 2.0 * u * t * cur.y + t * t * to.y,
            ));
        }
    }
    out
}

/// Paint the glyph for `kind` centred on `c`, `size` points high. One drawing language at every
/// size: a softly tinted rounded body, a heavier fold or tab, and a solid motif in the kind colour.
pub fn paint(p: &Painter, kind: Kind, c: Pos2, size: f32, color: Color32) {
    let k = size / 16.0;
    let w = (1.25 * k).clamp(1.1, 2.6);
    let st = Stroke::new(w, color);
    let tint = |a: f32| color.gamma_multiply(a);
    // The motif sits in the free area below the fold; the page itself is drawn unshifted.
    let lift = std::cell::Cell::new(0.0_f32);
    let at = |x: f32, y: f32| pos2(c.x + x * k, c.y + (y - lift.get()) * k);
    let round = |points: &[(f32, f32)], r: f32, fill: Color32, stroke: Stroke| {
        let pts: Vec<Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(Shape::convex_polygon(rounded(&pts, r * k), fill, stroke));
    };
    let stroke_line = |points: &[(f32, f32)], width: f32| {
        let pts: Vec<Pos2> = points.iter().map(|&(x, y)| at(x, y)).collect();
        p.add(Shape::line(pts.clone(), Stroke::new(width, color)));
        for end in [pts.first(), pts.last()].into_iter().flatten() {
            p.circle_filled(*end, width / 2.0, color);
        }
    };
    if kind == Kind::Folder {
        let back = [
            (-7.5, -5.5),
            (-1.5, -5.5),
            (0.0, -3.8),
            (7.5, -3.8),
            (7.5, 6.0),
            (-7.5, 6.0),
        ];
        round(&back, 1.6, tint(0.22), st);
        round(
            &[(-7.5, -1.2), (7.5, -1.2), (7.5, 6.0), (-7.5, 6.0)],
            1.6,
            tint(0.5),
            st,
        );
        return;
    }
    round(
        &[
            (-5.5, -7.5),
            (1.8, -7.5),
            (5.5, -3.8),
            (5.5, 7.5),
            (-5.5, 7.5),
        ],
        1.4,
        tint(0.14),
        st,
    );
    round(
        &[(1.8, -7.5), (1.8, -3.8), (5.5, -3.8)],
        0.6,
        tint(0.45),
        Stroke::new(w * 0.8, color),
    );
    lift.set(1.3);
    let solid = Stroke::NONE;
    match kind {
        Kind::Image => {
            p.circle_filled(at(-1.7, 0.2), 1.3 * k, color);
            round(
                &[(-4.0, 6.0), (-0.8, 1.6), (1.4, 4.2), (2.4, 3.0), (4.0, 6.0)],
                0.5,
                tint(0.85),
                solid,
            );
        }
        Kind::Audio => {
            p.circle_filled(at(-1.4, 4.4), 1.8 * k, color);
            stroke_line(&[(0.2, 4.2), (0.2, -0.8), (3.2, 0.6)], w * 1.1);
        }
        Kind::Video => {
            round(&[(-1.8, 0.0), (3.2, 3.4), (-1.8, 6.8)], 0.8, color, solid);
        }
        Kind::Code => {
            stroke_line(&[(-0.6, 0.6), (-3.2, 3.6), (-0.6, 6.6)], w * 1.1);
            stroke_line(&[(1.0, 0.6), (3.2, 3.6), (1.0, 6.6)], w * 1.1);
        }
        Kind::Document => {
            for (y, x) in [(0.4, 3.2), (3.2, 3.2), (6.0, 1.0)] {
                stroke_line(&[(-3.2, y), (x, y)], w);
            }
        }
        Kind::Data => {
            for (x, y) in [(-3.4, 0.0), (0.4, 0.0), (-3.4, 3.4), (0.4, 3.4)] {
                round(
                    &[(x, y), (x + 3.0, y), (x + 3.0, y + 2.6), (x, y + 2.6)],
                    0.5,
                    tint(0.75),
                    solid,
                );
            }
        }
        Kind::Archive => {
            for y in [0.2, 2.6, 5.0] {
                round(
                    &[(-0.9, y), (0.9, y), (0.9, y + 1.3), (-0.9, y + 1.3)],
                    0.3,
                    color,
                    solid,
                );
            }
            round(
                &[(-1.7, 5.6), (1.7, 5.6), (1.7, 7.2), (-1.7, 7.2)],
                0.5,
                tint(0.85),
                solid,
            );
        }
        Kind::Other | Kind::Folder => {
            for x in [-2.4, 0.0, 2.4] {
                p.circle_filled(at(x, 4.0), 0.8 * k, color);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extensions_map_to_kinds() {
        assert_eq!(kind_of_name("Holiday.JPG"), Kind::Image);
        assert_eq!(kind_of_name("main.rs"), Kind::Code);
        assert_eq!(kind_of_name("song.flac"), Kind::Audio);
        assert_eq!(kind_of_name("a.tar.gz"), Kind::Archive);
        assert_eq!(kind_of_name("README"), Kind::Other);
        assert_eq!(kind_of_name(".hidden"), Kind::Other);
        assert_eq!(kind_of_name("trailing."), Kind::Other);
    }

    /// Every glyph keeps 3:1 against every surface it sits on (WCAG 1.4.11, graphics).
    #[test]
    fn kind_colours_are_visible_on_every_row_surface() {
        use crate::theme::{Tokens, contrast};
        for t in [Tokens::dark(), Tokens::light()] {
            for kind in [
                Kind::Folder,
                Kind::Image,
                Kind::Audio,
                Kind::Video,
                Kind::Code,
                Kind::Document,
                Kind::Data,
                Kind::Archive,
                Kind::Other,
            ] {
                for (name, bg) in [
                    ("bg", t.bg),
                    ("panel", t.panel),
                    ("hover", t.hover_bg),
                    ("selection", t.selection_bg),
                ] {
                    let ratio = contrast(t.kind.of(kind), bg);
                    assert!(
                        ratio >= 3.0,
                        "{kind:?} on {name} ({}): {ratio:.2}:1",
                        if t.dark { "dark" } else { "light" }
                    );
                }
            }
        }
    }
}
