//! Listing view modes and the Details column catalogue (capabilities `listing-view-modes`,
//! `listing-columns`). Pure data: ids, labels, groups and the per-pane column set.

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// How a Files pane lays out its entries.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum ListingView {
    /// Names only, flowing in columns top to bottom, scrolling sideways.
    List,
    /// Name, Size, Modified and Type.
    #[default]
    Regular,
    /// Name plus the pane's chosen columns.
    Details,
    /// Tiles with a picture of each file (capability `content-thumbnails`).
    Thumbnails,
}

impl ListingView {
    pub const ALL: [ListingView; 4] = [
        ListingView::List,
        ListingView::Regular,
        ListingView::Details,
        ListingView::Thumbnails,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::List => "list",
            Self::Regular => "regular",
            Self::Details => "details",
            Self::Thumbnails => "thumbnails",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "list" => Some(Self::List),
            "regular" => Some(Self::Regular),
            "details" => Some(Self::Details),
            "thumbnails" => Some(Self::Thumbnails),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::List => "List",
            Self::Regular => "Regular",
            Self::Details => "Details",
            Self::Thumbnails => "Thumbnails",
        }
    }

    /// List → Regular → Details → Thumbnails → List.
    pub fn next(self) -> Self {
        match self {
            Self::List => Self::Regular,
            Self::Regular => Self::Details,
            Self::Details => Self::Thumbnails,
            Self::Thumbnails => Self::List,
        }
    }
}

impl Serialize for ListingView {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

/// An unknown or malformed value reads as Regular instead of failing the whole file.
impl<'de> Deserialize<'de> for ListingView {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Lenient::deserialize(d)?;
        Ok(raw.0.as_deref().and_then(Self::parse).unwrap_or_default())
    }
}

/// A string if the value is one, else nothing (never an error).
pub(crate) struct Lenient(pub(crate) Option<String>);

impl<'de> Deserialize<'de> for Lenient {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Lenient;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("any value")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<Lenient, E> {
                Ok(Lenient((v.len() <= MAX_ID_LEN).then(|| v.to_string())))
            }
            fn visit_bool<E>(self, _: bool) -> Result<Lenient, E> {
                Ok(Lenient(None))
            }
            fn visit_i64<E>(self, _: i64) -> Result<Lenient, E> {
                Ok(Lenient(None))
            }
            fn visit_u64<E>(self, _: u64) -> Result<Lenient, E> {
                Ok(Lenient(None))
            }
            fn visit_f64<E>(self, _: f64) -> Result<Lenient, E> {
                Ok(Lenient(None))
            }
            fn visit_unit<E>(self) -> Result<Lenient, E> {
                Ok(Lenient(None))
            }
            fn visit_none<E>(self) -> Result<Lenient, E> {
                Ok(Lenient(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<Lenient, A::Error> {
                while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(Lenient(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<Lenient, A::Error> {
                while a
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(Lenient(None))
            }
        }
        d.deserialize_any(V)
    }
}

/// Longest column id accepted from a state file or command.
const MAX_ID_LEN: usize = 64;

/// The groups of the column chooser, in menu order.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnGroup {
    General,
    Times,
    Ownership,
    Image,
    Photo,
    Audio,
    Document,
}

impl ColumnGroup {
    pub const ALL: [ColumnGroup; 7] = [
        Self::General,
        Self::Times,
        Self::Ownership,
        Self::Image,
        Self::Photo,
        Self::Audio,
        Self::Document,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Times => "Times",
            Self::Ownership => "Ownership & attributes",
            Self::Image => "Image",
            Self::Photo => "Photo (EXIF)",
            Self::Audio => "Audio",
            Self::Document => "Document",
        }
    }
}

/// Where a column's value comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColumnSource {
    /// The directory listing itself ([`fm_vfs::Entry`]); free to show and sort.
    Listing,
    /// Read later from the file's content (local files only), off the UI thread.
    Content,
}

macro_rules! catalogue {
    ($( $variant:ident => ($id:literal, $label:literal, $group:ident, $source:ident, $right:literal) ),* $(,)?) => {
        /// One column of the Details catalogue. Order here is the catalogue order (a newly added
        /// column is placed by it); the chooser groups by [`ColumnId::group`].
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum ColumnId { $( $variant ),* }

        impl ColumnId {
            /// Every column, in catalogue order.
            pub const ALL: &'static [ColumnId] = &[ $( ColumnId::$variant ),* ];

            /// The stable id used in state files and commands.
            pub fn as_str(self) -> &'static str {
                match self { $( ColumnId::$variant => $id ),* }
            }

            pub fn parse(s: &str) -> Option<Self> {
                match s { $( $id => Some(ColumnId::$variant), )* _ => None }
            }

            /// Header and chooser label.
            pub fn label(self) -> &'static str {
                match self { $( ColumnId::$variant => $label ),* }
            }

            pub fn group(self) -> ColumnGroup {
                match self { $( ColumnId::$variant => ColumnGroup::$group ),* }
            }

            pub fn source(self) -> ColumnSource {
                match self { $( ColumnId::$variant => ColumnSource::$source ),* }
            }

            /// Numbers and times read best right-aligned.
            pub fn right_aligned(self) -> bool {
                match self { $( ColumnId::$variant => $right ),* }
            }
        }
    };
}

catalogue! {
    Name => ("name", "Name", General, Listing, false),
    Extension => ("extension", "Extension", General, Listing, false),
    Size => ("size", "Size", General, Listing, true),
    Modified => ("modified", "Modified", Times, Listing, true),
    Type => ("type", "Type", General, Listing, false),
    LinkTarget => ("link_target", "Link target", General, Listing, false),
    Items => ("items", "Items", General, Content, true),
    Created => ("created", "Created", Times, Listing, true),
    Accessed => ("accessed", "Accessed", Times, Listing, true),
    DateTaken => ("date_taken", "Date taken", Times, Content, true),
    Permissions => ("permissions", "Permissions", Ownership, Listing, false),
    PermissionsOctal => ("permissions_octal", "Permissions (octal)", Ownership, Listing, false),
    Owner => ("owner", "Owner", Ownership, Listing, false),
    Group => ("group", "Group", Ownership, Listing, false),
    Attributes => ("attributes", "Attributes", Ownership, Listing, false),
    Dimensions => ("dimensions", "Dimensions", Image, Content, true),
    Width => ("width", "Width", Image, Content, true),
    Height => ("height", "Height", Image, Content, true),
    BitDepth => ("bit_depth", "Bit depth", Image, Content, true),
    CameraMake => ("camera_make", "Camera make", Photo, Content, false),
    CameraModel => ("camera_model", "Camera model", Photo, Content, false),
    Lens => ("lens", "Lens", Photo, Content, false),
    ExposureTime => ("exposure_time", "Exposure time", Photo, Content, true),
    FNumber => ("f_number", "F-number", Photo, Content, true),
    Iso => ("iso", "ISO", Photo, Content, true),
    FocalLength => ("focal_length", "Focal length", Photo, Content, true),
    FocalLength35 => ("focal_length_35mm", "Focal length (35 mm)", Photo, Content, true),
    Flash => ("flash", "Flash", Photo, Content, false),
    Orientation => ("orientation", "Orientation", Photo, Content, false),
    ExposureProgram => ("exposure_program", "Exposure program", Photo, Content, false),
    WhiteBalance => ("white_balance", "White balance", Photo, Content, false),
    MeteringMode => ("metering_mode", "Metering mode", Photo, Content, false),
    GpsLatitude => ("gps_latitude", "GPS latitude", Photo, Content, true),
    GpsLongitude => ("gps_longitude", "GPS longitude", Photo, Content, true),
    GpsAltitude => ("gps_altitude", "GPS altitude", Photo, Content, true),
    Software => ("software", "Software", Photo, Content, false),
    Artist => ("artist", "Artist (photo)", Photo, Content, false),
    Copyright => ("copyright", "Copyright", Photo, Content, false),
    ImageDescription => ("image_description", "Image description", Photo, Content, false),
    Title => ("title", "Title", Audio, Content, false),
    AudioArtist => ("audio_artist", "Artist", Audio, Content, false),
    Album => ("album", "Album", Audio, Content, false),
    AlbumArtist => ("album_artist", "Album artist", Audio, Content, false),
    Track => ("track", "Track", Audio, Content, true),
    Disc => ("disc", "Disc", Audio, Content, true),
    Year => ("year", "Year", Audio, Content, true),
    Genre => ("genre", "Genre", Audio, Content, false),
    Duration => ("duration", "Duration", Audio, Content, true),
    Bitrate => ("bitrate", "Bitrate", Audio, Content, true),
    SampleRate => ("sample_rate", "Sample rate", Audio, Content, true),
    Channels => ("channels", "Channels", Audio, Content, true),
    Pages => ("pages", "Pages", Document, Content, true),
    PdfTitle => ("pdf_title", "Title (PDF)", Document, Content, false),
    Author => ("author", "Author", Document, Content, false),
    Subject => ("subject", "Subject", Document, Content, false),
    Producer => ("producer", "Producer", Document, Content, false),
}

impl Serialize for ColumnId {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

/// An unknown id (from a newer version or a hand-edited file) reads as Name, so a sort key
/// falls back to name order instead of failing the layout. Column sets drop unknown ids
/// themselves (see [`DetailsColumns`]).
impl<'de> Deserialize<'de> for ColumnId {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let raw = Lenient::deserialize(d)?;
        Ok(raw.0.as_deref().and_then(Self::parse).unwrap_or(Self::Name))
    }
}

/// Most columns a Details set may hold (Name not counted).
pub const MAX_DETAILS_COLUMNS: usize = 24;
/// Narrowest and widest manually chosen Details column, in logical px (0 = fit content).
pub const MIN_DETAILS_WIDTH: f32 = 40.0;
pub const MAX_DETAILS_WIDTH: f32 = 600.0;
/// Narrowest and widest Name column the user may set in Details view (0 = automatic).
pub const MIN_DETAILS_NAME_WIDTH: f32 = 160.0;
pub const MAX_DETAILS_NAME_WIDTH: f32 = 4000.0;

/// Whether `w` is a valid Details Name width: 0 (automatic) or within bounds.
pub fn details_name_width_ok(w: f32) -> bool {
    w == 0.0 || (MIN_DETAILS_NAME_WIDTH..=MAX_DETAILS_NAME_WIDTH).contains(&w)
}

/// The default Details set on Unix: Regular's columns plus Permissions, Owner and Group.
pub const UNIX_DETAILS: [ColumnId; 6] = [
    ColumnId::Size,
    ColumnId::Modified,
    ColumnId::Type,
    ColumnId::Permissions,
    ColumnId::Owner,
    ColumnId::Group,
];

/// The default on Windows: files there have attributes, not Unix permissions.
pub const WINDOWS_DETAILS: [ColumnId; 6] = [
    ColumnId::Size,
    ColumnId::Modified,
    ColumnId::Type,
    ColumnId::Attributes,
    ColumnId::Owner,
    ColumnId::Group,
];

/// The default Details set on this platform.
pub const DEFAULT_DETAILS: [ColumnId; 6] = if cfg!(windows) {
    WINDOWS_DETAILS
} else {
    UNIX_DETAILS
};

/// One shown Details column and its preferred width (0 = fit content).
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct ColumnPref {
    pub id: ColumnId,
    pub width: f32,
}

/// The columns a pane shows after Name in Details view.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(transparent)]
pub struct DetailsColumns {
    columns: Vec<ColumnPref>,
}

impl Default for DetailsColumns {
    fn default() -> Self {
        Self {
            columns: DEFAULT_DETAILS
                .iter()
                .map(|id| ColumnPref {
                    id: *id,
                    width: 0.0,
                })
                .collect(),
        }
    }
}

/// Why a column set was refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ColumnsError {
    TooMany,
    Duplicate(ColumnId),
    NameIsImplicit,
    BadWidth,
}

impl std::fmt::Display for ColumnsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TooMany => write!(f, "at most {MAX_DETAILS_COLUMNS} columns"),
            Self::Duplicate(id) => write!(f, "column {} appears twice", id.as_str()),
            Self::NameIsImplicit => f.write_str("name is always shown first; do not list it"),
            Self::BadWidth => write!(
                f,
                "widths must be 0 or {MIN_DETAILS_WIDTH}..={MAX_DETAILS_WIDTH}"
            ),
        }
    }
}

fn width_ok(w: f32) -> bool {
    w == 0.0 || (MIN_DETAILS_WIDTH..=MAX_DETAILS_WIDTH).contains(&w)
}

impl DetailsColumns {
    /// A validated set: no Name, no duplicates, at most [`MAX_DETAILS_COLUMNS`], widths 0 or
    /// within bounds. An empty set is allowed (Name alone).
    pub fn new(columns: Vec<ColumnPref>) -> Result<Self, ColumnsError> {
        if columns.len() > MAX_DETAILS_COLUMNS {
            return Err(ColumnsError::TooMany);
        }
        let mut seen = std::collections::BTreeSet::new();
        for c in &columns {
            if c.id == ColumnId::Name {
                return Err(ColumnsError::NameIsImplicit);
            }
            if !seen.insert(c.id) {
                return Err(ColumnsError::Duplicate(c.id));
            }
            if !width_ok(c.width) {
                return Err(ColumnsError::BadWidth);
            }
        }
        Ok(Self { columns })
    }

    /// For sets made from valid ones: the caller keeps the rules of [`Self::new`].
    pub(crate) fn from_valid(columns: Vec<ColumnPref>) -> Self {
        Self { columns }
    }

    pub fn columns(&self) -> &[ColumnPref] {
        &self.columns
    }

    pub fn contains(&self, id: ColumnId) -> bool {
        self.columns.iter().any(|c| c.id == id)
    }

    /// The set with `id` added in catalogue order (content-fitted) or removed. Name and a
    /// full set are left unchanged.
    pub fn toggled(&self, id: ColumnId) -> Self {
        let mut columns = self.columns.clone();
        if let Some(ix) = columns.iter().position(|c| c.id == id) {
            columns.remove(ix);
        } else if id != ColumnId::Name && columns.len() < MAX_DETAILS_COLUMNS {
            let at = columns
                .iter()
                .position(|c| c.id > id)
                .unwrap_or(columns.len());
            columns.insert(at, ColumnPref { id, width: 0.0 });
        }
        Self { columns }
    }

    /// The same columns with new widths (missing or invalid entries keep the old width).
    pub fn with_widths(&self, widths: &[f32]) -> Self {
        let mut columns = self.columns.clone();
        for (c, w) in columns.iter_mut().zip(widths) {
            if w.is_finite() {
                c.width = if *w == 0.0 {
                    0.0
                } else {
                    w.clamp(MIN_DETAILS_WIDTH, MAX_DETAILS_WIDTH)
                };
            }
        }
        Self { columns }
    }
}

/// What a state file may hold: anything; unknown ids, Name, duplicates, bad widths and
/// entries past the cap are dropped, keeping the rest in order.
impl<'de> Deserialize<'de> for DetailsColumns {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = Option<Vec<RawPref>>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a list of columns")
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(raw) = a.next_element::<RawPref>()? {
                    if out.len() < MAX_DETAILS_COLUMNS * 4 {
                        out.push(raw);
                    }
                }
                Ok(Some(out))
            }
            fn visit_str<E>(self, _: &str) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_bool<E>(self, _: bool) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_i64<E>(self, _: i64) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_u64<E>(self, _: u64) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_f64<E>(self, _: f64) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_none<E>(self) -> Result<Self::Value, E> {
                Ok(None)
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<Self::Value, A::Error> {
                while a
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(None)
            }
        }
        let Some(raw) = d.deserialize_any(V)? else {
            return Ok(Self::default());
        };
        let mut seen = std::collections::BTreeSet::new();
        let mut columns = Vec::new();
        for r in raw {
            let Some(id) = r.id.as_deref().and_then(ColumnId::parse) else {
                continue;
            };
            if id == ColumnId::Name || !seen.insert(id) {
                continue;
            }
            let width = r
                .width
                .map(|w| w as f32)
                .filter(|w| width_ok(*w))
                .unwrap_or(0.0);
            columns.push(ColumnPref { id, width });
            if columns.len() == MAX_DETAILS_COLUMNS {
                break;
            }
        }
        Ok(Self { columns }.for_platform(cfg!(windows)))
    }
}

impl DetailsColumns {
    /// A set saved as the Unix default reads as the Windows one on Windows, where the
    /// Permissions column has nothing to show; any other set is left as chosen.
    pub fn for_platform(mut self, windows: bool) -> Self {
        let ids: Vec<ColumnId> = self.columns.iter().map(|c| c.id).collect();
        if windows && ids == UNIX_DETAILS {
            for c in &mut self.columns {
                if c.id == ColumnId::Permissions {
                    c.id = ColumnId::Attributes;
                    c.width = 0.0;
                }
            }
        }
        self
    }
}

/// One stored column entry, read leniently: anything that is not `{id, width?}` yields an
/// entry without an id, which is then dropped.
#[derive(Default)]
struct RawPref {
    id: Option<String>,
    width: Option<f64>,
}

impl<'de> Deserialize<'de> for RawPref {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = RawPref;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a column entry")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<RawPref, A::Error> {
                let mut out = RawPref::default();
                while let Some(key) = a.next_key::<Lenient>()? {
                    match key.0.as_deref() {
                        Some("id") => out.id = a.next_value::<Lenient>()?.0,
                        Some("width") => out.width = a.next_value::<LenientNum>()?.0,
                        _ => {
                            a.next_value::<serde::de::IgnoredAny>()?;
                        }
                    }
                }
                Ok(out)
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<RawPref, A::Error> {
                while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(RawPref::default())
            }
            fn visit_str<E>(self, _: &str) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
            fn visit_bool<E>(self, _: bool) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
            fn visit_i64<E>(self, _: i64) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
            fn visit_u64<E>(self, _: u64) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
            fn visit_f64<E>(self, _: f64) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
            fn visit_unit<E>(self) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
            fn visit_none<E>(self) -> Result<RawPref, E> {
                Ok(RawPref::default())
            }
        }
        d.deserialize_any(V)
    }
}

/// A number if the value is one, else nothing.
struct LenientNum(Option<f64>);

impl<'de> Deserialize<'de> for LenientNum {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct V;
        impl<'de> serde::de::Visitor<'de> for V {
            type Value = LenientNum;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a number")
            }
            fn visit_i64<E>(self, v: i64) -> Result<LenientNum, E> {
                Ok(LenientNum(Some(v as f64)))
            }
            fn visit_u64<E>(self, v: u64) -> Result<LenientNum, E> {
                Ok(LenientNum(Some(v as f64)))
            }
            fn visit_f64<E>(self, v: f64) -> Result<LenientNum, E> {
                Ok(LenientNum(v.is_finite().then_some(v)))
            }
            fn visit_str<E>(self, _: &str) -> Result<LenientNum, E> {
                Ok(LenientNum(None))
            }
            fn visit_bool<E>(self, _: bool) -> Result<LenientNum, E> {
                Ok(LenientNum(None))
            }
            fn visit_unit<E>(self) -> Result<LenientNum, E> {
                Ok(LenientNum(None))
            }
            fn visit_none<E>(self) -> Result<LenientNum, E> {
                Ok(LenientNum(None))
            }
            fn visit_seq<A: serde::de::SeqAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<LenientNum, A::Error> {
                while a.next_element::<serde::de::IgnoredAny>()?.is_some() {}
                Ok(LenientNum(None))
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut a: A,
            ) -> Result<LenientNum, A::Error> {
                while a
                    .next_entry::<serde::de::IgnoredAny, serde::de::IgnoredAny>()?
                    .is_some()
                {}
                Ok(LenientNum(None))
            }
        }
        d.deserialize_any(V)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn view_cycles_and_round_trips() {
        assert_eq!(ListingView::List.next(), ListingView::Regular);
        assert_eq!(ListingView::Regular.next(), ListingView::Details);
        assert_eq!(ListingView::Details.next(), ListingView::Thumbnails);
        assert_eq!(ListingView::Thumbnails.next(), ListingView::List);
        for v in ListingView::ALL {
            let json = serde_json::to_string(&v).expect("ser");
            assert_eq!(serde_json::from_str::<ListingView>(&json).expect("de"), v);
        }
    }

    #[test]
    fn unknown_view_reads_as_regular() {
        for bad in [r#""grid""#, "3", "null", "[1]", r#"{"a":1}"#] {
            assert_eq!(
                serde_json::from_str::<ListingView>(bad).expect(bad),
                ListingView::Regular,
                "{bad}"
            );
        }
    }

    #[test]
    fn catalogue_ids_are_unique_and_parse_back() {
        let mut seen = std::collections::BTreeSet::new();
        for id in ColumnId::ALL {
            assert!(seen.insert(id.as_str()), "{}", id.as_str());
            assert_eq!(ColumnId::parse(id.as_str()), Some(*id));
            assert!(!id.label().is_empty());
        }
        assert!(ColumnId::ALL.len() >= 50);
    }

    #[test]
    fn the_unix_default_becomes_attributes_on_windows_only() {
        // Built directly: loading applies this platform's rule already.
        let unix = |widths: [f32; 6]| {
            let prefs = UNIX_DETAILS
                .iter()
                .zip(widths)
                .map(|(id, width)| ColumnPref { id: *id, width })
                .collect();
            DetailsColumns::new(prefs).expect("set")
        };
        let ids = |set: &DetailsColumns| set.columns().iter().map(|c| c.id).collect::<Vec<_>>();
        let json: Vec<String> = UNIX_DETAILS
            .iter()
            .map(|id| format!(r#"{{"id":"{}"}}"#, id.as_str()))
            .collect();
        let loaded: DetailsColumns =
            serde_json::from_str(&format!("[{}]", json.join(","))).expect("set");
        assert_eq!(
            ids(&loaded),
            DEFAULT_DETAILS,
            "loading follows this platform"
        );
        let saved = unix([0.0, 0.0, 0.0, 90.0, 0.0, 0.0]).for_platform(true);
        assert_eq!(ids(&saved), WINDOWS_DETAILS);
        assert_eq!(saved.columns().get(3).map(|c| c.width), Some(0.0));
        assert_eq!(ids(&unix([0.0; 6]).for_platform(false)), UNIX_DETAILS);
        // A set the user changed keeps Permissions.
        let custom: DetailsColumns =
            serde_json::from_str(r#"[{"id":"permissions"},{"id":"size"}]"#).expect("set");
        assert_eq!(
            ids(&custom.for_platform(true)),
            [ColumnId::Permissions, ColumnId::Size]
        );
    }

    #[test]
    fn default_set_is_regular_plus_ownership() {
        let ids: Vec<_> = DetailsColumns::default()
            .columns()
            .iter()
            .map(|c| c.id)
            .collect();
        assert_eq!(ids, DEFAULT_DETAILS);
    }

    #[test]
    fn state_file_drops_unknown_duplicate_and_bad_entries() {
        let json = r#"[
            {"id":"permissions","width":0},
            {"id":"from_the_future"},
            {"id":"name"},
            {"id":"permissions","width":90},
            {"id":"owner","width":5000},
            7,
            {"id":"camera_model","width":120}
        ]"#;
        let set: DetailsColumns = serde_json::from_str(json).expect("lenient");
        assert_eq!(
            set.columns(),
            &[
                ColumnPref {
                    id: ColumnId::Permissions,
                    width: 0.0
                },
                ColumnPref {
                    id: ColumnId::Owner,
                    width: 0.0
                },
                ColumnPref {
                    id: ColumnId::CameraModel,
                    width: 120.0
                },
            ]
        );
        let junk: DetailsColumns = serde_json::from_str(r#""nope""#).expect("junk");
        assert_eq!(junk, DetailsColumns::default());
    }

    #[test]
    fn state_file_caps_the_set() {
        let many: Vec<_> = ColumnId::ALL
            .iter()
            .map(|id| serde_json::json!({"id": id.as_str()}))
            .collect();
        let set: DetailsColumns =
            serde_json::from_value(serde_json::Value::Array(many)).expect("de");
        assert_eq!(set.columns().len(), MAX_DETAILS_COLUMNS);
    }

    #[test]
    fn new_validates() {
        let p = |id, width| ColumnPref { id, width };
        assert_eq!(
            DetailsColumns::new(vec![p(ColumnId::Name, 0.0)]),
            Err(ColumnsError::NameIsImplicit)
        );
        assert_eq!(
            DetailsColumns::new(vec![p(ColumnId::Owner, 0.0), p(ColumnId::Owner, 0.0)]),
            Err(ColumnsError::Duplicate(ColumnId::Owner))
        );
        assert_eq!(
            DetailsColumns::new(vec![p(ColumnId::Owner, 20.0)]),
            Err(ColumnsError::BadWidth)
        );
        let too_many = ColumnId::ALL[1..=MAX_DETAILS_COLUMNS + 1]
            .iter()
            .map(|id| p(*id, 0.0))
            .collect();
        assert_eq!(DetailsColumns::new(too_many), Err(ColumnsError::TooMany));
        assert!(DetailsColumns::new(Vec::new()).is_ok());
    }

    #[test]
    fn toggled_inserts_in_catalogue_order_and_removes() {
        let set = DetailsColumns::default().toggled(ColumnId::Created);
        let ids: Vec<_> = set.columns().iter().map(|c| c.id).collect();
        // The default differs per platform (Permissions or Attributes after Type).
        let mut expected = DEFAULT_DETAILS.to_vec();
        expected.insert(3, ColumnId::Created);
        assert_eq!(ids, expected);
        let back = set.toggled(ColumnId::Created);
        assert_eq!(back, DetailsColumns::default());
        assert_eq!(
            DetailsColumns::default().toggled(ColumnId::Name),
            DetailsColumns::default()
        );
    }

    #[test]
    fn unknown_sort_column_reads_as_name() {
        assert_eq!(
            serde_json::from_str::<ColumnId>(r#""zzz""#).expect("de"),
            ColumnId::Name
        );
    }
}
