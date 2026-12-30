//! How high the rows of one Files pane are (capability `listing-view-modes`).

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::columns::Lenient;

/// A Files pane's own row height, or the one from Preferences.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PaneDensity {
    /// As set in Preferences › Appearance.
    #[default]
    Inherit,
    Compact,
    Standard,
    Comfortable,
}

impl PaneDensity {
    pub const ALL: [PaneDensity; 4] = [
        Self::Inherit,
        Self::Compact,
        Self::Standard,
        Self::Comfortable,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Inherit => "inherit",
            Self::Compact => "compact",
            Self::Standard => "standard",
            Self::Comfortable => "comfortable",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|d| d.as_str() == s)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Inherit => "Inherit from Preferences",
            Self::Compact => "Compact",
            Self::Standard => "Standard",
            Self::Comfortable => "Comfortable",
        }
    }

    /// Distance from one row to the next in points, at 100 % zoom with the default text size
    /// and line spacing. `None` follows Preferences.
    pub fn row_height(self) -> Option<f32> {
        match self {
            Self::Inherit => None,
            Self::Compact => Some(22.0),
            Self::Standard => Some(28.0),
            Self::Comfortable => Some(36.0),
        }
    }

    pub(crate) fn is_inherit(&self) -> bool {
        *self == Self::Inherit
    }
}

impl Serialize for PaneDensity {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

/// An unknown or malformed value reads as Inherit instead of failing the whole file.
impl<'de> Deserialize<'de> for PaneDensity {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Lenient::deserialize(d)?;
        Ok(raw.0.as_deref().and_then(Self::parse).unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::PaneState;
    use fm_vfs::VfsUri;

    #[test]
    fn it_is_saved_with_the_pane_and_old_layouts_inherit() {
        let mut pane = PaneState::new(VfsUri::root_file());
        let plain = serde_json::to_value(&pane).expect("json");
        assert!(plain.get("density").is_none(), "Inherit is not written");
        let old: PaneState = serde_json::from_value(plain.clone()).expect("old");
        assert_eq!(old.density, PaneDensity::Inherit);
        for d in PaneDensity::ALL {
            pane.density = d;
            let json = serde_json::to_value(&pane).expect("json");
            let back: PaneState = serde_json::from_value(json).expect("back");
            assert_eq!(back.density, d);
            assert_eq!(pane.setup_only().density, d);
        }
        for bad in [
            serde_json::json!("huge"),
            serde_json::json!(3),
            serde_json::json!(null),
            serde_json::json!({"a": [1]}),
        ] {
            let mut json = plain.clone();
            if let Some(map) = json.as_object_mut() {
                map.insert("density".into(), bad.clone());
            }
            let back: PaneState = serde_json::from_value(json).expect("lenient");
            assert_eq!(back.density, PaneDensity::Inherit, "{bad}");
        }
    }
}
