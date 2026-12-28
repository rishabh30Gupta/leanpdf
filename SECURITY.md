# Security policy

## Reporting a vulnerability

Please report security problems privately at
**<https://github.com/rishabh30Gupta/leanpdf/security/advisories/new>** (GitHub's "Report a vulnerability"
form), not in a public issue. Include the input that triggers the problem if you can.

Once a fix is ready it is released straight away, and the advisory is published with credit to you, unless
you prefer not to be named.

## How a report is handled

1. **Acknowledge.** The maintainer replies in the private advisory to confirm the report has been received.
2. **Confirm and assess.** The maintainer reproduces the problem, works out which versions are affected, and
   rates its severity with CVSS in the advisory.
3. **Fix in private.** The fix and a regression test are prepared in the advisory's private fork, so nothing
   is public before a release exists.
4. **Release.** The fix is merged and released through the usual automatic pipeline (a `fix:` or `security:`
   change leads straight to a signed release; see RELEASING.md).
5. **Disclose.** The advisory is published with the fixed version, a CVE identifier requested through GitHub,
   and credit to the reporter unless they asked not to be named. The release notes link to it.

If a report turns out not to be a vulnerability, the maintainer explains why in the advisory and closes it.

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
| `@page` rules | 64, each margin box's `content` at most 32 strings or counters and 512 characters | `css::MAX_PAGE_RULES`, `css::MAX_CONTENT_PIECES`, `css::MAX_CONTENT_CHARS` |
| Lengths and font size | ±100,000 px and 1,000 px; NaN and infinity are ignored | css |
| Font files | 64 MiB each; must parse as TrueType with glyf outlines, or rendering stops with an error | font.rs |

- **Memory safety.** The crate contains no `unsafe` code. Dependencies are checked against the RustSec advisory
  database in CI on every push and daily.

The regression tests for these guarantees are in `tests/hostile.rs`.

## What you can and cannot expect

These are the security requirements leanpdf is built and tested to meet:

- Rendering any input, however hostile, returns a PDF or an error within the limits above. It does not crash,
  hang, run code, read files or open network connections.
- The PDF contains only what the document and the caller's images describe, and links only to `http:`, `https:`
  and `mailto:` targets.
- Releases are signed and come with build provenance, so you can check that a download was built by this
  repository's release workflow from a tagged commit (see "Checking a release" in RELEASING.md).

What leanpdf does not do, so you must handle it yourself:

- **The HTTP service has no authentication and no rate limiting per client.** It serves HTTPS (TLS 1.2 and 1.3)
  with your certificate, and plain HTTP only if you set `LEANPDF_ALLOW_HTTP=true`. Decide who may call it with a
  network policy, a private network or a proxy. Its limits protect the service from one heavy request, not from
  many callers.
- **It does not sanitise the content.** Text in the HTML appears in the PDF. If the HTML is built from user
  input, escaping that input is the caller's job, as it would be for a web page.
- **It does not encrypt or sign PDFs**, and it does not remove metadata you put in the document.
- **JPEG files are passed through unchanged** (see above), so their safety rests on the PDF reader.

## Assurance case

Why the requirements above hold, in the structure the OpenSSF Best Practices criteria ask for.

### Threat model and trust boundaries

The attacker controls the HTML (and possibly the images) given to leanpdf, and wants to read data, reach other
systems, run code, or deny service. The trust boundaries are:

1. **Caller to renderer:** the HTML string, the image bytes and the options passed to `render`. Everything that
   crosses it is treated as untrusted. Options are checked for range; HTML and images are parsed defensively.
2. **Network to HTTP service:** the request body and query string. Traffic is encrypted with TLS 1.2 or 1.3 by
   default. The server checks the body size, the option names and values and the text encoding before
   rendering.
3. **Renderer to PDF reader:** the output. leanpdf writes only the PDF objects it generates itself, and only
   allow-listed link targets, so a document cannot make the reader run script or open local files.
4. **Source to release:** the build. Releases are built in GitHub Actions from a tagged commit, signed with
   Sigstore and attested with SLSA provenance; dependencies are locked and audited.

### Secure design principles applied

- **Least privilege:** the renderer has no file, network or process access at all; the container runs as a
  non-root user with a read-only root file system, and CI workflows get read-only tokens, raised per job only
  where a job must write.
- **Fail-safe defaults:** unknown CSS, unknown options and unknown link schemes are ignored or rejected rather
  than guessed at; the server stops at start-up on a bad setting instead of running with a default.
- **Economy of mechanism:** one small Rust crate with a handful of dependencies, no JavaScript engine and no
  browser.
- **Complete mediation:** every limit is checked where the input is read (parser, cascade, layout, image
  decoder), not only at the entry point.
- **Defence in depth:** memory safety from Rust, explicit resource limits, a render timeout and concurrency
  limit in the server, and container hardening.

### Common weaknesses countered

| Weakness | How it is countered | Evidence |
|---|---|---|
| Server-side request forgery, local file read (CWE-918, CWE-22) | No URL fetching or file reading exists in the renderer | design; `tests/render.rs` |
| Uncontrolled resource consumption (CWE-400, CWE-770) | Limits on input, pages, images, nesting, rules, lengths; server timeouts | `tests/hostile.rs`; weekly fuzzing |
| Memory-safety errors (CWE-787, CWE-125, CWE-416) | Safe Rust only (`#![forbid(unsafe_code)]`) | compiler; fuzzing |
| Stack overflow from deep nesting (CWE-674) | Nesting depth capped at 256 | `tests/hostile.rs` |
| Integer overflow in sizes (CWE-190) | Sizes clamped and checked before allocation | `tests/hostile.rs` |
| Script injection through links (CWE-79 in the reader) | Link scheme allow-list | `tests/features.rs` |
| Vulnerable dependencies (CWE-1395) | cargo-deny, cargo-audit, OSV-Scanner, Dependabot, Trivy | `.github/workflows/security.yml` |
| Tampered releases (CWE-494) | Signed checksums, provenance, signed images | RELEASING.md |

## Security reviews

The latest review is [docs/security-review-2026-12.md](docs/security-review-2026-12.md) (December 2026): its
method, the requirements checked, and its findings and how each was handled.
