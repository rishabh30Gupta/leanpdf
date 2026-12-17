# Benchmark

Compares leanpdf with other HTML-to-PDF renderers on two synthetic documents, generated with Jinja2 from the
same template in `bench.py`. The data is made up.

- **statement:** a header, a summary table and one long table of N line items.
- **itemised:** N small boxed tables, one per item, each with `page-break-inside: avoid`. This is the shape of
  many invoices and reports.

Every renderer gets the same HTML (with `<!DOCTYPE html>`), at A4 and 100% scale. Each run is in its own
container limited to 2 CPUs. "Peak memory" is the container's cgroup `memory.current` sampled every 20 ms, the
figure Kubernetes compares with a pod's limit. It includes Python and the generated HTML (`before_render_mb`
in the results), not just the renderer.

## Run it

```bash
bench/run.sh            # from the repository root; builds bench/Dockerfile, writes bench/results.jsonl
docker run --rm --cpus=2 leanbench python bench.py itemised leanpdf 8000    # a single run
```

## Results (17 Dec 2026)

Linux host, Docker, 2 CPUs per run. Versions:
- leanpdf 0.1.0
- wkhtmltopdf 0.12.6.1 (patched Qt)
- Chromium 160 via Playwright 1.66.0
- PlutoPrint 0.24.0
- WeasyPrint 70.0
- xhtml2pdf 0.2.29

Raw numbers are in [`results.jsonl`](results.jsonl).

**statement, 50,000 rows (about 1,000 pages)**

| Renderer | Time | Peak memory |
|---|---|---|
| **leanpdf** | **0.68 s** | **83 MB** |
| PlutoPrint | 13.3 s | 983 MB |
| wkhtmltopdf | 76.5 s | 717 MB |
| Chromium | failed: `Page.printToPDF: Printing failed` | |

**statement, 10,000 rows (about 200 pages)**

| Renderer | Time | Peak memory |
|---|---|---|
| **leanpdf** | **0.13 s** | **27 MB** |
| PlutoPrint | 1.7 s | 202 MB |
| Chromium | 2.6 s | 1,632 MB |
| wkhtmltopdf | 5.3 s | 161 MB |
| WeasyPrint | 40.9 s | 1,420 MB |

**itemised, 8,000 items (1,144 pages)**

| Renderer | Time | Peak memory |
|---|---|---|
| **leanpdf** | **0.27 s** | **32 MB** |
| PlutoPrint | 3.0 s | 340 MB |
| Chromium | 4.1 s | 1,218 MB |
| wkhtmltopdf | 5.9 s | 328 MB |

**1,000 rows or items**

| Renderer | Time | Peak memory |
|---|---|---|
| leanpdf | 0.01–0.03 s | 14–16 MB |
| wkhtmltopdf, Chromium, PlutoPrint | 0.5–1.1 s | 36–306 MB |
| WeasyPrint | 5.0–13.8 s | 205–515 MB |
| xhtml2pdf | 6.6–7.4 s | 128–154 MB |

## Layout agreement

On a 60-item check:
- leanpdf, Chromium and wkhtmltopdf gave **identical page counts** on both shapes.
- Text widths agreed within 0.6 pt.

At larger sizes:
- On *itemised*, leanpdf matches Chromium and wkhtmltopdf exactly (1,144 pages).
- On *statement*, it uses about 4% fewer pages (193 against Chromium's 201 at 10,000 rows), because its table
  rows come out slightly shorter.
- PlutoPrint and xhtml2pdf lay out differently, so their page counts are higher.

Without a doctype, Chromium and wkhtmltopdf use quirks mode, where tables don't inherit the body's font size.
leanpdf always follows standards mode, which is why the template declares `<!DOCTYPE html>`.
