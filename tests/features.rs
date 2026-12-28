// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Features and bug fixes, checked against what ends up in the PDF: page contents are inflated and searched.
use leanpdf::{render, Options};

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

/// Every content stream, inflated, one string per page (fonts and images are not text and are skipped).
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

/// The strings shown on each page, in drawing order: (page, text).
fn shown(pdf: &[u8]) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (p, page) in pages(pdf).iter().enumerate() {
        for line in page.lines() {
            if line.ends_with(") Tj") {
                let s = &line[line.find('(').unwrap() + 1..line.len() - 4];
                out.push((p, s.replace("\\(", "(").replace("\\)", ")")));
            } else if line.ends_with("> Tj") {
                // a hex string: one char per byte
                let hex = &line[1..line.len() - 4];
                let bytes = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).unwrap());
                out.push((p, bytes.map(char::from).collect()));
            }
        }
    }
    out
}

/// (x, y) of every text object, in PDF points.
fn positions(pdf: &[u8]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    for page in pages(pdf) {
        for line in page.lines().filter(|l| l.ends_with(" Tm")) {
            let v: Vec<f32> = line.split_whitespace().filter_map(|t| t.parse().ok()).collect();
            out.push((v[4], v[5]));
        }
    }
    out
}

fn opts() -> Options {
    Options { zoom: 1.0, ..Options::default() }
}

fn pdf(html: &str) -> Vec<u8> {
    render(html, &opts()).unwrap()
}

#[test]
fn a_cell_taller_than_a_page_keeps_every_line() {
    let lines: String = (0..200).map(|i| format!("<p>LINE{i:03}</p>")).collect();
    let out = pdf(&format!("<table style='width:100%'><tr><td>{lines}</td><td>side</td></tr></table><p>END</p>"));
    let text = shown(&out);
    for i in 0..200 {
        assert!(text.iter().any(|t| t.1 == format!("LINE{i:03}")), "LINE{i:03} missing");
    }
    // in order, page by page, and the text after the table comes last
    let pages_of: Vec<usize> = text.iter().filter(|t| t.1.starts_with("LINE")).map(|t| t.0).collect();
    assert!(pages_of.windows(2).all(|w| w[0] <= w[1]) && pages_of.last() > pages_of.first());
    assert_eq!(text.last().unwrap().1, "END");
    // no line is drawn below the bottom margin or above the top one
    let o = opts();
    for (_, y) in positions(&out) {
        assert!(y > o.margin - 1.0 && y < o.page_height - o.margin + 1.0, "y {y}");
    }
}

#[test]
fn text_directly_inside_flex_is_kept() {
    let text = shown(&pdf("<div style='display:flex'>Total: <b>$12.00</b></div>"));
    let all: Vec<&str> = text.iter().map(|t| t.1.as_str()).collect();
    assert!(all.contains(&"Total:") && all.contains(&"$12.00"), "{all:?}");
}

#[test]
fn rowspan_cells_span_rows_and_do_not_push_cells_over() {
    let out = pdf("<table style='width:400px'><tr><td rowspan=2>A</td><td>B</td></tr><tr><td>C</td></tr></table>");
    let p = positions(&out);
    // drawing order: A, B (row 1), C (row 2); C sits under B, not under A
    assert_eq!(p.len(), 3, "{p:?}");
    assert!((p[1].0 - p[2].0).abs() < 0.01, "C under B: {p:?}");
    // A is centred across both rows: between B and C
    assert!(p[0].1 < p[1].1 && p[0].1 > p[2].1, "{p:?}");
}

#[test]
fn list_items_get_markers() {
    let text = shown(&pdf("<ul><li>one<li>two</ul><ol start=3><li>three<li>four</ol><ol style='list-style:upper-roman'><li>x</ol><ul style='list-style:none'><li>bare</ul>"));
    let all: Vec<&str> = text.iter().map(|t| t.1.as_str()).collect();
    // the bullet is WinAnsi byte 0x95
    assert_eq!(all.iter().filter(|t| **t == "\u{95}").count(), 2, "{all:?}");
    for want in ["3.", "4.", "I.", "bare"] {
        assert!(all.contains(&want), "missing {want}: {all:?}");
    }
    // markers and items: 2 + 2 bullets and words, 2 + 2 numbers and words, 1 + 1 numeral and word, and the bare item
    assert_eq!(all.len(), 11, "{all:?}");
}

#[test]
fn colours_backgrounds_and_border_widths() {
    let out = pdf("<p style='color:#c00'>red</p><div style='background:rgb(0,0,255);border:4px solid green'>box</div>\
                   <table><tr><td bgcolor=yellow>cell</td></tr></table><p style='color:transparent'>still black</p>");
    let page = &pages(&out)[0];
    assert!(page.contains("0.8 0 0 rg"), "text colour");
    assert!(page.contains("0 0 1 rg"), "background fill");
    assert!(page.contains("1 1 0 rg"), "bgcolor attribute");
    assert!(page.contains("0 0.5019608 0 RG"), "border colour: {page}");
    assert!(page.contains(" re\nf"), "filled rectangle");
    // a 4px border at zoom 1 is 3 pt wide
    assert!(page.contains("3 w"), "border width");
    // backgrounds are drawn before (under) the text
    assert!(page.find(" re\n").unwrap() < page.find(" Tj").unwrap());
}

#[test]
fn thead_rows_repeat_on_every_page() {
    let rows: String = (0..400).map(|i| format!("<tr><td>row {i}</td></tr>")).collect();
    let out = pdf(&format!("<table><thead><tr><th>HEAD</th></tr></thead><tbody>{rows}</tbody></table>"));
    let text = shown(&out);
    let npages = text.last().unwrap().0 + 1;
    assert!(npages > 2);
    let heads: Vec<usize> = text.iter().filter(|t| t.1 == "HEAD").map(|t| t.0).collect();
    assert_eq!(heads, (0..npages).collect::<Vec<_>>());
    // the header is the first thing on each page, and no row is lost
    for p in 0..npages {
        assert_eq!(text.iter().find(|t| t.0 == p).unwrap().1, "HEAD");
    }
    assert_eq!(text.iter().filter(|t| t.1.starts_with("row ")).count(), 400);
}

#[test]
fn forced_page_breaks() {
    let text = shown(&pdf(
        "<p>one</p><div style='page-break-before:always'>two</div><p style='break-after:page'>three</p><p>four</p>",
    ));
    let page = |s: &str| text.iter().find(|t| t.1 == s).unwrap().0;
    assert_eq!((page("one"), page("two"), page("three"), page("four")), (0, 1, 1, 2));
    // a break before the very first content does not leave a blank first page
    let text = shown(&pdf("<div style='page-break-before:always'>first</div>"));
    assert_eq!(text[0].0, 0);
}

#[test]
fn links_are_clickable_only_for_web_and_mail() {
    let out = pdf("<a href='https://example.com/a'>web</a> <a href='mailto:x@example.com'>mail</a> \
                   <a href='javascript:alert(1)'>js</a> <a href='file:///etc/passwd'>file</a> <a href='/rel'>rel</a>");
    let s = String::from_utf8_lossy(&out);
    assert_eq!(s.matches("/Subtype /Link").count(), 2);
    assert!(s.contains("(https://example.com/a)") && s.contains("(mailto:x@example.com)"));
    for bad in ["javascript", "file:", "/rel"] {
        assert!(!s.contains(bad), "{bad} must not be a link");
    }
}

#[test]
fn text_styles() {
    let text = shown(&pdf(
        "<p style='text-transform:uppercase'>loud words</p><p style='text-transform:capitalize'>a title here</p>",
    ));
    let all: Vec<&str> = text.iter().map(|t| t.1.as_str()).collect();
    assert!(all.contains(&"LOUD WORDS") && all.contains(&"A Title Here"), "{all:?}");
    // underline: a line under the word
    let page = &pages(&pdf("<u>under</u>"))[0];
    assert!(page.contains(" l\n"), "{page}");
    // nowrap keeps a long run on one line in a narrow box
    let p = positions(&pdf("<div style='width:40px;white-space:nowrap'>one two three four</div>"));
    assert_eq!(p.len(), 1, "{p:?}");
    // line-height: 2 doubles the distance between lines
    let p = positions(&pdf("<div style='line-height:2;width:30px'>aa bb</div>"));
    assert!(((p[0].1 - p[1].1) / 0.75 - 32.0).abs() < 0.1, "{p:?}");
}

#[test]
fn vertical_align_top_and_bottom() {
    let html = |v: &str| format!("<table><tr><td>a<br>b<br>c</td><td style='vertical-align:{v}'>x</td></tr></table>");
    let y = |v: &str| positions(&pdf(&html(v)))[3].1;
    assert!(y("top") > y("middle") && y("middle") > y("bottom"));
}

#[test]
fn document_title_goes_into_the_pdf() {
    let out = pdf("<html><head><title>Invoice  INV-1</title></head><body>x</body></html>");
    assert!(find(&out, b"/Title (Invoice INV-1)").is_some());
}

#[test]
fn jpeg_images_pass_through() {
    // just a JPEG frame header: the PDF carries the file as it is and the viewer decodes it
    let jpeg = [
        0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x20, 0x03, 1, 0x22, 0, 2, 0x11, 1, 3, 0x11, 1,
        0xFF, 0xD9,
    ];
    let mut o = opts();
    o.images.insert("p.jpg".into(), jpeg.to_vec());
    let out = render("<img src=p.jpg>", &o).unwrap();
    let s = String::from_utf8_lossy(&out);
    assert!(s.contains("/DCTDecode") && s.contains("/Width 32") && s.contains("/Height 16"));
    // a truncated one is an error
    o.images.insert("p.jpg".into(), jpeg[..8].to_vec());
    assert!(render("<img src=p.jpg>", &o).is_err());
}

#[test]
fn page_sizes() {
    assert_eq!(leanpdf::page_size("letter"), Some((612.0, 792.0)));
    assert_eq!(leanpdf::page_size("A3"), Some((841.89, 1190.55)));
    assert_eq!(leanpdf::page_size("B9"), None);
    for (name, media_box) in [
        ("B5", "/MediaBox [0 0 498.9 708.66]"),
        ("A6", "/MediaBox [0 0 297.64 419.53]"),
        ("Executive", "/MediaBox [0 0 522 756]"),
    ] {
        let (page_width, page_height) = leanpdf::page_size(name).unwrap();
        let out = render("<p>hi</p>", &Options { page_width, page_height, ..opts() }).unwrap();
        assert!(String::from_utf8_lossy(&out).contains(media_box), "{name}: {media_box} missing");
    }
}

#[test]
fn bordered_block_split_across_pages_is_drawn_on_each() {
    let body: String = (0..120).map(|i| format!("<p>para {i}</p>")).collect();
    let out = pdf(&format!("<div style='border:1px solid black;background:#eee'>{body}</div>"));
    let pg = pages(&out);
    assert!(pg.len() >= 2);
    for p in &pg {
        // each page has the box's background and its side borders
        assert!(p.contains(" re\nf") && p.matches(" l\n").count() >= 2, "{p}");
    }
}

#[test]
fn flex_percentages_are_of_the_container() {
    let o = opts();
    let p = positions(&pdf(
        "<div style='display:flex'><div style='width:50%'>L</div><div style='width:50%;text-align:right'>R</div></div>",
    ));
    // R ends at the right edge of the content area, not three quarters of the way across
    let content_w = o.page_width - 2.0 * o.margin;
    assert!(p[1].0 > o.margin + content_w * 0.9, "{p:?}");
}

#[test]
fn links_are_blue_and_underlined_unless_styled() {
    let page = &pages(&pdf("<a href='https://example.com/'>link</a>"))[0];
    assert!(page.contains("0 0 0.93333334 rg") && page.contains(" l\n"), "{page}");
    let page =
        &pages(&pdf("<style>a { color: black; text-decoration: none }</style><a href='https://example.com/'>link</a>"))
            [0];
    assert!(!page.contains(" rg") && !page.contains(" l\n"), "{page}");
}

#[test]
fn border_style_with_border_width_draws_the_border() {
    // regression: only the border shorthand drew a border; border-style plus border-width drew nothing
    let maroon = "0.5019608 0 0 RG";
    let drawn = |style: &str| {
        let pdf = render(&format!("<div style='{style}'>x</div>"), &Options::default()).unwrap();
        pages(&pdf).join("\n").contains(maroon)
    };
    assert!(drawn("border-style: solid; border-width: 2px; border-color: maroon"));
    assert!(drawn("border-width: 2px; border-style: dashed; border-color: maroon"));
    assert!(drawn("border-style: solid; border-top-width: 1pt; border-top-color: maroon"));
    // four values, like margin: only the top is drawn
    assert!(drawn("border-style: solid none none; border-color: maroon"));
    assert!(drawn("border-style: none solid; border-right-color: maroon"));
    assert!(!drawn("border-style: none solid; border-top-color: maroon"));
    // none, a zero width and unknown keywords draw nothing
    assert!(!drawn("border-style: none; border-width: 2px; border-color: maroon"));
    assert!(!drawn("border-style: solid; border-width: 0; border-color: maroon"));
    assert!(!drawn("border-style: wavy; border-color: maroon"));
    // the shorthand still works, and border-style: none still removes it
    assert!(drawn("border: 2px solid maroon"));
    assert!(!drawn("border: 2px solid maroon; border-style: none"));
}

/// The PDF fill operator for an sRGB colour, as the renderer writes it.
fn fill(r: u8, g: u8, b: u8) -> String {
    format!("{} {} {} rg", r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0)
}

#[test]
fn named_colours_match_css() {
    let colours: &[(&str, (u8, u8, u8))] = &[
        ("white", (255, 255, 255)),
        ("blue", (0, 0, 255)),
        ("grey", (128, 128, 128)),
        ("darkgray", (169, 169, 169)),
        ("lightgrey", (211, 211, 211)),
        ("dimgray", (105, 105, 105)),
        ("gainsboro", (220, 220, 220)),
        ("whitesmoke", (245, 245, 245)),
        ("silver", (192, 192, 192)),
        ("maroon", (128, 0, 0)),
        ("darkred", (139, 0, 0)),
        ("purple", (128, 0, 128)),
        ("magenta", (255, 0, 255)),
        ("lime", (0, 255, 0)),
        ("darkgreen", (0, 100, 0)),
        ("olive", (128, 128, 0)),
        ("lightyellow", (255, 255, 224)),
        ("navy", (0, 0, 128)),
        ("darkblue", (0, 0, 139)),
        ("teal", (0, 128, 128)),
        ("cyan", (0, 255, 255)),
        ("orange", (255, 165, 0)),
        ("darkorange", (255, 140, 0)),
        ("brown", (165, 42, 42)),
        ("pink", (255, 192, 203)),
        ("gold", (255, 215, 0)),
        ("beige", (245, 245, 220)),
        ("ivory", (255, 255, 240)),
        ("lightblue", (173, 216, 230)),
        ("steelblue", (70, 130, 180)),
        ("lightgreen", (144, 238, 144)),
        ("crimson", (220, 20, 60)),
        ("indigo", (75, 0, 130)),
        ("slategrey", (112, 128, 144)),
        ("#4682b4", (70, 130, 180)),
        ("#4682b4ff", (70, 130, 180)),
        ("rgb(70, 130, 180)", (70, 130, 180)),
        ("rgba(70, 130, 180, 50%)", (70, 130, 180)),
    ];
    for (name, (r, g, b)) in colours {
        let html = format!("<div style='background-color: {name}; height: 10px'></div>");
        let pdf = render(&html, &Options::default()).unwrap();
        let page = pages(&pdf).join("\n");
        assert!(page.contains(&fill(*r, *g, *b)), "{name}: expected {} in\n{page}", fill(*r, *g, *b));
    }
}

#[test]
fn transparent_colours_draw_nothing() {
    for name in ["transparent", "#0000", "#12345600", "rgba(1, 2, 3, 0)"] {
        let html = format!("<div style='background-color: {name}; height: 10px'></div>");
        let pdf = render(&html, &Options::default()).unwrap();
        assert!(!pages(&pdf).join("\n").contains(" rg\n"), "{name} should not paint a background");
    }
}

#[test]
fn longhand_box_properties_units_and_selectors() {
    // padding and margin set side by side in different units; compound and pseudo-class selectors
    let html = "<style>
        /* comments are skipped */
        div.box#main { padding-top: 1em; padding-right: 1rem; padding-bottom: 2pt; padding-left: 3mm;
          margin-right: 5px; margin-left: 5px; background-color: beige }
        p:first-child { color: crimson } p:last-child { color: indigo } p:hover { color: lime }
      </style>
      <div class=box id=main><p>first</p><p>last</p></div><div class=box><p>other</p></div>";
    let pdf = render(html, &Options::default()).unwrap();
    let page = pages(&pdf).join("\n");
    for (r, g, b) in [(245, 245, 220), (220, 20, 60), (75, 0, 130)] {
        assert!(page.contains(&fill(r, g, b)), "missing {} in\n{page}", fill(r, g, b));
    }
    assert!(!page.contains(&fill(0, 255, 0)), ":hover never matches in a PDF");
    // div.box#main needs both the class and the id: only one beige background
    assert_eq!(page.matches(&fill(245, 245, 220)).count(), 1);
}

/// A document of `n` pages, each with one paragraph, and the given `@page` rules.
fn paged(rules: &str, n: usize) -> Vec<u8> {
    let body = (1..=n).map(|i| format!("<p style='page-break-after:always'>Body {i}</p>")).collect::<String>();
    pdf(&format!("<style>{rules}</style>{body}"))
}

/// The text drawn by the margin boxes of each page. Their content streams are written after every page's own.
fn furniture(pdf: &[u8], n: usize) -> Vec<Vec<String>> {
    let shown = shown(pdf);
    (n..2 * n).map(|p| shown.iter().filter(|(q, _)| *q == p).map(|(_, s)| s.clone()).collect()).collect()
}

#[test]
fn page_numbers_headers_and_footers() {
    let rules = "@page { margin: 2cm;
        @top-left { content: 'Example Ltd'; font-weight: bold }
        @bottom-center { content: \"Page \" counter(page) \" of \" counter(pages) }
        @bottom-right { content: counter(page, upper-roman) '/' counter(pages, lower-alpha); color: #808080 } }
        @page :first { @top-left { content: none } @top-right { content: 'Cover; {draft} \\'Q4\\'' } }
        p { color: #102030 }";
    let pdf = paged(rules, 3);
    let f = furniture(&pdf, 3);
    assert_eq!(f[0], ["Cover; {draft} 'Q4'", "Page 1 of 3", "I/c"]);
    assert_eq!(f[1], ["Example Ltd", "Page 2 of 3", "II/c"]);
    assert_eq!(f[2], ["Example Ltd", "Page 3 of 3", "III/c"]);
    // the body is unchanged: the rule after @page still applies
    let streams = pages(&pdf);
    assert!(streams[0].contains("0.0627451 0.1254902 0.1882353 rg"), "{}", streams[0]);
    // weight and colour
    assert!(streams[4].contains("/F2 "), "{}", streams[4]);
    assert!(streams[4].contains("0.5019608 0.5019608 0.5019608 rg"), "{}", streams[4]);
    // each page draws its own stream plus its margin boxes
    assert!(find(&pdf, b"/Contents [").is_some());
}

#[test]
fn margin_boxes_sit_in_the_margins() {
    let pdf = paged(
        "@page { @top-left { content: 'L' } @top-center { content: 'C' } @top-right { content: 'R' }
                 @bottom-left { content: 'l' } @bottom-center { content: 'c' } @bottom-right { content: 'r' } }",
        1,
    );
    let pos = positions(&pdf);
    // the body first, then top-left, top-center, top-right, bottom-left, bottom-center, bottom-right
    let (body, b) = (pos[0], &pos[1..]);
    let (w, h, m) = (595.28, 841.89, 28.35);
    assert!(b[0].1 > h - m && b[0].1 < h && b[0].1 > body.1, "{pos:?}");
    assert!(b[3].1 < m && b[3].1 > 0.0, "{pos:?}");
    assert!((b[0].1 - b[2].1).abs() < 0.01 && (b[3].1 - b[5].1).abs() < 0.01);
    assert!((b[0].0 - m).abs() < 0.01 && (b[3].0 - m).abs() < 0.01);
    assert!(b[1].0 > w / 2.0 - 10.0 && b[1].0 < w / 2.0);
    assert!(b[2].0 > w - m - 10.0 && b[2].0 < w - m);
}

#[test]
fn documents_without_margin_boxes_render_as_before() {
    for rules in [
        "",
        "@page { size: A4; margin: 0 }",
        "@page :left { @top-left { content: 'x' } }",
        "@page { @top-left { content: none } @bottom-left { content: url(x.png) attr(title) } }",
    ] {
        let pdf = paged(rules, 2);
        assert!(find(&pdf, b"/Contents [").is_none(), "{rules}");
        assert_eq!(shown(&pdf).len(), 2, "{rules}");
    }
    // the @page rule is taken out whole, so the rules after it are read as before
    let a = pdf("<style>@page { @top-left { content: '}' } } p { color: red }</style><p>x</p>");
    assert!(pages(&a)[0].contains("1 0 0 rg"), "{}", pages(&a)[0]);
}
