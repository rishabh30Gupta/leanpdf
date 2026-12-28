// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! leanpdf: a small, fast, low-memory HTML-to-PDF renderer that needs no browser.
//!
//! It lays out the HTML and CSS that printed documents (reports, statements, invoices, letters) use, the way a
//! browser would: blocks, inline text, lists, tables with colspan, rowspan, borders and repeated headers, a flex row,
//! margins, padding, widths, colours and backgrounds, page breaks, links, and PNG or JPEG images passed in by the
//! caller. It never fetches anything over the network: an <img> whose src is not in `Options::images` is left
//! blank.

// The renderer itself has no unsafe code (the optional pyo3 binding generates some in its macros).
#![cfg_attr(not(feature = "python"), forbid(unsafe_code))]

mod css;
pub mod dom;
mod font;
mod layout;
mod metrics;
mod pdf;

use std::collections::HashMap;
use std::fmt;

/// Why a document was not rendered.
#[derive(Debug, Clone, PartialEq)]
pub enum Error {
    /// An option is out of range (non-finite or non-positive zoom, a page smaller than its margins,
    /// compression above 10).
    InvalidOptions(&'static str),
    /// The HTML is larger than `Options::max_input_bytes`.
    InputTooLarge { bytes: usize, limit: usize },
    /// The document would need more than `Options::max_pages` pages.
    TooManyPages { limit: usize },
    /// An image is not a PNG or JPEG this renderer can read, or is larger than `Options::max_image_pixels`.
    BadImage(String),
    /// A font is not a TrueType (glyf) font this renderer can read, or only one of the pair was given.
    BadFont,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::InvalidOptions(why) => write!(f, "invalid options: {why}"),
            Error::InputTooLarge { bytes, limit } => write!(f, "HTML is {bytes} bytes, over the limit of {limit}"),
            Error::TooManyPages { limit } => write!(f, "document needs more than {limit} pages"),
            Error::BadImage(src) => write!(f, "image {src:?} is not a readable PNG or JPEG within the size limit"),
            Error::BadFont => write!(f, "fonts must be a pair of readable TrueType (glyf) fonts: regular and bold"),
        }
    }
}

impl std::error::Error for Error {}

pub struct Options {
    /// CSS px are scaled by this much: 1 prints like a browser at 100% (1 px = 0.75 pt), like wkhtmltopdf's --zoom.
    pub zoom: f32,
    /// Page size and margin in PDF points (A4, 10 mm by default).
    pub page_width: f32,
    pub page_height: f32,
    pub margin: f32,
    /// <img src> -> PNG or JPEG bytes
    pub images: HashMap<String, Vec<u8>>,
    /// zlib level for page content, 0-10 (1 is fast, 6 is the usual default)
    pub compression: u8,
    /// TrueType regular and bold fonts to draw all text with (embedded as subsets; any script they cover).
    /// Both or neither; without them text uses the built-in Helvetica (Windows-1252 characters only).
    pub font: Option<Vec<u8>>,
    pub bold_font: Option<Vec<u8>>,
    /// Snap font sizes, line heights and borders to whole device pixels at `zoom`, as wkhtmltopdf (WebKit) does,
    /// so pages break where wkhtmltopdf's do. Off: exact sizes, like Chromium.
    pub pixel_snap: bool,
    /// Limits that keep a hostile or broken document from using unbounded time or memory.
    pub max_input_bytes: usize,
    pub max_pages: usize,
    pub max_image_pixels: u64,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            zoom: 1.0,
            page_width: 595.28,
            page_height: 841.89,
            margin: 28.35,
            images: HashMap::new(),
            compression: 3,
            font: None,
            bold_font: None,
            pixel_snap: false,
            max_input_bytes: 512 << 20,
            max_pages: 50_000,
            max_image_pixels: 25_000_000,
        }
    }
}

/// A page size by name (A3, A4, A5, A6, B5, Letter, Legal, Tabloid, Executive), in PDF points, portrait.
pub fn page_size(name: &str) -> Option<(f32, f32)> {
    Some(match name.to_ascii_lowercase().as_str() {
        "a3" => (841.89, 1190.55),
        "a4" => (595.28, 841.89),
        "a5" => (419.53, 595.28),
        "a6" => (297.64, 419.53),
        "b5" => (498.9, 708.66),
        "letter" => (612.0, 792.0),
        "legal" => (612.0, 1008.0),
        "tabloid" => (792.0, 1224.0),
        "executive" => (522.0, 756.0),
        _ => return None,
    })
}

fn decode_image(data: &[u8], max_pixels: u64) -> Option<pdf::Image> {
    if data.starts_with(&[0xFF, 0xD8]) {
        jpeg_info(data, max_pixels)
    } else {
        decode_png(data, max_pixels)
    }
}

/// A JPEG's size and colour components, read from its frame header. The file itself goes into the PDF unchanged
/// (nothing here decodes it).
fn jpeg_info(data: &[u8], max_pixels: u64) -> Option<pdf::Image> {
    let mut i = 2;
    while i + 4 <= data.len() {
        if data[i] != 0xFF {
            return None;
        }
        let marker = data[i + 1];
        if marker == 0xFF {
            i += 1;
            continue;
        }
        let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
        // start of frame (baseline, extended, progressive), not DHT (C4), JPG (C8) or DAC (CC)
        if matches!(marker, 0xC0..=0xCF) && !matches!(marker, 0xC4 | 0xC8 | 0xCC) {
            let f = data.get(i + 4..i + 2 + len)?;
            let (height, width, components) =
                (u16::from_be_bytes([f[1], f[2]]) as u32, u16::from_be_bytes([f[3], f[4]]) as u32, f[5]);
            if width == 0
                || height == 0
                || width as u64 * height as u64 > max_pixels
                || !matches!(components, 1 | 3 | 4)
            {
                return None;
            }
            return Some(pdf::Image { width, height, data: pdf::ImageData::Jpeg { data: data.to_vec(), components } });
        }
        i += 2 + len;
    }
    None
}

fn decode_png(data: &[u8], max_pixels: u64) -> Option<pdf::Image> {
    // the decoder's own memory limit guards against decompression bombs; the pixel check below bounds ours
    let mut decoder = png::Decoder::new_with_limits(
        std::io::Cursor::new(data),
        png::Limits { bytes: (max_pixels as usize).saturating_mul(4).max(1 << 20) },
    );
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    if info.width as u64 * info.height as u64 > max_pixels {
        return None;
    }
    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (frame.width, frame.height);
    let px = &buf[..frame.buffer_size()];
    let mut rgb = Vec::with_capacity(w as usize * h as usize * 3);
    match frame.color_type {
        png::ColorType::Rgb => rgb.extend_from_slice(px),
        png::ColorType::Rgba => {
            for p in px.as_chunks::<4>().0 {
                // composite on white
                let a = p[3] as u32;
                for c in &p[..3] {
                    rgb.push(((*c as u32 * a + 255 * (255 - a)) / 255) as u8);
                }
            }
        }
        png::ColorType::Grayscale => px.iter().for_each(|&g| rgb.extend_from_slice(&[g, g, g])),
        png::ColorType::GrayscaleAlpha => {
            for p in px.as_chunks::<2>().0 {
                let g = ((p[0] as u32 * p[1] as u32 + 255 * (255 - p[1] as u32)) / 255) as u8;
                rgb.extend_from_slice(&[g, g, g]);
            }
        }
        _ => return None,
    }
    Some(pdf::Image {
        width: w,
        height: h,
        data: pdf::ImageData::Flate { data: miniz_oxide::deflate::compress_to_vec_zlib(&rgb, 6), gray: false },
    })
}

fn check(html: &str, opts: &Options) -> Result<(), Error> {
    let ok = |v: f32| v.is_finite() && v > 0.0;
    if !ok(opts.zoom) || opts.zoom > 20.0 {
        return Err(Error::InvalidOptions("zoom must be a finite number above 0 and at most 20"));
    }
    if !ok(opts.page_width) || !ok(opts.page_height) || opts.page_width > 14_400.0 || opts.page_height > 14_400.0 {
        return Err(Error::InvalidOptions("page size must be finite, above 0 and at most 14400 pt"));
    }
    if !opts.margin.is_finite()
        || opts.margin < 0.0
        || opts.page_width - 2.0 * opts.margin < 1.0
        || opts.page_height - 2.0 * opts.margin < 1.0
    {
        return Err(Error::InvalidOptions("margins must leave room on the page"));
    }
    if opts.compression > 10 {
        return Err(Error::InvalidOptions("compression must be 0-10"));
    }
    // node positions are stored as u32 offsets into the HTML
    let limit = opts.max_input_bytes.min(u32::MAX as usize - 1);
    if html.len() > limit {
        return Err(Error::InputTooLarge { bytes: html.len(), limit });
    }
    Ok(())
}

/// The document's <title>, if it has one.
fn title(n: dom::NodeRef) -> Option<String> {
    let mut stack = vec![n];
    let mut seen = 0;
    while let Some(n) = stack.pop() {
        seen += 1;
        if seen > 10_000 {
            return None;
        }
        for c in n.children() {
            if c.tag() == "title" {
                let t: String = c.children().filter(|t| t.is_text()).map(|t| t.text().into_owned()).collect();
                let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
                return (!t.is_empty()).then(|| t.chars().take(500).collect());
            }
            if matches!(c.tag(), "html" | "head") {
                stack.push(c);
            }
        }
    }
    None
}

/// Renders an HTML document to PDF bytes.
pub fn render(html: &str, opts: &Options) -> Result<Vec<u8>, Error> {
    check(html, opts)?;
    let timing = std::env::var_os("LEANPDF_TIMING").is_some();
    let t0 = std::time::Instant::now();
    let doc = dom::Doc::parse(html);
    if timing {
        eprintln!("parse: {:?}", t0.elapsed());
    }

    let mut sheet = css::Stylesheet::default();
    fn styles(n: dom::NodeRef, sheet: &mut css::Stylesheet) {
        for c in n.children() {
            if c.tag() == "style" {
                let text: String = c.children().filter(|t| t.is_text()).map(|t| t.text().into_owned()).collect();
                sheet.add(&text);
            } else if c.is_element() {
                styles(c, sheet);
            }
        }
    }
    styles(doc.root(), &mut sheet);

    // images: src -> (index, natural width px, natural height px)
    let mut images = Vec::new();
    let mut lookup_table: HashMap<String, (usize, f32, f32)> = HashMap::new();
    for (src, bytes) in &opts.images {
        let img = decode_image(bytes, opts.max_image_pixels).ok_or_else(|| Error::BadImage(src.clone()))?;
        lookup_table.insert(src.clone(), (images.len(), img.width as f32, img.height as f32));
        images.push(img);
    }
    let lookup = |src: &str| lookup_table.get(src).copied();

    let fonts = match (&opts.font, &opts.bold_font) {
        (None, None) => font::Fonts::Builtin,
        (Some(r), Some(b)) => font::Fonts::TrueType {
            regular: Box::new(font::TrueType::parse(r.clone()).ok_or(Error::BadFont)?),
            bold: Box::new(font::TrueType::parse(b.clone()).ok_or(Error::BadFont)?),
        },
        _ => return Err(Error::BadFont),
    };
    let snap = font::Snap(opts.pixel_snap.then_some(opts.zoom));
    let mut sink = pdf::Paginator::new(
        opts.page_width,
        opts.page_height,
        opts.margin,
        opts.zoom,
        images,
        opts.compression,
        opts.max_pages,
        fonts,
        snap,
    );
    let mut width_px = (opts.page_width - 2.0 * opts.margin) / (opts.zoom * 0.75);
    if opts.pixel_snap {
        // the page is laid out in whole device pixels
        width_px = (width_px * opts.zoom).floor() / opts.zoom;
    }
    sink.title = title(doc.root());
    sink.page_boxes = sheet.page.clone();
    let mut layouter = layout::Layouter::new(sheet, sink, &lookup);
    let root_style = css::Style::root();
    layouter.flow(doc.root(), &root_style, 0.0, width_px, 0.0);
    let out = layouter.sink.finish().ok_or(Error::TooManyPages { limit: opts.max_pages })?;
    if timing {
        eprintln!("total: {:?}", t0.elapsed());
    }
    Ok(out)
}

#[cfg(feature = "python")]
mod python {
    use pyo3::exceptions::PyValueError;
    use pyo3::prelude::*;
    use pyo3::types::{PyBytes, PyString};
    use std::collections::HashMap;

    /// html_to_pdf(html, zoom=1.0, images=None, compression=3, font=None, bold_font=None, pixel_snap=False,
    ///             page_size="A4", landscape=False, margin_mm=None) -> bytes;
    /// raises ValueError when the document, fonts or options are out of bounds
    #[pyfunction]
    #[pyo3(signature = (html, zoom=1.0, images=None, compression=3, font=None, bold_font=None, pixel_snap=false,
                        page_size="A4", landscape=false, margin_mm=None))]
    #[allow(clippy::too_many_arguments)]
    fn html_to_pdf<'py>(
        py: Python<'py>,
        html: &Bound<'py, PyString>,
        zoom: f32,
        images: Option<HashMap<String, Vec<u8>>>,
        compression: u8,
        font: Option<Vec<u8>>,
        bold_font: Option<Vec<u8>>,
        pixel_snap: bool,
        page_size: &str,
        landscape: bool,
        margin_mm: Option<f32>,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let (mut page_width, mut page_height) = super::page_size(page_size).ok_or_else(|| {
            PyValueError::new_err("page_size must be one of A3, A4, A5, A6, B5, Letter, Legal, Tabloid, Executive")
        })?;
        if landscape {
            std::mem::swap(&mut page_width, &mut page_height);
        }
        let defaults = super::Options::default();
        let opts = super::Options {
            zoom,
            images: images.unwrap_or_default(),
            compression,
            font,
            bold_font,
            pixel_snap,
            page_width,
            page_height,
            margin: margin_mm.map_or(defaults.margin, |m| m * 72.0 / 25.4),
            ..defaults
        };
        // borrows Python's UTF-8 copy of the string; no second copy of a large document
        let html: &str = html.to_str()?;
        let out = py.detach(|| super::render(html, &opts)).map_err(|e| PyValueError::new_err(e.to_string()))?;
        Ok(PyBytes::new(py, &out))
    }

    #[pymodule]
    fn leanpdf(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add_function(wrap_pyfunction!(html_to_pdf, m)?)?;
        m.add("__version__", env!("CARGO_PKG_VERSION"))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(color: png::ColorType, depth: png::BitDepth, w: u32, h: u32, data: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(color);
        enc.set_depth(depth);
        enc.write_header().unwrap().write_image_data(data).unwrap();
        out
    }

    /// The RGB samples of a decoded PNG.
    fn rgb(img: &pdf::Image) -> Vec<u8> {
        match &img.data {
            pdf::ImageData::Flate { data, gray } => {
                assert!(!gray);
                miniz_oxide::inflate::decompress_to_vec_zlib(data).unwrap()
            }
            pdf::ImageData::Jpeg { .. } => panic!("not a PNG"),
        }
    }

    #[test]
    fn pngs_of_every_colour_type_become_rgb_on_white() {
        use png::{BitDepth::*, ColorType::*};
        let i = decode_png(&png(Rgb, Eight, 2, 1, &[1, 2, 3, 4, 5, 6]), 100).unwrap();
        assert_eq!((i.width, i.height, rgb(&i)), (2, 1, vec![1, 2, 3, 4, 5, 6]));
        // alpha: composited on white (opaque, transparent)
        let i = decode_png(&png(Rgba, Eight, 2, 1, &[10, 20, 30, 255, 10, 20, 30, 0]), 100).unwrap();
        assert_eq!(rgb(&i), [10, 20, 30, 255, 255, 255]);
        let i = decode_png(&png(Grayscale, Eight, 2, 1, &[0, 200]), 100).unwrap();
        assert_eq!(rgb(&i), [0, 0, 0, 200, 200, 200]);
        let i = decode_png(&png(GrayscaleAlpha, Eight, 2, 1, &[0, 255, 0, 0]), 100).unwrap();
        assert_eq!(rgb(&i), [0, 0, 0, 255, 255, 255]);
        // 1-bit grey is expanded to 8 bits
        let i = decode_png(&png(Grayscale, One, 8, 1, &[0b1000_0000]), 100).unwrap();
        assert_eq!(rgb(&i)[..6], [255, 255, 255, 0, 0, 0]);
        // too many pixels, and not a PNG at all
        assert!(decode_png(&png(Rgb, Eight, 2, 1, &[0; 6]), 1).is_none());
        assert!(decode_png(b"GIF89a", 100).is_none());
        assert!(decode_image(b"", 100).is_none());
    }

    /// A JPEG header: SOI, an APP0 segment, padding, then a frame header with this marker.
    fn jpeg(sof: u8, w: u16, h: u16, components: u8) -> Vec<u8> {
        let mut d = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 4, 0, 0, 0xFF];
        d.extend_from_slice(&[0xFF, sof, 0, 8, 8]);
        d.extend_from_slice(&h.to_be_bytes());
        d.extend_from_slice(&w.to_be_bytes());
        d.push(components);
        d
    }

    #[test]
    fn jpeg_frame_headers() {
        for sof in [0xC0, 0xC1, 0xC2] {
            let i = decode_image(&jpeg(sof, 30, 20, 3), 1000).unwrap();
            assert_eq!((i.width, i.height), (30, 20));
            assert!(matches!(i.data, pdf::ImageData::Jpeg { components: 3, .. }));
        }
        assert!(matches!(
            jpeg_info(&jpeg(0xC0, 1, 1, 1), 10).unwrap().data,
            pdf::ImageData::Jpeg { components: 1, .. }
        ));
        assert!(matches!(
            jpeg_info(&jpeg(0xC0, 1, 1, 4), 10).unwrap().data,
            pdf::ImageData::Jpeg { components: 4, .. }
        ));
        // DHT is not a frame header: no frame follows
        assert!(jpeg_info(&jpeg(0xC4, 1, 1, 3), 10).is_none());
        assert!(jpeg_info(&jpeg(0xC0, 0, 1, 3), 10).is_none());
        assert!(jpeg_info(&jpeg(0xC0, 1, 0, 3), 10).is_none());
        assert!(jpeg_info(&jpeg(0xC0, 100, 100, 3), 10).is_none());
        assert!(jpeg_info(&jpeg(0xC0, 1, 1, 2), 10).is_none());
        // a frame header cut short, a byte that is not a marker, and no frame at all
        let mut cut = jpeg(0xC0, 1, 1, 3);
        cut.truncate(cut.len() - 3);
        assert!(jpeg_info(&cut, 10).is_none());
        assert!(jpeg_info(&[0xFF, 0xD8, 0x00, 0x00, 0x00, 0x00], 10).is_none());
        assert!(jpeg_info(&[0xFF, 0xD8, 0xFF, 0xD9], 10).is_none());
    }

    #[test]
    fn options_are_checked() {
        let bad = |o: Options| match check("", &o) {
            Err(Error::InvalidOptions(why)) => why,
            other => panic!("{other:?}"),
        };
        let d = Options::default;
        assert!(bad(Options { zoom: 0.0, ..d() }).contains("zoom"));
        assert!(bad(Options { zoom: f32::NAN, ..d() }).contains("zoom"));
        assert!(bad(Options { zoom: 21.0, ..d() }).contains("zoom"));
        assert!(bad(Options { page_width: -1.0, ..d() }).contains("page size"));
        assert!(bad(Options { page_height: f32::INFINITY, ..d() }).contains("page size"));
        assert!(bad(Options { page_width: 20_000.0, ..d() }).contains("page size"));
        assert!(bad(Options { page_height: 20_000.0, ..d() }).contains("page size"));
        assert!(bad(Options { margin: -1.0, ..d() }).contains("margins"));
        assert!(bad(Options { margin: f32::NAN, ..d() }).contains("margins"));
        assert!(bad(Options { margin: 297.5, ..d() }).contains("margins"));
        assert!(bad(Options { page_width: 100.0, margin: 49.6, ..d() }).contains("margins"));
        assert!(bad(Options { compression: 11, ..d() }).contains("compression"));
        assert_eq!(
            check("abcd", &Options { max_input_bytes: 3, ..d() }),
            Err(Error::InputTooLarge { bytes: 4, limit: 3 })
        );
        assert_eq!(check("abc", &Options { max_input_bytes: 3, ..d() }), Ok(()));
    }

    #[test]
    fn errors_explain_themselves() {
        assert_eq!(Error::InvalidOptions("x").to_string(), "invalid options: x");
        assert_eq!(Error::InputTooLarge { bytes: 5, limit: 4 }.to_string(), "HTML is 5 bytes, over the limit of 4");
        assert_eq!(Error::TooManyPages { limit: 3 }.to_string(), "document needs more than 3 pages");
        assert!(Error::BadImage("a.png".into()).to_string().contains("\"a.png\""));
        assert!(Error::BadFont.to_string().contains("TrueType"));
        let e: Box<dyn std::error::Error> = Box::new(Error::BadFont);
        assert!(e.source().is_none());
    }

    #[test]
    fn page_sizes_by_name() {
        assert_eq!(page_size("A3"), Some((841.89, 1190.55)));
        assert_eq!(page_size("a4"), Some((595.28, 841.89)));
        assert_eq!(page_size("A5"), Some((419.53, 595.28)));
        assert_eq!(page_size("LETTER"), Some((612.0, 792.0)));
        assert_eq!(page_size("legal"), Some((612.0, 1008.0)));
        assert_eq!(page_size("Tabloid"), Some((792.0, 1224.0)));
        assert_eq!(page_size("A6"), Some((297.64, 419.53)));
        assert_eq!(page_size("b5"), Some((498.9, 708.66)));
        assert_eq!(page_size("Executive"), Some((522.0, 756.0)));
        assert_eq!(page_size("B9"), None);
    }

    #[test]
    fn titles() {
        let t = |html: &str| title(dom::Doc::parse(html).root());
        assert_eq!(t("<html><head><title>  A \n  title </title></head></html>").as_deref(), Some("A title"));
        assert_eq!(t("<title>Bare</title><p>x</p>").as_deref(), Some("Bare"));
        assert_eq!(t("<title>   </title>"), None);
        assert_eq!(t("<body><div><title>not in head</title></div></body>"), None);
        assert_eq!(t(&format!("<title>{}</title>", "x".repeat(600))).map(|s| s.len()), Some(500));
    }
}
