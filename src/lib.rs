//! leanpdf: a small, fast, low-memory HTML-to-PDF renderer for table-heavy documents.
//!
//! It supports the subset of HTML and CSS that generated documents (invoices, reports, statements) typically use (blocks, inline text, <br>, <b>, tables with
//! colspan and borders, a flex row, margins, padding, widths, text-align, page-break-inside: avoid, PNG images
//! passed in by the caller). It never fetches anything over the network: an <img> whose src is not in
//! `Options::images` is left blank.

mod css;
pub mod dom;
mod layout;
mod metrics;
mod pdf;

use std::collections::HashMap;

pub struct Options {
    /// Like wkhtmltopdf's --zoom: CSS px are scaled by this much.
    pub zoom: f32,
    /// Page size and margin in PDF points (A4, 10 mm by default).
    pub page_width: f32,
    pub page_height: f32,
    pub margin: f32,
    /// <img src> -> PNG bytes
    pub images: HashMap<String, Vec<u8>>,
    /// zlib level for page content, 0-10 (1 is fast, 6 is the usual default)
    pub compression: u8,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            zoom: 0.4,
            page_width: 595.28,
            page_height: 841.89,
            margin: 28.35,
            images: HashMap::new(),
            compression: 3,
        }
    }
}

fn decode_png(data: &[u8]) -> Option<pdf::Image> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(data));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()?];
    let frame = reader.next_frame(&mut buf).ok()?;
    let (w, h) = (frame.width, frame.height);
    let px = &buf[..frame.buffer_size()];
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    match frame.color_type {
        png::ColorType::Rgb => rgb.extend_from_slice(px),
        png::ColorType::Rgba => {
            for p in px.chunks_exact(4) {
                // composite on white
                let a = p[3] as u32;
                for c in &p[..3] {
                    rgb.push(((*c as u32 * a + 255 * (255 - a)) / 255) as u8);
                }
            }
        }
        png::ColorType::Grayscale => px.iter().for_each(|&g| rgb.extend_from_slice(&[g, g, g])),
        png::ColorType::GrayscaleAlpha => {
            for p in px.chunks_exact(2) {
                let g = ((p[0] as u32 * p[1] as u32 + 255 * (255 - p[1] as u32)) / 255) as u8;
                rgb.extend_from_slice(&[g, g, g]);
            }
        }
        _ => return None,
    }
    Some(pdf::Image { width: w, height: h, data: miniz_oxide::deflate::compress_to_vec_zlib(&rgb, 6) })
}

/// Renders an HTML document to PDF bytes.
pub fn render(html: &str, opts: &Options) -> Vec<u8> {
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
        if let Some(img) = decode_png(bytes) {
            lookup_table.insert(src.clone(), (images.len(), img.width as f32, img.height as f32));
            images.push(img);
        }
    }
    let lookup = |src: &str| lookup_table.get(src).copied();

    let sink = pdf::Paginator::new(opts.page_width, opts.page_height, opts.margin, opts.zoom, images, opts.compression);
    let width_px = (opts.page_width - 2.0 * opts.margin) / (opts.zoom * 0.75);
    let mut layouter = layout::Layouter::new(sheet, sink, &lookup);
    let root_style = css::Style::root();
    layouter.flow(doc.root(), &root_style, 0.0, width_px, 0.0);
    let out = layouter.sink.finish();
    if timing {
        eprintln!("total: {:?}", t0.elapsed());
    }
    out
}

#[cfg(feature = "python")]
mod python {
    use pyo3::prelude::*;
    use pyo3::types::{PyBytes, PyString};
    use std::collections::HashMap;

    /// html_to_pdf(html, zoom=0.4, images=None, compression=3) -> bytes
    #[pyfunction]
    #[pyo3(signature = (html, zoom=0.4, images=None, compression=3))]
    fn html_to_pdf<'py>(
        py: Python<'py>,
        html: &Bound<'py, PyString>,
        zoom: f32,
        images: Option<HashMap<String, Vec<u8>>>,
        compression: u8,
    ) -> PyResult<Bound<'py, PyBytes>> {
        let opts = super::Options { zoom, images: images.unwrap_or_default(), compression, ..Default::default() };
        // borrows Python's UTF-8 copy of the string; no second copy of a large document
        let html: &str = html.to_str()?;
        let out = py.detach(|| super::render(html, &opts));
        Ok(PyBytes::new(py, &out))
    }

    #[pymodule]
    fn leanpdf(m: &Bound<'_, PyModule>) -> PyResult<()> {
        m.add_function(wrap_pyfunction!(html_to_pdf, m)?)?;
        Ok(())
    }
}
