// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Less common layout paths (presentational attributes, lists, flex, table sizing, pixel snapping, groups kept
//! together, rows taller than a page, images), checked against what ends up in the PDF.
use leanpdf::{render, Options};

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Every page content stream, inflated, one string per page.
fn pages(pdf: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = pdf;
    while let Some(i) = find(rest, b"stream\n") {
        let body = &rest[i + 7..];
        let end = find(body, b"endstream").unwrap();
        let data = body[..end].strip_suffix(b"\n").unwrap_or(&body[..end]);
        if let Ok(content) = miniz_oxide::inflate::decompress_to_vec_zlib(data) {
            let text = String::from_utf8_lossy(&content).into_owned();
            if text.contains(" Tm") || text.contains(" re") || text.contains(" l\n") || text.contains(" Do") {
                out.push(text);
            }
        }
        rest = &body[end + 9..];
    }
    out
}

/// Every text object: (page, x, y, string), in drawing order, in PDF points.
fn texts(pdf: &[u8]) -> Vec<(usize, f32, f32, String)> {
    let mut out = Vec::new();
    for (p, page) in pages(pdf).iter().enumerate() {
        let mut at = (0.0, 0.0);
        for line in page.lines() {
            if line.ends_with(" Tm") {
                let v: Vec<f32> = line.split_whitespace().filter_map(|t| t.parse().ok()).collect();
                at = (v[4], v[5]);
            } else if line.ends_with(") Tj") {
                let s = &line[line.find('(').unwrap() + 1..line.len() - 4];
                out.push((p, at.0, at.1, s.replace("\\(", "(").replace("\\)", ")")));
            } else if line.ends_with("> Tj") {
                // a hex string: one character per byte
                let hex = &line[1..line.len() - 4];
                let bytes = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap());
                out.push((p, at.0, at.1, bytes.map(char::from).collect()));
            }
        }
    }
    out
}

fn text<'a>(t: &'a [(usize, f32, f32, String)], s: &str) -> &'a (usize, f32, f32, String) {
    t.iter().find(|t| t.3 == s).unwrap_or_else(|| panic!("{s:?} not drawn: {t:?}"))
}

/// The PDF fill operator for an sRGB colour, as the renderer writes it.
fn fill(r: u8, g: u8, b: u8) -> String {
    format!("{} {} {} rg", r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

fn pdf(html: &str) -> Vec<u8> {
    render(html, &Options::default()).unwrap()
}

fn all_pages(html: &str) -> String {
    pages(&pdf(html)).join("\n")
}

/// The PDF line-drawing segments (x1, y1, x2, y2) of one page.
fn segments(page: &str) -> Vec<(f32, f32, f32, f32)> {
    let mut out = Vec::new();
    let mut from = None;
    for line in page.lines() {
        let v: Vec<f32> = line.split_whitespace().filter_map(|t| t.parse().ok()).collect();
        if line.ends_with(" m") {
            from = Some((v[0], v[1]));
        } else if line.ends_with(" l") {
            let (x1, y1) = from.take().unwrap();
            out.push((x1, y1, v[0], v[1]));
        }
    }
    out
}

#[test]
fn presentational_attributes() {
    let page = all_pages(
        "<table border=1 cellpadding=10 bgcolor='#00ff00'><tr bgcolor=Red><td valign=TOP>a<br>b<br>c</td>\
         <td valign=bottom bgcolor=nonsense>x</td></tr></table><font color=navy>navy</font>\
         <font color=bogus>plain</font><div align=CENTER>mid</div><div align=right>end</div><div align=justify>j</div>",
    );
    for (r, g, b) in [(0, 255, 0), (255, 0, 0), (0, 0, 128)] {
        assert!(page.contains(&fill(r, g, b)), "{}: {page}", fill(r, g, b));
    }
    // border=1: every cell gets a border (four lines each, plus the table's own)
    assert!(segments(&page).len() >= 8, "{page}");
    let out = pdf("<table border=1 cellpadding=10><tr><td valign=top>a<br>b<br>c</td><td valign=bottom>x</td>\
                   </tr></table><div align=center>mid</div><div align=right>end</div><div align=justify>j</div>");
    let t = texts(&out);
    // valign=bottom puts x level with the last line of the other cell; cellpadding moves text in by 10px
    assert!((text(&t, "x").2 - text(&t, "c").2).abs() < 0.01, "{t:?}");
    let o = Options::default();
    assert!(text(&t, "a").1 > o.margin + 10.0 * 0.75, "{t:?}");
    let content_w = o.page_width - 2.0 * o.margin;
    assert!((text(&t, "mid").1 - (o.margin + content_w / 2.0)).abs() < 20.0, "{t:?}");
    assert!(text(&t, "end").1 > o.margin + content_w * 0.9, "{t:?}");
    assert!(text(&t, "j").1 < o.margin + 20.0, "{t:?}");
}

#[test]
fn width_attributes() {
    let x_of = |html: &str, s: &str| text(&texts(&pdf(html)), s).1;
    // width=100 (px) and width=50% on the first column: the second column starts there
    let px = x_of("<table style='border-collapse:collapse'><tr><td width=100>a</td><td>b</td></tr></table>", "b");
    let px2 = x_of("<table><tr><td width='100px;'>a</td><td>b</td></tr></table>", "b");
    assert!((px - px2).abs() < 0.01 && px > 100.0 * 0.75, "{px} {px2}");
    let pct = x_of("<table style='width:100%'><tr><td width=50%>a</td><td>b</td></tr></table>", "b");
    let o = Options::default();
    // the column edge, then the cell's 1px padding
    assert!((pct - (o.margin + (o.page_width - 2.0 * o.margin) / 2.0 + 0.75)).abs() < 0.01, "{pct}");
    // a width attribute that is not a number is ignored, and CSS wins over the attribute
    let junk = x_of("<table><tr><td width=wide>a</td><td>b</td></tr></table>", "b");
    let none = x_of("<table><tr><td>a</td><td>b</td></tr></table>", "b");
    let css = x_of("<table><tr><td width=300 style='width:100px'>a</td><td>b</td></tr></table>", "b");
    assert!((junk - none).abs() < 0.01 && (junk - px).abs() > 1.0 && (css - px).abs() < 0.01, "{junk} {css} {px}");
}

#[test]
fn list_numbering_and_markers() {
    let t = texts(&pdf("<ol start=5><li>five<li value=10>ten<li>eleven</ol>\
         <ol style='list-style-type:lower-alpha'><li>a1<li>a2</ol>\
         <ul style='list-style:square'><li><table><tr><td>in table</td></tr></table></ul>\
         <li>loose item"));
    let all: Vec<&str> = t.iter().map(|t| t.3.as_str()).collect();
    for want in ["5.", "10.", "11.", "a.", "b.", "in table", "loose item"] {
        assert!(all.contains(&want), "missing {want}: {all:?}");
    }
    // a bullet (WinAnsi 0x95) for the item holding a table and for the item outside any list
    assert_eq!(all.iter().filter(|t| **t == "\u{95}").count(), 2, "{all:?}");
    // a marker sits left of its item, on the same baseline
    let (m, i) = (text(&t, "10."), text(&t, "ten"));
    assert!(m.1 < i.1 && (m.2 - i.2).abs() < 0.01, "{t:?}");
    // the item holding only a table gets its bullet at its top, left of the table's text
    let bullet = text(&t, "\u{95}");
    let cell = text(&t, "in table");
    assert!(bullet.1 < cell.1 && bullet.2 >= cell.2 - 1.0, "{bullet:?} {cell:?}");
}

#[test]
fn auto_margins_centre_a_block_with_a_width() {
    let o = Options::default();
    let t =
        texts(&pdf("<div style='width:200px;margin:0 auto'>c</div><div style='width:200px;margin-left:auto'>l</div>"));
    let content_w = (o.page_width - 2.0 * o.margin) / 0.75;
    let want = o.margin + (content_w - 200.0) / 2.0 * 0.75;
    assert!((text(&t, "c").1 - want).abs() < 0.1, "{t:?} want {want}");
    // only one side auto: not centred
    assert!((text(&t, "l").1 - o.margin).abs() < 0.01, "{t:?}");
}

#[test]
fn inline_images_sit_on_the_line_with_space_around_them() {
    let png = {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 2, 2);
        enc.set_color(png::ColorType::Rgb);
        enc.write_header().unwrap().write_image_data(&[200; 12]).unwrap();
        out
    };
    let mut o = Options::default();
    o.images.insert("a.png".into(), png);
    let out = render("<p>before <img src=a.png width=40> after <img src=missing.png width=30></p>", &o).unwrap();
    let page = &pages(&out)[0];
    // one image drawn (the missing one only takes room), 40 px wide and as tall as its shape: 30 x 30 pt
    assert_eq!(page.matches(" Do").count(), 1, "{page}");
    assert!(page.contains("30 0 0 30 "), "{page}");
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("/FlateDecode") && s.contains("/DeviceRGB") && s.contains("/Width 2"));
    let t = texts(&out);
    // "after" is past the image and a space on either side of it
    assert!(text(&t, "after").1 - text(&t, "before").1 > 40.0 * 0.75 + 4.0, "{t:?}");
    // a PNG that cannot be read is an error naming it
    o.images.insert("bad.png".into(), b"not a png".to_vec());
    assert_eq!(render("x", &o).unwrap_err(), leanpdf::Error::BadImage("bad.png".into()));
}

#[test]
fn grey_and_cmyk_jpegs() {
    let jpeg = |components: u8| {
        let mut d = vec![0xFF, 0xD8, 0xFF, 0xFF, 0xC0, 0x00, 8 + 3 * components, 0x08, 0x00, 0x10, 0x00, 0x20];
        d.push(components);
        for c in 0..components {
            d.extend_from_slice(&[c + 1, 0x11, 0]);
        }
        d.extend_from_slice(&[0xFF, 0xD9]);
        d
    };
    let mut o = Options::default();
    o.images.insert("g.jpg".into(), jpeg(1));
    o.images.insert("k.jpg".into(), jpeg(4));
    let s = String::from_utf8_lossy(&render("<img src=g.jpg><img src=k.jpg>", &o).unwrap()).into_owned();
    assert!(s.contains("/DeviceGray") && s.contains("/DeviceCMYK"), "{s}");
    // Adobe CMYK JPEGs are stored inverted
    assert!(s.contains("/Decode [1 0 1 0 1 0 1 0]"), "{s}");
}

#[test]
fn flex_rows() {
    let o = Options::default();
    let content_w = (o.page_width - 2.0 * o.margin) / 0.75;
    // gap: items with widths that overflow are shrunk in proportion so they and the gaps fit
    let t = texts(&pdf(&format!(
        "<div style='display:flex;gap:20px'><div style='width:{w}px;padding:0 5px'>A</div><div style='display:none'>H</div>\
         <div style='width:{w}px;border:1px solid'>B</div></div>",
        w = content_w
    )));
    assert!(t.iter().all(|t| t.3 != "H"));
    let (a, b) = (text(&t, "A"), text(&t, "B"));
    assert!(b.1 < o.margin + content_w * 0.75 && b.1 > a.1, "{t:?}");
    // items that fit are not shrunk; an item without a width means no shrinking at all
    let t = texts(&pdf("<div style='display:flex;column-gap:10px'><div style='width:100px'>A</div><div>B</div></div>"));
    assert!(((text(&t, "B").1 - text(&t, "A").1) / 0.75 - 110.0).abs() < 0.1, "{t:?}");
    // text directly in the container is an item as wide as its text, with the gap around it
    let t = texts(&pdf("<div style='display:flex;gap:10px'>lead text<div style='width:50px'>item</div>tail end</div>"));
    let (lead, item, tail) = (text(&t, "lead text"), text(&t, "item"), text(&t, "tail end"));
    assert!(lead.2 == item.2 && item.2 == tail.2, "{t:?}");
    assert!(((tail.1 - item.1) / 0.75 - 60.0).abs() < 0.1 && item.1 - lead.1 > 10.0 * 0.75, "{t:?}");
    // an empty flex container takes no room
    let t = texts(&pdf("<div style='display:flex;gap:4px'></div><p style='margin:0'>after</p>"));
    assert_eq!(t.len(), 1);
}

#[test]
fn table_columns_are_sized_from_their_content() {
    let o = Options::default();
    let left = o.margin + 0.75; // a cell's 1px padding
                                // narrow content: each column as wide as its widest line, spare room shared in proportion
    let t = texts(&pdf("<table style='width:300px'><tr><td>aa</td><td>bbbbbbbb</td></tr></table>"));
    let gap = text(&t, "bbbbbbbb").1 - left;
    assert!(gap > 0.0 && gap < 150.0 * 0.75, "{t:?}");
    // too narrow even for the longest words: columns in proportion to their minimum
    let long = "x".repeat(60);
    let t = texts(&pdf(&format!("<table style='width:100px'><tr><td>{long}</td><td>{long}</td></tr></table>")));
    let xs: Vec<f32> = t.iter().map(|t| t.1).collect();
    assert!(((xs[1] - xs[0]) / 0.75 - 50.0).abs() < 1.0, "{xs:?}");
    // between min and max: words wrap, the column with more to wrap gets more of the room
    let words = "word ".repeat(40);
    let t = texts(&pdf(&format!("<table style='width:400px'><tr><td>{words}</td><td>a few words</td></tr></table>")));
    let first: Vec<_> = t.iter().filter(|t| t.3.starts_with("word")).collect();
    let second = t.iter().find(|t| t.3.starts_with('a')).unwrap();
    assert!(first.len() > 2 && second.1 - left > (left + 300.0 - second.1), "{t:?}");
    // cells measured with line breaks, images, nested blocks, nowrap and hidden parts
    let t = texts(&pdf(
        "<table style='width:100%'><tr><td> lead <br>x<img width=80><span style='display:none'>hidden</span>\
         <div style='width:120px;padding:0 4px;margin:0 2px;border:1px solid'>fixed</div><div style='border-left:1px solid'><i>em</i></div>\
         <p style='display:none'>gone</p></td><td style='white-space:nowrap'>no wrap here</td></tr></table>",
    ));
    assert!(t.iter().all(|t| t.3 != "hidden" && t.3 != "gone"), "{t:?}");
    assert!(text(&t, "no wrap here").1 > text(&t, "fixed").1 + 120.0 * 0.75, "{t:?}");
}

#[test]
fn spanning_cells_widen_their_columns() {
    let o = Options::default();
    let left = o.margin + 0.75; // a cell's 1px padding
                                // a colspan cell wider than the columns under it widens them both
    let t = texts(&pdf(
        "<table><tr><td colspan=2>a much longer heading than the cells</td></tr><tr><td>a</td><td>b</td></tr></table>",
    ));
    let (a, b) = (text(&t, "a"), text(&t, "b"));
    assert!(b.1 - a.1 > 50.0, "{t:?}");
    // an explicit width on a spanning cell is shared by the columns it covers
    let t = texts(&pdf(
        "<table><tr><td colspan=2 style='width:300px'>head</td><td>c</td></tr><tr><td>a</td><td>b</td><td>z</td></tr></table>",
    ));
    assert!(((text(&t, "b").1 - left) / 0.75 - 150.0).abs() < 3.0, "{t:?}");
    // every column with a width: nothing to measure
    let t = texts(&pdf("<table><tr><td style='width:100px'>a</td><td style='width:50px'>b</td></tr><tr><td>c</td><td>d</td></tr></table>"));
    assert!(((text(&t, "b").1 - text(&t, "a").1) / 0.75 - 100.0).abs() < 0.5, "{t:?}");
    // a hidden row is skipped, and cells past the last column of a later, wider row are dropped from sizing
    let t = texts(&pdf(
        "<table><tr style='display:none'><td>gone</td></tr><tr><td>a</td></tr><tr><td>b</td><td>c</td></tr></table>",
    ));
    assert!(t.iter().all(|t| t.3 != "gone") && text(&t, "c").1 > text(&t, "b").1, "{t:?}");
    // a rowspan reaching past the last row ends with the table
    let t = texts(&pdf("<table><tr><td rowspan=5>tall</td><td>a</td></tr><tr><td>b</td></tr></table><p>after</p>"));
    assert!(text(&t, "after").2 < text(&t, "b").2, "{t:?}");
}

#[test]
fn row_and_table_backgrounds() {
    let page = all_pages(
        "<table style='background:#010203;border:1px solid'><tr style='background:#040506'><td>a</td></tr>\
         <tr><td style='background:#070809'>b</td></tr></table>",
    );
    for (r, g, b) in [(1, 2, 3), (4, 5, 6), (7, 8, 9)] {
        assert!(page.contains(&fill(r, g, b)), "{}: {page}", fill(r, g, b));
    }
    // the table's fill is under the row's, which is under the cell's
    let at = |c: (u8, u8, u8)| page.find(&fill(c.0, c.1, c.2)).unwrap();
    assert!(at((1, 2, 3)) < at((4, 5, 6)) && at((4, 5, 6)) < at((7, 8, 9)));
}

#[test]
fn boxes_inside_table_cells() {
    // a bordered block inside a cell is drawn with the row
    let page = all_pages(
        "<table><tr><td><div style='border:2px solid #0a0b0c;background:#0d0e0f'>boxed</div></td></tr></table>",
    );
    assert!(page.contains(&fill(13, 14, 15)) && page.contains(" RG"), "{page}");
    assert_eq!(segments(&page).len(), 4, "{page}");
}

#[test]
fn pixel_snapped_tables_use_whole_device_pixels() {
    let o = Options { zoom: 2.0, pixel_snap: true, ..Options::default() };
    let html = "<table border=1 style='border:1px solid;width:100%'><tr><td>one</td><td style='width:33%'>two</td>\
                <td>three three three</td></tr><tr><td colspan=2>wide</td><td>x</td></tr></table>";
    let out = render(html, &o).unwrap();
    let t = texts(&out);
    let dev = 0.75; // pt per device pixel (1 CSS px is 2 device pixels, 1.5 pt, at zoom 2)
    for s in ["one", "two", "three three three", "wide", "x"] {
        let x = (text(&t, s).1 - o.margin) / dev;
        assert!((x - x.round()).abs() < 0.02, "{s} at {x} device px: {t:?}");
    }
    assert!(text(&t, "one").1 < text(&t, "two").1 && text(&t, "two").1 < text(&t, "three three three").1);
    // the table's own border lines are a whole device pixel wide
    let page = &pages(&out)[0];
    assert!(page.contains("1.5 w"), "{page}");
    // a table too narrow for its columns' minimums keeps its text in order
    let long = "y".repeat(40);
    let out =
        render(&format!("<table style='width:150px'><tr><td>{long}</td><td>{long}</td></tr></table>"), &o).unwrap();
    let t = texts(&out);
    assert!(t[0].1 < t[1].1, "{t:?}");
}

#[test]
fn a_group_kept_together_moves_to_the_next_page_with_its_boxes() {
    let o = Options::default();
    let page_px = (o.page_height - 2.0 * o.margin) / 0.75;
    let out = pdf(&format!(
        "<div style='height:{}px;background:#eee'></div><div style='page-break-inside:avoid'><p>first</p>\
         <div style='border:1px solid #0a0b0c;background:#0d0e0f'>boxed</div><p>last</p></div>",
        page_px - 60.0
    ));
    let t = texts(&out);
    assert_eq!((text(&t, "first").0, text(&t, "boxed").0, text(&t, "last").0), (1, 1, 1), "{t:?}");
    let pg = pages(&out);
    assert!(pg[1].contains(&fill(13, 14, 15)) && segments(&pg[1]).len() == 4, "{}", pg[1]);
}

#[test]
fn a_group_taller_than_a_page_is_split_with_its_boxes_on_each_page() {
    let body: String = (0..80).map(|i| format!("<p>para {i}</p>")).collect();
    let out = pdf(&format!(
        "<div style='break-inside:avoid'><div style='border:1px solid #0a0b0c;background:#0d0e0f'>{body}</div></div>"
    ));
    let pg = pages(&out);
    assert!(pg.len() >= 2);
    for p in &pg {
        assert!(p.contains(&fill(13, 14, 15)) && segments(p).len() >= 2, "{p}");
    }
    let t = texts(&out);
    for i in 0..80 {
        text(&t, &format!("para {i}"));
    }
    // an empty group draws nothing
    assert!(pages(&pdf("<div style='page-break-inside:avoid'></div>")).is_empty());
}

#[test]
fn rows_taller_than_a_page_keep_images_and_links_whole() {
    let png = {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, 1, 1);
        enc.set_color(png::ColorType::Grayscale);
        enc.write_header().unwrap().write_image_data(&[0]).unwrap();
        out
    };
    let mut o = Options::default();
    o.images.insert("dot.png".into(), png);
    let mut cell = String::new();
    for i in 0..60 {
        cell += &format!(
            "<p>line {i}</p><img src=dot.png width=60 height=60><br><a href='https://example.com/{i}'>link {i}</a>"
        );
    }
    let out = render(
        &format!("<table style='background:#eee'><tr><td style='border:1px solid'>{cell}</td></tr></table>"),
        &o,
    )
    .unwrap();
    let pg = pages(&out);
    assert!(pg.len() > 3);
    // every image and every link made it, and no image is cut by a page edge
    assert_eq!(pg.iter().map(|p| p.matches(" Do").count()).sum::<usize>(), 60);
    assert_eq!(String::from_utf8_lossy(&out).matches("/Subtype /Link").count(), 60);
    for p in &pg {
        for line in p.lines().filter(|l| l.ends_with(" cm")) {
            let v: Vec<f32> = line.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            let (h, y) = (v[3], v[5]);
            assert!(y >= o.margin - 0.01 && y + h <= o.page_height - o.margin + 0.01, "{line}");
        }
    }
    let t = texts(&out);
    for i in 0..60 {
        text(&t, &format!("line {i}"));
    }
}

#[test]
fn a_header_row_is_repeated_above_a_row_that_starts_a_page() {
    let o = Options::default();
    let page_px = (o.page_height - 2.0 * o.margin) / 0.75;
    // a tall second row moves to the next page, and the header goes above it there
    let out = pdf(&format!(
        "<div style='height:{}px'></div><table><thead><tr><th style='height:30px'>HEAD</th></tr></thead>\
         <tr><td style='height:{}px'>body</td></tr></table>",
        page_px - 100.0,
        page_px / 2.0
    ));
    let t = texts(&out);
    let heads: Vec<usize> = t.iter().filter(|t| t.3 == "HEAD").map(|t| t.0).collect();
    assert_eq!(heads, [0, 1], "{t:?}");
    assert_eq!(text(&t, "body").0, 1);
    assert!(text(&t, "body").2 < t.iter().filter(|t| t.3 == "HEAD").nth(1).unwrap().2);
}

#[test]
fn snapped_borders_are_whole_device_pixels() {
    let o = Options { zoom: 2.0, pixel_snap: true, ..Options::default() };
    let page =
        &pages(&render("<div style='border:1px solid'>x</div><div style='border:3px solid'>y</div>", &o).unwrap())[0];
    // 1px at zoom 2 snaps to 2 device pixels: 1.5 pt; 3px to 6 device pixels: 4.5 pt
    assert!(page.contains("1.5 w") && page.contains("4.5 w"), "{page}");
}

#[test]
fn timing_goes_to_stderr_when_asked() {
    let dir = std::env::temp_dir().join(format!("leanpdf-paths-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let input = dir.join("in.html");
    std::fs::write(&input, "<p>x</p>").unwrap();
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_leanpdf"))
        .arg(&input)
        .arg(dir.join("out.pdf"))
        .env("LEANPDF_TIMING", "1")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && err.contains("parse:") && err.contains("total:"), "{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
