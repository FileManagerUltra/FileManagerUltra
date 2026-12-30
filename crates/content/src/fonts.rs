//! The bundled faces. Labels, names and numbers of the interface use Noto Sans (SIL Open
//! Font License in `assets/fonts/NotoSans-OFL.txt`).
//!
//! The reading face (Atkinson Hyperlegible, SIL Open Font License in
//! `assets/fonts/OFL.txt`). The Markdown preview reads with it, and Mermaid diagrams are
//! measured and drawn with the same bytes so their labels always fit.

/// Family name inside the font files.
pub const FAMILY: &str = "Atkinson Hyperlegible";
pub const REGULAR: &[u8] = include_bytes!("../assets/fonts/AtkinsonHyperlegible-Regular.ttf");
pub const BOLD: &[u8] = include_bytes!("../assets/fonts/AtkinsonHyperlegible-Bold.ttf");

/// The face of the interface: every digit has one width, so sizes and dates line up.
pub const LABEL: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_faces_are_truetype_files() {
        for bytes in [REGULAR, BOLD, LABEL] {
            assert!(bytes.len() > 10_000);
            assert_eq!(bytes.get(..4), Some(&[0, 1, 0, 0][..]), "TrueType magic");
        }
    }
}
