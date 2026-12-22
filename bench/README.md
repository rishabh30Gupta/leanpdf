# Benchmark

Compares leanpdf with other HTML-to-PDF renderers on three synthetic documents, generated with Jinja2 from the
templates in `bench.py`. The data is made up.

- **report:** N sections, each with a heading, a paragraph with coloured text, a row of three figure boxes with
  backgrounds and borders, a bulleted list and a small table with a coloured header row. The shape of most
  generated reports.
- **statement:** a header, a summary table and one long table of N line items.
- **itemised:** N small boxed tables, one per item, each with `page-break-inside: avoid`.

Every renderer gets the same HTML (with `<!DOCTYPE html>`), at A4 and 100% scale, with backgrounds printed. Each
run is in its own container limited to 2 CPUs. "Peak memory" is the container's cgroup `memory.current` sampled
every 20 ms, the figure Kubernetes compares with a pod's limit. It includes Python and the generated HTML
(`before_render_mb` in the results), not just the renderer.

Only results that were measured are listed. A renderer missing from a table was not run at that size, because it
takes minutes (WeasyPrint, xhtml2pdf).

## Run it

```bash
bench/run.sh            # from the repository root; builds bench/Dockerfile, writes bench/results.jsonl
docker run --rm --cpus=2 leanbench python bench.py report leanpdf 2000    # a single run
```

## Results (22 Dec 2026)

Linux host (14 cores, desktop in use), Docker, 2 CPUs per run. Every figure is the **median of three full runs**
of the suite; all three are in [`results.jsonl`](results.jsonl) (`secs_all`, `peak_mb_all`). Every renderer gave
the same page count in all three runs. Versions:
- leanpdf 0.1.0 (this repository)
- wkhtmltopdf 0.12.6.1 (patched Qt)
- Chromium via Playwright 1.66.0
- PlutoPrint 0.24.0
- WeasyPrint 70.0
- xhtml2pdf 0.2.29

**report, 2,000 sections (637 pages in leanpdf and Chromium)**

| Renderer | Time | Peak memory | Pages |
|---|---|---|---|
| **leanpdf** | **0.31 s** | **24 MB** | 637 |
| Chromium | 4.56 s | 743 MB | 637 |
| PlutoPrint | 4.71 s | 181 MB | 751 |
| wkhtmltopdf | 8.29 s | 191 MB | 801 |
| WeasyPrint | 84.9 s | 1,425 MB | 715 |

**statement, 50,000 rows (about 1,000 pages)**

| Renderer | Time | Peak memory | Pages |
|---|---|---|---|
| **leanpdf** | **0.68 s** | **83 MB** | 1,001 |
| PlutoPrint | 25.3 s | 973 MB | 1,137 |
| wkhtmltopdf | 154 s | 718 MB | 1,026 |

Chromium failed on this document in all three runs (`Page.printToPDF: Printing failed`).

**statement, 10,000 rows (about 200 pages)**

| Renderer | Time | Peak memory | Pages |
|---|---|---|---|
| **leanpdf** | **0.37 s** | **27 MB** | 201 |
| PlutoPrint | 2.49 s | 203 MB | 228 |
| Chromium | 4.82 s | 1,633 MB | 201 |
| wkhtmltopdf | 10.2 s | 162 MB | 206 |
| WeasyPrint | 94.9 s | 1,412 MB | 214 |

**itemised, 8,000 items (1,144 pages)**

| Renderer | Time | Peak memory | Pages |
|---|---|---|---|
| **leanpdf** | **0.44 s** | **33 MB** | 1,144 |
| PlutoPrint | 6.52 s | 340 MB | 1,334 |
| Chromium | 7.04 s | 1,205 MB | 1,144 |
| wkhtmltopdf | 13.3 s | 329 MB | 1,144 |

**Small documents: report with 200 sections, statement and itemised with 1,000 rows or items**

| Renderer | Time | Peak memory |
|---|---|---|
| leanpdf | 0.04–0.09 s | 14–16 MB |
| PlutoPrint | 0.77–0.91 s | 35–59 MB |
| Chromium | 1.51–2.05 s | 223–306 MB |
| wkhtmltopdf | 1.62–2.43 s | 37–79 MB |
| xhtml2pdf | 7.9–16.1 s | 82–154 MB |
| WeasyPrint | 7.4–31.8 s | 183–515 MB |

## Layout agreement

Page counts from the runs above. leanpdf gives the same page count as Chromium on every document and size that
Chromium could print:

| Document | leanpdf | Chromium | wkhtmltopdf | PlutoPrint |
|---|---|---|---|---|
| report, 200 sections | 64 | 64 | 81 | 76 |
| report, 2,000 sections | 637 | 637 | 801 | 751 |
| statement, 1,000 rows | 21 | 21 | 21 | 23 |
| statement, 10,000 rows | 201 | 201 | 206 | 228 |
| itemised, 1,000 items | 144 | 144 | 144 | 167 |
| itemised, 8,000 items | 1,144 | 1,144 | 1,144 | 1,334 |

Without a doctype, Chromium and wkhtmltopdf use quirks mode, where tables don't inherit the body's font size.
leanpdf always follows standards mode, which is why the template declares `<!DOCTYPE html>`.
