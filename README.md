# leanpdf

A small, fast, low-memory HTML-to-PDF renderer written in Rust, with a Python binding.

It is made for **generated, table-heavy documents** such as invoices, statements and reports: Jinja2 or other
template output with tables, inline CSS and no JavaScript. It does not use Chromium, WebKit or any browser
engine. It never touches the network or the file system.

It is **not a general browser engine.** It implements the subset of HTML and CSS such documents typically use
(listed below) and lays it out the way a browser would.

## Why

Rendering a synthetic 8,000-row invoice (about 1,150 A4 pages) from a real-world Jinja2 template. Each run was
in its own container limited to 2 CPUs. Peak memory is the whole container, Python included.

| Renderer | Time | Peak memory |
|---|---|---|
| **leanpdf** | **1.2 s** | **80 MB** |
| wkhtmltopdf 0.12.6.1 | 38 s | 830 MB |
| Chromium (Playwright `page.pdf`) | 30 s | 2,697 MB |
| PlutoPrint | 37 s | 794 MB |
| WeasyPrint 70 (4,000 rows) | 1,061 s | 4,151 MB |

About 0.6 s and 54 MB of leanpdf's figures are Python building the HTML. Rendering two such documents at the
same time peaked at 157 MB.

## Use from Python

```python
import leanpdf

pdf_bytes = leanpdf.html_to_pdf(
    html,                                   # str: the rendered document
    zoom=0.4,                               # CSS px scale, like wkhtmltopdf --zoom
    images={"logo.png": open("logo.png", "rb").read()},   # optional; <img src> -> PNG bytes
    compression=3,                          # zlib level for page content, 0-10
)
```

The GIL is released while rendering. An `<img>` whose `src` is not in `images` is left blank: nothing is fetched.
A document or option out of bounds raises `ValueError` (see Security).

## Use from Rust or the command line

```rust
let pdf: Vec<u8> = leanpdf::render(&html, &leanpdf::Options::default())?;   // Result<Vec<u8>, leanpdf::Error>
```

```bash
leanpdf examples/invoice.html invoice.pdf --zoom 0.6 --image logo.png=path/to/logo.png
```

## What it supports

- **HTML:** any tags. Unknown tags act like `<div>` or `<span>`. The parser is forgiving, the way template
  output needs:
  - a missing `<tr>`;
  - a `</th>` that closes a `<td>`;
  - cells and rows closed implicitly;
  - an included template's own `<html>/<head>/<body>`;
  - comments, entities and unquoted attributes.
- **CSS:** inline `style`, `<style>` blocks with tag, `.class`, `#id`, descendant and `:first-child` /
  `:last-child` selectors. Properties:
  - `display` (block, inline, flex row, table parts, none)
  - `width` and `height` (px, %, em, pt, mm)
  - `margin` (including negative and `auto` centering)
  - `padding`
  - `border` and `border-*` (on or off, 1px)
  - `text-align`, `font-weight`, `font-size`
  - `page-break-inside: avoid`
- **Tables:** automatic column widths like a browser (min- and max-content, explicit widths, `colspan`),
  vertical centering and collapsed borders. Page breaks fall between rows, and a row is never split.
- **Text:** Helvetica and Helvetica-Bold, the PDF built-in fonts, so nothing is embedded and files stay small.
  Characters are limited to Windows-1252 (Latin-1 plus €, curly quotes and dashes). Anything else prints as `?`.
- **Images:** PNG, passed in by the caller.

## What it does not do (yet)

- No JavaScript, no external stylesheets, and no web fonts.
- No `float` text wrapping (floats are laid out as blocks), no `position`, no grid, no background colours and no
  rounded corners.
- No `rowspan`.
- No non-Latin scripts. Embedding a Unicode font is the natural next step.

If your documents use something not listed above, check the output.

## How it stays small

- **Parsing:** one `Vec` of nodes that point into the input string, so text is never copied. Whitespace inside
  table structure is dropped.
- **Layout:** works on one continuous strip. Each finished line or table row goes straight to the paginator.
- **Pages:** each PDF page is compressed and written as soon as it is full, so the laid-out document is never held
  in memory.
- **Fonts:** none are embedded.

## Security

It never fetches URLs or reads files, has no JavaScript and contains no `unsafe` code. Hostile input gets an
error or a bounded PDF, never a crash or a hang: input size, pages, image size, nesting depth, columns, style
rules and lengths all have limits. See [SECURITY.md](SECURITY.md) for the threat model and the limits, and
`tests/hostile.rs` for the tests. Dependencies are audited against RustSec in CI.

## Build

```bash
cargo build --release                                  # library + CLI
cargo test --release
PYO3_NO_PYTHON=1 cargo build --release --lib --features python   # Python module (abi3, Python 3.10+)
# copy target/release/libleanpdf.so to leanpdf.abi3.so on your PYTHONPATH, or build a wheel with maturin
```

`DUMP_TREE=1 leanpdf in.html out.pdf` prints the parsed element tree. `LEANPDF_TIMING=1` prints timings.

## Code layout

| File | Purpose |
|---|---|
| `src/dom.rs` | Compact, forgiving HTML parser |
| `src/css.rs` | Style parsing, selector matching and the cascade |
| `src/layout.rs` | Block, inline, flex and table layout |
| `src/pdf.rs` | Page breaking and PDF writing |
| `src/metrics.rs` | Helvetica character widths, generated by `tools/gen_widths.py` from Liberation Sans (metric-compatible) |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your
option.
