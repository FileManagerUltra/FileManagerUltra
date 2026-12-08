//! Bulk pixel arithmetic for picture comparison. It lives here because this crate is optimised
//! in dev builds; the loops touch tens of millions of pixels.

/// A borrowed straight-RGBA picture.
#[derive(Clone, Copy)]
pub struct Raster<'a> {
    pub width: u32,
    pub height: u32,
    pub rgba: &'a [u8],
}

/// Average `k`×`k` blocks (edge blocks use what is there); returns `(width, height, rgba)`.
pub fn shrink(p: Raster<'_>, k: u32) -> (u32, u32, Vec<u8>) {
    let k = k.max(1) as usize;
    let (src_w, src_h) = (p.width as usize, p.height as usize);
    let (w, h) = (src_w.div_ceil(k), src_h.div_ceil(k));
    let mut sums = vec![0u32; w * 4];
    let mut counts = vec![0u32; w];
    let mut rgba = Vec::with_capacity(w * h * 4);
    for by in 0..h {
        sums.fill(0);
        counts.fill(0);
        let rows = p
            .rgba
            .chunks_exact(src_w.max(1) * 4)
            .skip(by * k)
            .take(k.min(src_h.saturating_sub(by * k)));
        for row in rows {
            for (bx, block) in row.chunks(k * 4).enumerate() {
                if let (Some(sum), Some(count)) =
                    (sums.get_mut(bx * 4..bx * 4 + 4), counts.get_mut(bx))
                {
                    for px in block.as_chunks::<4>().0.iter() {
                        for (s, c) in sum.iter_mut().zip(px) {
                            *s += u32::from(*c);
                        }
                        *count += 1;
                    }
                }
            }
        }
        for (sum, count) in sums.as_chunks::<4>().0.iter().zip(&counts) {
            let n = (*count).max(1);
            rgba.extend(sum.iter().map(|s| (s / n) as u8));
        }
    }
    (w as u32, h as u32, rgba)
}

/// Row `y` of a picture, empty when it has none.
fn row_of<'a>(r: Option<Raster<'a>>, y: usize) -> &'a [u8] {
    r.and_then(|r| {
        let stride = r.width as usize * 4;
        r.rgba.get(y * stride..(y + 1) * stride)
    })
    .unwrap_or(&[])
}

/// The newer picture faded, with every pixel that differs by more than `tolerance` (summed
/// channel distance) painted `mark`, on a canvas of `width`×`height` that fits both sides.
/// A pixel missing on one side counts as changed. Returns the RGBA and the changed count.
pub fn difference(
    left: Option<Raster<'_>>,
    right: Option<Raster<'_>>,
    (width, height): (u32, u32),
    tolerance: u32,
    mark: [u8; 4],
) -> (Vec<u8>, u64) {
    let (w, h) = (width as usize, height as usize);
    let mut out = Vec::with_capacity(w * h * 4);
    let mut changed = 0u64;
    let fade = |c: u8| (u16::from(c) * 2 / 5 + 100) as u8;
    for y in 0..h {
        let (a, b) = (row_of(left, y), row_of(right, y));
        for x in 0..w {
            let at = x * 4;
            let pa = a.get(at..at + 4);
            let pb = b.get(at..at + 4);
            let differs = match (pa, pb) {
                (Some(pa), Some(pb)) => {
                    pa.iter()
                        .zip(pb)
                        .map(|(p, q)| u32::from(*p).abs_diff(u32::from(*q)))
                        .sum::<u32>()
                        > tolerance
                }
                (None, None) => false,
                _ => true,
            };
            if differs {
                changed += 1;
                out.extend_from_slice(&mark);
            } else if let Some(&[r, g, bl, al]) = pb.or(pa) {
                out.extend_from_slice(&[fade(r), fade(g), fade(bl), al]);
            } else {
                out.extend_from_slice(&[fade(0), fade(0), fade(0), 0]);
            }
        }
    }
    (out, changed)
}
