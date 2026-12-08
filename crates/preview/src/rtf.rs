//! Rich Text Format reader (capability `rtf-preview`). RTF is read into the Markdown
//! document model ([`MdDoc`]) so the native document view, Find, selection, copy and zoom
//! work unchanged. Only text structure is kept: paragraphs, bold/italic/strike runs,
//! headings from the style sheet, lists, tables, hyperlinks and pictures. Pictures are not
//! decoded here: each becomes an `embedded:` image naming its byte range in the file, which
//! the engine's image pool reads and decodes ([`pict`]) when it comes into view.
//!
//! Hostile input is bounded: source size, group depth, control word length and parameter
//! range, blocks, inline runs, table cells, text and pictures are capped, and nothing in a
//! document (objects, linked pictures, field codes) is ever loaded or run.

pub mod pict;

use std::collections::HashMap;

use encoding_rs::Encoding;
use fm_vfs::{Entry, FmError, Vfs};

use crate::markdown::{
    Alignment, Inline, ListItem, MAX_BLOCKS, MAX_CELLS, MAX_COLUMNS, MAX_INLINES, MdBlock, MdDoc,
    MdImage, Table,
};
use crate::{Limits, Preview, text};

/// Source read; pictures are hex inside the text, so far more than Markdown's 1 MiB.
pub const MAX_SOURCE: usize = 64 << 20;
const MAX_DEPTH: usize = 64;
const MAX_WORD: usize = 32;
const MAX_PICTURES: usize = 200;
/// Characters of document text kept.
const MAX_TEXT: usize = 4 << 20;
const MAX_NAME: usize = 64;
const MAX_FIELD: usize = 2048;
/// Pixel edge a picture's goal size is clamped to.
const MAX_EDGE: u32 = 4000;

/// Whether `head` starts like an RTF document (`{\rtf`, optionally after a UTF-8 BOM).
pub fn is_rtf(head: &[u8]) -> bool {
    head.strip_prefix(&[0xEF, 0xBB, 0xBF])
        .unwrap_or(head)
        .starts_with(b"{\\rtf")
}

pub fn render(vfs: &dyn Vfs, entry: &Entry, limits: &Limits) -> Result<Preview, FmError> {
    let (bytes, more) = text::read_capped(vfs, entry, MAX_SOURCE)?;
    let total = entry.size.unwrap_or(bytes.len() as u64);
    Ok(Preview::Markdown(parse(&bytes, limits, total, more)))
}

/// Read `src` (the first bytes of a file of `total` bytes; `more` when it was cut).
pub fn parse(src: &[u8], limits: &Limits, total: u64, more: bool) -> MdDoc {
    let mut reader = Reader::new();
    reader.run(src);
    reader.finish();
    let source = source_text(src, &reader.pictures, limits.text_bytes);
    MdDoc {
        blocks: reader.blocks,
        source: text::make_doc(&source.0, "rtf", limits, source.1 || more, total),
        truncated: reader.truncated || more,
        total_bytes: total,
    }
}

/// The RTF text for the Source view: picture data collapsed to `[picture: N KiB]`.
fn source_text(src: &[u8], pictures: &[(usize, usize)], cap: usize) -> (String, bool) {
    let mut out = String::new();
    let mut at = 0usize;
    for &(start, end) in pictures {
        if start < at || end > src.len() {
            continue;
        }
        out.extend(
            src.get(at..start)
                .unwrap_or_default()
                .iter()
                .map(|&b| b as char),
        );
        out.push_str(&format!("[picture: {} KiB]", (end - start).div_ceil(2048)));
        at = end;
        if out.len() > cap {
            break;
        }
    }
    if out.len() <= cap {
        out.extend(src.get(at..).unwrap_or_default().iter().map(|&b| b as char));
    }
    let cut = out.len() > cap;
    if cut {
        let mut end = cap;
        while !out.is_char_boundary(end) {
            end = end.saturating_sub(1);
        }
        out.truncate(end);
    }
    (out, cut)
}

// ---------------------------------------------------------------------------------------
// Tokens

#[derive(Debug, PartialEq, Eq)]
enum Token<'a> {
    Open,
    Close,
    /// A control word; `name` is empty for one that is too long or has a parameter out of
    /// range (ignored).
    Word {
        name: &'a [u8],
        param: Option<i32>,
    },
    Symbol(u8),
    Hex(u8),
    /// `\binN` data, as a range of the source.
    Bin(usize, usize),
    /// Plain text bytes, starting at the given source offset.
    Text(usize, &'a [u8]),
}

struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
}

impl<'a> Lexer<'a> {
    fn byte(&self, at: usize) -> Option<u8> {
        self.src.get(at).copied()
    }

    fn next_token(&mut self) -> Option<Token<'a>> {
        loop {
            let b = self.byte(self.pos)?;
            match b {
                b'{' => {
                    self.pos += 1;
                    return Some(Token::Open);
                }
                b'}' => {
                    self.pos += 1;
                    return Some(Token::Close);
                }
                b'\r' | b'\n' => self.pos += 1,
                b'\\' => return Some(self.control()),
                _ => {
                    let start = self.pos;
                    let rest = self.src.get(start..).unwrap_or_default();
                    let len = rest
                        .iter()
                        .position(|c| matches!(c, b'{' | b'}' | b'\\' | b'\r' | b'\n'))
                        .unwrap_or(rest.len());
                    self.pos += len;
                    return Some(Token::Text(start, rest.get(..len).unwrap_or_default()));
                }
            }
        }
    }

    fn control(&mut self) -> Token<'a> {
        self.pos += 1;
        let Some(c) = self.byte(self.pos) else {
            return Token::Symbol(b'\\');
        };
        if !c.is_ascii_alphabetic() {
            self.pos += 1;
            if c == b'\'' {
                let hex = |d: Option<u8>| (d? as char).to_digit(16);
                let (h, l) = (hex(self.byte(self.pos)), hex(self.byte(self.pos + 1)));
                if let (Some(h), Some(l)) = (h, l) {
                    self.pos += 2;
                    return Token::Hex((h * 16 + l) as u8);
                }
                // Broken escape: dropped.
                return Token::Word {
                    name: b"",
                    param: None,
                };
            }
            if c == b'\r' || c == b'\n' {
                return Token::Word {
                    name: b"par",
                    param: None,
                };
            }
            return Token::Symbol(c);
        }
        let start = self.pos;
        while self.byte(self.pos).is_some_and(|b| b.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let name = self.src.get(start..self.pos).unwrap_or_default();
        let mut param = None;
        let mut valid = name.len() <= MAX_WORD;
        let negative = self.byte(self.pos) == Some(b'-');
        let digits_at = self.pos + usize::from(negative);
        if self.byte(digits_at).is_some_and(|b| b.is_ascii_digit()) {
            self.pos = digits_at;
            let mut value: i64 = 0;
            while let Some(d) = self.byte(self.pos).filter(u8::is_ascii_digit) {
                value = value.saturating_mul(10).saturating_add(i64::from(d - b'0'));
                self.pos += 1;
            }
            let value = if negative { -value } else { value };
            match i32::try_from(value) {
                Ok(v) => param = Some(v),
                Err(_) => valid = false,
            }
        }
        if self.byte(self.pos) == Some(b' ') {
            self.pos += 1;
        }
        if !valid {
            return Token::Word {
                name: b"",
                param: None,
            };
        }
        if name == b"bin" {
            let len = param.and_then(|p| usize::try_from(p).ok()).unwrap_or(0);
            let start = self.pos;
            let end = start.saturating_add(len).min(self.src.len());
            self.pos = end;
            return Token::Bin(start, end);
        }
        Token::Word { name, param }
    }
}

// ---------------------------------------------------------------------------------------
// Reader

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dest {
    Body,
    Skip,
    FontTable,
    StyleSheet,
    ListMarker,
    FieldInstruction,
    Picture,
    /// An OLE object: skipped, except its `\result`.
    Object,
}

#[derive(Clone, Debug)]
struct State {
    dest: Dest,
    bold: bool,
    italic: bool,
    strike: bool,
    hidden: bool,
    font: Option<i32>,
    uc: u32,
    link: Option<String>,
    /// The next control word may start a destination this reader does not know (`\*`).
    starred: bool,
}

impl State {
    fn new() -> Self {
        Self {
            dest: Dest::Body,
            bold: false,
            italic: false,
            strike: false,
            hidden: false,
            font: None,
            uc: 1,
            link: None,
            starred: false,
        }
    }
}

#[derive(Default)]
struct Font {
    charset: Option<i32>,
    name: String,
}

#[derive(Default)]
struct Style {
    name: String,
    outline: Option<i32>,
}

impl Style {
    fn heading(&self) -> Option<u8> {
        let name = self
            .name
            .trim()
            .trim_end_matches(';')
            .trim()
            .to_ascii_lowercase();
        if let Some(n) = name.strip_prefix("heading ")
            && let Ok(level) = n.trim().parse::<u8>()
            && (1..=6).contains(&level)
        {
            return Some(level);
        }
        self.outline
            .and_then(|o| u8::try_from(o).ok())
            .filter(|o| *o < 6)
            .map(|o| o + 1)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Marker {
    Bullet,
    Number,
}

#[derive(Default)]
struct Para {
    style: Option<i32>,
    outline: Option<i32>,
    in_table: bool,
    list: Option<Marker>,
}

#[derive(Default)]
struct Picture {
    kind: &'static str,
    goal_w: Option<i32>,
    goal_h: Option<i32>,
    pic_w: Option<i32>,
    pic_h: Option<i32>,
    scale_x: Option<i32>,
    scale_y: Option<i32>,
    data: Option<(usize, usize)>,
    bin: bool,
}

impl Picture {
    /// Display size in pixels: the goal size (twips, 15 per pixel at 96 dpi), else the
    /// natural size (pixels for bitmaps, 0.01 mm for metafiles).
    fn size(&self) -> (Option<u32>, Option<u32>) {
        let metafile = matches!(self.kind, "wmf" | "emf");
        let edge = |goal: Option<i32>, natural: Option<i32>, scale: Option<i32>| {
            let px = match (goal, natural) {
                (Some(g), _) if g > 0 => f64::from(g) / 15.0,
                (_, Some(n)) if n > 0 && metafile => f64::from(n) * 96.0 / 2540.0,
                (_, Some(n)) if n > 0 => f64::from(n),
                _ => return None,
            };
            let scaled = px * f64::from(scale.filter(|s| *s > 0).unwrap_or(100)) / 100.0;
            Some((scaled.round() as u32).clamp(1, MAX_EDGE))
        };
        (
            edge(self.goal_w, self.pic_w, self.scale_x),
            edge(self.goal_h, self.pic_h, self.scale_y),
        )
    }
}

struct Field {
    depth: usize,
    instruction: String,
}

struct Row {
    cells: Vec<Vec<Inline>>,
    images: Vec<Vec<MdImage>>,
    header: bool,
}

struct Reader {
    stack: Vec<State>,
    state: State,
    fonts: HashMap<i32, Font>,
    font_def: Option<i32>,
    styles: HashMap<i32, Style>,
    style_def: Option<i32>,
    default_font: Option<i32>,
    ansi: &'static Encoding,
    para: Para,
    /// Runs of the paragraph (or table cell) being read.
    runs: Vec<Inline>,
    images: Vec<MdImage>,
    /// Bytes waiting to be decoded with the current font's code page.
    bytes: Vec<u8>,
    skip: u32,
    marker_text: String,
    fields: Vec<Field>,
    picture: Option<(usize, Picture)>,
    /// Data ranges of every picture seen, for the Source view.
    pictures: Vec<(usize, usize)>,
    picture_count: usize,
    row: Row,
    row_header: bool,
    rows: Vec<Row>,
    blocks: Vec<MdBlock>,
    inlines: usize,
    cells: usize,
    text_len: usize,
    truncated: bool,
    stopped: bool,
}

impl Reader {
    fn new() -> Self {
        Self {
            stack: Vec::new(),
            state: State::new(),
            fonts: HashMap::new(),
            font_def: None,
            styles: HashMap::new(),
            style_def: None,
            default_font: None,
            ansi: encoding_rs::WINDOWS_1252,
            para: Para::default(),
            runs: Vec::new(),
            images: Vec::new(),
            bytes: Vec::new(),
            skip: 0,
            marker_text: String::new(),
            fields: Vec::new(),
            picture: None,
            pictures: Vec::new(),
            picture_count: 0,
            row: Row {
                cells: Vec::new(),
                images: Vec::new(),
                header: false,
            },
            row_header: false,
            rows: Vec::new(),
            blocks: Vec::new(),
            inlines: 0,
            cells: 0,
            text_len: 0,
            truncated: false,
            stopped: false,
        }
    }

    fn stop(&mut self) {
        self.truncated = true;
        self.stopped = true;
    }

    fn run(&mut self, src: &[u8]) {
        let mut lexer = Lexer { src, pos: 0 };
        while !self.stopped {
            let Some(token) = lexer.next_token() else {
                break;
            };
            if !matches!(token, Token::Text(..) | Token::Hex(_)) {
                self.flush_bytes();
            }
            match token {
                Token::Open => {
                    if self.stack.len() >= MAX_DEPTH {
                        self.stop();
                        break;
                    }
                    self.skip = 0;
                    let mut next = self.state.clone();
                    next.starred = false;
                    self.stack.push(std::mem::replace(&mut self.state, next));
                }
                Token::Close => self.close_group(),
                Token::Word { name, param } => self.word(name, param),
                Token::Symbol(c) => self.symbol(c),
                Token::Hex(b) => self.hex(b),
                Token::Bin(start, end) => self.binary(start, end),
                Token::Text(start, bytes) => self.text_bytes(start, bytes),
            }
        }
        self.flush_bytes();
    }

    fn close_group(&mut self) {
        let depth = self.stack.len();
        match self.state.dest {
            Dest::ListMarker => {
                let t = self.marker_text.trim();
                let numbered = t.chars().next().is_some_and(|c| c.is_alphanumeric())
                    && t.chars().any(|c| matches!(c, '.' | ')'));
                // A marker group inside the marker group (rare) ends only at the outer one.
                if self.stack.last().is_none_or(|s| s.dest != Dest::ListMarker) {
                    self.para.list = Some(if numbered {
                        Marker::Number
                    } else {
                        Marker::Bullet
                    });
                    self.marker_text.clear();
                }
            }
            Dest::Picture if self.picture.as_ref().is_some_and(|(d, _)| *d == depth) => {
                self.finish_picture();
            }
            _ => {}
        }
        if self.fields.last().is_some_and(|f| f.depth == depth) {
            self.fields.pop();
        }
        self.skip = 0;
        match self.stack.pop() {
            Some(previous) => self.state = previous,
            // An unbalanced closing brace: the document ends here.
            None => self.stopped = true,
        }
    }

    fn set_dest(&mut self, dest: Dest) {
        self.state.dest = dest;
    }

    /// The code page of the current font.
    fn encoding(&self) -> Option<&'static Encoding> {
        let font = self.state.font.or(self.default_font);
        let charset = font
            .and_then(|f| self.fonts.get(&f))
            .and_then(|f| f.charset);
        match charset {
            None | Some(1) => Some(self.ansi),
            Some(2) => None,
            Some(c) => Some(charset_encoding(c).unwrap_or(self.ansi)),
        }
    }

    fn symbol_font_is_wingdings(&self) -> bool {
        let font = self.state.font.or(self.default_font);
        font.and_then(|f| self.fonts.get(&f))
            .is_some_and(|f| f.name.to_ascii_lowercase().contains("wingdings"))
    }

    fn flush_bytes(&mut self) {
        if self.bytes.is_empty() {
            return;
        }
        let bytes = std::mem::take(&mut self.bytes);
        let text = match self.encoding() {
            Some(enc) => enc.decode_without_bom_handling(&bytes).0.into_owned(),
            None => {
                let wingdings = self.symbol_font_is_wingdings();
                bytes.iter().map(|&b| symbol_char(b, wingdings)).collect()
            }
        };
        self.emit(&text);
    }

    fn text_bytes(&mut self, start: usize, bytes: &[u8]) {
        if self.state.dest == Dest::Picture {
            let end = start + bytes.len();
            if let Some((_, p)) = self.picture.as_mut()
                && !p.bin
            {
                p.data = Some(match p.data {
                    Some((s, _)) => (s, end),
                    None => (start, end),
                });
            }
            return;
        }
        let mut bytes = bytes;
        while self.skip > 0
            && let Some((_, rest)) = bytes.split_first()
        {
            bytes = rest;
            self.skip -= 1;
        }
        self.bytes.extend_from_slice(bytes);
    }

    fn hex(&mut self, b: u8) {
        if self.skip > 0 {
            self.skip -= 1;
            return;
        }
        self.bytes.push(b);
    }

    fn binary(&mut self, start: usize, end: usize) {
        if self.state.dest == Dest::Picture
            && let Some((_, p)) = self.picture.as_mut()
        {
            p.data = Some((start, end));
            p.bin = true;
        }
    }

    fn symbol(&mut self, c: u8) {
        if self.skip > 0 && c != b'*' {
            self.skip -= 1;
            return;
        }
        match c {
            b'*' => self.state.starred = true,
            b'\\' | b'{' | b'}' => self.emit(&(c as char).to_string()),
            b'~' => self.emit("\u{a0}"),
            b'_' => self.emit("\u{2011}"),
            b'|' | b'-' | b':' => {}
            _ => {}
        }
    }

    /// Text decoded from the document: routed by destination.
    fn emit(&mut self, s: &str) {
        if s.is_empty() {
            return;
        }
        match self.state.dest {
            Dest::Body if self.state.hidden => {}
            Dest::Body => self.push_run(s),
            Dest::FontTable => {
                if let Some(font) = self.font_def.and_then(|f| self.fonts.get_mut(&f))
                    && font.name.len() < MAX_NAME
                {
                    font.name.push_str(s);
                }
            }
            Dest::StyleSheet => {
                if let Some(style) = self.style_def.and_then(|s| self.styles.get_mut(&s))
                    && style.name.len() < MAX_NAME
                {
                    style.name.push_str(s);
                }
            }
            Dest::ListMarker => {
                if self.marker_text.len() < MAX_NAME {
                    self.marker_text.push_str(s);
                }
            }
            Dest::FieldInstruction => {
                if let Some(field) = self.fields.last_mut()
                    && field.instruction.len() < MAX_FIELD
                {
                    field.instruction.push_str(s);
                }
            }
            Dest::Skip | Dest::Picture | Dest::Object => {}
        }
    }

    fn push_run(&mut self, s: &str) {
        let left = MAX_TEXT.saturating_sub(self.text_len);
        if left == 0 {
            self.stop();
            return;
        }
        let s: String = s.chars().take(left).collect();
        self.text_len += s.chars().count();
        let st = &self.state;
        if let Some(last) = self.runs.last_mut()
            && last.bold == st.bold
            && last.italic == st.italic
            && last.strike == st.strike
            && last.link == st.link
        {
            last.text.push_str(&s);
            return;
        }
        if self.inlines >= MAX_INLINES {
            self.stop();
            return;
        }
        self.inlines += 1;
        self.runs.push(Inline {
            text: s,
            bold: st.bold,
            italic: st.italic,
            strike: st.strike,
            code: false,
            link: st.link.clone(),
        });
    }

    fn word(&mut self, name: &[u8], param: Option<i32>) {
        let starred = std::mem::take(&mut self.state.starred);
        if name.is_empty() {
            return;
        }
        let on = param != Some(0);
        let dest = self.state.dest;
        // Destinations first: they apply wherever the reader is not skipping.
        if dest != Dest::Skip {
            let started = match name {
                b"fonttbl" => Some(Dest::FontTable),
                b"stylesheet" => Some(Dest::StyleSheet),
                b"pntext" | b"listtext" => Some(Dest::ListMarker),
                b"fldinst" => Some(Dest::FieldInstruction),
                b"pict" => Some(Dest::Picture),
                b"object" => Some(Dest::Object),
                b"colortbl"
                | b"info"
                | b"header"
                | b"headerl"
                | b"headerr"
                | b"headerf"
                | b"footer"
                | b"footerl"
                | b"footerr"
                | b"footerf"
                | b"footnote"
                | b"annotation"
                | b"atnid"
                | b"atnauthor"
                | b"xe"
                | b"tc"
                | b"txe"
                | b"rxe"
                | b"nonshppict"
                | b"listtable"
                | b"listoverridetable"
                | b"revtbl"
                | b"rsidtbl"
                | b"generator"
                | b"filetbl"
                | b"themedata"
                | b"colorschememapping"
                | b"datastore"
                | b"latentstyles"
                | b"xmlnstbl"
                | b"pgdsctbl"
                | b"pn"
                | b"blipuid"
                | b"picprop"
                | b"objdata"
                | b"bkmkstart"
                | b"bkmkend" => Some(Dest::Skip),
                _ => None,
            };
            if let Some(next) = started {
                if dest == Dest::Object && next != Dest::Skip {
                    // Everything inside an object is skipped but its result.
                    self.set_dest(Dest::Skip);
                    return;
                }
                self.start_dest(next);
                return;
            }
        }
        match dest {
            Dest::Skip => return,
            Dest::Object => {
                if name == b"result" {
                    self.set_dest(Dest::Body);
                } else if starred {
                    self.set_dest(Dest::Skip);
                }
                return;
            }
            Dest::FontTable => {
                match name {
                    b"f" => {
                        self.font_def = param;
                        if let Some(id) = param {
                            self.fonts.entry(id).or_default();
                        }
                    }
                    b"fcharset" => {
                        if let Some(font) = self.font_def.and_then(|f| self.fonts.get_mut(&f)) {
                            font.charset = param;
                        }
                    }
                    _ if starred => self.set_dest(Dest::Skip),
                    _ => {}
                }
                return;
            }
            Dest::StyleSheet => {
                match name {
                    b"s" | b"cs" | b"ds" | b"ts" => {
                        // Character and table styles never make headings.
                        self.style_def = param.filter(|_| name == b"s");
                        if let Some(id) = self.style_def {
                            self.styles.entry(id).or_default();
                        }
                    }
                    b"outlinelevel" => {
                        if let Some(style) = self.style_def.and_then(|s| self.styles.get_mut(&s)) {
                            style.outline = param;
                        }
                    }
                    _ if starred => self.set_dest(Dest::Skip),
                    _ => {}
                }
                return;
            }
            Dest::Picture => {
                if let Some((_, p)) = self.picture.as_mut() {
                    match name {
                        b"pngblip" => p.kind = "png",
                        b"jpegblip" => p.kind = "jpeg",
                        b"wmetafile" => p.kind = "wmf",
                        b"emfblip" => p.kind = "emf",
                        b"dibitmap" => p.kind = "dib",
                        b"macpict" | b"pmmetafile" | b"wbitmap" => p.kind = "other",
                        b"picwgoal" => p.goal_w = param,
                        b"pichgoal" => p.goal_h = param,
                        b"picw" => p.pic_w = param,
                        b"pich" => p.pic_h = param,
                        b"picscalex" => p.scale_x = param,
                        b"picscaley" => p.scale_y = param,
                        _ if starred => self.set_dest(Dest::Skip),
                        _ => {}
                    }
                }
                return;
            }
            Dest::ListMarker | Dest::FieldInstruction => {
                if starred {
                    self.set_dest(Dest::Skip);
                }
                // Characters still decode with their font.
                if name == b"f" {
                    self.state.font = param;
                } else if let Some(text) = special_char(name) {
                    self.emit(text);
                } else if name == b"u" {
                    self.unicode(param);
                }
                return;
            }
            Dest::Body => {}
        }
        if starred && !matches!(name, b"shppict" | b"fldrslt" | b"field") {
            // An optional destination this reader does not understand.
            self.set_dest(Dest::Skip);
            return;
        }
        match name {
            b"ansicpg" => {
                if let Some(enc) = param.and_then(codepage_encoding) {
                    self.ansi = enc;
                }
            }
            b"mac" => self.ansi = encoding_rs::MACINTOSH,
            b"deff" => self.default_font = param,
            b"field" => self.fields.push(Field {
                depth: self.stack.len(),
                instruction: String::new(),
            }),
            b"fldrslt" => {
                if let Some(url) = self.fields.last().and_then(|f| hyperlink(&f.instruction)) {
                    self.state.link = Some(url);
                }
            }
            b"b" => self.state.bold = on,
            b"i" => self.state.italic = on,
            b"strike" | b"striked" => self.state.strike = on,
            b"v" => self.state.hidden = on,
            b"plain" => {
                let st = &mut self.state;
                (st.bold, st.italic, st.strike, st.hidden) = (false, false, false, false);
                st.font = None;
            }
            b"f" => self.state.font = param,
            b"uc" => {
                self.state.uc = param
                    .and_then(|p| u32::try_from(p).ok())
                    .unwrap_or(1)
                    .min(16)
            }
            b"u" => self.unicode(param),
            // Word writes a list item's marker group before its `\pard`: the marker stays.
            b"pard" => {
                let list = self.para.list.take();
                self.para = Para {
                    list,
                    ..Para::default()
                };
            }
            b"s" => self.para.style = param,
            b"outlinelevel" => self.para.outline = param,
            b"intbl" => self.para.in_table = true,
            b"trowd" => self.row_header = false,
            b"trhdr" => self.row_header = true,
            b"par" | b"sect" | b"page" => self.end_paragraph(),
            b"line" => self.emit("\n"),
            b"cell" | b"nestcell" => self.end_cell(),
            b"row" | b"nestrow" => self.end_row(),
            _ => {
                if let Some(text) = special_char(name) {
                    self.emit(text);
                }
            }
        }
    }

    fn start_dest(&mut self, dest: Dest) {
        self.set_dest(dest);
        match dest {
            Dest::FontTable => self.font_def = None,
            Dest::StyleSheet => self.style_def = None,
            Dest::ListMarker => self.marker_text.clear(),
            Dest::Picture => {
                self.picture = Some((self.stack.len(), Picture::default()));
            }
            _ => {}
        }
    }

    fn unicode(&mut self, param: Option<i32>) {
        let Some(p) = param else { return };
        let code = if p < 0 { p + 65_536 } else { p };
        let c = u32::try_from(code)
            .ok()
            .and_then(char::from_u32)
            .unwrap_or('\u{FFFD}');
        self.emit(&c.to_string());
        self.skip = self.state.uc;
    }

    fn finish_picture(&mut self) {
        let Some((_, p)) = self.picture.take() else {
            return;
        };
        let Some((start, end)) = p.data.filter(|(s, e)| e > s) else {
            return;
        };
        self.pictures.push((start, end));
        if self.picture_count >= MAX_PICTURES {
            self.truncated = true;
            return;
        }
        self.picture_count += 1;
        let kind = if p.kind.is_empty() { "other" } else { p.kind };
        let (width, height) = p.size();
        self.images.push(MdImage {
            alt: "Picture".into(),
            url: format!(
                "embedded:{kind}:{}:{start}:{}",
                if p.bin { "bin" } else { "hex" },
                end - start
            ),
            width,
            height,
            ..MdImage::default()
        });
    }

    fn heading_level(&self) -> Option<u8> {
        if let Some(level) = self
            .para
            .style
            .and_then(|s| self.styles.get(&s))
            .and_then(Style::heading)
        {
            return Some(level);
        }
        self.para
            .outline
            .and_then(|o| u8::try_from(o).ok())
            .filter(|o| *o < 6)
            .map(|o| o + 1)
    }

    fn take_runs(&mut self) -> Vec<Inline> {
        let mut runs = std::mem::take(&mut self.runs);
        // Trailing line breaks and spaces of a paragraph carry nothing.
        while let Some(last) = runs.last_mut() {
            let trimmed = last.text.trim_end().len();
            last.text.truncate(trimmed);
            if last.text.is_empty() {
                runs.pop();
            } else {
                break;
            }
        }
        runs
    }

    fn push_block(&mut self, block: MdBlock) {
        if self.blocks.len() >= MAX_BLOCKS {
            self.stop();
            return;
        }
        self.blocks.push(block);
    }

    fn end_paragraph(&mut self) {
        if self.para.in_table {
            // A paragraph break inside a table cell stays in the cell.
            self.emit("\n");
            return;
        }
        self.flush_table();
        let runs = self.take_runs();
        let images = std::mem::take(&mut self.images);
        let list = self.para.list.take();
        if !runs.is_empty() {
            if let Some(marker) = list {
                let item = ListItem {
                    checked: None,
                    blocks: vec![MdBlock::Para(runs)],
                };
                let start = (marker == Marker::Number).then_some(1);
                match self.blocks.last_mut() {
                    Some(MdBlock::List { start: s, items }) if *s == start => items.push(item),
                    _ => self.push_block(MdBlock::List {
                        start,
                        items: vec![item],
                    }),
                }
            } else if let Some(level) = self.heading_level() {
                self.push_block(MdBlock::Heading(level, runs));
            } else {
                self.push_block(MdBlock::Para(runs));
            }
        }
        if !images.is_empty() {
            self.push_block(MdBlock::Images(images));
        }
    }

    fn end_cell(&mut self) {
        if self.cells >= MAX_CELLS {
            self.truncated = true;
            self.runs.clear();
            self.images.clear();
            return;
        }
        self.cells += 1;
        let runs = self.take_runs();
        let images = std::mem::take(&mut self.images);
        if self.row.cells.len() < MAX_COLUMNS {
            self.row.cells.push(runs);
            self.row.images.push(images);
        }
        self.para.list = None;
    }

    fn end_row(&mut self) {
        let mut row = std::mem::replace(
            &mut self.row,
            Row {
                cells: Vec::new(),
                images: Vec::new(),
                header: false,
            },
        );
        row.header = self.row_header;
        if !row.cells.is_empty() {
            self.rows.push(row);
        }
        self.para.in_table = false;
    }

    fn flush_table(&mut self) {
        if !self.row.cells.is_empty() {
            self.end_row();
        }
        if self.rows.is_empty() {
            return;
        }
        let rows = std::mem::take(&mut self.rows);
        let columns = rows.iter().map(|r| r.cells.len()).max().unwrap_or(0);
        let headed = rows.first().is_some_and(|r| r.header);
        let mut header = Vec::new();
        let mut body = Vec::new();
        let mut images = Vec::new();
        for (n, mut row) in rows.into_iter().enumerate() {
            row.cells.resize_with(columns, Vec::new);
            row.images.resize_with(columns, Vec::new);
            if n == 0 && headed {
                header = row.cells;
                images.push(row.images);
            } else {
                if n == 0 {
                    images.push(Vec::new());
                }
                body.push(row.cells);
                images.push(row.images);
            }
        }
        self.push_block(MdBlock::Table(Table {
            alignments: vec![Alignment::Left; columns],
            header,
            rows: body,
            images,
            headerless: !headed,
        }));
    }

    fn finish(&mut self) {
        self.flush_bytes();
        let was_table = self.para.in_table || !self.row.cells.is_empty();
        if was_table {
            self.end_cell_if_open();
        }
        self.para.in_table = false;
        self.end_paragraph();
        self.flush_table();
    }

    /// Text after the last `\cell` of a document that ends mid-row.
    fn end_cell_if_open(&mut self) {
        if !self.runs.is_empty() || !self.images.is_empty() {
            self.end_cell();
        }
    }
}

/// The URL of a `HYPERLINK "url"` field instruction (not `\l` bookmarks inside the file).
fn hyperlink(instruction: &str) -> Option<String> {
    let rest = instruction.trim_start();
    let rest = rest
        .get(..9)
        .filter(|w| w.eq_ignore_ascii_case("HYPERLINK"))
        .and_then(|_| rest.get(9..))?;
    let mut url = None;
    let mut words = rest.split('"');
    let before = words.next().unwrap_or_default();
    if before.contains("\\l") {
        return None;
    }
    if let Some(quoted) = words.next() {
        url = Some(quoted.trim().to_string());
    }
    let url = url.or_else(|| rest.split_whitespace().next().map(str::to_string))?;
    (!url.is_empty() && url.len() <= MAX_FIELD).then_some(url)
}

/// Characters named by control words.
fn special_char(name: &[u8]) -> Option<&'static str> {
    Some(match name {
        b"tab" => "    ",
        b"emdash" => "—",
        b"endash" => "–",
        b"bullet" => "•",
        b"lquote" => "‘",
        b"rquote" => "’",
        b"ldblquote" => "“",
        b"rdblquote" => "”",
        b"emspace" | b"enspace" | b"qmspace" => " ",
        _ => return None,
    })
}

/// `\fcharsetN` to a code page.
fn charset_encoding(charset: i32) -> Option<&'static Encoding> {
    Some(match charset {
        0 => encoding_rs::WINDOWS_1252,
        77 => encoding_rs::MACINTOSH,
        128 => encoding_rs::SHIFT_JIS,
        129 | 130 => encoding_rs::EUC_KR,
        134 => encoding_rs::GBK,
        136 => encoding_rs::BIG5,
        161 => encoding_rs::WINDOWS_1253,
        162 => encoding_rs::WINDOWS_1254,
        163 => encoding_rs::WINDOWS_1258,
        177 => encoding_rs::WINDOWS_1255,
        178 => encoding_rs::WINDOWS_1256,
        186 => encoding_rs::WINDOWS_1257,
        204 => encoding_rs::WINDOWS_1251,
        222 => encoding_rs::WINDOWS_874,
        238 => encoding_rs::WINDOWS_1250,
        _ => return None,
    })
}

/// `\ansicpgN` to a code page.
fn codepage_encoding(cp: i32) -> Option<&'static Encoding> {
    Some(match cp {
        874 => encoding_rs::WINDOWS_874,
        932 => encoding_rs::SHIFT_JIS,
        936 => encoding_rs::GBK,
        949 => encoding_rs::EUC_KR,
        950 => encoding_rs::BIG5,
        1250 => encoding_rs::WINDOWS_1250,
        1251 => encoding_rs::WINDOWS_1251,
        1252 => encoding_rs::WINDOWS_1252,
        1253 => encoding_rs::WINDOWS_1253,
        1254 => encoding_rs::WINDOWS_1254,
        1255 => encoding_rs::WINDOWS_1255,
        1256 => encoding_rs::WINDOWS_1256,
        1257 => encoding_rs::WINDOWS_1257,
        1258 => encoding_rs::WINDOWS_1258,
        10000 => encoding_rs::MACINTOSH,
        65001 => encoding_rs::UTF_8,
        _ => return None,
    })
}

/// A byte of the Symbol font (or Wingdings) as Unicode, where a mapping exists.
fn symbol_char(b: u8, wingdings: bool) -> char {
    if wingdings {
        return match b {
            0x9F | 0x6C => '●',
            0xA7 | 0x6E => '▪',
            0xD8 => '➢',
            0xFC => '✓',
            0xFB => '✗',
            0x20 => ' ',
            _ => '•',
        };
    }
    const GREEK_UPPER: &str = "ΑΒΧΔΕΦΓΗΙϑΚΛΜΝΟΠΘΡΣΤΥςΩΞΨΖ";
    const GREEK_LOWER: &str = "αβχδεφγηιϕκλμνοπθρστυϖωξψζ";
    match b {
        b'A'..=b'Z' => GREEK_UPPER
            .chars()
            .nth(usize::from(b - b'A'))
            .unwrap_or('?'),
        b'a'..=b'z' => GREEK_LOWER
            .chars()
            .nth(usize::from(b - b'a'))
            .unwrap_or('?'),
        0x20..=0x40 | 0x5B..=0x60 | 0x7B..=0x7E => b as char,
        0xA3 => '≤',
        0xA5 => '∞',
        0xAC => '←',
        0xAD => '↑',
        0xAE => '→',
        0xAF => '↓',
        0xB0 => '°',
        0xB1 => '±',
        0xB3 => '≥',
        0xB4 => '×',
        0xB7 => '•',
        0xB8 => '÷',
        0xB9 => '≠',
        0xBB => '≈',
        0xD6 => '√',
        0xD7 => '⋅',
        0xE5 => '∑',
        0xF2 => '∫',
        _ => '?',
    }
}

#[cfg(test)]
mod tests;
