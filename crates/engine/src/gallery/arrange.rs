//! Display order of a gallery: tiles sorted by one value, optionally under a heading per
//! folder. Everything compared is worked out once per tile, never per comparison.

use std::cmp::Ordering;
use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::SystemTime;

use fm_layout::ColKey;
use fm_vfs::{Entry, VfsUri};

/// A folder of the gallery, shared by its tiles.
#[derive(Debug, PartialEq, Eq)]
pub struct Folder {
    /// Path relative to the gallery's root; empty for the root itself.
    pub path: String,
    pub uri: VfsUri,
    /// The folder, or one above it inside the gallery, is hidden.
    pub hidden: bool,
    /// Levels below the root.
    pub depth: usize,
    key: Box<[u8]>,
}

impl Folder {
    pub fn root(uri: VfsUri) -> Arc<Self> {
        Arc::new(Self {
            path: String::new(),
            uri,
            hidden: false,
            depth: 0,
            key: Box::default(),
        })
    }

    /// The folder `entry` directly inside `self`.
    pub fn child(&self, entry: &Entry) -> Arc<Self> {
        let path = if self.path.is_empty() {
            entry.name.clone()
        } else {
            format!("{}/{}", self.path, entry.name)
        };
        Arc::new(Self {
            key: natural_key(&path),
            path,
            uri: entry.uri.clone(),
            hidden: self.hidden || crate::is_hidden(entry),
            depth: self.depth + 1,
        })
    }

    /// Display order: each folder right before the ones inside it.
    pub fn compare(&self, other: &Self) -> Ordering {
        self.key
            .cmp(&other.key)
            .then_with(|| self.path.cmp(&other.path))
    }
}

/// One file (or, without subfolders, one listed entry) of a gallery.
#[derive(Debug)]
pub struct Tile {
    pub entry: Entry,
    pub folder: Arc<Folder>,
    /// Hidden itself or inside a hidden folder.
    pub hidden: bool,
    key: Box<[u8]>,
}

impl Tile {
    pub fn new(entry: Entry, folder: &Arc<Folder>) -> Arc<Self> {
        Arc::new(Self {
            hidden: folder.hidden || crate::is_hidden(&entry),
            key: natural_key(&entry.name),
            folder: folder.clone(),
            entry,
        })
    }

    /// A tile of a pane's own listing, which has its order already.
    pub fn listed(entry: Entry, folder: &Arc<Folder>) -> Arc<Self> {
        Arc::new(Self {
            hidden: crate::is_hidden(&entry),
            key: Box::default(),
            folder: folder.clone(),
            entry,
        })
    }

    /// Path relative to the gallery's root, for showing: two files of one name differ here.
    pub fn relative(&self) -> String {
        if self.folder.path.is_empty() {
            self.entry.display_name().to_string()
        } else {
            format!("{}/{}", self.folder.path, self.entry.display_name())
        }
    }

    /// Its uri names this file. Names no path can carry are shown, but nothing acts on them.
    pub fn usable(&self) -> bool {
        self.entry.meta.unusable.is_none()
    }
}

/// Bytes that compare like the listing's natural order: case-insensitive, digit runs by
/// value, and a folder right before what is inside it.
fn natural_key(text: &str) -> Box<[u8]> {
    let lower = text.to_lowercase();
    let mut out = Vec::with_capacity(lower.len() + 4);
    let mut chars = lower.chars().peekable();
    let mut utf8 = [0u8; 4];
    while let Some(c) = chars.next() {
        if c == '/' {
            out.push(0);
        } else if c.is_ascii_digit() {
            let mut run = vec![c as u8];
            while let Some(d) = chars.next_if(char::is_ascii_digit) {
                run.push(d as u8);
            }
            let zeros = run.iter().take_while(|d| **d == b'0').count();
            let digits = run.get(zeros..).unwrap_or_default();
            out.push(b'0');
            out.push(u8::try_from(digits.len()).unwrap_or(u8::MAX));
            out.extend_from_slice(digits);
        } else {
            out.extend_from_slice(c.encode_utf8(&mut utf8).as_bytes());
        }
    }
    out.into()
}

/// Works out the value of a tile.
pub type ValueOf<'a> = &'a dyn Fn(&Tile) -> Option<Value>;

/// What tiles are compared by.
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Number(f64),
    Time(SystemTime),
    Text(Box<[u8]>),
}

impl Value {
    pub fn text(text: &str) -> Self {
        Self::Text(natural_key(text))
    }

    fn compare(&self, other: &Self) -> Ordering {
        match (self, other) {
            (Self::Number(a), Self::Number(b)) => a.total_cmp(b),
            (Self::Time(a), Self::Time(b)) => a.cmp(b),
            (Self::Text(a), Self::Text(b)) => a.cmp(b),
            // One sort gives one kind of value.
            _ => Ordering::Equal,
        }
    }
}

impl From<ColKey> for Value {
    fn from(key: ColKey) -> Self {
        match key {
            ColKey::Num(n) => Self::Number(n as f64),
            ColKey::Time(t) => Self::Time(t),
            ColKey::Text(t) => Self::text(&t),
        }
    }
}

/// A run of tiles under one folder heading.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub folder: Arc<Folder>,
    /// Index of its first tile among the shown ones.
    pub start: usize,
    /// How many files it has, shown or folded away.
    pub count: usize,
    pub collapsed: bool,
}

#[derive(Debug, Default)]
pub struct Arranged {
    /// The tiles on show: none of a collapsed group.
    pub tiles: Vec<Arc<Tile>>,
    /// Empty unless grouped.
    pub groups: Vec<Group>,
    pub folders: usize,
}

/// How [`arrange`] orders and groups.
pub struct Order<'a> {
    pub descending: bool,
    /// Folders (by relative path) whose tiles are folded away; `None` leaves the gallery flat.
    pub collapsed: Option<&'a BTreeSet<String>>,
}

/// Sort `tiles` by `value` (`None` sorts by name). Tiles without a value come last in
/// either direction; equal ones follow name and then relative path.
pub fn arrange(tiles: Vec<Arc<Tile>>, value: Option<ValueOf<'_>>, order: &Order<'_>) -> Arranged {
    let flip = |o: Ordering| if order.descending { o.reverse() } else { o };
    let mut keyed: Vec<(Option<Value>, Arc<Tile>)> = tiles
        .into_iter()
        .map(|t| (value.and_then(|v| v(&t)), t))
        .collect();
    keyed.sort_by(|(va, a), (vb, b)| {
        let place = if order.collapsed.is_some() {
            a.folder.compare(&b.folder)
        } else {
            Ordering::Equal
        };
        let by_value = || match (va, vb) {
            _ if value.is_none() => flip(a.key.cmp(&b.key)),
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(x), Some(y)) => flip(x.compare(y)),
        };
        place
            .then_with(by_value)
            .then_with(|| a.key.cmp(&b.key))
            .then_with(|| a.folder.compare(&b.folder))
            .then_with(|| a.entry.name.cmp(&b.entry.name))
    });
    let folders = keyed
        .iter()
        .map(|(_, t)| t.folder.path.as_str())
        .collect::<std::collections::HashSet<_>>()
        .len();
    let mut out = Arranged {
        folders,
        ..Arranged::default()
    };
    for (_, tile) in keyed {
        if let Some(collapsed) = order.collapsed {
            if out
                .groups
                .last()
                .is_none_or(|g| g.folder.path != tile.folder.path)
            {
                out.groups.push(Group {
                    folder: tile.folder.clone(),
                    start: out.tiles.len(),
                    count: 0,
                    collapsed: collapsed.contains(&tile.folder.path),
                });
            }
            if let Some(group) = out.groups.last_mut() {
                group.count += 1;
                if group.collapsed {
                    continue;
                }
            }
        }
        out.tiles.push(tile);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use fm_vfs::EntryKind;

    fn tiles(paths: &[&str]) -> Vec<Arc<Tile>> {
        paths
            .iter()
            .map(|p| {
                let mut folder = Folder::root(VfsUri::parse("/r").expect("uri"));
                let (dir, name) = p.rsplit_once('/').unwrap_or(("", p));
                for part in dir.split('/').filter(|p| !p.is_empty()) {
                    let uri = folder.uri.join(part).expect("join");
                    folder = folder.child(&Entry::new(uri, EntryKind::Dir));
                }
                let uri = folder.uri.join(name).expect("join");
                let mut e = Entry::new(uri, EntryKind::File);
                e.size = name.chars().next().map(|c| u64::from(u32::from(c)));
                Tile::new(e, &folder)
            })
            .collect()
    }

    fn names(a: &Arranged) -> Vec<String> {
        a.tiles.iter().map(|t| t.relative()).collect()
    }

    const FLAT: Order<'static> = Order {
        descending: false,
        collapsed: None,
    };

    #[test]
    fn flat_galleries_sort_by_name_then_relative_path() {
        let all = tiles(&[
            "b/a.jpg",
            "f10.jpg",
            "a.jpg",
            "a b/a.jpg",
            "F2.jpg",
            "a/a.jpg",
        ]);
        let a = arrange(all, None, &FLAT);
        assert_eq!(
            names(&a),
            [
                "a.jpg",
                "a/a.jpg",
                "a b/a.jpg",
                "b/a.jpg",
                "F2.jpg",
                "f10.jpg"
            ]
        );
        assert!(a.groups.is_empty());
        assert_eq!(a.folders, 4);
    }

    #[test]
    fn groups_follow_their_path_and_collapsed_ones_keep_their_count() {
        let all = tiles(&["b/z.jpg", "top.jpg", "a/c/x.jpg", "b/y.jpg", "a/w.jpg"]);
        let collapsed = BTreeSet::from(["b".to_string()]);
        let a = arrange(
            all,
            None,
            &Order {
                descending: false,
                collapsed: Some(&collapsed),
            },
        );
        assert_eq!(names(&a), ["top.jpg", "a/w.jpg", "a/c/x.jpg"]);
        let groups: Vec<_> = a
            .groups
            .iter()
            .map(|g| (g.folder.path.as_str(), g.start, g.count, g.collapsed))
            .collect();
        assert_eq!(
            groups,
            [
                ("", 0, 1, false),
                ("a", 1, 1, false),
                ("a/c", 2, 1, false),
                ("b", 3, 2, true)
            ]
        );
    }

    #[test]
    fn missing_values_come_last_in_both_directions() {
        let value = |t: &Tile| {
            (!t.entry.name.starts_with('x'))
                .then(|| Value::Number(t.entry.size.unwrap_or(0) as f64))
        };
        for (descending, want) in [
            (false, ["a.jpg", "b.jpg", "x1.jpg", "s/x1.jpg"]),
            (true, ["b.jpg", "a.jpg", "x1.jpg", "s/x1.jpg"]),
        ] {
            let all = tiles(&["s/x1.jpg", "x1.jpg", "b.jpg", "a.jpg"]);
            let a = arrange(
                all,
                Some(&value),
                &Order {
                    descending,
                    collapsed: None,
                },
            );
            assert_eq!(names(&a), want);
        }
    }

    #[test]
    fn natural_keys_order_numbers_by_value() {
        let mut v = ["a10", "a9", "a", "b", "a09x", "é", "a/b", "a 1"];
        v.sort_by_key(|s| natural_key(s));
        assert_eq!(v, ["a", "a/b", "a 1", "a9", "a09x", "a10", "b", "é"]);
    }
}
