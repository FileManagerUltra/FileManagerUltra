use super::*;
use crate::markdown::plain_text;

fn fixture(name: &str) -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/rtf")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

fn read(src: &[u8]) -> MdDoc {
    parse(src, &Limits::default(), src.len() as u64, false)
}

fn runs(block: &MdBlock) -> &[Inline] {
    match block {
        MdBlock::Para(r) | MdBlock::Heading(_, r) => r,
        other => panic!("not text: {other:?}"),
    }
}

#[test]
fn headers_are_recognised_after_a_bom_only() {
    assert!(is_rtf(b"{\\rtf1\\ansi"));
    assert!(is_rtf(b"\xEF\xBB\xBF{\\rtf1"));
    assert!(!is_rtf(b"  {\\rtf1"));
    assert!(!is_rtf(b"{\\rt"));
}

#[test]
fn a_word_letter_reads_as_headings_paragraphs_lists_a_table_and_a_link() {
    let doc = read(&fixture("letter.rtf"));
    assert!(!doc.truncated);
    let text = plain_text(&doc.blocks);
    assert_eq!(
        plain_text(&doc.blocks[..1]),
        "Page header of every page",
        "a plain \\header shows"
    );
    for hidden in [
        "Secret Operator",
        "Times New Roman",
        "hidden comment",
        "Normal;",
    ] {
        assert!(!text.contains(hidden), "{hidden} leaked: {text}");
    }
    assert!(
        matches!(&doc.blocks[1], MdBlock::Heading(1, r) if r[0].text == "Appointment confirmation")
    );
    assert!(
        doc.blocks
            .iter()
            .any(|b| matches!(b, MdBlock::Heading(2, r) if r[0].text == "What to bring")),
        "outline level heading"
    );
    let para = doc
        .blocks
        .iter()
        .map(|b| match b {
            MdBlock::Para(r) => r.as_slice(),
            _ => &[],
        })
        .find(|r| r.iter().any(|i| i.text.contains("confirm")))
        .expect("paragraph");
    assert!(para.iter().any(|i| i.bold && i.text == "Tuesday 12 March"));
    assert!(para.iter().any(|i| i.italic && i.text == "10:30"));
    assert!(para.iter().any(|i| i.strike && i.text == "Main Street 1"));

    let list = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            MdBlock::List { start: None, items } => Some(items),
            _ => None,
        })
        .expect("bulleted list");
    assert_eq!(list.len(), 2);
    assert!(text.contains("• Your passport"), "{text}");

    let table = doc
        .blocks
        .iter()
        .find_map(|b| match b {
            MdBlock::Table(t) => Some(t),
            _ => None,
        })
        .expect("table");
    assert!(!table.headerless);
    assert_eq!(table.header[0][0].text, "Item");
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[1][1][0].text, "EUR 650,00");
    assert_eq!(table.images.len(), 3);

    let link = doc
        .blocks
        .iter()
        .flat_map(|b| match b {
            MdBlock::Para(r) => r.as_slice(),
            _ => &[],
        })
        .find(|i| i.link.is_some())
        .expect("link");
    assert_eq!(link.text, "example.org/appointments");
    assert_eq!(
        link.link.as_deref(),
        Some("https://example.org/appointments")
    );
    assert!(text.contains("Café €5 “quoted”— done"), "{text}");
    assert!(text.contains("Polish: Żółw Ń"), "{text}");
}

#[test]
fn code_pages_per_font_and_unicode_skips() {
    let doc = read(&fixture("codepages.rtf"));
    let lines: Vec<String> = doc
        .blocks
        .iter()
        .map(|b| runs(b).iter().map(|i| i.text.as_str()).collect())
        .collect();
    assert_eq!(lines[0], "Licencja: Żółta ść");
    assert_eq!(lines[1], "Привет");
    assert_eq!(lines[2], "αβγ");
    assert_eq!(lines[3], "€€ end");
    // A double-byte code page (kept out of the fixture: the snapshot fonts have no CJK).
    let jp = read(b"{\\rtf1{\\fonttbl{\\f3\\fcharset128 MS Mincho;}}\\f3 \\'93\\'fa\\'96\\'7b}");
    assert_eq!(plain_text(&jp.blocks), "日本");
}

#[test]
fn spec_examples_decode() {
    let doc = read(b"{\\rtf1{\\fonttbl{\\f0\\fcharset238 A;}}\\f0 \\'af\\'d1 \\uc1\\u8364?}");
    assert_eq!(plain_text(&doc.blocks), "ŻŃ €");
    let neg = read(b"{\\rtf1 \\u-3913?}");
    assert_eq!(plain_text(&neg.blocks), "\u{F0B7}");
}

#[test]
fn pictures_become_embedded_images_with_their_data_range() {
    let src = fixture("picture.rtf");
    let doc = read(&src);
    let images: Vec<&MdImage> = doc
        .blocks
        .iter()
        .flat_map(|b| match b {
            MdBlock::Images(i) => i.as_slice(),
            _ => &[],
        })
        .collect();
    // The bitmap metafile, the vector one and the object's result; the object data never.
    assert_eq!(images.len(), 3, "{:?}", doc.blocks);
    let first = images[0];
    assert_eq!((first.width, first.height), (Some(16), Some(12)));
    let parts: Vec<&str> = first.url.split(':').collect();
    assert_eq!(parts[..3], ["embedded", "wmf", "hex"]);
    let (start, len): (usize, usize) = (
        parts[3].parse().expect("start"),
        parts[4].parse().expect("len"),
    );
    let data = pict::decode_data(&src[start..start + len], true, 1 << 20).expect("hex");
    let png = pict::to_image("wmf", data).expect("bitmap");
    let img = image::load_from_memory(&png).expect("decodes");
    assert_eq!((img.width(), img.height()), (16, 12));

    let vector = images[1].url.split(':').collect::<Vec<_>>();
    let (start, len): (usize, usize) =
        (vector[3].parse().expect("s"), vector[4].parse().expect("l"));
    let data = pict::decode_data(&src[start..start + len], true, 1 << 20).expect("hex");
    assert_eq!(
        pict::to_image("wmf", data),
        Err(pict::VECTOR_ONLY.to_string())
    );

    let text = plain_text(&doc.blocks);
    assert!(
        text.contains("Linked picture") && !text.contains("tracker"),
        "{text}"
    );
    assert!(!text.contains("Excel"), "{text}");

    let source: String = doc
        .source
        .lines
        .iter()
        .flatten()
        .map(|s| s.text.as_str())
        .collect();
    assert!(source.contains("[picture: 1 KiB]"), "{source}");
    assert!(
        !source.contains("0000000000000000"),
        "picture hex stays out of the source view"
    );
}

#[test]
fn binary_picture_data_is_a_range_too() {
    let mut src = b"{\\rtf1{\\pict\\pngblip\\picwgoal150\\pichgoal150\\bin4 ".to_vec();
    src.extend_from_slice(&[0x89, b'P', b'N', b'G']);
    src.extend_from_slice(b"}}");
    let doc = read(&src);
    let MdBlock::Images(images) = &doc.blocks[0] else {
        panic!("{:?}", doc.blocks)
    };
    assert_eq!(
        images[0].url,
        format!("embedded:png:bin:{}:4", src.len() - 6)
    );
    assert_eq!(images[0].width, Some(10));
}

#[test]
fn hostile_documents_are_bounded_and_never_panic() {
    // 100 000 nested groups: stops at the depth limit, truncated.
    let mut deep = b"{\\rtf1 start ".to_vec();
    deep.extend(std::iter::repeat_n(b'{', 100_000));
    deep.extend_from_slice(b"inner");
    let doc = read(&deep);
    assert!(doc.truncated);
    assert!(plain_text(&doc.blocks).contains("start"));

    // Never closed, broken escapes, a \bin past the end, absurd parameters and words.
    for src in [
        &b"{\\rtf1 open forever \\b bold"[..],
        b"{\\rtf1 \\'zz \\'4 \\u99999999999? end}",
        b"{\\rtf1 {\\pict\\pngblip\\bin999999999 abc}}",
        b"{\\rtf1 \\abcdefghijklmnopqrstuvwxyzabcdefghijklmnop text}",
        b"{\\rtf1 \\uc-5\\u65 A\\u-99999 \\fs99999999999999999999 x}",
        b"}}}{\\rtf1 x}",
        b"{\\rtf1 \\cell\\cell\\row\\row\\intbl\\par\\trhdr\\row}",
        b"{\\rtf1 {\\listtext {\\listtext 1.}}{\\field{\\fldrslt {\\field}}}\\",
        b"",
    ] {
        let _ = read(src);
    }
    let doc = read(b"{\\rtf1 open forever \\b bold");
    assert!(plain_text(&doc.blocks).contains("open forever bold"));

    // Random and truncated input.
    let letter = fixture("letter.rtf");
    for cut in (0..letter.len()).step_by(37) {
        let _ = read(&letter[..cut]);
    }
    let mut seed = 0x2545_F491_4F6C_DD1Du64;
    for _ in 0..300 {
        let mut buf = Vec::new();
        for _ in 0..400 {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            let alphabet = b"{}\\'*0123456789abcdefuparbintblcellrowpict -";
            buf.push(alphabet[(seed % alphabet.len() as u64) as usize]);
        }
        let _ = read(&buf);
    }
}

#[test]
fn many_blocks_and_pictures_stop_at_their_limits() {
    let mut src = b"{\\rtf1 ".to_vec();
    for _ in 0..(MAX_BLOCKS + 10) {
        src.extend_from_slice(b"p\\par ");
    }
    src.push(b'}');
    let doc = read(&src);
    assert!(doc.truncated);
    assert_eq!(doc.blocks.len(), MAX_BLOCKS);

    let mut src = b"{\\rtf1 ".to_vec();
    for _ in 0..(MAX_PICTURES + 5) {
        src.extend_from_slice(b"{\\pict\\pngblip 00}");
    }
    src.push(b'}');
    let doc = read(&src);
    assert!(doc.truncated);
    let count: usize = doc
        .blocks
        .iter()
        .map(|b| match b {
            MdBlock::Images(i) => i.len(),
            _ => 0,
        })
        .sum();
    assert_eq!(count, MAX_PICTURES);
}

#[test]
fn hyperlink_instructions() {
    assert_eq!(
        hyperlink(" HYPERLINK \"https://a.example/x\" "),
        Some("https://a.example/x".into())
    );
    assert_eq!(
        hyperlink("HYPERLINK https://b.example"),
        Some("https://b.example".into())
    );
    assert_eq!(hyperlink("HYPERLINK \\l \"_Toc1\""), None);
    assert_eq!(hyperlink("INCLUDEPICTURE \"https://x\""), None);
    assert_eq!(hyperlink("HYPER"), None);
}

#[test]
fn a_name_that_says_rtf_is_believed_only_with_the_header() {
    use crate::sniff::{Kind, configured};
    let letter = fixture("letter.rtf");
    assert_eq!(
        configured("Letter.rtf", &letter, Some(Kind::Rtf)),
        Kind::Rtf
    );
    assert_eq!(
        configured("anything.doc", &letter, None),
        Kind::Rtf,
        "content says RTF"
    );
    let readme = fixture("Readme.rtf");
    assert!(matches!(
        configured("Readme.rtf", &readme, Some(Kind::Rtf)),
        Kind::Text(_)
    ));
}

#[test]
fn field_codes_show_only_their_result_and_load_nothing() {
    let doc = read(
        b"{\\rtf1 {\\field{\\*\\fldinst INCLUDETEXT \"C:\\\\\\\\secret.txt\"}{\\fldrslt shown result}}\\par \
          {\\field{\\*\\fldinst DDEAUTO Excel \"C:\\\\\\\\x.xls\" A1}{\\fldrslt dde result}}\\par \
          {\\field{\\*\\fldinst INCLUDEPICTURE \"https://example.org/t.png\" \\\\d}{\\fldrslt}}\\par \
          {\\object\\objemb{\\*\\objdata 01050000}{\\result object result}}\\par}",
    );
    let text = plain_text(&doc.blocks);
    assert!(
        text.contains("shown result")
            && text.contains("dde result")
            && text.contains("object result"),
        "{text}"
    );
    for leaked in ["secret", "Excel", "example.org", "0105"] {
        assert!(!text.contains(leaked), "{leaked}: {text}");
    }
    let has_links_or_images = doc.blocks.iter().any(|b| match b {
        MdBlock::Images(_) => true,
        MdBlock::Para(r) => r.iter().any(|i| i.link.is_some()),
        _ => false,
    });
    assert!(
        !has_links_or_images,
        "no field but HYPERLINK makes a link or picture"
    );
}

fn tables(doc: &MdDoc) -> Vec<&Table> {
    doc.blocks
        .iter()
        .filter_map(|b| match b {
            MdBlock::Table(t) => Some(t),
            _ => None,
        })
        .collect()
}

fn cell_text(cell: &[Inline]) -> String {
    cell.iter().map(|i| i.text.as_str()).collect()
}

#[test]
fn the_first_page_header_and_footer_frame_the_body() {
    let doc = read(&fixture("layout.rtf"));
    let text = plain_text(&doc.blocks);
    for other in [
        "page two onwards",
        "Footer of later pages",
        "Second section header",
    ] {
        assert!(!text.contains(other), "{other}: {text}");
    }
    let MdBlock::Table(letterhead) = &doc.blocks[0] else {
        panic!("letterhead first: {:?}", doc.blocks[0])
    };
    assert_eq!(
        cell_text(&letterhead.rows[0][1]),
        "Example Bank Town and Country"
    );
    let n = doc.blocks.len();
    assert!(matches!(doc.blocks[n - 2], MdBlock::Rule));
    assert!(plain_text(&doc.blocks[n - 1..]).contains("registered in Example Town"));
    assert!(text.find("Second section.") < text.find("registered"));
}

#[test]
fn layout_tables_keep_their_columns_merges_alignment_and_borders() {
    let doc = read(&fixture("layout.rtf"));
    let all = tables(&doc);
    let letter = all
        .iter()
        .find(|t| {
            t.rows
                .first()
                .is_some_and(|r| cell_text(&r[0]) == "Post address")
        })
        .expect("layout table");
    let grid = letter.grid.as_ref().expect("grid");
    // Edges -1418, 0, 3969, 5783, 5812, 9015, 9072 twips.
    assert_eq!(grid.widths, [95, 265, 121, 2, 214, 4]);
    assert!(letter.headerless);
    let row = |n: usize| &grid.cells[n + 1];
    let address = row(0)[1];
    assert_eq!((address.col, address.cols, address.rows), (1, 1, 3));
    assert_eq!(
        (row(0)[0].rows, row(0)[0].align, row(0)[0].border),
        (3, Alignment::Right, false)
    );
    assert_eq!(row(1)[0].rows, 0, "covered by the label above");
    assert_eq!(row(2)[1].rows, 0);
    assert_eq!(
        (row(1)[2].col, row(1)[2].cols),
        (2, 2),
        "Visit spans the sliver column"
    );
    let date = row(3)[1];
    assert_eq!((date.col, date.cols), (1, 4));
    assert_eq!(
        cell_text(&letter.rows[3][0]),
        "Date",
        "leading empty paragraphs dropped"
    );
    assert!(cell_text(&letter.rows[0][1]).contains("\n\nMr. A. Example\nExample Street 8"));
    assert_eq!(
        cell_text(&letter.rows[2][3]),
        "010-1234567\ninfo@example.org"
    );

    let boxed = all
        .iter()
        .find(|t| t.rows.first().is_some_and(|r| cell_text(&r[0]) == "Advice"))
        .expect("bordered table");
    let grid = boxed.grid.as_ref().expect("grid");
    assert_eq!(grid.widths, [200, 200]);
    assert!(grid.cells[1].iter().all(|c| c.border && c.rows == 1));
}
