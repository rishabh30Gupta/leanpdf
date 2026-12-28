<p align="center">
  <img src="site/assets/mark.svg" width="56" height="56" alt="">
</p>

<h1 align="center">leanpdf</h1>

<p align="center">
  <b>HTML to PDF without a browser.</b><br>
  A small, fast, memory-light renderer in Rust, with a Python binding, a command-line tool and a signed container service.
</p>

<p align="center">
  <a href="https://github.com/rishabh30Gupta/leanpdf/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/rishabh30Gupta/leanpdf?color=0b3d2e&label=release"></a>
  <a href="https://github.com/rishabh30Gupta/leanpdf/actions/workflows/ci.yml"><img alt="Tests" src="https://github.com/rishabh30Gupta/leanpdf/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/rishabh30Gupta/leanpdf/actions/workflows/security.yml"><img alt="Security" src="https://github.com/rishabh30Gupta/leanpdf/actions/workflows/security.yml/badge.svg?branch=main"></a>
  <a href="https://github.com/rishabh30Gupta/leanpdf/actions/workflows/container.yml"><img alt="Container" src="https://github.com/rishabh30Gupta/leanpdf/actions/workflows/container.yml/badge.svg?branch=main"></a>
  <a href="https://scorecard.dev/viewer/?uri=github.com/rishabh30Gupta/leanpdf"><img alt="OpenSSF Scorecard" src="https://api.scorecard.dev/projects/github.com/rishabh30Gupta/leanpdf/badge"></a>
  <a href="https://www.bestpractices.dev/projects/18740"><img alt="OpenSSF Best Practices" src="https://www.bestpractices.dev/projects/18740/badge"></a>
  <a href="#license"><img alt="License: MIT or Apache-2.0" src="https://img.shields.io/badge/license-MIT%20or%20Apache--2.0-5e554a"></a>
</p>

<p align="center">
  <a href="https://rishabh30gupta.github.io/leanpdf/">Website</a> ·
  <a href="#quick-start">Quick start</a> ·
  <a href="#benchmarks">Benchmarks</a> ·
  <a href="server/README.md">HTTP service</a> ·
  <a href="https://github.com/rishabh30Gupta/leanpdf/releases">Releases</a> ·
  <a href="#roadmap">Roadmap</a>
</p>

<p align="center">
  <img src="site/assets/demo.png" width="880" alt="The leanpdf-server demo page: HTML on the left, the rendered one-page account statement on the right, 3.8 KB in 60 ms">
</p>

leanpdf turns HTML into PDF for documents you generate: reports, statements, invoices, letters, receipts, tickets,
certificates and data exports. It lays out HTML and CSS the way a browser would for the large part of CSS that
printed documents use, without Chromium, WebKit or any other browser engine. It never touches the network or the
file system, so it is safe to run on documents that contain untrusted text.

<table>
  <tr><td><b>About 15 times faster</b></td><td>than headless Chromium on a 637-page report: 0.31 s against 4.56 s</td></tr>
  <tr><td><b>About 30 times less memory</b></td><td>24 MB against Chromium's 743 MB on the same report</td></tr>
  <tr><td><b>Pages match Chromium</b></td><td>the same page count on every benchmark document Chromium could print</td></tr>
  <tr><td><b>A 1.8 MB container</b></td><td>static binary on distroless, non-root, signed, with an SBOM and provenance</td></tr>
  <tr><td><b>Safe on hostile input</b></td><td>no <code>unsafe</code> code, no network or file access, limits on size, pages, time and memory, fuzzed in CI</td></tr>
</table>

## Quick start

**Python** (wheels for Linux, macOS and Windows on the [release page](https://github.com/rishabh30Gupta/leanpdf/releases/latest))

```python
import leanpdf

pdf = leanpdf.html_to_pdf("<h1>Hello</h1><p>From leanpdf</p>", page_size="A4")
open("hello.pdf", "wb").write(pdf)
```

**Images and fonts from Python**

leanpdf never fetches files, web fonts or `@font-face` resources, so your code reads the files and passes their bytes in:

```python
from pathlib import Path

import leanpdf

html = '<img src="logo.png" alt="Logo"><h1>Statement</h1><p>Total due</p>'
pdf = leanpdf.html_to_pdf(
    html,
    images={"logo.png": Path("logo.png").read_bytes()},
    font=Path("DejaVuSans.ttf").read_bytes(),
    bold_font=Path("DejaVuSans-Bold.ttf").read_bytes(),
)
Path("statement.pdf").write_bytes(pdf)
```

The `images` key must match the HTML `<img src>` exactly, and each value is raw PNG or JPEG bytes. An image with no matching key renders as a blank area; leanpdf does not fetch it. `font` and `bold_font` take TrueType bytes with a `glyf` table. `bold_font` is optional, and omitting both fonts uses the built in font.

**Command line** (static binaries on the release page)

```bash
leanpdf examples/report.html report.pdf --page-size Letter
```

**HTTP service**, with a demo page at <https://localhost:8080/>. It serves HTTPS with your certificate, and plain
HTTP only when you allow it (for a quick local try, or behind a proxy that terminates TLS):

```bash
docker run --rm -p 8080:8080 --read-only -v "$PWD/tls:/tls:ro" \
  -e LEANPDF_TLS_CERT=/tls/cert.pem -e LEANPDF_TLS_KEY=/tls/key.pem ghcr.io/rishabh30gupta/leanpdf-server:latest
curl --data-binary @examples/report.html 'https://localhost:8080/render?page_size=A4' -o report.pdf

# or, on your own machine only:
docker run --rm -p 127.0.0.1:8080:8080 --read-only -e LEANPDF_ALLOW_HTTP=true ghcr.io/rishabh30gupta/leanpdf-server:latest
```

**Rust**

```rust
let pdf: Vec<u8> = leanpdf::render(&html, &leanpdf::Options::default())?;
```

## Benchmarks

<p align="center">
  <img src="site/assets/bench-report.svg" width="880" alt="Time to render a 637-page report: leanpdf 0.31 s, Chromium 4.56 s, PlutoPrint 4.71 s, wkhtmltopdf 8.29 s. Peak memory: leanpdf 24 MB, PlutoPrint 181 MB, wkhtmltopdf 191 MB, Chromium 743 MB.">
</p>

All three document shapes from the reproducible benchmark in [`bench/`](bench/): the median of three runs, each
renderer in its own container limited to 2 CPUs. Peak memory is the whole container, Python and the generated HTML
included.

| Document | leanpdf | Chromium (Playwright) | PlutoPrint | wkhtmltopdf |
|---|---|---|---|---|
| Report, 2,000 sections, 637 pages | **0.31 s, 24 MB** | 4.6 s, 743 MB | 4.7 s, 181 MB | 8.3 s, 191 MB |
| 10,000-row table, about 200 pages | **0.37 s, 27 MB** | 4.8 s, 1,633 MB | 2.5 s, 203 MB | 10.2 s, 162 MB |
| 8,000 boxed items, 1,144 pages | **0.44 s, 33 MB** | 7.0 s, 1,205 MB | 6.5 s, 340 MB | 13.3 s, 329 MB |

On a 50,000-row table (about 1,000 pages) leanpdf took 0.68 s and 83 MB, PlutoPrint 25 s and wkhtmltopdf 154 s;
Chromium failed to print it. leanpdf and Chromium give the same page count on every document above. See
[`bench/README.md`](bench/README.md) for WeasyPrint and xhtml2pdf, versions, method and how to run it yourself.

## Run as a service

`leanpdf-server` puts the renderer behind HTTP, for apps that would rather call a service than link a library:

- **Endpoints:** `POST /render`, `/healthz` and `/readyz` checks, Prometheus `/metrics`, and a demo page at `/`.
- **Secure by default:** HTTPS with TLS 1.2 and 1.3 (post-quantum key exchange preferred); plain HTTP only when
  `LEANPDF_ALLOW_HTTP=true` is set, for running behind a proxy that terminates TLS.
- **Under load:** limits on body size, pages, render time and concurrent renders. It answers `503` with
  `Retry-After` when every slot is busy, instead of slowing down.
- **Operations:** JSON logs, settings from environment variables checked at start-up, and a graceful shutdown on
  SIGTERM (readiness fails first, running renders finish).
- **Image:** a static binary on distroless, running as a non-root user with a read-only root filesystem. Built for
  amd64 and arm64.

Endpoints, settings, metrics and example queries: [server/README.md](server/README.md).

## How it is built and shipped

Every change goes through the same automated pipeline, and every published file can be traced back to the commit
and workflow that built it.

| Stage | What runs |
|---|---|
| **Test** | Unit, layout and hostile-input tests on Linux, macOS and Windows; the minimum Rust version; Python wheels on Python 3.10 and 3.13; every example PDF checked with qpdf |
| **Scan** | CodeQL, cargo-audit (RustSec), cargo-deny (licences and sources), OSV-Scanner, Gitleaks, zizmor for the workflows, dependency review on pull requests, OpenSSF Scorecard; dependencies and the published images are rescanned daily |
| **Fuzz** | libFuzzer on the renderer, on every pull request that changes the code and weekly |
| **Container** | Built and smoke-tested locked down on every pull request (read-only, no capabilities), then scanned with Trivy; on `main`, built for amd64 and arm64, pushed to GHCR with an SBOM and SLSA provenance, and signed with cosign |
| **Release** | A version tag builds binaries, wheels and the source package, signed checksums with SLSA provenance, a GitHub release with the changelog, the versioned image and the PyPI release |
| **Update** | Dependabot for Rust crates, GitHub Actions and base images, merged and released automatically once every check passes; every action and base image is pinned by digest |

Check an image before you run it:

```bash
cosign verify ghcr.io/rishabh30gupta/leanpdf-server:latest \
  --certificate-identity-regexp '^https://github.com/rishabh30Gupta/leanpdf/' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
gh attestation verify oci://ghcr.io/rishabh30gupta/leanpdf-server:latest --owner rishabh30Gupta
```

How a release is made: [RELEASING.md](RELEASING.md).

## What it supports

<details>
<summary><b>HTML, CSS, tables, text, images and pages</b>: the full list</summary>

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
  - `gap` and `column-gap` between flex items (items with set widths shrink to make room, like a browser)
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
- **Pages:** A3, A4, A5, A6, B5, Letter, Legal, Tabloid or Executive, portrait or landscape, any margin.
- **Headers, footers and page numbers:** the six `@page` margin boxes `@top-left`, `@top-center`, `@top-right`,
  `@bottom-left`, `@bottom-center` and `@bottom-right`, each centred in the page margin. `content` takes strings,
  `counter(page)` and `counter(pages)` (with an optional list style, such as `upper-roman`); `font-size`,
  `font-weight` and `color` style the text. `@page :first` changes or removes (`content: none`) them on the first
  page:

  ```css
  @page {
    @top-right { content: "Quarterly report"; font-size: 11px; color: #57606a; }
    @bottom-center { content: "Page " counter(page) " of " counter(pages); font-size: 11px; }
  }
  @page :first { @top-right { content: none; } }
  ```

</details>

## What it does not do (yet)

- No JavaScript, no external stylesheets, and no web fonts.
- No `float` text wrapping (floats are laid out as blocks), no `position`, no grid, no rounded corners, no dashed
  or dotted borders, and no background images.
- No italic (the built-in fonts and the font options are a regular and a bold face).
- `@page` size and margins are not read: set them with the page size and margin options. Margin boxes hold one
  line of text each, with no images, no HTML (running elements) and no `:left` / `:right` pages.
- No complex text shaping, no right-to-left text, and no font fallback (a character the font lacks is drawn as
  its missing-glyph box).

If your documents use something not listed above, check the output.

## Roadmap

The aim is a general HTML-to-PDF renderer for documents, safe and small. This is the plan for 2027, in rough
order:

1. **Page furniture:** headers, footers and page numbers are done (`@page` margin boxes); next are `@page` size
   and margins, and running elements (HTML, such as a logo, in a header).
2. **Layout:** floats with text wrapping, `position` (relative, absolute, fixed per page), full flexbox (wrapping,
   `justify-content`, `align-items`) and grid.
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

**Not planned**, because each would break those rules or turn leanpdf into a browser: running JavaScript,
fetching stylesheets, fonts or images over the network by itself, reading local files named in the HTML, and
rendering web pages built for screens rather than documents. Larger changes are discussed in an issue first
(see [GOVERNANCE.md](GOVERNANCE.md)).

## Python options

```python
import leanpdf

pdf_bytes = leanpdf.html_to_pdf(
    html,                                   # str: the rendered document
    zoom=1.0,                               # CSS px scale: 1 prints like a browser at 100%
    images={"logo.png": open("logo.png", "rb").read()},   # optional; <img src> -> PNG or JPEG bytes
    compression=3,                          # zlib level for page content, 0-10
    font=None, bold_font=None,              # optional TrueType bytes (both or neither): any script they cover
    pixel_snap=False,                       # True: lay out like wkhtmltopdf (see below)
    page_size="A4",                         # A3, A4, A5, A6, B5, Letter, Legal, Tabloid or Executive
    landscape=False,
    margin_mm=None,                         # page margin on every side; default 10 mm
)
```

The GIL is released while rendering. An `<img>` whose `src` is not in `images` is left blank: nothing is fetched.
A document or option out of bounds raises `ValueError` (see Security).

## Command-line options

```bash
leanpdf examples/statement.html statement.pdf --page-size Letter
leanpdf examples/invoice.html invoice.pdf --image logo.png=path/to/logo.png --landscape --margin-mm 15
leanpdf in.html out.pdf --zoom 0.4 --font DejaVuSans.ttf DejaVuSans-Bold.ttf --pixel-snap
leanpdf --help
```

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

Releases are automatic: a merged `fix:` or `feat:` pull request leads to a release pull request, which merges
itself once its checks pass and publishes everything. Security fixes from Dependabot go through the same path
with no one involved. See [RELEASING.md](RELEASING.md).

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

## Contributing

Bug reports and pull requests are welcome: see [CONTRIBUTING.md](CONTRIBUTING.md). Every fix and feature
comes with a test. How the code fits together is in [ARCHITECTURE.md](ARCHITECTURE.md), how decisions are made
in [GOVERNANCE.md](GOVERNANCE.md), and the code of conduct in [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md).

## License

Licensed under either of [Apache License, Version 2.0](LICENSE-APACHE) or [MIT license](LICENSE-MIT), at your
option.
