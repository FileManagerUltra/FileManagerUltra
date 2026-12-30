//! Built-in column sets of the Details chooser, and moving one column (capability
//! `listing-columns`). Name is always first and never part of a set.

use crate::columns::{ColumnId, ColumnPref, DetailsColumns};

/// A built-in set of Details columns, in chooser order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnPreset {
    Standard,
    Developer,
    Photography,
    Music,
    Documents,
}

impl ColumnPreset {
    pub const ALL: [ColumnPreset; 5] = [
        Self::Standard,
        Self::Developer,
        Self::Photography,
        Self::Music,
        Self::Documents,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "Standard",
            Self::Developer => "Developer",
            Self::Photography => "Photography",
            Self::Music => "Music",
            Self::Documents => "Documents",
        }
    }

    /// Its columns after Name. Files on Windows have attributes, not Unix permissions.
    pub fn columns(self, windows: bool) -> &'static [ColumnId] {
        use ColumnId as C;
        match self {
            Self::Standard => &[C::Size, C::Modified, C::Type],
            Self::Developer if windows => {
                &[C::Size, C::Modified, C::Attributes, C::Owner, C::Group]
            }
            Self::Developer => &[C::Size, C::Modified, C::Permissions, C::Owner, C::Group],
            Self::Photography => &[
                C::Dimensions,
                C::CameraModel,
                C::Iso,
                C::FNumber,
                C::DateTaken,
            ],
            Self::Music => &[C::AudioArtist, C::Album, C::Duration, C::Bitrate],
            Self::Documents => &[C::Author, C::Pages, C::Modified, C::Size],
        }
    }

    /// The preset that shows exactly `set`'s columns in its order; `None` is a custom set.
    pub fn of(set: &DetailsColumns, windows: bool) -> Option<Self> {
        Self::ALL.into_iter().find(|p| {
            p.columns(windows)
                .iter()
                .eq(set.columns().iter().map(|c| &c.id))
        })
    }
}

impl DetailsColumns {
    /// The columns of `preset`: those shown already keep their width, new ones fit their
    /// values.
    pub fn with_preset(&self, preset: ColumnPreset, windows: bool) -> Self {
        let columns = preset
            .columns(windows)
            .iter()
            .map(|id| {
                let width = self
                    .columns()
                    .iter()
                    .find(|c| c.id == *id)
                    .map_or(0.0, |c| c.width);
                ColumnPref { id: *id, width }
            })
            .collect();
        Self::from_valid(columns)
    }

    /// Where `id` is, counted from the first column after Name.
    pub fn position(&self, id: ColumnId) -> Option<usize> {
        self.columns().iter().position(|c| c.id == id)
    }

    /// `id` put before the column that is now at `slot` (the number of columns: last), widths
    /// kept. `None` when nothing would change: not shown, Name, or already there.
    pub fn moved(&self, id: ColumnId, slot: usize) -> Option<Self> {
        let from = self.position(id)?;
        let to = if slot > from { slot - 1 } else { slot };
        if to == from || to >= self.columns().len() {
            return None;
        }
        let mut columns = self.columns().to_vec();
        let column = columns.remove(from);
        columns.insert(to, column);
        Some(Self::from_valid(columns))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(set: &DetailsColumns) -> Vec<ColumnId> {
        set.columns().iter().map(|c| c.id).collect()
    }

    #[test]
    fn every_preset_is_a_valid_set_and_recognised() {
        for windows in [false, true] {
            for p in ColumnPreset::ALL {
                let set = DetailsColumns::default().with_preset(p, windows);
                assert_eq!(DetailsColumns::new(set.columns().to_vec()), Ok(set.clone()));
                assert_eq!(ColumnPreset::of(&set, windows), Some(p));
                let has = |id| set.contains(id);
                assert!(!(windows && has(ColumnId::Permissions)), "{p:?}");
                assert!(windows || !has(ColumnId::Attributes), "{p:?}");
            }
            // What Reset restores is no preset.
            assert_eq!(ColumnPreset::of(&DetailsColumns::default(), windows), None);
        }
    }

    #[test]
    fn a_preset_keeps_retained_widths_and_fits_new_columns() {
        let set = DetailsColumns::default().with_widths(&[90.0, 0.0, 120.0]);
        let docs = set.with_preset(ColumnPreset::Documents, false);
        let widths: Vec<f32> = docs.columns().iter().map(|c| c.width).collect();
        assert_eq!(
            ids(&docs),
            [
                ColumnId::Author,
                ColumnId::Pages,
                ColumnId::Modified,
                ColumnId::Size
            ]
        );
        assert_eq!(widths, [0.0, 0.0, 0.0, 90.0]);
    }

    #[test]
    fn moving_keeps_widths_and_ignores_what_changes_nothing() {
        let set = DetailsColumns::default()
            .with_preset(ColumnPreset::Photography, false)
            .with_widths(&[100.0, 0.0, 60.0]);
        let moved = set.moved(ColumnId::Iso, 0).expect("moved");
        assert_eq!(ids(&moved).first(), Some(&ColumnId::Iso));
        assert_eq!(ids(&moved).get(1), Some(&ColumnId::Dimensions));
        assert_eq!(
            moved.columns().iter().map(|c| c.width).collect::<Vec<_>>(),
            [60.0, 100.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(ColumnPreset::of(&moved, false), None);
        // Before itself, or before the next one: the same place.
        assert_eq!(set.moved(ColumnId::Iso, 2), None);
        assert_eq!(set.moved(ColumnId::Iso, 3), None);
        assert_eq!(
            ids(&set.moved(ColumnId::Iso, 5).expect("last")).last(),
            Some(&ColumnId::Iso)
        );
        assert_eq!(set.moved(ColumnId::Iso, 6), None);
        assert_eq!(set.moved(ColumnId::Name, 0), None);
        assert_eq!(set.moved(ColumnId::Owner, 0), None);
    }

    #[test]
    fn toggling_keeps_the_order_the_user_made() {
        let set = DetailsColumns::default()
            .with_preset(ColumnPreset::Standard, false)
            .moved(ColumnId::Type, 0)
            .expect("moved");
        let more = set.toggled(ColumnId::Owner);
        let kept: Vec<_> = ids(&more)
            .into_iter()
            .filter(|id| *id != ColumnId::Owner)
            .collect();
        assert_eq!(kept, ids(&set));
        assert_eq!(more.toggled(ColumnId::Owner), set);
    }
}
