//! Fallback fonts from the operating system (capability `appearance`): the bundled faces
//! have no CJK, emoji-symbol or many other scripts, so names in those scripts would show as
//! boxes. At startup a background thread reads at most one installed face per group from
//! well-known locations; nothing is bundled, and a machine without them keeps the boxes.

use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, channel};

/// Largest font file read (Noto Sans CJK is about 20 MB).
const MAX_FONT_BYTES: u64 = 64 * 1024 * 1024;

/// One fallback face: a stable name and the file's bytes (a `.ttc` collection uses face 0).
#[derive(Clone)]
pub struct FallbackFont {
    pub name: String,
    pub bytes: Vec<u8>,
}

impl std::fmt::Debug for FallbackFont {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "FallbackFont({}, {} bytes)", self.name, self.bytes.len())
    }
}

/// Groups in fallback order; the first existing file of each group is used. Colour-only
/// emoji fonts (bitmap glyphs) are left out: they would draw nothing instead of a box.
fn candidates() -> Vec<(&'static str, Vec<PathBuf>)> {
    let p = |paths: &[&str]| paths.iter().map(PathBuf::from).collect::<Vec<_>>();
    if cfg!(windows) {
        let fonts = std::env::var_os("WINDIR")
            .map(|w| Path::new(&w).join("Fonts"))
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows\Fonts"));
        let f = |names: &[&str]| names.iter().map(|n| fonts.join(n)).collect::<Vec<_>>();
        vec![
            ("system-broad", f(&["segoeui.ttf", "arial.ttf"])),
            (
                "system-cjk",
                f(&["msyh.ttc", "YuGothR.ttc", "msgothic.ttc", "malgun.ttf"]),
            ),
            ("system-symbols", f(&["seguisym.ttf"])),
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            (
                "system-broad",
                p(&["/System/Library/Fonts/Supplemental/Arial Unicode.ttf"]),
            ),
            (
                "system-cjk",
                p(&[
                    "/System/Library/Fonts/Hiragino Sans GB.ttc",
                    "/System/Library/Fonts/PingFang.ttc",
                    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
                ]),
            ),
            (
                "system-symbols",
                p(&["/System/Library/Fonts/Apple Symbols.ttf"]),
            ),
        ]
    } else {
        vec![
            (
                "system-broad",
                p(&[
                    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
                    "/usr/share/fonts/dejavu/DejaVuSans.ttf",
                    "/usr/share/fonts/TTF/DejaVuSans.ttf",
                    "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans.ttf",
                ]),
            ),
            (
                "system-cjk",
                p(&[
                    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/google-noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/opentype/noto-cjk/NotoSansCJK-Regular.ttc",
                    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
                    "/usr/share/fonts/wenquanyi/wqy-microhei/wqy-microhei.ttc",
                    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
                ]),
            ),
            (
                "system-symbols",
                p(&[
                    "/usr/share/fonts/truetype/noto/NotoEmoji-Regular.ttf",
                    "/usr/share/fonts/noto/NotoEmoji-Regular.ttf",
                    "/usr/share/fonts/truetype/ancient-scripts/Symbola_hint.ttf",
                    "/usr/share/fonts/gdouros-symbola/Symbola.ttf",
                ]),
            ),
        ]
    }
}

/// The first readable font file of each group in `groups` (blocking; tests pass their own).
pub fn load(groups: &[(&'static str, Vec<PathBuf>)]) -> Vec<FallbackFont> {
    groups
        .iter()
        .filter_map(|(name, paths)| {
            paths.iter().find_map(|path| {
                let meta = std::fs::metadata(path).ok()?;
                if !meta.is_file() || meta.len() > MAX_FONT_BYTES || meta.len() < 12 {
                    return None;
                }
                let bytes = std::fs::read(path).ok()?;
                looks_like_font(&bytes).then(|| FallbackFont {
                    name: (*name).to_string(),
                    bytes,
                })
            })
        })
        .collect()
}

/// TrueType, OpenType or a collection of them (anything else is not handed to the
/// font rasteriser).
fn looks_like_font(bytes: &[u8]) -> bool {
    matches!(
        bytes.get(..4),
        Some([0, 1, 0, 0] | b"OTTO" | b"ttcf" | b"true")
    )
}

/// Read the system fallback fonts on a background thread; the receiver gets one list.
pub fn spawn_loader() -> Receiver<Vec<FallbackFont>> {
    let (tx, rx) = channel();
    // Without a thread there are no fallbacks: the receiver simply never yields.
    let _ = std::thread::Builder::new()
        .name("fm-fonts".into())
        .spawn(move || {
            let _ = tx.send(load(&candidates()));
        });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_the_first_real_font_per_group_and_skips_the_rest() {
        let dir = std::env::temp_dir().join(format!("fm-fonts-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let fake = dir.join("fake.ttf");
        let real = dir.join("real.ttf");
        let other = dir.join("other.otf");
        std::fs::write(&fake, b"<html>not a font</html>").expect("write");
        std::fs::write(&real, [&[0u8, 1, 0, 0][..], &[0; 60]].concat()).expect("write");
        std::fs::write(&other, [&b"OTTO"[..], &[0; 60]].concat()).expect("write");
        let groups = vec![
            (
                "a",
                vec![dir.join("missing.ttf"), fake, real, other.clone()],
            ),
            ("b", vec![dir.clone(), dir.join("missing.ttc")]),
            ("c", vec![other]),
        ];
        let got = load(&groups);
        let names: Vec<_> = got.iter().map(|f| f.name.as_str()).collect();
        assert_eq!(names, ["a", "c"]);
        assert_eq!(got.first().map(|f| f.bytes.len()), Some(64));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn every_platform_has_candidates() {
        assert_eq!(candidates().len(), 3);
    }
}
