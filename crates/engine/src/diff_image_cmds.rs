//! Picture comparison for the diff view (capability `git-diff`): decodes both sides of a
//! comparison when they are pictures (any format the preview reads, or an SVG rendered), builds
//! the pixel difference on the worker, and holds the `preview.diff.image` / `.source` commands.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};

use fm_content::Limits;
use fm_content::pixels::{self, Raster};
use fm_git::diff::Content;
use fm_layout::ImageCompare;
use fm_vfs::FmError;

use crate::file_cmds::object;
use crate::registry::{CommandSpec, Params};

/// Most pixels one side may have when decoded; larger pictures fall back to "Binary files differ".
const MAX_PIXELS: u64 = 64_000_000;
/// Pixels above which both sides are shrunk by the same whole factor before comparing, so a
/// photo stays within texture limits and memory.
const WORK_PIXELS: u64 = 16_000_000;
/// Longest side a picture may keep (a GPU texture limit); longer ones are shrunk too.
const WORK_SIDE: u32 = 8192;
/// Summed channel distance above which two pixels count as different (hides encoder noise).
const TOLERANCE: u32 = 12;
/// Colour of a changed pixel in the difference view.
const CHANGED: [u8; 4] = [255, 40, 60, 255];

/// A decoded picture: straight (non-premultiplied) RGBA.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// The pixel difference of a comparison.
#[derive(Debug)]
pub struct Changes {
    /// The newer picture with changed pixels painted in, on a canvas that fits both.
    pub picture: Picture,
    pub changed: u64,
}

/// Both sides of a picture comparison. The difference is only worked out once somebody asks.
#[derive(Debug)]
pub struct ImagePair {
    /// `None` when the picture does not exist on that side (added or deleted).
    pub left: Option<Arc<Picture>>,
    pub right: Option<Arc<Picture>>,
    /// Size of the canvas that fits both pictures.
    pub canvas: (u32, u32),
    /// The pictures are rendered SVG documents, so a text diff of the source exists too.
    pub svg: bool,
    /// Whole factor both pictures were shrunk by (1 = full size); sizes shown to the user are
    /// the pictures' own times this.
    pub scale: u32,
    changes: OnceLock<Arc<Changes>>,
    started: AtomicBool,
}

impl ImagePair {
    /// The difference if it has been worked out already; never starts the work.
    pub fn changes_if_ready(&self) -> Option<Arc<Changes>> {
        self.changes.get().cloned()
    }

    /// The difference, once a background thread has computed it (the first call starts it);
    /// `None` until then, so the UI thread never waits.
    pub fn changes(self: &Arc<Self>) -> Option<Arc<Changes>> {
        if let Some(done) = self.changes.get() {
            return Some(done.clone());
        }
        if !self.started.swap(true, Ordering::AcqRel) {
            let pair = self.clone();
            let spawned = std::thread::Builder::new()
                .name("picture-difference".into())
                .spawn(move || {
                    let (picture, changed) =
                        difference(pair.left.as_deref(), pair.right.as_deref());
                    let changed = changed * u64::from(pair.scale) * u64::from(pair.scale);
                    let _ = pair.changes.set(Arc::new(Changes { picture, changed }));
                });
            if spawned.is_err() {
                self.started.store(false, Ordering::Release);
            }
        }
        None
    }
}

fn decode(bytes: &[u8]) -> Option<(Picture, bool)> {
    if let Ok((width, height, rgba)) = fm_content::image_prev::decode_original(bytes, MAX_PIXELS) {
        return Some((
            Picture {
                width,
                height,
                rgba,
            },
            false,
        ));
    }
    if !fm_content::svg::looks_like_svg(bytes) {
        return None;
    }
    let limits = Limits {
        image_pixels: MAX_PIXELS,
        ..Limits::default()
    };
    let (thumb, _) = fm_content::svg::rasterize_scaled(bytes, 1.0, &limits).ok()?;
    Some((
        Picture {
            width: thumb.width,
            height: thumb.height,
            rgba: thumb.rgba,
        },
        true,
    ))
}

fn side(content: &Content) -> Result<Option<(Picture, bool)>, ()> {
    match content {
        Content::Missing => Ok(None),
        Content::Bytes(bytes) => decode(bytes).map(Some).ok_or(()),
    }
}

fn raster(p: &Picture) -> Raster<'_> {
    Raster {
        width: p.width,
        height: p.height,
        rgba: &p.rgba,
    }
}

fn shrink(p: &Picture, k: u32) -> Picture {
    let (width, height, rgba) = pixels::shrink(raster(p), k);
    Picture {
        width,
        height,
        rgba,
    }
}

fn difference(left: Option<&Picture>, right: Option<&Picture>) -> (Picture, u64) {
    let dim = |f: fn(&Picture) -> u32| left.iter().chain(&right).map(|p| f(p)).max().unwrap_or(0);
    let (width, height) = (dim(|p| p.width), dim(|p| p.height));
    let (rgba, changed) = pixels::difference(
        left.map(raster),
        right.map(raster),
        (width, height),
        TOLERANCE,
        CHANGED,
    );
    (
        Picture {
            width,
            height,
            rgba,
        },
        changed,
    )
}

/// The comparison of two sides when both are pictures (or one is missing and the other is);
/// `None` otherwise, so the text or binary diff stands.
pub fn pair(left: &Content, right: &Content) -> Option<ImagePair> {
    let (l, r) = (side(left).ok()?, side(right).ok()?);
    if l.is_none() && r.is_none() {
        return None;
    }
    let svg = l.iter().chain(&r).any(|(_, svg)| *svg);
    let mut left = l.map(|(p, _)| p);
    let mut right = r.map(|(p, _)| p);
    let biggest = left
        .iter()
        .chain(&right)
        .map(|p| u64::from(p.width) * u64::from(p.height))
        .max()
        .unwrap_or(0);
    let mut scale = 1u32;
    let longest = left
        .iter()
        .chain(&right)
        .map(|p| p.width.max(p.height))
        .max()
        .unwrap_or(0);
    while biggest / (u64::from(scale) * u64::from(scale)) > WORK_PIXELS
        || longest / scale > WORK_SIDE
    {
        scale += 1;
    }
    if scale > 1 {
        left = left.map(|p| shrink(&p, scale));
        right = right.map(|p| shrink(&p, scale));
    }
    let dim = |f: fn(&Picture) -> u32| left.iter().chain(&right).map(&f).max().unwrap_or(0);
    let canvas = (dim(|p| p.width), dim(|p| p.height));
    if canvas.0 == 0 || canvas.1 == 0 {
        return None;
    }
    Some(ImagePair {
        left: left.map(Arc::new),
        right: right.map(Arc::new),
        canvas,
        svg,
        scale,
        changes: OnceLock::new(),
        started: AtomicBool::new(false),
    })
}

fn showing_pictures(s: &crate::session::Session) -> bool {
    s.content_pane(&Params::Null)
        .is_ok_and(|pane| s.diff_images(pane).is_some())
}

fn image_mode() -> CommandSpec {
    CommandSpec {
        id: "content.diff.image",
        label: "Picture Compare Mode",
        menu: &["View", "Preview Diff", "Picture Compare Mode"],
        shortcut: None,
        params: "{pane?: number, mode?: \"side\"|\"swipe\"|\"difference\"} (default: next mode)",
        enabled: showing_pictures,
        run: |s, p: &Params| {
            let wanted = match object(p)?.and_then(|m| m.get("mode")) {
                None | Some(Params::Null) => None,
                Some(v) => Some(match v.as_str() {
                    Some("side") => ImageCompare::Side,
                    Some("swipe") => ImageCompare::Swipe,
                    Some("difference") => ImageCompare::Difference,
                    _ => {
                        return Err(FmError::InvalidParams(
                            "mode must be side, swipe or difference".to_string(),
                        ));
                    }
                }),
            };
            let d = s.pane_diff_state_mut(p)?;
            d.image = wanted.unwrap_or(match d.image {
                ImageCompare::Side => ImageCompare::Swipe,
                ImageCompare::Swipe => ImageCompare::Difference,
                ImageCompare::Difference => ImageCompare::Side,
            });
            Ok(())
        },
    }
}

fn source() -> CommandSpec {
    CommandSpec {
        id: "content.diff.source",
        label: "Diff SVG Source",
        menu: &["View", "Preview Diff", "SVG Source or Picture"],
        shortcut: None,
        params: "{pane?: number, on?: boolean} (default: toggle)",
        enabled: |s| {
            s.content_pane(&Params::Null)
                .is_ok_and(|pane| s.diff_images(pane).is_some_and(|i| i.svg))
        },
        run: |s, p: &Params| {
            let on = match object(p)?.and_then(|m| m.get("on")) {
                None | Some(Params::Null) => None,
                Some(v) => Some(v.as_bool().ok_or_else(|| {
                    FmError::InvalidParams("on must be true or false".to_string())
                })?),
            };
            let d = s.pane_diff_state_mut(p)?;
            d.source = on.unwrap_or(!d.source);
            Ok(())
        },
    }
}

pub fn specs() -> Vec<CommandSpec> {
    vec![image_mode(), source()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn changes(pair: &Arc<ImagePair>) -> Arc<Changes> {
        for _ in 0..600 {
            if let Some(c) = pair.changes() {
                return c;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("difference never finished");
    }

    fn png(pixels: &[[u8; 4]], width: u32) -> Content {
        let height = pixels.len() as u32 / width;
        let raw: Vec<u8> = pixels.iter().flatten().copied().collect();
        let mut out = Vec::new();
        let encoder = image::codecs::png::PngEncoder::new(&mut out);
        image::ImageEncoder::write_image(
            encoder,
            &raw,
            width,
            height,
            image::ExtendedColorType::Rgba8,
        )
        .expect("encode");
        Content::Bytes(out)
    }

    #[test]
    fn changed_pixels_are_counted_and_painted() {
        let black = [0, 0, 0, 255];
        let white = [255, 255, 255, 255];
        let pair =
            Arc::new(pair(&png(&[black, black], 2), &png(&[black, white], 2)).expect("pictures"));
        let diff = changes(&pair);
        assert_eq!(diff.changed, 1);
        assert_eq!(diff.picture.rgba.get(4..8), Some(&CHANGED[..]));
        assert!(!pair.svg);
    }

    #[test]
    fn photos_beyond_the_work_size_are_shrunk_by_one_shared_factor() {
        let (w, h) = (5000u32, 4000u32);
        let flat = |c: [u8; 4]| png(&vec![c; (w * h) as usize], w);
        let pair = Arc::new(pair(&flat([9, 9, 9, 255]), &flat([200, 9, 9, 255])).expect("photos"));
        assert_eq!(pair.scale, 2);
        assert_eq!(
            pair.left.as_ref().map(|p| (p.width, p.height)),
            Some((2500, 2000))
        );
        let diff = changes(&pair);
        assert_eq!(diff.picture.width, 2500);
        assert_eq!(diff.changed, u64::from(w) * u64::from(h));
    }

    #[test]
    fn a_missing_side_marks_everything_changed() {
        let c = [10, 20, 30, 255];
        let pair = Arc::new(pair(&Content::Missing, &png(&[c, c], 2)).expect("pictures"));
        assert!(pair.left.is_none());
        assert_eq!(changes(&pair).changed, 2);
    }

    #[test]
    fn svg_is_rendered_and_not_pictures_are_refused() {
        let svg = |fill: &str| {
            Content::Bytes(
                format!(
                    "<svg xmlns='http://www.w3.org/2000/svg' width='4' height='4'><rect width='4' height='4' fill='{fill}'/></svg>"
                )
                .into_bytes(),
            )
        };
        let pair = Arc::new(pair(&svg("red"), &svg("blue")).expect("svg"));
        assert!(pair.svg);
        assert_eq!(changes(&pair).changed, 16);
        let text = Content::Bytes(b"just text".to_vec());
        assert!(super::pair(&text, &text).is_none());
        assert!(super::pair(&Content::Missing, &Content::Missing).is_none());
    }
}
