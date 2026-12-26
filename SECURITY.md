# Security policy

## Reporting a vulnerability

Please report security problems privately at
**<https://github.com/rishabh30Gupta/leanpdf/security/advisories/new>** (GitHub's "Report a vulnerability"
form), not in a public issue. Include the input that triggers the problem if you can.

Once a fix is ready it is released straight away, and the advisory is published with credit to you, unless
you prefer not to be named.

## Supported versions

Only the latest release gets security fixes. Fixes are released as soon as they are merged: dependency fixes
are merged and released automatically once every check passes (see RELEASING.md).

## How the project watches for vulnerabilities

- RustSec, OSV and cargo-deny check every dependency daily and on every change.
- Dependabot opens a pull request as soon as an advisory affects a dependency or the base image.
- CodeQL scans the code, zizmor the workflows and Gitleaks the history on every change.
- Trivy scans the container image on every change, and the published images daily. The binary in the image
  carries its crate list (cargo-auditable), so the scan covers the Rust dependencies too.
- The renderer is fuzzed weekly and on every change to it.
- Releases are signed: see "Verify a download" in RELEASING.md.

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
  database in CI on every push and daily.

The regression tests for these guarantees are in `tests/hostile.rs`.
