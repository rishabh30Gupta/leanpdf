# Security policy

## Reporting a vulnerability

Please report security problems privately through GitHub's **"Report a vulnerability"** button on the
repository's Security tab, not in a public issue. Include the input that triggers the problem if you can.

## Threat model

leanpdf is meant to render HTML that may contain untrusted text, and it is designed to fail safely:

- **No network or file access.** It never fetches URLs or reads files. Images are only the PNG or JPEG bytes the
  caller passes in. There is no JavaScript and there are no external stylesheets. This rules out the server-side
  request forgery and local-file-read class of bugs (for example wkhtmltopdf's CVE-2022-35583).
- **Safe links.** `<a href>` becomes a clickable link only for `http:`, `https:` and `mailto:` targets of up to
  2,048 characters with no control characters. `javascript:`, `file:`, relative paths and anything else are drawn
  as text with no link, so a document cannot make a PDF viewer run script or open a local file.
- **JPEG images are passed through.** leanpdf reads only a JPEG's size from its header and puts the file in the
  PDF unchanged; the PDF viewer decodes it. Callers who pass in JPEGs from untrusted sources rely on the reader's
  JPEG decoder, as they would when serving the JPEG on its own. PNGs are decoded by leanpdf and re-encoded.
- **Bounded resources.** Hostile or broken input returns an error or a bounded PDF. It never crashes the host
  process, never hangs and never allocates without limit. The limits:

| Limit | Default | Where |
|---|---|---|
| HTML size | 512 MiB | `Options::max_input_bytes` |
| Pages | 50,000 | `Options::max_pages` |
| Image size | 25 megapixels per image, with decoder memory capped | `Options::max_image_pixels` |
| Element nesting depth | 256 (deeper elements are kept but flattened) | `dom::MAX_DEPTH` |
| Columns and colspan | 1,000 | layout |
| Rowspan | 65,534, and never past the table's last row | layout |
| Border width | 100 px | css |
| Line height | 100 times the font size, or 100,000 px | css |
| Link target length | 2,048 characters | layout |
| Style rules | 2,000 | `css::MAX_RULES` |
| Lengths and font size | ±100,000 px and 1,000 px; NaN and infinity are ignored | css |
| Font files | 64 MiB each; must parse as TrueType with glyf outlines, or rendering stops with an error | font.rs |

- **Memory safety.** The crate contains no `unsafe` code. Dependencies are checked against the RustSec advisory
  database in CI on every push and weekly.

The regression tests for these guarantees are in `tests/hostile.rs`.
