// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! leanpdf IN.html OUT.pdf [options]: see `leanpdf --help`.
use std::process::exit;
use std::time::Instant;

const USAGE: &str = "usage: leanpdf IN.html OUT.pdf [options]

options:
  --zoom N               scale from CSS px; 1 prints like a browser at 100% (default 1)
  --page-size NAME       A3, A4, A5, A6, B5, Letter, Legal, Tabloid or Executive (default A4)
  --landscape            turn the page sideways
  --margin-mm N          page margin on every side (default 10)
  --compression N        zlib level for page content, 0-10 (default 3)
  --image SRC=FILE       PNG or JPEG bytes for <img src=SRC> (repeatable)
  --font REGULAR BOLD    TrueType fonts to draw all text with
  --pixel-snap           lay out in whole device pixels, like wkhtmltopdf
  --version              print the version
  -h, --help             print this help";

fn fail(msg: &str) -> ! {
    eprintln!("leanpdf: {msg}\n\n{USAGE}");
    exit(2)
}

fn read(path: &str) -> Vec<u8> {
    std::fs::read(path).unwrap_or_else(|e| fail(&format!("cannot read {path}: {e}")))
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut opts = leanpdf::Options::default();
    let mut files = Vec::new();
    let (mut size, mut landscape) = ((opts.page_width, opts.page_height), false);
    let value = |args: &mut std::iter::Skip<std::env::Args>, flag: &str| -> String {
        args.next().unwrap_or_else(|| fail(&format!("{flag} needs a value")))
    };
    while let Some(a) = args.next() {
        match a.as_str() {
            "-h" | "--help" => {
                println!("{USAGE}");
                return;
            }
            "--version" => {
                println!("leanpdf {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--zoom" => opts.zoom = value(&mut args, &a).parse().unwrap_or_else(|_| fail("--zoom needs a number")),
            "--compression" => {
                opts.compression = value(&mut args, &a).parse().unwrap_or_else(|_| fail("--compression needs 0-10"))
            }
            "--margin-mm" => {
                let mm: f32 = value(&mut args, &a).parse().unwrap_or_else(|_| fail("--margin-mm needs a number"));
                opts.margin = mm * 72.0 / 25.4;
            }
            "--page-size" => {
                let v = value(&mut args, &a);
                size = leanpdf::page_size(&v).unwrap_or_else(|| fail(&format!("unknown page size {v:?}")));
            }
            "--landscape" => landscape = true,
            "--image" => {
                let v = value(&mut args, &a);
                let (src, file) = v.split_once('=').unwrap_or_else(|| fail("--image needs SRC=FILE"));
                opts.images.insert(src.to_string(), read(file));
            }
            "--font" => {
                opts.font = Some(read(&value(&mut args, &a)));
                opts.bold_font = Some(read(&value(&mut args, "--font (bold)")));
            }
            "--pixel-snap" => opts.pixel_snap = true,
            other if other.starts_with("--") => fail(&format!("unknown option {other}")),
            other => files.push(other.to_string()),
        }
    }
    if files.len() != 2 {
        fail("give one input HTML file and one output PDF file");
    }
    (opts.page_width, opts.page_height) = if landscape { (size.1, size.0) } else { size };
    let html = String::from_utf8(read(&files[0])).unwrap_or_else(|_| fail(&format!("{} is not UTF-8 text", files[0])));
    if std::env::var("DUMP_TREE").is_ok() {
        let d = leanpdf::dom::Doc::parse(&html);
        leanpdf::dom::dump(d.root(), 0, 7);
        return;
    }
    let t = Instant::now();
    let pdf = leanpdf::render(&html, &opts).unwrap_or_else(|e| {
        eprintln!("leanpdf: {e}");
        exit(1)
    });
    let secs = t.elapsed().as_secs_f64();
    std::fs::write(&files[1], &pdf).unwrap_or_else(|e| fail(&format!("cannot write {}: {e}", files[1])));
    eprintln!("{} bytes of HTML -> {} bytes of PDF in {:.3} s", html.len(), pdf.len(), secs);
}
