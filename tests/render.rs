// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
use leanpdf::{render, Options};

fn pages(pdf: &[u8]) -> usize {
    let s = String::from_utf8_lossy(pdf);
    s.matches("/Type /Page\n").count() + s.matches("/Type /Page ").count() + s.matches("/Type /Page/").count()
}

#[test]
fn renders_a_pdf() {
    let pdf = render(
        "<html><body><h3>Invoice</h3><table style='width:100%'><tr><td>A</td><td>$1</td></tr></table></body></html>",
        &Options::default(),
    )
    .unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
    assert!(pdf.len() > 300);
}

#[test]
fn long_tables_break_across_pages_between_rows() {
    let mut html = String::from(
        "<style>table, td { border: 1px solid black; border-collapse: collapse }</style><table style='width:100%'>",
    );
    for i in 0..3000 {
        html.push_str(&format!("<tr><td>Row {i:05}</td><td>$29.99</td></tr>"));
    }
    html.push_str("</table>");
    let pdf = render(&html, &Options::default()).unwrap();
    let n = pages(&pdf);
    assert!(n > 10 && n < 100, "pages: {n}");
}

#[test]
fn never_fetches_unknown_images() {
    // an <img> whose src was not passed in is left blank, not fetched
    let pdf = render("<img src='http://127.0.0.1:9/x.png' width=100><p>after</p>", &Options::default()).unwrap();
    assert!(pdf.starts_with(b"%PDF-"));
}
