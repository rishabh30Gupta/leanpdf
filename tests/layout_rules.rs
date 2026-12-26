// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! CSS layout rules checked against where text lands in the PDF (text positions come from each text object's Tm).
use leanpdf::{render, Options};

/// (x, y) of every text object, in drawing order, in PDF points (y grows upwards).
fn text_positions(pdf: &[u8]) -> Vec<(f32, f32)> {
    let mut out = Vec::new();
    let mut rest = pdf;
    while let Some(i) = find(rest, b"stream\n") {
        let body = &rest[i + 7..];
        let end = find(body, b"endstream").unwrap();
        let data = body[..end].strip_suffix(b"\n").unwrap_or(&body[..end]);
        if let Ok(content) = miniz_oxide::inflate::decompress_to_vec_zlib(data) {
            let text = String::from_utf8_lossy(&content);
            for line in text.lines().filter(|l| l.ends_with(" Tm")) {
                let v: Vec<f32> = line.split_whitespace().filter_map(|t| t.parse().ok()).collect();
                if v.len() == 6 {
                    out.push((v[4], v[5]));
                }
            }
        }
        rest = &body[end + 9..];
    }
    out
}

fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

fn ys(html: &str, opts: &Options) -> Vec<f32> {
    text_positions(&render(html, opts).unwrap()).into_iter().map(|p| p.1).collect()
}

const ZOOM1: f32 = 0.75; // pt per CSS px at zoom 1
fn opts() -> Options {
    Options { zoom: 1.0, ..Options::default() }
}

#[test]
fn sibling_margins_collapse_to_the_larger() {
    let y = ys("<div style='margin-bottom:40px'>A</div><div style='margin-top:30px'>B</div>", &opts());
    let line = 16.0 * 1.15;
    // 40px apart (the larger margin), not 70
    assert!(((y[0] - y[1]) / ZOOM1 - (line + 40.0)).abs() < 0.5, "{y:?}");
}

#[test]
fn first_child_margin_collapses_through_its_parent() {
    let a = ys("<p style='margin:0'>A</p><div><div style='margin-top:30px'>B</div></div>", &opts());
    let b =
        ys("<p style='margin:0'>A</p><div style='margin-top:30px'><div style='margin-top:30px'>B</div></div>", &opts());
    assert!((a[1] - b[1]).abs() < 0.01, "a {a:?} b {b:?}");
}

#[test]
fn floats_keep_their_children_margins() {
    let plain = ys("<p style='margin:0'>A</p><div><h3 style='margin-top:30px'>B</h3></div>", &opts());
    let float = ys(
        "<p style='margin:0'>A</p><div style='margin-top:30px; float:left'><h3 style='margin-top:30px'>B</h3></div>",
        &opts(),
    );
    // the float does not collapse with the heading inside it: 30 + 30
    assert!(((plain[1] - float[1]) / ZOOM1 - 30.0).abs() < 0.5, "plain {plain:?} float {float:?}");
}

#[test]
fn negative_margins_cannot_make_a_block_shorter_than_zero() {
    // the parent's last child pulls up above the parent's top, so its content height would be negative;
    // it is 0 instead, and what follows starts at the parent's top (where B is)
    let y = ys("<p style='margin:0'>A</p><div><div>B</div><div style='margin-top:-60px'>C</div></div><p style='margin:0'>D</p>", &opts());
    assert!((y[1] - y[3]).abs() < 0.01, "{y:?}");
}

#[test]
fn spanning_cell_width_is_shared_by_its_columns() {
    let html = "<table style='width:800px'><tr><td colspan=2 style='width:25%'>A</td><td colspan=2>B</td></tr>\
                <tr><td>a</td><td>b</td><td>c</td><td>d</td></tr></table>";
    let p = text_positions(&render(html, &opts()).unwrap());
    // B starts where the first two columns (25% of 800px) end
    let gap = (p[1].0 - p[0].0) / ZOOM1;
    assert!((gap - 200.0).abs() < 2.0, "{p:?}");
}

#[test]
fn lines_may_break_after_a_hyphen() {
    let p = text_positions(&render("<div style='width:60px'>2026-11-03</div>", &opts()).unwrap());
    assert!(p.len() >= 2 && p[0].1 != p[p.len() - 1].1, "{p:?}");
}

#[test]
fn pixel_snap_rounds_line_heights_to_device_pixels() {
    // zoom 0.4: 16px Helvetica is drawn at 6 device px; ascent and descent round up to 6 + 2 = 8 px = 20 CSS px
    let o = Options { zoom: 0.4, pixel_snap: true, ..Options::default() };
    let y = ys("<div>A</div><div>B</div><div>C</div>", &o);
    let step = (y[0] - y[1]) / (0.4 * 0.75);
    assert!((step - 20.0).abs() < 0.01, "{y:?}");
}

#[test]
fn truetype_fonts_are_embedded_as_subsets() {
    let dir = std::env::var("LEANPDF_TEST_FONTS").unwrap_or_else(|_| "/usr/share/fonts/truetype/dejavu".into());
    let (Ok(regular), Ok(bold)) =
        (std::fs::read(format!("{dir}/DejaVuSans.ttf")), std::fs::read(format!("{dir}/DejaVuSans-Bold.ttf")))
    else {
        eprintln!("DejaVu Sans not found in {dir}: skipped");
        return;
    };
    let size = regular.len();
    let o = Options { font: Some(regular), bold_font: Some(bold), ..Options::default() };
    let pdf = render("<p>Zoë Ωmega naïve <b>Ünïcode</b> 中</p>", &o).unwrap();
    for needle in [&b"/FontFile2"[..], b"/ToUnicode", b"/Identity-H", b"/CIDFontType2"] {
        assert!(find(&pdf, needle).is_some(), "missing {}", String::from_utf8_lossy(needle));
    }
    // only the glyphs used are kept
    assert!(pdf.len() < size / 4, "PDF is {} bytes for a {} byte font", pdf.len(), size);
    // a font without the other weight is an error, not a silent fallback
    let o = Options { font: Some(vec![0; 10]), ..Options::default() };
    assert!(render("x", &o).is_err());
}

fn xs(html: &str) -> Vec<f32> {
    text_positions(&render(html, &opts()).unwrap()).into_iter().map(|p| p.0).collect()
}

#[test]
fn flex_gap_separates_items() {
    // 100px items, 30px apart: the second starts 130px after the first
    let x = xs(
        r#"<div style="display:flex;gap:30px"><div style="width:100px">a</div><div style="width:100px">b</div></div>"#,
    );
    assert!((x[1] - x[0] - 130.0 * ZOOM1).abs() < 0.01, "{x:?}");
    // `gap: row column` uses the column gap; `column-gap` alone works too
    let two = xs(r#"<div style="display:flex;gap:5px 20px"><div style="width:100px">a</div><div>b</div></div>"#);
    assert!((two[1] - two[0] - 120.0 * ZOOM1).abs() < 0.01, "{two:?}");
    let col = xs(r#"<div style="display:flex;column-gap:20px"><div style="width:100px">a</div><div>b</div></div>"#);
    assert_eq!(two, col);
}

#[test]
fn flex_items_shrink_to_make_room_for_the_gap() {
    // 60% + 40% plus an 18px gap overflow, so both items shrink in proportion, like a browser:
    // the second item then ends exactly at the container's right edge
    let page = 595.28 - 2.0 * 28.35; // A4 minus 10 mm margins, in points
    let w = page / ZOOM1; // the container, in CSS px
    let html =
        r#"<div style="display:flex;gap:18px"><div style="width:60%">a</div><div style="width:40%">b</div></div>"#;
    let x = xs(html);
    let scale = (w - 18.0) / w;
    let second = 28.35 + (0.6 * w * scale + 18.0) * ZOOM1;
    assert!((x[1] - second).abs() < 0.05, "{x:?} vs {second}");
    // without a gap nothing shrinks: the second item starts right after 60%
    let x = xs(&html.replace("gap:18px", ""));
    assert!((x[1] - (28.35 + 0.6 * page)).abs() < 0.05, "{x:?}");
}
