//! User-configurable filename associations, in deterministic priority order.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use fm_content::{Format, Kind};
use fm_layout::{SortDir, SortKey, SortSpec};
use fm_vfs::{Entry, EntryKind, FmError};
use serde::{Deserialize, Serialize};

use crate::glob::Glob;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ContentType {
    Logs,
    Images,
    Video,
    Audio,
    Pdf,
    Markdown,
    Rtf,
    Svg,
    Json,
    Yaml,
    Toml,
    Xml,
    Html,
    Csv,
    Text,
}

impl ContentType {
    /// Also the matching priority shown in Preferences.
    pub const ALL: [Self; 15] = [
        Self::Logs,
        Self::Images,
        Self::Video,
        Self::Audio,
        Self::Pdf,
        Self::Markdown,
        Self::Rtf,
        Self::Svg,
        Self::Json,
        Self::Yaml,
        Self::Toml,
        Self::Xml,
        Self::Html,
        Self::Csv,
        Self::Text,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Logs => "Logs",
            Self::Images => "Images",
            Self::Video => "Video",
            Self::Audio => "Audio",
            Self::Pdf => "PDF",
            Self::Markdown => "Markdown",
            Self::Rtf => "RTF",
            Self::Svg => "SVG",
            Self::Json => "JSON",
            Self::Yaml => "YAML",
            Self::Toml => "TOML",
            Self::Xml => "XML",
            Self::Html => "HTML",
            Self::Csv => "CSV",
            Self::Text => "Text",
        }
    }

    /// One file of this type, as the Type column names it.
    pub fn singular(self) -> &'static str {
        match self {
            Self::Logs => "Log",
            Self::Images => "Image",
            other => other.label(),
        }
    }

    pub fn default_patterns(self) -> Vec<String> {
        self.default_text()
            .split("; ")
            .map(str::to_string)
            .collect()
    }

    fn default_text(self) -> String {
        match self {
            Self::Logs => {
                let mut patterns = vec!["*.log".to_string(), "*.log.gz".into(), "*.log.[0-9]*".into(), "*.log-[0-9]*".into()];
                for base in ["syslog", "messages", "secure", "maillog", "cron", "debug", "dmesg"] {
                    for suffix in ["", ".gz", ".[0-9]*", "-[0-9]*"] {
                        patterns.push(format!("{base}{suffix}"));
                    }
                }
                patterns.join("; ")
            }
            Self::Images => "*.png; *.jpg; *.jpeg; *.gif; *.webp; *.bmp; *.ico".into(),
            Self::Video => "*.mp4; *.m4v; *.mkv; *.mov; *.avi; *.webm; *.wmv; *.flv; *.mpg; *.mpeg; *.3gp; *.ogv".into(),
            Self::Audio => "*.mp3; *.flac; *.ogg; *.wav; *.m4a; *.aac".into(),
            Self::Pdf => "*.pdf".into(),
            Self::Markdown => "*.md; *.markdown".into(),
            Self::Rtf => "*.rtf".into(),
            Self::Svg => "*.svg; *.svgz".into(),
            Self::Json => "*.json; *.geojson; *.webmanifest".into(),
            Self::Yaml => "*.yaml; *.yml".into(),
            Self::Toml => "*.toml".into(),
            Self::Xml => "*.xml; *.xsd; *.xsl; *.xslt; *.plist; *.xhtml; *.csproj; *.wsdl".into(),
            Self::Html => "*.html; *.htm".into(),
            Self::Csv => "*.csv; *.tsv; *.tab".into(),
            Self::Text => "*.txt; *.text".into(),
        }
    }

    fn kind(self) -> Kind {
        match self {
            Self::Logs => Kind::Log,
            Self::Images => Kind::Image("image"),
            Self::Video => Kind::Video,
            Self::Audio => Kind::Audio,
            Self::Pdf => Kind::Pdf,
            Self::Markdown => Kind::Markdown,
            Self::Rtf => Kind::Rtf,
            Self::Svg => Kind::Svg,
            Self::Json => Kind::Structured(Format::Json),
            Self::Yaml => Kind::Structured(Format::Yaml),
            Self::Toml => Kind::Structured(Format::Toml),
            Self::Xml => Kind::Structured(Format::Xml),
            Self::Html => Kind::Text("html".into()),
            Self::Csv => Kind::Table,
            Self::Text => Kind::Text("text".into()),
        }
    }
}

/// One file type and its filename patterns, one pattern per entry.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilterGroup {
    #[serde(rename = "type")]
    pub kind: ContentType,
    pub patterns: Vec<String>,
}

/// Ordered groups: earlier groups win when a filename matches several types.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct ContentFilters(pub Vec<FilterGroup>);

/// Saved either as the current ordered list or as the older one-string-per-type table.
#[derive(Deserialize)]
#[serde(untagged)]
enum Saved {
    Groups(Vec<MaybeGroup>),
    Legacy(BTreeMap<ContentType, String>),
    /// Hand-edited junk: use defaults rather than discarding every other preference.
    Other(serde::de::IgnoredAny),
}

#[derive(Deserialize)]
#[serde(untagged)]
enum MaybeGroup {
    Group(FilterGroup),
    Other(serde::de::IgnoredAny),
}

impl<'de> Deserialize<'de> for ContentFilters {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let groups = match Saved::deserialize(deserializer)? {
            Saved::Groups(groups) => groups
                .into_iter()
                .filter_map(|g| match g {
                    MaybeGroup::Group(group) => Some(group),
                    MaybeGroup::Other(_) => None,
                })
                .collect(),
            Saved::Other(_) => Vec::new(),
            Saved::Legacy(map) => ContentType::ALL
                .into_iter()
                .filter_map(|kind| {
                    map.get(&kind).map(|text| FilterGroup {
                        kind,
                        patterns: text
                            .split([';', ',', '|'])
                            .map(str::trim)
                            .filter(|p| !p.is_empty())
                            .map(str::to_string)
                            .collect(),
                    })
                })
                .collect(),
        };
        Ok(Self::from_groups(groups))
    }
}

impl Default for ContentFilters {
    fn default() -> Self {
        Self::from_groups(Vec::new())
    }
}

impl ContentFilters {
    /// Keep the first group of each type and append defaults for any missing type.
    ///
    /// Settings from before the SVG type existed listed `*.svg` under XML: SVG is inserted
    /// directly above XML and takes that default pattern over; other patterns stay put.
    /// Settings from before the RTF type existed get it directly below Markdown.
    pub fn from_groups(groups: Vec<FilterGroup>) -> Self {
        let mut out: Vec<FilterGroup> = Vec::new();
        for group in groups {
            if !out.iter().any(|g| g.kind == group.kind) {
                out.push(group);
            }
        }
        if !out.iter().any(|g| g.kind == ContentType::Svg)
            && let Some(xml) = out.iter().position(|g| g.kind == ContentType::Xml)
        {
            if let Some(group) = out.get_mut(xml) {
                group.patterns.retain(|p| !p.eq_ignore_ascii_case("*.svg"));
            }
            out.insert(
                xml,
                FilterGroup {
                    kind: ContentType::Svg,
                    patterns: ContentType::Svg.default_patterns(),
                },
            );
        }
        if !out.iter().any(|g| g.kind == ContentType::Rtf)
            && let Some(markdown) = out.iter().position(|g| g.kind == ContentType::Markdown)
        {
            out.insert(
                markdown + 1,
                FilterGroup {
                    kind: ContentType::Rtf,
                    patterns: ContentType::Rtf.default_patterns(),
                },
            );
        }
        for kind in ContentType::ALL {
            if !out.iter().any(|g| g.kind == kind) {
                out.push(FilterGroup {
                    kind,
                    patterns: kind.default_patterns(),
                });
            }
        }
        Self(out)
    }

    pub fn patterns(&self, kind: ContentType) -> &[String] {
        self.0
            .iter()
            .find(|g| g.kind == kind)
            .map(|g| g.patterns.as_slice())
            .unwrap_or_default()
    }

    pub fn compile(&self) -> Result<ContentRules, FmError> {
        let mut rules = ContentRules::default();
        let mut seen = Vec::new();
        for group in &self.0 {
            let kind = group.kind;
            if seen.contains(&kind) {
                return Err(FmError::InvalidParams(format!(
                    "{} appears more than once",
                    kind.label()
                )));
            }
            seen.push(kind);
            if group.patterns.len() > crate::glob::MAX_PATTERNS {
                return Err(FmError::InvalidParams(format!(
                    "{} has more than {} patterns",
                    kind.label(),
                    crate::glob::MAX_PATTERNS
                )));
            }
            for pattern in &group.patterns {
                validate_pattern(kind, pattern)?;
            }
            let joined = group.patterns.join(";");
            if joined.len() > crate::glob::MAX_PATTERN_LEN {
                return Err(FmError::InvalidParams(format!(
                    "{} patterns exceed {} bytes in total",
                    kind.label(),
                    crate::glob::MAX_PATTERN_LEN
                )));
            }
            let mut globs = Vec::new();
            for pattern in &group.patterns {
                match plain_extension(pattern) {
                    // An earlier type keeps an extension both list.
                    Some(ext) => {
                        let rank = seen.len();
                        rules.extensions.entry(ext).or_insert((rank, kind));
                    }
                    None => globs.push(pattern.as_str()),
                }
            }
            if !globs.is_empty() {
                let glob = Glob::parse(&globs.join(";")).map_err(|error| {
                    FmError::InvalidParams(format!("{} patterns: {error}", kind.label()))
                })?;
                rules.globs.push((seen.len(), kind, glob));
            }
        }
        Ok(rules)
    }
}

fn validate_pattern(kind: ContentType, pattern: &str) -> Result<(), FmError> {
    let label = kind.label();
    if pattern.trim().is_empty() {
        return Err(FmError::InvalidParams(format!(
            "{label} patterns cannot be empty; remove the pattern instead"
        )));
    }
    if pattern.len() > 256 {
        return Err(FmError::InvalidParams(format!(
            "{label} patterns are limited to 256 bytes each"
        )));
    }
    if pattern
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ';' | ',' | '|'))
    {
        return Err(FmError::InvalidParams(format!(
            "{label} patterns must be one filename pattern, without paths, separators (; , |) or control characters"
        )));
    }
    Ok(())
}

/// The extension of a plain `*.ext` pattern, case-folded.
fn plain_extension(pattern: &str) -> Option<String> {
    let ext = pattern.trim().strip_prefix("*.")?;
    (!ext.is_empty() && ext.bytes().all(|b| b.is_ascii_alphanumeric()))
        .then(|| ext.to_ascii_lowercase())
}

/// Compiled patterns, each with the rank of its type (lower wins). Nearly all patterns are
/// `*.ext`; looking those up keeps naming the types of a huge folder cheap.
#[derive(Clone, Debug, Default)]
pub struct ContentRules {
    extensions: HashMap<String, (usize, ContentType)>,
    /// The other patterns per type, in rank order.
    globs: Vec<(usize, ContentType, Glob)>,
}

impl ContentRules {
    pub fn kind(&self, name: &str) -> Option<Kind> {
        self.content_type(name).map(ContentType::kind)
    }

    /// The first type in priority order with a pattern matching `name`.
    pub fn content_type(&self, name: &str) -> Option<ContentType> {
        let plain = name
            .rsplit_once('.')
            .map(|(_, ext)| ext.chars().map(crate::glob::fold).collect::<String>())
            .and_then(|ext| self.extensions.get(&ext).copied());
        let best = plain.map_or(usize::MAX, |(rank, _)| rank);
        self.globs
            .iter()
            .take_while(|(rank, ..)| *rank < best)
            .find(|(.., glob)| glob.matches(name))
            .map(|(_, kind, _)| *kind)
            .or(plain.map(|(_, kind)| kind))
    }

    /// What the Type column says about `entry` (capability `listing-columns`). Decided from
    /// the name alone, so it is the same on every location.
    pub fn type_name(&self, entry: &Entry) -> Cow<'static, str> {
        match entry.kind {
            EntryKind::Dir => "Dir".into(),
            EntryKind::Symlink { .. } => "Link".into(),
            EntryKind::Other => "Other".into(),
            EntryKind::File => match self.content_type(&entry.name) {
                Some(kind) => kind.singular().into(),
                None => shown_extension(&entry.name).map_or("File".into(), Cow::Owned),
            },
        }
    }

    /// Group the files of `order` by type name when `sort` is by Type. `order` is already
    /// sorted by `sort`, which keeps entries of one kind together and in name order.
    pub(crate) fn group_by_type(&self, entries: &[Entry], order: &mut [u32], sort: &SortSpec) {
        if sort.key != SortKey::Type {
            return;
        }
        let is_file = |i: &u32| {
            entries
                .get(*i as usize)
                .is_some_and(|e| e.kind == EntryKind::File)
        };
        for files in order.chunk_by_mut(|a, b| is_file(a) == is_file(b)) {
            if !files.first().is_some_and(is_file) {
                continue;
            }
            // Cached keys: every name is matched once, not once per comparison.
            let key = |i: &u32| {
                entries
                    .get(*i as usize)
                    .map(|e| self.type_name(e).to_ascii_lowercase())
            };
            match sort.dir {
                SortDir::Asc => files.sort_by_cached_key(key),
                SortDir::Desc => files.sort_by_cached_key(|i| std::cmp::Reverse(key(i))),
            }
        }
    }
}

/// Longest extension shown as a type; anything longer is part of the name.
const MAX_SHOWN_EXTENSION: usize = 10;

/// The extension in capitals when it looks like one. Names are untrusted: `x. a whole
/// sentence` and `disk.001` have none.
fn shown_extension(name: &str) -> Option<String> {
    let ext = fm_layout::extension_of(name)?;
    (ext.len() <= MAX_SHOWN_EXTENSION
        && ext.bytes().all(|b| b.is_ascii_alphanumeric())
        && ext.bytes().any(|b| b.is_ascii_alphabetic()))
    .then(|| ext.to_ascii_uppercase())
}

/// The compiled patterns of the preferences, kept in step by `Session::sync_type_rules`.
#[derive(Debug)]
pub(crate) struct TypeRules {
    source: ContentFilters,
    rules: ContentRules,
    generation: u64,
}

impl Default for TypeRules {
    fn default() -> Self {
        let source = ContentFilters::default();
        Self {
            rules: source.compile().unwrap_or_default(),
            source,
            generation: 0,
        }
    }
}

impl TypeRules {
    /// Compile `filters` when they differ from the ones in use. Patterns that do not compile
    /// keep the previous rules (the preferences never store such patterns).
    pub(crate) fn sync(&mut self, filters: &ContentFilters) {
        if self.source == *filters {
            return;
        }
        self.source = filters.clone();
        if let Ok(rules) = filters.compile() {
            self.rules = rules;
            self.generation += 1;
        }
    }
}

impl crate::Session {
    /// Follow the file types of the preferences. Called before listings are drawn or sorted.
    pub(crate) fn sync_type_rules(&mut self) {
        self.type_rules.sync(&self.prefs.content_filters);
    }

    pub(crate) fn type_rules(&self) -> &ContentRules {
        &self.type_rules.rules
    }

    /// The Type column's text for `entry`.
    pub fn type_name(&self, entry: &Entry) -> Cow<'static, str> {
        self.type_rules.rules.type_name(entry)
    }

    /// Goes up whenever [`Session::type_name`] may answer differently.
    pub fn type_generation(&self) -> u64 {
        self.type_rules.generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rtf_names_content_as_rtf_and_old_settings_gain_the_group_below_markdown() {
        let rules = ContentFilters::default()
            .compile()
            .expect("defaults compile");
        assert_eq!(rules.kind("Letter.RTF"), Some(Kind::Rtf));
        assert_eq!(rules.kind("notes.md"), Some(Kind::Markdown));

        // Settings saved before RTF existed: Markdown moved to the top by the user.
        let saved =
            r#"[{"type":"markdown","patterns":["*.md"]},{"type":"logs","patterns":["*.log"]}]"#;
        let filters: ContentFilters = serde_json::from_str(saved).expect("loads");
        let order: Vec<ContentType> = filters.0.iter().map(|g| g.kind).collect();
        assert_eq!(
            &order[..3],
            [ContentType::Markdown, ContentType::Rtf, ContentType::Logs]
        );
        assert_eq!(filters.patterns(ContentType::Rtf), ["*.rtf"]);
        assert_eq!(
            filters.patterns(ContentType::Markdown),
            ["*.md"],
            "other groups stay as saved"
        );

        // A user who emptied the RTF group keeps it empty.
        let saved = r#"[{"type":"rtf","patterns":[]},{"type":"markdown","patterns":["*.md"]}]"#;
        let filters: ContentFilters = serde_json::from_str(saved).expect("loads");
        assert!(filters.patterns(ContentType::Rtf).is_empty());
        assert_eq!(filters.compile().expect("compiles").kind("a.rtf"), None);
    }

    fn entry(name: &str, kind: EntryKind) -> Entry {
        let root = fm_vfs::VfsUri::parse("/types").expect("uri");
        let mut entry = Entry::new(root.join("x").expect("uri"), kind);
        entry.name = name.into();
        entry
    }

    fn file(name: &str) -> Entry {
        entry(name, EntryKind::File)
    }

    fn rules() -> ContentRules {
        ContentFilters::default()
            .compile()
            .expect("defaults compile")
    }

    #[test]
    fn type_names_come_from_the_patterns_then_the_extension() {
        let rules = rules();
        for (name, expected) in [
            ("photo.JPG", "Image"),
            ("server.log.1", "Log"),
            ("syslog", "Log"),
            ("clip.mkv", "Video"),
            ("song.flac", "Audio"),
            ("a.pdf", "PDF"),
            ("README.md", "Markdown"),
            ("a.rtf", "RTF"),
            ("a.svg", "SVG"),
            ("a.json", "JSON"),
            ("a.yml", "YAML"),
            ("a.toml", "TOML"),
            ("a.xml", "XML"),
            ("a.html", "HTML"),
            ("a.csv", "CSV"),
            ("a.txt", "Text"),
            ("main.rs", "RS"),
            ("backup.tar.gz", "GZ"),
            ("x.7z", "7Z"),
            ("Makefile", "File"),
        ] {
            assert_eq!(rules.type_name(&file(name)), expected, "{name}");
        }
    }

    #[test]
    fn hostile_or_odd_extensions_are_just_files() {
        let rules = rules();
        let long = format!("a.{}", "x".repeat(5_000));
        for name in [
            "",
            ".",
            "..",
            "a.",
            ".bashrc",
            "disk.001",
            "Notes v1. final version",
            "a.b\u{7}c",
            "a.r\u{202e}s",
            "a.été",
            "a.elevenchars",
            long.as_str(),
        ] {
            assert_eq!(rules.type_name(&file(name)), "File", "{name:?}");
        }
        assert_eq!(rules.type_name(&file("a.tenletters")), "TENLETTERS");
    }

    #[test]
    fn only_files_are_named_after_their_type() {
        let rules = rules();
        let link = EntryKind::Symlink { target: "x".into() };
        assert_eq!(rules.type_name(&entry("a.png", EntryKind::Dir)), "Dir");
        assert_eq!(rules.type_name(&entry("a.png", link)), "Link");
        assert_eq!(rules.type_name(&entry("a.png", EntryKind::Other)), "Other");
    }

    #[test]
    fn own_patterns_and_their_order_decide() {
        let mut filters = ContentFilters::default();
        for group in &mut filters.0 {
            if matches!(group.kind, ContentType::Images | ContentType::Text) {
                group.patterns.push("*.heic".into());
            }
        }
        let name = |f: &ContentFilters| {
            f.compile()
                .expect("compiles")
                .type_name(&file("a.heic"))
                .into_owned()
        };
        assert_eq!(name(&ContentFilters::default()), "HEIC");
        assert_eq!(name(&filters), "Image");
        filters.0.reverse();
        assert_eq!(name(&filters), "Text");
    }

    #[test]
    fn extension_lookup_and_wildcards_agree_on_priority() {
        // Same outcome as trying every pattern in order, whichever way a pattern is stored.
        let filters = ContentFilters::default();
        let rules = rules();
        for name in [
            "a.log",
            "a.log.gz",
            "a.LOG.7",
            "a.png",
            ".png",
            "a.b.PNG",
            "a.\u{212a}t",
            "png",
            "cron",
            "cron.md",
            "syslog.txt",
            "debug-3.md",
            "debug.1.csv",
            "a.xml",
            "",
        ] {
            let slow = filters.0.iter().find(|g| {
                g.patterns
                    .iter()
                    .any(|p| Glob::parse(p).expect("glob").matches(name))
            });
            assert_eq!(rules.content_type(name), slow.map(|g| g.kind), "{name:?}");
        }
    }

    #[test]
    fn rules_follow_changed_patterns_and_survive_bad_ones() {
        let mut rules = TypeRules::default();
        rules.sync(&ContentFilters::default());
        assert_eq!(rules.generation, 0, "unchanged patterns");
        let mut filters = ContentFilters::default();
        filters.0.retain(|g| g.kind != ContentType::Images);
        rules.sync(&filters);
        assert_eq!(rules.generation, 1);
        assert_eq!(rules.rules.type_name(&file("a.png")), "PNG");
        for group in &mut filters.0 {
            group.patterns = vec!["a/b".into()];
        }
        rules.sync(&filters);
        assert_eq!(rules.generation, 1);
        assert_eq!(rules.rules.type_name(&file("a.png")), "PNG");
    }

    fn sorted(entries: &[Entry], sort: &SortSpec) -> Vec<String> {
        let mut order: Vec<u32> = (0..entries.len() as u32).collect();
        order.sort_by(|a, b| sort.compare(&entries[*a as usize], &entries[*b as usize]));
        rules().group_by_type(entries, &mut order, sort);
        order
            .iter()
            .map(|i| entries[*i as usize].name.clone())
            .collect()
    }

    #[test]
    fn sorting_by_type_groups_files_and_keeps_names_in_order() {
        let link = EntryKind::Symlink { target: "x".into() };
        let entries = [
            entry("a-link.png", link),
            file("d.rs"),
            file("b10.png"),
            file("a.txt"),
            entry("z-dir", EntryKind::Dir),
            file("c.jpg"),
            file("b2.png"),
            file("Makefile"),
        ];
        let mut sort = SortSpec {
            key: SortKey::Type,
            ..SortSpec::default()
        };
        assert_eq!(
            sorted(&entries, &sort),
            [
                "z-dir",
                "Makefile",
                "b2.png",
                "b10.png",
                "c.jpg",
                "d.rs",
                "a.txt",
                "a-link.png"
            ]
        );
        sort.dir = SortDir::Desc;
        assert_eq!(
            sorted(&entries, &sort),
            [
                "z-dir",
                "a-link.png",
                "a.txt",
                "d.rs",
                "c.jpg",
                "b10.png",
                "b2.png",
                "Makefile"
            ]
        );
        sort.dirs_first = false;
        assert_eq!(
            sorted(&entries, &sort).last().map(String::as_str),
            Some("z-dir")
        );
        sort.key = SortKey::Name;
        assert_eq!(sorted(&entries, &sort)[0], "z-dir", "other keys untouched");
    }

    /// Run by hand: `-- --ignored --nocapture time_type_sort`.
    #[test]
    #[ignore = "timing, not a check"]
    fn time_type_sort() {
        let exts = ["jpg", "rs", "txt", "tar.gz", "docx", "log.3", "h", "md"];
        let entries: Vec<Entry> = (0..100_000usize)
            .map(|i| file(&format!("IMG_{:06}.{}", i * 7919 % 100_000, exts[i % 8])))
            .collect();
        for key in [SortKey::Name, SortKey::Type] {
            let sort = SortSpec {
                key,
                ..SortSpec::default()
            };
            let start = std::time::Instant::now();
            assert_eq!(sorted(&entries, &sort).len(), 100_000);
            println!("{key:?}: {:?}", start.elapsed());
        }
    }
}
