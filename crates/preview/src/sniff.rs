//! Decide what a file is from its bytes first and its name second.

use crate::log;
use crate::structured::Format;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Image(&'static str),
    Video,
    Audio,
    Pdf,
    Log,
    Markdown,
    /// A Rich Text Format document, read into the Markdown document view.
    Rtf,
    /// An SVG drawing: rendered, with its XML source one toggle away.
    Svg,
    Structured(Format),
    /// Delimited text (CSV/TSV) shown as a table.
    Table,
    /// Plain text with a highlighter language token (extension or name), possibly empty.
    Text(String),
    Binary,
}

impl Kind {
    pub fn hint(&self) -> &'static str {
        match self {
            Kind::Video => "Video playback needs ffmpeg; metadata is shown instead.",
            Kind::Audio => "Audio metadata is not available in this build.",
            Kind::Pdf => "PDF document.",
            _ => "",
        }
    }
}

/// Header object GUID that starts every ASF (WMA/WMV) file.
const ASF_GUID: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];

fn magic(head: &[u8]) -> Option<Kind> {
    let h = head;
    if h.starts_with(&[0x89, b'P', b'N', b'G']) {
        return Some(Kind::Image("png"));
    }
    if h.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some(Kind::Image("jpeg"));
    }
    if h.starts_with(b"GIF87a") || h.starts_with(b"GIF89a") {
        return Some(Kind::Image("gif"));
    }
    // TIFF structure: camera RAW photos (DNG, CR2, NEF, ARW…) and TIFF images, shown through
    // their embedded JPEG.
    if crate::raw_prev::is_tiff(h) {
        return Some(Kind::Image("tiff"));
    }
    let at = |r: std::ops::Range<usize>| h.get(r).unwrap_or_default();
    if at(0..4) == b"RIFF" {
        match at(8..12) {
            b"WEBP" => return Some(Kind::Image("webp")),
            b"AVI " => return Some(Kind::Video),
            b"WAVE" => return Some(Kind::Audio),
            _ => {}
        }
    }
    if h.len() >= 12 && at(4..8) == b"ftyp" {
        return Some(Kind::Video);
    }
    if h.starts_with(&[0x1A, 0x45, 0xDF, 0xA3]) {
        return Some(Kind::Video);
    }
    if h.starts_with(b"ID3") || h.starts_with(b"fLaC") || h.starts_with(b"OggS") {
        return Some(Kind::Audio);
    }
    // Monkey's Audio, WavPack, AIFF/AIFF-C.
    if h.starts_with(b"MAC ")
        || h.starts_with(b"wvpk")
        || (at(0..4) == b"FORM" && matches!(at(8..12), b"AIFF" | b"AIFC"))
    {
        return Some(Kind::Audio);
    }
    if h.starts_with(b"%PDF") {
        return Some(Kind::Pdf);
    }
    if crate::rtf::is_rtf(h) {
        return Some(Kind::Rtf);
    }
    None
}

/// Does `name` look like a log file (`x.log`, `x.log.3`, `x.log.2.gz`, `x.log-20240101`)?
pub fn is_log_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".gz").unwrap_or(&lower);
    if stem.ends_with(".log") {
        return true;
    }
    if let Some(ix) = stem.rfind(".log") {
        let rest = stem.get(ix + 4..).unwrap_or_default();
        return rest.len() > 1
            && matches!(rest.as_bytes().first(), Some(b'.' | b'-'))
            && rest
                .bytes()
                .skip(1)
                .all(|b| b.is_ascii_digit() || b == b'-');
    }
    false
}

/// A gzipped file the preview reads as a document rather than an archive to browse: a
/// rotated log (`x.log.2.gz`, `syslog.3.gz`). The log viewer decompresses it itself.
pub fn is_compressed_log(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".gz") && (is_log_name(name) || is_system_log_name(name))
}

fn is_system_log_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".gz").unwrap_or(&lower);
    [
        "syslog", "messages", "secure", "maillog", "cron", "debug", "dmesg",
    ]
    .iter()
    .any(|base| {
        stem == *base
            || stem.strip_prefix(base).is_some_and(|suffix| {
                let bytes = suffix.as_bytes();
                bytes.len() > 1
                    && matches!(bytes.first(), Some(b'.' | b'-'))
                    && bytes
                        .iter()
                        .skip(1)
                        .all(|b| b.is_ascii_digit() || *b == b'-')
            })
    })
}

/// Text in a legacy 8-bit code page (Windows-1252, ISO-8859-x): not valid UTF-8, but no
/// NUL bytes and hardly any control characters, which binary formats always have near the
/// start. Old HTML pages and PHP scripts are often saved like this.
fn is_legacy_text(head: &[u8]) -> bool {
    if head.is_empty() || head.contains(&0) {
        return false;
    }
    let controls = head
        .iter()
        .filter(|&&b| (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C | 0x1A)) || b == 0x7F)
        .count();
    controls * 100 <= head.len()
}

/// UTF-8/UTF-16 text or legacy 8-bit text.
fn is_text_like(head: &[u8]) -> bool {
    is_text(head) || is_legacy_text(head)
}

fn is_text(head: &[u8]) -> bool {
    if head.starts_with(&[0xFF, 0xFE]) || head.starts_with(&[0xFE, 0xFF]) {
        return true;
    }
    if head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // A multi-byte char cut at the end of the head is still text.
        Err(e) => e.error_len().is_none() && e.valid_up_to() + 4 > head.len(),
    }
}

/// Whether the document's root element is `<svg`: only an XML declaration, comments, a
/// doctype and whitespace may come before it (unlike [`crate::svg::looks_like_svg`], an HTML
/// page with an inline drawing does not count).
pub fn is_svg_document(head: &[u8]) -> bool {
    let mut rest = head.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(head);
    loop {
        rest = rest.trim_ascii_start();
        if rest.starts_with(b"<svg") {
            return rest
                .get(4)
                .is_none_or(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'));
        }
        let end: &[u8] = if rest.starts_with(b"<?") {
            b"?>"
        } else if rest.starts_with(b"<!--") {
            b"-->"
        } else if rest.starts_with(b"<!") {
            b">"
        } else {
            return false;
        };
        let Some(at) = rest.windows(end.len()).position(|w| w == end) else {
            return false;
        };
        rest = rest.get(at + end.len()..).unwrap_or_default();
    }
}

fn ext_of(name: &str) -> String {
    name.rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default()
}

/// Classify `path` (any separator) given the first bytes of the file.
pub fn sniff(path: &str, head: &[u8]) -> Kind {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    if is_log_name(name) {
        return Kind::Log;
    }
    // A backup copy (`notes.md.bak-20261123b`, `notes.md~`) previews like its original;
    // log names are matched as they are (`messages.backup` is not the system log).
    let base = fm_editor::strip_backup_suffix(name);
    if head.starts_with(&[0x1F, 0x8B]) {
        return if is_system_log_name(name) {
            Kind::Log
        } else if ext_of(base) == "svgz" {
            Kind::Svg
        } else {
            Kind::Binary
        };
    }
    if let Some(k) = magic(head) {
        return k;
    }
    let ext = ext_of(base);
    // ASF holds both WMA (audio) and WMV (video); the extension tells them apart.
    if head.starts_with(&ASF_GUID) {
        return if ext == "wma" {
            Kind::Audio
        } else {
            Kind::Video
        };
    }
    if ext == "ico" && head.starts_with(&[0, 0, 1, 0]) {
        return Kind::Image("ico");
    }
    if ext == "bmp" && head.starts_with(b"BM") {
        return Kind::Image("bmp");
    }
    // Spreadsheet exports are often Windows-1252: only NUL bytes make them binary.
    if matches!(ext.as_str(), "csv" | "tsv" | "tab") && (is_text(head) || !head.contains(&0)) {
        return Kind::Table;
    }
    if !is_text_like(head) {
        return Kind::Binary;
    }
    if is_system_log_name(name) {
        return Kind::Log;
    }
    let norm = path.replace('\\', "/");
    if norm.contains("/var/report/") && head.first() == Some(&b'{') {
        return Kind::Log;
    }
    if ext == "svg" || is_svg_document(head) {
        return Kind::Svg;
    }
    if let Some(f) = Format::from_ext(&ext) {
        return Kind::Structured(f);
    }
    if matches!(ext.as_str(), "md" | "markdown") {
        return Kind::Markdown;
    }
    let text = String::from_utf8_lossy(head);
    if log::detect_text(&text).is_some() && !name.contains('.') {
        return Kind::Log;
    }
    let lang = if ext.is_empty() {
        name.to_string()
    } else {
        ext
    };
    Kind::Text(lang)
}

/// Content fallback for configured filename associations. Does not reapply built-in
/// filename associations that the user may have removed.
pub fn content(path: &str, head: &[u8]) -> Kind {
    if let Some(kind) = magic(head) {
        return kind;
    }
    if head.starts_with(&[0, 0, 1, 0]) {
        return Kind::Image("ico");
    }
    if head.starts_with(b"BM") {
        return Kind::Image("bmp");
    }
    if head.starts_with(&[0x1f, 0x8b]) || !is_text_like(head) {
        return Kind::Binary;
    }
    if is_svg_document(head) {
        return Kind::Svg;
    }
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let base = fm_editor::strip_backup_suffix(name);
    let text = String::from_utf8_lossy(head);
    if (!name.contains('.') && log::detect_text(&text).is_some())
        || (path.replace('\\', "/").contains("/var/report/") && head.first() == Some(&b'{'))
    {
        return Kind::Log;
    }
    let ext = ext_of(base);
    Kind::Text(if ext.is_empty() {
        name.to_string()
    } else {
        ext
    })
}

/// Associations choose a renderer, but do not turn binary input into text.
pub fn configured(path: &str, head: &[u8], association: Option<Kind>) -> Kind {
    match association {
        // A name that says RTF is believed only with the header; otherwise the content decides.
        Some(Kind::Rtf) if crate::rtf::is_rtf(head) => Kind::Rtf,
        Some(Kind::Rtf) => content(path, head),
        Some(kind @ (Kind::Log | Kind::Svg)) if head.starts_with(&[0x1f, 0x8b]) => kind,
        Some(Kind::Table) if is_text(head) || !head.contains(&0) => Kind::Table,
        Some(
            kind @ (Kind::Log
            | Kind::Markdown
            | Kind::Svg
            | Kind::Structured(_)
            | Kind::Table
            | Kind::Text(_)),
        ) => {
            if is_text_like(head) {
                kind
            } else {
                content(path, head)
            }
        }
        Some(kind) => kind,
        None => content(path, head),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn svg_documents() {
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg"/>"#;
        let prolog = b"\xEF\xBB\xBF<?xml version=\"1.0\"?>\n<!-- made by hand -->\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x\">\n<svg>";
        for head in [&svg[..], &prolog[..], b"<svg>", b"  <svg\nwidth=\"1\">"] {
            assert!(is_svg_document(head), "{}", String::from_utf8_lossy(head));
        }
        for head in [
            &b"<html><body><svg/></body></html>"[..],
            b"<svgfoo/>",
            b"<?xml version=\"1.0\"?><root/>",
            b"<!-- never closed <svg",
            b"",
        ] {
            assert!(!is_svg_document(head), "{}", String::from_utf8_lossy(head));
        }
        assert_eq!(sniff("a.svg", b"<svg/>"), Kind::Svg);
        assert_eq!(sniff("a.xml", svg), Kind::Svg);
        assert_eq!(sniff("a.xml", b"<root/>"), Kind::Structured(Format::Xml));
        assert_eq!(content("drawing", svg), Kind::Svg);
        assert_eq!(configured("a.svg", svg, Some(Kind::Svg)), Kind::Svg);
        let gz = [0x1f, 0x8b, 8, 0];
        assert_eq!(sniff("a.svgz", &gz), Kind::Svg);
        assert_eq!(sniff("a.gz", &gz), Kind::Binary);
        assert_eq!(configured("a.svgz", &gz, Some(Kind::Svg)), Kind::Svg);
        assert_eq!(
            configured("a.svg", &[0x89, b'P', b'N', b'G', 0], Some(Kind::Svg)),
            Kind::Image("png"),
            "binary data is never parsed as SVG text"
        );
    }

    #[test]
    fn bytes_beat_extension() {
        assert_eq!(
            sniff("a.txt", &[0x89, b'P', b'N', b'G', 0]),
            Kind::Image("png")
        );
        assert_eq!(sniff("a.png", b"hello"), Kind::Text("png".into()));
    }

    #[test]
    fn log_names() {
        for n in [
            "error.log",
            "access.log.1",
            "system.log.2.gz",
            "x.LOG",
            "a.log-20240101",
        ] {
            assert!(is_log_name(n), "{n}");
        }
        for n in ["catalog", "log.txt", "a.logic", "b.log.bak"] {
            assert!(!is_log_name(n), "{n}");
        }
    }

    #[test]
    fn extensionless_system_logs_and_rotations_are_logs() {
        for name in [
            "/var/log/syslog",
            "/var/log/syslog.1",
            "/var/log/messages",
            "/var/log/messages-20261027",
            "/var/log/secure",
            "/var/log/maillog",
            "/var/log/cron",
            "/var/log/debug",
            "/var/log/dmesg",
            "/var/log/auth.log",
            "/var/log/kern.log",
        ] {
            assert_eq!(
                sniff(name, b"Oct 27 13:00:00 host service: started\n"),
                Kind::Log,
                "{name}"
            );
        }
        assert_eq!(sniff("/var/log/syslog.2.gz", &[0x1f, 0x8b]), Kind::Log);
        assert!(is_compressed_log("alternatives.log.2.gz"));
        assert!(is_compressed_log("syslog.3.gz"));
        assert!(!is_compressed_log("alternatives.log.1"), "not compressed");
        assert!(!is_compressed_log("photos.tar.gz"));
        assert!(!is_compressed_log("data.json.gz"));
        assert_eq!(
            sniff("/var/log/messages-20261027.gz", &[0x1f, 0x8b]),
            Kind::Log
        );
        for name in [
            "/var/log/syslog.conf",
            "/var/log/messages.backup",
            "/tmp/cron.sh",
        ] {
            assert_ne!(sniff(name, b"plain text"), Kind::Log, "{name}");
        }
    }

    #[test]
    fn binary_login_databases_are_not_text_logs() {
        for name in [
            "/var/log/lastlog",
            "/var/log/wtmp",
            "/var/log/btmp",
            "/var/log/syslog",
        ] {
            assert_eq!(sniff(name, &[0, 0, 1, 2, 0, 0]), Kind::Binary, "{name}");
        }
    }

    #[test]
    fn legacy_code_page_text_is_text_not_binary() {
        // An old HTML page and a PHP script in Windows-1252 / ISO-8859-1 (CRLF, é and ®).
        let html = b"<!--\r\nhttp://example.test/\r\n-->\r\n<HTML><BODY>Ode aan Tonsje, caf\xe9</BODY></HTML>\r\n";
        assert_eq!(
            sniff("/d/odeaantonsje.html", html),
            Kind::Text("html".into())
        );
        let php = b"<?php\r\n/* Yapter 2.14b2 \xae */\r\necho 'x';\r\n";
        assert_eq!(sniff("/d/yapter.php", php), Kind::Text("php".into()));
        assert_eq!(
            configured("/d/yapter.php", php, Some(Kind::Text("php".into()))),
            Kind::Text("php".into()),
            "a filename association keeps legacy text"
        );
        // Binary stays binary: NUL bytes, or many control characters.
        assert_eq!(sniff("/d/x.html", b"<html>\x00\x01\x02"), Kind::Binary);
        // Not UTF-8 (high bytes) and one control byte in ten: binary, not legacy text.
        let noisy: Vec<u8> = (0..200u8)
            .map(|i| match i % 10 {
                0 => 0x01,
                5 => 0xE9,
                _ => b'a',
            })
            .collect();
        assert_eq!(sniff("/d/x.txt", &noisy), Kind::Binary);
    }

    #[test]
    fn backup_copies_preview_like_their_original() {
        assert_eq!(
            sniff("/d/betterstack-disk-panel.md.bak-20261123b", b"# Title\n"),
            sniff("/d/betterstack-disk-panel.md", b"# Title\n")
        );
        assert_eq!(
            sniff("/d/conf.yaml~", b"a: 1\n"),
            sniff("/d/conf.yaml", b"a: 1\n")
        );
        // The bytes still decide first: a PNG named like a text backup is an image.
        assert_eq!(
            sniff("/d/notes.txt.bak", b"\x89PNG\r\n\x1a\n"),
            sniff("/d/x.png", b"\x89PNG\r\n\x1a\n")
        );
    }

    #[test]
    fn structured_markdown_binary() {
        assert_eq!(sniff("c.json", b"{}"), Kind::Structured(Format::Json));
        assert_eq!(sniff("README.md", b"# hi"), Kind::Markdown);
        assert_eq!(sniff("blob.bin", &[1, 0, 2, 0]), Kind::Binary);
        assert_eq!(sniff("a.xyz", b"\xff\xfeh\0i\0"), Kind::Text("xyz".into()));
    }

    #[test]
    fn magento_report_is_a_log() {
        assert_eq!(sniff("/srv/var/report/123", b"{\"0\":\"x\"}"), Kind::Log);
    }

    #[test]
    fn video_and_audio() {
        let mut mp4 = vec![0, 0, 0, 24];
        mp4.extend_from_slice(b"ftypisom");
        assert_eq!(sniff("a.mp4", &mp4), Kind::Video);
        assert_eq!(sniff("a.mp3", b"ID3\x03"), Kind::Audio);
        let asf = [
            0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62,
            0xCE, 0x6C, 0, 0,
        ];
        assert_eq!(sniff("song.WMA", &asf), Kind::Audio);
        assert_eq!(sniff("clip.wmv", &asf), Kind::Video);
        assert_eq!(sniff("a.ape", b"MAC \x96\x0f"), Kind::Audio);
        assert_eq!(sniff("a.wv", b"wvpk...."), Kind::Audio);
        assert_eq!(sniff("a.aiff", b"FORM\0\0\0\x10AIFFCOMM"), Kind::Audio);
    }

    #[test]
    fn configured_associations_fall_back_to_content_not_removed_names() {
        assert_eq!(
            configured("a.log", b"plain text", None),
            Kind::Text("log".into())
        );
        assert_eq!(
            configured("syslog", b"plain text", None),
            Kind::Text("syslog".into())
        );
        assert_eq!(
            configured("Makefile", b"all:\n\techo done\n", None),
            Kind::Text("Makefile".into())
        );
        assert_eq!(configured("app.trace", b"line", Some(Kind::Log)), Kind::Log);
        assert_eq!(
            configured("app.trace.gz", &[0x1f, 0x8b], Some(Kind::Log)),
            Kind::Log
        );
        assert_eq!(
            configured("wtmp", &[0, 0, 1, 2], Some(Kind::Log)),
            Kind::Binary
        );
        assert_eq!(
            configured("a.json", &[0, 1, 0], Some(Kind::Structured(Format::Json))),
            Kind::Binary
        );
        assert_eq!(
            configured("photo.blob", &[0x89, b'P', b'N', b'G', 0], None),
            Kind::Image("png")
        );
        assert_eq!(configured("data.blob", b"ID3", None), Kind::Audio);
        assert_eq!(
            configured("data", b"[2024-05-01 10:00:00] main.INFO: started\n", None),
            Kind::Log
        );
    }
}
