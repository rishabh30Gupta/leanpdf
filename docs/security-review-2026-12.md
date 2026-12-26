# Security review, December 2026

| | |
|---|---|
| Date | 26 December 2026 |
| Version reviewed | 0.1.3 (commit on `main` after PR #19) |
| Reviewed by | the maintainer, with an AI code assistant reading the code and the automated scanners' results |
| Scope | the renderer (`src/`), the command line, the Python binding, the HTTP service (`server/`), the container image, and the build and release pipeline (`.github/workflows/`) |
| Next review | before 1.0, or by December 2027, whichever is first |

## Method

1. Restated the security requirements and trust boundaries (SECURITY.md, "What you can and cannot expect" and
   "Assurance case") and checked each one against the code.
2. Read the code at each trust boundary: option checks and input limits in `src/lib.rs`, the HTML parser's depth
   limit, the CSS value parsers, image decoding (`decode_png`, `jpeg_info`), link handling, PDF writing, and the
   server's request handling, limits, timeouts and headers.
3. Reviewed the results of the automated tools that run on every change: CodeQL (Rust and Actions), Clippy,
   cargo-audit, cargo-deny, OSV-Scanner, dependency review, Gitleaks, zizmor, Trivy (source, image and the
   published images) and the cargo-fuzz runs.
4. Reviewed the release pipeline: token permissions per job, pinned actions, signing, provenance and who can
   publish.

## Requirements checked

| Requirement | Result |
|---|---|
| No file, network or process access while rendering | Holds. The renderer has no file or socket code; images come only from `Options::images`. |
| Any input gives a PDF or an error within the documented limits | Holds. Every limit in SECURITY.md is checked where the input is read and has a test in `tests/hostile.rs`; fuzzing finds no panics or hangs. |
| Output cannot make a PDF reader run script or open files | Holds. Links are written only for `http:`, `https:` and `mailto:`; all strings are written through `pdf-writer`, which escapes them, so document text cannot inject PDF syntax. |
| Memory safety | Holds. `#![forbid(unsafe_code)]` in the renderer; unsafe code exists only in dependencies and in the PyO3 macros. |
| Releases can be verified | Holds. Signed checksums (Sigstore), SLSA provenance and signed images; publishing uses OIDC with no long-lived tokens. |

## Findings

| # | Finding | Severity | Status |
|---|---|---|---|
| 1 | The HTTP service spoke only plain HTTP, relying on a proxy for TLS. A deployment without a proxy would send documents in clear text. | Medium | **Fixed in 0.2.0:** the service serves HTTPS (TLS 1.2 and 1.3, via rustls) and refuses to start on plain HTTP unless `LEANPDF_ALLOW_HTTP=true` is set. |
| 2 | Only the demo page sent hardening headers; API responses had no `X-Content-Type-Options` or cache control. | Low | **Fixed in 0.2.0:** every response carries `X-Content-Type-Options: nosniff` and `Cache-Control: no-store`; HTTPS responses also carry `Strict-Transport-Security`. |
| 3 | `/metrics` needs no authentication. It exposes request and render counts and timings, no document content. | Low | Accepted, and documented in the server README: restrict it with a network policy if the counts are sensitive. |
| 4 | JPEG files are embedded without being decoded, so their safety rests on the PDF reader's JPEG decoder. | Low | Accepted, and documented in SECURITY.md; callers can re-encode untrusted JPEGs or pass PNGs. |
| 5 | One maintainer: no second person reviews the maintainer's own changes. Required checks catch known issues but not every design mistake. | Process | Open. Recorded in GOVERNANCE.md; a second maintainer is sought. |

No critical or high-severity issues were found. Every automated scanner reported no open findings for the code at
the time of the review.
