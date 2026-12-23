# leanpdf

A small, fast, low-memory HTML-to-PDF renderer written in Rust, with a Python binding.
Website: <https://rishabh30gupta.github.io/leanpdf/>

It turns HTML documents into PDF without a browser: reports, statements, invoices, letters, receipts, tickets,
certificates, data exports, anything you would otherwise print from a template through Chromium or wkhtmltopdf.
It does not use Chromium, WebKit or any browser engine, and it never touches the network or the file system,
so it is safe to run on documents that contain untrusted text.

It lays out HTML and CSS the way a browser would, for the large part of CSS that printed documents use (listed
below), and it is growing toward the rest: see the [roadmap](#roadmap). It is not a browser: there is no
JavaScript.

## Why

Synthetic documents from the reproducible benchmark in [`bench/`](bench/): the median of three runs, each renderer
in its own container limited to 2 CPUs. Peak memory is the whole container, Python and the generated HTML
included.

| Document | leanpdf | Chromium (Playwright) | PlutoPrint | wkhtmltopdf |
|---|---|---|---|---|
| Report, 2,000 sections, 637 pages | **0.31 s, 24 MB** | 4.6 s, 743 MB | 4.7 s, 181 MB | 8.3 s, 191 MB |
| 10,000-row table, about 200 pages | **0.37 s, 27 MB** | 4.8 s, 1,633 MB | 2.5 s, 203 MB | 10.2 s, 162 MB |
| 8,000 boxed items, 1,144 pages | **0.44 s, 33 MB** | 7.0 s, 1,205 MB | 6.5 s, 340 MB | 13.3 s, 329 MB |

On a 50,000-row table (about 1,000 pages) leanpdf took 0.68 s and 83 MB, PlutoPrint 25 s and wkhtmltopdf 154 s;
Chromium failed to print it. leanpdf and Chromium give the same page count on every document above. See
[`bench/README.md`](bench/README.md) for WeasyPrint and xhtml2pdf, versions, method and how to run it yourself.

## Use from Python

```python
import leanpdf

pdf_bytes = leanpdf.html_to_pdf(
    html,                                   # str: the rendered document
    zoom=1.0,                               # CSS px scale: 1 prints like a browser at 100%
    images={"logo.png": open("logo.png", "rb").read()},   # optional; <img src> -> PNG or JPEG bytes
    compression=3,                          # zlib level for page content, 0-10
    font=None, bold_font=None,              # optional TrueType bytes (both or neither): any script they cover
    pixel_snap=False,                       # True: lay out like wkhtmltopdf (see below)
    page_size="A4",                         # A3, A4, A5, Letter, Legal or Tabloid
    landscape=False,
    margin_mm=None,                         # page margin on every side; default 10 mm
)
```

The GIL is released while rendering. An `<img>` whose `src` is not in `images` is left blank: nothing is fetched.
A document or option out of bounds raises `ValueError` (see Security).

## Use from Rust or the command line

```rust
let pdf: Vec<u8> = leanpdf::render(&html, &leanpdf::Options::default())?;   // Result<Vec<u8>, leanpdf::Error>
```

```bash
leanpdf examples/statement.html statement.pdf --page-size Letter
leanpdf examples/invoice.html invoice.pdf --image logo.png=path/to/logo.png --landscape --margin-mm 15
leanpdf in.html out.pdf --zoom 0.4 --font DejaVuSans.ttf DejaVuSans-Bold.ttf --pixel-snap
leanpdf --help
```

## Run as a service

`leanpdf-server` puts the renderer behind HTTP, for apps that would rather call a service than link a library.
It ships as a small container image: a static binary on distroless, running as a non-root user, for amd64 and
arm64, signed with cosign and published with an SBOM and build provenance.

```bash
docker run --rm -p 8080:8080 --read-only ghcr.io/rishabh30gupta/leanpdf-server:latest
curl --data-binary @examples/report.html 'localhost:8080/render?page_size=A4' -o report.pdf
```

It has health and readiness checks, Prometheus metrics, JSON logs, limits on size, pages, time and concurrency,
and a graceful shutdown. Endpoints and settings: [server/README.md](server/README.md).

## Replacing wkhtmltopdf

Moving existing templates off wkhtmltopdf? To produce the same pages it did, use the same `--zoom`, pass the font
it drew with and turn on `pixel_snap`. On Debian and
Ubuntu that font is DejaVu Sans (package `fonts-dejavu-core`), wkhtmltopdf's usual default sans-serif:

```python
regular = open("/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf", "rb").read()
bold = open("/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf", "rb").read()
pdf = leanpdf.html_to_pdf(html, zoom=0.4, font=regular, bold_font=bold, pixel_snap=True)   # same --zoom as before
```

`pixel_snap` follows the WebKit engine inside wkhtmltopdf:
- It lays out in whole device pixels: font sizes, line heights, margins, padding and widths.
- A 1-pixel collapsed table border takes 0 pixels on the top and left and 1 on the bottom and right.
- Auto-sized columns get its widths.
- The top margin at the start of the first page is dropped.

Measured against wkhtmltopdf 0.12.6 on a set of table-heavy business document templates, page counts matched in
every case tested. Most text lands within 1–2 pt of where wkhtmltopdf put it.

One known difference: in very long single tables, wkhtmltopdf makes an occasional row a few pixels taller, at
irregular points that follow no rule in the HTML, so rows can drift slightly over many pages.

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
  - `display` (block, inline, flex row, table parts, list-item, none)
  - `width` and `height` (px, %, em, rem, pt, mm)
  - `margin` (including negative and `auto` centering), with margin collapsing like a browser
  - `float: left|right` and `overflow` start a new block formatting context (the float itself is laid out as a block)
  - `padding`
  - `border`, `border-*`, `border-width`, `border-color` (solid lines of any width and colour)
  - `color`, `background` and `background-color` (hex, `rgb()`, `rgba()` and named colours)
  - `text-align`, `font-weight`, `font-size`, `line-height`, `text-transform`, `text-decoration: underline`,
    `white-space: nowrap`, `vertical-align` (top, middle, bottom) in table cells
  - `list-style-type` (disc, decimal, alpha, roman, none)
  - `page-break-before`, `page-break-after` and `page-break-inside: avoid` (and their `break-*` names)
- **HTML attributes:** `bgcolor`, `valign`, `align`, `width`, a table's `border` and `cellpadding`,
  `<font color>`, `<ol start>` and `<li value>`.
- **Tables:** automatic column widths like a browser (min- and max-content, explicit widths, also on cells with a
  `colspan`), `colspan` and `rowspan`, vertical alignment and collapsed borders. Page breaks fall between rows; a
  `<thead>` is repeated at the top of every page the table continues on. A row taller than a page is split
  between lines of text, so nothing is lost.
- **Lists:** `<ul>` and `<ol>` with markers and the usual indent.
- **Links:** `<a href>` to `http:`, `https:` or `mailto:` becomes a clickable link in the PDF.
- **Document title:** `<title>` becomes the PDF's title.
- **Text:**
  - By default, Helvetica and Helvetica-Bold, the PDF built-in fonts, so nothing is embedded and files stay small.
    These are limited to Windows-1252 characters (Latin-1 plus €, curly quotes and dashes); anything else prints as `?`.
  - With `font` and `bold_font`, any TrueType (glyf) fonts. Only the glyphs used are embedded, with a ToUnicode map
    so the text can be copied and searched. Any script the font covers works; there is no complex shaping
    (Arabic joining, Indic reordering).
  - Lines break at spaces and after a hyphen between letters or digits.
- **Images:** PNG and JPEG, passed in by the caller.
- **Pages:** A3, A4, A5, Letter, Legal or Tabloid, portrait or landscape, any margin.

## What it does not do (yet)

- No JavaScript, no external stylesheets, and no web fonts.
- No `float` text wrapping (floats are laid out as blocks), no `position`, no grid, no rounded corners, no dashed
  or dotted borders, and no background images.
- No italic (the built-in fonts and the font options are a regular and a bold face).
- No `@page` rules, page headers or footers, or page numbers.
- No complex text shaping, no right-to-left text, and no font fallback (a character the font lacks is drawn as
  its missing-glyph box).

If your documents use something not listed above, check the output.

## Roadmap

The aim is a general HTML-to-PDF renderer for documents, safe and small. In rough order:

1. **Page furniture:** `@page` size and margins, running headers and footers, page numbers ("Page 3 of 12").
2. **Layout:** floats with text wrapping, `position` (relative, absolute, fixed per page), full flexbox (wrapping,
   `justify-content`, `align-items`, `gap`) and grid.
3. **Text:** italic and bold-italic faces, `font-family` with several fonts and fallback between them,
   `letter-spacing`, `text-indent`, justified text, `white-space: pre`.
4. **Selectors:** child (`>`), sibling (`+`, `~`), attribute (`[type=x]`) and `:nth-child()` selectors.
5. **Boxes:** rounded corners, dashed and dotted borders, `box-sizing`, `min-`/`max-width`, background images.
6. **Images and graphics:** SVG, data URIs, and an optional resolver the caller provides for image URLs.
7. **Documents:** a PDF outline from headings, internal links (`href="#id"`), and tagged PDF and PDF/A for
   accessibility and archiving.
8. **Text shaping:** right-to-left scripts and complex shaping.
9. **Distribution:** wheels for Linux, macOS and Windows on PyPI, and the crate on crates.io.

Each step keeps the same rules: no network or file access unless the caller provides it, bounded time and memory
for any input, and output that stays the same for documents that already render well.

## How it stays small

- **Parsing:** one `Vec` of nodes that point into the input string, so text is never copied. Whitespace inside
  table structure is dropped.
- **Layout:** works on one continuous strip. Each finished line or table row goes straight to the paginator.
- **Pages:** each PDF page is compressed and written as soon as it is full, so the laid-out document is never held
  in memory.
- **Fonts:** none embedded by default; with TrueType fonts, a subset of only the glyphs used.

## Security

It never fetches URLs or reads files, has no JavaScript and contains no `unsafe` code. Hostile input gets an
error or a bounded PDF, never a crash or a hang: input size, pages, image size, nesting depth, columns, style
rules, lengths and font size all have limits. See [SECURITY.md](SECURITY.md) for the threat model and the limits, and
`tests/hostile.rs` for the tests. Dependencies are audited against RustSec in CI.

## Build

```bash
cargo build --release                                  # library + CLI
cargo test --release
PYO3_NO_PYTHON=1 cargo build --release --lib --features python   # Python module (abi3, Python 3.10+)
# copy target/release/libleanpdf.so to leanpdf.abi3.so on your PYTHONPATH, or build a wheel with maturin
```

`DUMP_TREE=1 leanpdf in.html out.pdf` prints the parsed element tree. `LEANPDF_TIMING=1` prints timings.

```bash
cargo run --release -p leanpdf-server                    # the HTTP service, on port 8080
docker build -t leanpdf-server . && server/smoke-test.sh leanpdf-server   # its image, tested locked down
```

Releases are built by CI from a version tag: see [RELEASING.md](RELEASING.md).

## Code layout

| File | Purpose |
|---|---|
| `src/dom.rs` | Compact, forgiving HTML parser |
| `src/css.rs` | Style parsing, selector matching and the cascade |
| `src/layout.rs` | Block, inline, flex and table layout |
| `src/pdf.rs` | Page breaking and PDF writing |
| `src/font.rs` | Built-in and TrueType fonts: metrics, encoding, subsetting, and the whole-pixel line metrics |
| `src/metrics.rs` | Helvetica character widths, generated by `tools/gen_widths.py` from Liberation Sans (metric-compatible) |
| `server/` | The HTTP service, its container smoke test and its documentation |
| `.github/workflows/` | Tests, security scans, fuzzing, container image, releases and the website |

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your
option.
