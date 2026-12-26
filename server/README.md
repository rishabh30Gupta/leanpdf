# leanpdf-server

An HTTP service around leanpdf: send HTML, get a PDF back.

```bash
docker run --rm -p 8080:8080 --read-only -v "$PWD/tls:/tls:ro" \
  -e LEANPDF_TLS_CERT=/tls/cert.pem -e LEANPDF_TLS_KEY=/tls/key.pem ghcr.io/rishabh30gupta/leanpdf-server:latest
curl --data-binary @report.html 'https://localhost:8080/render?page_size=Letter&margin_mm=15' -o report.pdf
```

The service serves **HTTPS only** (TLS 1.2 and 1.3) when it has a certificate. Without one it refuses to start,
unless `LEANPDF_ALLOW_HTTP=true` says plain HTTP is wanted: use that only on your own machine, or behind a proxy
or Kubernetes ingress that terminates TLS (then probes use `scheme: HTTP`; with a certificate, `scheme: HTTPS`).
Every response carries `X-Content-Type-Options: nosniff` and `Cache-Control: no-store`, and over HTTPS
`Strict-Transport-Security`.

`/metrics` needs no authentication: it shows request and render counts and timings, never document content. Limit
who can reach it with a network policy if those counts are sensitive.

Open <https://localhost:8080/> for a demo page that renders HTML you type and shows the PDF beside it. The page
is built into the binary and loads nothing from elsewhere; its Content-Security-Policy only lets it call this
server.

## Endpoints

| Method and path | What it does |
|---|---|
| `GET /` | A demo page: edit HTML, render it with the options below, see and download the PDF, and the endpoint list. |
| `POST /render` | The body is the HTML, as UTF-8. Returns `application/pdf`. |
| `GET /healthz` | Liveness: `200 ok` while the process is up. |
| `GET /readyz` | Readiness: `200 ready`, or `503` once shutdown has started. |
| `GET /metrics` | Prometheus metrics. |
| `GET /version` | `{"version":"0.1.0"}` |

### Options for /render

Options go in the query string. An unknown option is an error, so a typo doesn't go unnoticed.

| Option | Values | Default |
|---|---|---|
| `page_size` | A3, A4, A5, A6, B5, Letter, Legal, Tabloid, Executive | A4 |
| `landscape` | true or false | false |
| `margin_mm` | number | 10 |
| `zoom` | number; 1 prints like a browser at 100% | 1 |
| `compression` | 0 to 10 | 3 |
| `pixel_snap` | true or false; lays out like wkhtmltopdf | false |

### Errors

Errors are JSON: `{"error":"..."}`.

| Status | When |
|---|---|
| 400 | An unknown or malformed option, or a body that isn't UTF-8 |
| 413 | The body is larger than `LEANPDF_MAX_BODY_BYTES` |
| 422 | The document can't be rendered: too many pages, or an option out of range |
| 503 | Every render slot stayed busy for `LEANPDF_QUEUE_TIMEOUT_MS`; comes with `Retry-After: 1` |
| 504 | The render took longer than `LEANPDF_RENDER_TIMEOUT_MS` |

## Settings

Settings are environment variables, read at start-up. A bad value stops the server with exit code 2 and a
message, rather than running with a setting you didn't mean.

| Variable | Default | Meaning |
|---|---|---|
| `LEANPDF_ADDR` | `0.0.0.0:8080` | Address to listen on |
| `LEANPDF_TLS_CERT`, `LEANPDF_TLS_KEY` | none | PEM files of the certificate chain and private key; serve HTTPS |
| `LEANPDF_ALLOW_HTTP` | `false` | `true` serves plain HTTP when no certificate is set; otherwise the service refuses to start |
| `LEANPDF_MAX_BODY_BYTES` | 10485760 (10 MiB) | Largest HTML accepted |
| `LEANPDF_MAX_PAGES` | 2000 | Most pages in one document |
| `LEANPDF_CONCURRENCY` | one per CPU | Renders at the same time |
| `LEANPDF_QUEUE_TIMEOUT_MS` | 5000 | How long a request waits for a free slot |
| `LEANPDF_RENDER_TIMEOUT_MS` | 30000 | How long one render may take |
| `LEANPDF_SHUTDOWN_GRACE_MS` | 5000 | After SIGTERM, how long `/readyz` fails before the listener closes |
| `LEANPDF_FONT`, `LEANPDF_BOLD_FONT` | built-in Helvetica | Paths of a TrueType pair to draw text with, for scripts beyond Western European |

## Behaviour under load and at shutdown

- **Limited concurrency.** Rendering uses the CPU, so the server runs at most `LEANPDF_CONCURRENCY` renders
  at once and makes the rest wait. A request that waits too long gets `503` with `Retry-After`, so a load
  balancer or client can try another replica instead of piling up.
- **Timeouts.** A render that runs past its timeout gets `504`. Its slot is only freed when the render really
  ends, so a run of slow documents can't push the server past its CPU budget.
- **Graceful shutdown.** On SIGTERM or Ctrl-C, `/readyz` starts returning `503` so the load balancer stops
  sending traffic. The listener closes after `LEANPDF_SHUTDOWN_GRACE_MS`, and requests already running finish
  before the process exits with code 0. In Kubernetes, keep `terminationGracePeriodSeconds` above the grace
  period plus the render timeout.

## Metrics

| Metric | Type | Labels |
|---|---|---|
| `leanpdf_http_requests_total` | counter | `route`, `code` |
| `leanpdf_renders_total` | counter | `outcome`: ok, bad_request, unprocessable, too_large, busy, timeout, crashed |
| `leanpdf_render_duration_seconds` | histogram | from 5 ms to 30 s |
| `leanpdf_input_bytes_total`, `leanpdf_output_bytes_total` | counter | |
| `leanpdf_renders_in_flight` | gauge | |
| `leanpdf_render_slots` | gauge | |
| `leanpdf_build_info` | gauge | `version` |
| `process_resident_memory_bytes` | gauge | |

Two example queries:

```promql
# 95th-percentile render time over 5 minutes
histogram_quantile(0.95, sum by (le) (rate(leanpdf_render_duration_seconds_bucket[5m])))
# share of renders turned away because the server was busy
sum(rate(leanpdf_renders_total{outcome="busy"}[5m])) / sum(rate(leanpdf_renders_total[5m]))
```

## Logs

The server writes one JSON line to stdout per request, and one for each start-up, shutdown and error. Health
checks and metric scrapes aren't logged.

```json
{"ts":1766484000.123,"level":"info","msg":"request","method":"POST","path":"/render","status":200,"ms":4.2}
```

## The container image

- **Build:** a static musl binary on `gcr.io/distroless/static`, with no shell and no package manager. It runs
  as user 65532 and works with a read-only root filesystem and every capability dropped.
- **Health check:** the image's `HEALTHCHECK` calls `leanpdf-server healthcheck`, a built-in check, because
  the image has no curl.
- **Tested in CI:** every pull request builds the image and runs [smoke-test.sh](smoke-test.sh) on it, locked
  down as above. The test checks every endpoint, a real render, the metrics and a clean SIGTERM shutdown.
  Trivy then scans the image and fails the build on any fixable High or Critical vulnerability; the results
  are shown under the repository's Security tab.
- **Published:** on `main` and on each release, CI builds amd64 and arm64 on native runners and pushes them to
  GHCR with an SBOM and SLSA provenance. It then joins them under one tag and signs that tag with cosign
  (keyless).

To check where an image came from before you run it:

```bash
gh attestation verify oci://ghcr.io/rishabh30gupta/leanpdf-server:latest --owner rishabh30Gupta
cosign verify ghcr.io/rishabh30gupta/leanpdf-server:latest \
  --certificate-identity-regexp '^https://github.com/rishabh30Gupta/leanpdf/' \
  --certificate-oidc-issuer https://token.actions.githubusercontent.com
```
