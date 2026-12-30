//! What a Files pane remembers about its Thumbnails view (capability `content-thumbnails`).

use serde::{Deserialize, Deserializer, Serialize};

/// How many thumbnail sizes there are: small, medium and large.
pub const THUMB_SIZES: usize = 3;

/// Tile size, grouping and depth of one pane's gallery. The sort is the pane's own
/// ([`crate::ListingState::sort`]), shared with the other views.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct GallerySettings {
    /// 0 small, 1 medium, 2 large.
    pub size: usize,
    /// Tiles of a gallery with subfolders stand under a heading per folder.
    pub group: bool,
    /// Show the files of every folder below the pane's folder too.
    pub recursive: bool,
}

impl Default for GallerySettings {
    fn default() -> Self {
        Self {
            size: 0,
            group: true,
            recursive: false,
        }
    }
}

impl GallerySettings {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

/// Any value: `T` when it is one, else ignored.
#[derive(Deserialize)]
#[serde(untagged)]
enum Lenient<T> {
    Value(T),
    Other(serde::de::IgnoredAny),
}

impl<T> Default for Lenient<T> {
    fn default() -> Self {
        Self::Other(serde::de::IgnoredAny)
    }
}

impl<T> Lenient<T> {
    fn get(self) -> Option<T> {
        match self {
            Self::Value(v) => Some(v),
            Self::Other(_) => None,
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Saved {
    size: Lenient<usize>,
    group: Lenient<bool>,
    recursive: Lenient<bool>,
}

/// A missing, malformed or out-of-range field reads as its default; never an error that
/// would lose the rest of the layout.
impl<'de> Deserialize<'de> for GallerySettings {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let saved: Saved = Lenient::deserialize(d)?.get().unwrap_or_default();
        let or = Self::default();
        Ok(Self {
            size: saved
                .size
                .get()
                .filter(|n| *n < THUMB_SIZES)
                .unwrap_or(or.size),
            group: saved.group.get().unwrap_or(or.group),
            recursive: saved.recursive.get().unwrap_or(or.recursive),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let set = GallerySettings {
            size: 2,
            group: false,
            recursive: true,
        };
        let json = serde_json::to_string(&set).expect("ser");
        assert_eq!(
            serde_json::from_str::<GallerySettings>(&json).expect("de"),
            set
        );
    }

    #[test]
    fn malformed_settings_read_as_defaults() {
        for bad in [
            "null",
            "3",
            r#""x""#,
            r#"["a"]"#,
            "{}",
            r#"{"size":9,"group":1}"#,
        ] {
            assert_eq!(
                serde_json::from_str::<GallerySettings>(bad).expect(bad),
                GallerySettings::default(),
                "{bad}"
            );
        }
    }
}
