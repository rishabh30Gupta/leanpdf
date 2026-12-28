// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Hostile or broken input must give an error or a bounded PDF: never a crash, a hang or runaway memory.
//! Test threads have a 2 MB stack, smaller than a typical worker thread, so the nesting tests are meaningful.
use leanpdf::{render, Error, Options};
use std::time::{Duration, Instant};

fn ok_fast(html: &str) -> Vec<u8> {
    let t = Instant::now();
    let pdf = render(html, &Options::default()).expect("renders");
    // coverage instrumentation makes rendering several times slower, so the coverage job allows more time
    let limit = std::env::var("LEANPDF_TEST_TIME_LIMIT_S").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    assert!(t.elapsed() < Duration::from_secs(limit), "took {:?}", t.elapsed());
    assert!(pdf.starts_with(b"%PDF-"));
    pdf
}

#[test]
fn deep_block_nesting_does_not_overflow_the_stack() {
    ok_fast(&format!("{}x", "<div>".repeat(200_000)));
}

#[test]
fn deep_inline_nesting_does_not_overflow_the_stack() {
    ok_fast(&format!("{}x", "<b>".repeat(200_000)));
}

#[test]
fn deep_table_nesting_does_not_overflow_the_stack() {
    ok_fast(&format!("{}x", "<table><tr><td>".repeat(50_000)));
}

#[test]
fn huge_colspan_is_capped() {
    ok_fast("<table><tr><td colspan=2000000000>x</td><td colspan=999999>y</td></tr><tr><td>a</td></tr></table>");
}

#[test]
fn huge_heights_stop_at_the_page_limit() {
    let html = "<div style='height:1000000000px'>x</div>".repeat(5_000);
    let t = Instant::now();
    let r = render(&html, &Options { max_pages: 1_000, ..Options::default() });
    assert!(t.elapsed() < Duration::from_secs(10));
    assert_eq!(r, Err(Error::TooManyPages { limit: 1_000 }));
}

#[test]
fn non_finite_lengths_are_ignored() {
    ok_fast("<div style='width:NaNpx;height:infpx;margin:-infpx;font-size:1e38px;padding:NaN'>x</div><p>y</p>");
}

#[test]
fn many_style_rules_are_capped() {
    let html = format!(
        "<style>{}</style><table>{}</table>",
        "td{padding:1px}".repeat(50_000),
        "<tr><td>x</td></tr>".repeat(2_000)
    );
    ok_fast(&html);
}

#[test]
fn many_body_tags_are_linear() {
    ok_fast(&"<p>x</p><body><html><head>".repeat(50_000));
}

#[test]
fn broken_endings_and_entities() {
    for html in
        ["<div>a<!-- never closed", "<div>a<", "<div a='", "<style>td{color:red", "&#99999999999999;&#x110000;&#0;&;"]
    {
        ok_fast(html);
    }
}

#[test]
fn bad_options_are_rejected() {
    let html = "<p>x</p>";
    for o in [
        Options { zoom: 0.0, ..Options::default() },
        Options { zoom: f32::NAN, ..Options::default() },
        Options { margin: 400.0, ..Options::default() },
        Options { page_width: f32::INFINITY, ..Options::default() },
        Options { compression: 11, ..Options::default() },
    ] {
        assert!(matches!(render(html, &o), Err(Error::InvalidOptions(_))));
    }
}

#[test]
fn input_size_limit() {
    let r = render(&"x".repeat(2_000), &Options { max_input_bytes: 1_000, ..Options::default() });
    assert_eq!(r, Err(Error::InputTooLarge { bytes: 2_000, limit: 1_000 }));
}

#[test]
fn oversized_or_broken_images_are_rejected() {
    // a PNG header claiming 100000 x 100000 pixels: rejected before any pixel buffer is allocated
    fn chunk(t: &[u8], d: &[u8]) -> Vec<u8> {
        let mut v = (d.len() as u32).to_be_bytes().to_vec();
        v.extend_from_slice(t);
        v.extend_from_slice(d);
        let mut crc = 0xFFFF_FFFFu32;
        for &b in t.iter().chain(d) {
            crc ^= b as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
            }
        }
        v.extend_from_slice(&(!crc).to_be_bytes());
        v
    }
    let mut ihdr = 100_000u32.to_be_bytes().to_vec();
    ihdr.extend_from_slice(&100_000u32.to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    png.extend(chunk(b"IHDR", &ihdr));
    png.extend(chunk(b"IEND", b""));
    for bytes in [png, b"not a png".to_vec()] {
        let mut o = Options::default();
        o.images.insert("x.png".into(), bytes);
        assert_eq!(render("<img src=x.png>", &o), Err(Error::BadImage("x.png".into())));
    }
}

#[test]
fn page_amplification_is_bounded() {
    // tiny input, enormous fonts: still bounded by the font cap and the page limit
    let html = "<table>".to_string() + &"<tr><td style='font-size:100000px'>x</td></tr>".repeat(100) + "</table>";
    let pdf = ok_fast(&html);
    assert!(pdf.len() < 2_000_000);
}

#[test]
fn huge_rowspan_and_thead_are_bounded() {
    let rows = "<tr><td>x</td></tr>".repeat(20_000);
    ok_fast(&format!("<table><tr><td rowspan=999999999>a</td><td>b</td></tr>{rows}</table>"));
    ok_fast(&format!("<table><thead>{rows}</thead><tbody><tr><td>y</td></tr></tbody></table>"));
}

#[test]
fn one_enormous_cell_is_linear() {
    let lines = "<br>w".repeat(200_000);
    let html = format!("<table><tr><td>{lines}</td><td style='border:1px solid;background:red'>z</td></tr></table>");
    let t = Instant::now();
    let r = render(&html, &Options::default());
    // coverage instrumentation makes rendering several times slower, so the coverage job allows more time
    let limit = std::env::var("LEANPDF_TEST_TIME_LIMIT_S").ok().and_then(|s| s.parse().ok()).unwrap_or(10);
    assert!(t.elapsed() < Duration::from_secs(limit), "took {:?}", t.elapsed());
    assert!(r.is_ok() || r == Err(Error::TooManyPages { limit: 50_000 }));
}

#[test]
fn deep_lists_boxes_and_links() {
    ok_fast(&format!("{}x", "<ul><li style='border:3px solid red;background:#eee'>".repeat(100_000)));
    ok_fast(&format!("{}x", "<a href='https://example.com/'>".repeat(100_000)));
    ok_fast(&"<a href='https://example.com/'>link</a> ".repeat(50_000));
}

#[test]
fn extreme_new_property_values() {
    ok_fast(
        "<div style='line-height:1e30;border-width:1e30px;border:1e30px solid #zzzzzz;color:rgb(1e40,nan,-5)'>x</div>\
             <p style='line-height:-5;list-style:decimal'>y</p><ol start=-9223372036854775808><li>a<li>b</ol>\
             <ol start=9223372036854775807><li>a<li>b</ol><div style='page-break-before:always'></div>"
            .repeat(200)
            .as_str(),
    );
    let r = render(&"<div style='page-break-after:always'>x</div>".repeat(60_000), &Options::default());
    assert_eq!(r, Err(Error::TooManyPages { limit: 50_000 }));
}

#[test]
fn page_rules_are_bounded() {
    // many rules, long and many-piece content, nesting and unterminated blocks
    let piece = "'aaaaaaaaaa' counter(pages) ".repeat(10_000);
    let mut css = format!("@page {{ @bottom-center {{ content: {piece} }} }}");
    css.push_str(&"@page { @top-left { content: 'x' counter(page) } }".repeat(10_000));
    css.push_str(&"@page { @top-left { {{{{ ".repeat(1_000));
    let pdf = ok_fast(&format!("<style>{css}</style>{}", "<p style='page-break-after:always'>p</p>".repeat(2_000)));
    assert!(pdf.len() < 8 << 20, "{} bytes", pdf.len());
    ok_fast("<style>@page { @top-left { content: '\\</style><p>x");
    ok_fast("<style>@page</style><p>x");
}
