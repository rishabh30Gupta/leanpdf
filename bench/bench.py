"""Generic HTML-to-PDF benchmark: synthetic documents (no real data), every engine at 100% scale, A4.

usage: python bench.py SHAPE ENGINE N
  SHAPE  statement (one long table of N rows) | itemised (N small boxed tables, kept together)
  ENGINE leanpdf | wkhtmltopdf | chromium | weasyprint | plutoprint | xhtml2pdf
Prints one JSON line: pages, seconds, peak container memory (cgroup, what Kubernetes enforces).
"""
import io, json, os, sys, tempfile, threading, time
import jinja2

SHAPE, ENGINE, N = sys.argv[1], sys.argv[2], int(sys.argv[3])
CG = "/sys/fs/cgroup/memory.current"

TEMPLATE = """<!DOCTYPE html>
<html><head><style>
  body { font-family: Helvetica, Arial, sans-serif; font-size: 12px; }
  table, th, td { border: 1px solid black; border-collapse: collapse; }
  th, td { padding: 3px 5px; text-align: left; }
  td:last-child, th:last-child { text-align: right; }
  h3 { margin: 16px 0 6px 0; }
</style></head><body>
<div style="display: flex; margin-bottom: 24px;">
  <div style="width: 300px;"><h2>Example Co.</h2><div>1 Sample Street<br>Springfield</div></div>
  <div style="margin-left: 120px; width: 260px;">
    <div>Invoice Number : INV-0001</div><div>Invoice Date : 2026-12-01</div><div>Account : Acme &amp; Sons</div>
  </div>
</div>
<h3>Summary</h3>
<table style="width: 100%;">
  <tr><td style="width: 75%;">Line items</td><td>{{ items|length }}</td></tr>
  <tr><td>Subtotal</td><td>${{ total }}</td></tr>
  <tr><th>Total</th><th>${{ total }}</th></tr>
</table>
<h3>Details</h3>
{% if shape == "statement" %}
<table style="width: 100%;">
  <tr><th>#</th><th>Description</th><th>Date</th><th>Location</th><th>Qty</th><th>Unit</th><th>Amount</th></tr>
  {% for it in items %}<tr><td>{{ it.n }}</td><td>{{ it.desc }}</td><td>{{ it.date }}</td><td>{{ it.loc }}</td><td>{{ it.qty }}</td><td>${{ it.unit }}</td><td>${{ it.amount }}</td></tr>
  {% endfor %}
</table>
{% else %}
{% for it in items %}<table style="width: 100%; page-break-inside: avoid; margin-bottom: 8px;">
  <tr><th colspan="3" style="border: none;">Item {{ it.n }}: {{ it.desc }}<br>Date: {{ it.date }}<br>Location: {{ it.loc }}</th></tr>
  <tr><th style="width: 50%;">Charge</th><th style="width: 25%;">Qty</th><th style="width: 25%;">Amount</th></tr>
  <tr><td>Base price</td><td>{{ it.qty }}</td><td>${{ it.unit }}</td></tr>
  <tr><td>Fees</td><td>1</td><td>$2.50</td></tr>
  <tr><th colspan="2">Total</th><th>${{ it.amount }}</th></tr>
</table>
{% endfor %}
{% endif %}
</body></html>"""

items = [dict(n=i + 1, desc="Standard service package %05d" % i, date="2026-11-%02d" % (i % 28 + 1),
              loc="Location %s" % "ABCDE"[i % 5], qty=1 + i % 3, unit="29.99", amount="%.2f" % (29.99 * (1 + i % 3)))
         for i in range(N)]
html = jinja2.Template(TEMPLATE, autoescape=True).render(items=items, total="%.2f" % sum(float(i["amount"]) for i in items), shape=SHAPE)

peak = 0
stop = False
def sampler():
    global peak
    while not stop:
        try: peak = max(peak, int(open(CG).read()))
        except Exception: pass
        time.sleep(0.02)
threading.Thread(target=sampler, daemon=True).start()
base = int(open(CG).read())
t0 = time.time()

if ENGINE == "leanpdf":
    import leanpdf
    pdf = leanpdf.html_to_pdf(html, zoom=1.0)
elif ENGINE == "wkhtmltopdf":
    import pdfkit
    pdf = pdfkit.from_string(html, False, options={"page-size": "A4", "encoding": "UTF-8", "disable-smart-shrinking": None, "quiet": None})
elif ENGINE == "chromium":
    from playwright.sync_api import sync_playwright
    with sync_playwright() as p:
        b = p.chromium.launch()
        pg = b.new_page(); pg.set_content(html, wait_until="load")
        pdf = pg.pdf(format="A4", margin=dict(top="10mm", bottom="10mm", left="10mm", right="10mm")); b.close()
elif ENGINE == "weasyprint":
    from weasyprint import HTML
    pdf = HTML(string=html).write_pdf()
elif ENGINE == "plutoprint":
    import plutoprint
    d = tempfile.mkdtemp(); op = os.path.join(d, "o.pdf")
    book = plutoprint.Book(plutoprint.PAGE_SIZE_A4); book.load_html(html); book.write_to_pdf(op)
    pdf = open(op, "rb").read()
elif ENGINE == "xhtml2pdf":
    from xhtml2pdf import pisa
    buf = io.BytesIO(); pisa.CreatePDF(html, dest=buf); pdf = buf.getvalue()
secs = time.time() - t0
if os.environ.get("SAVE"): open(os.environ["SAVE"], "wb").write(pdf)
time.sleep(0.1); stop = True
from pypdf import PdfReader
print(json.dumps(dict(shape=SHAPE, engine=ENGINE, n=N, html_mb=round(len(html) / 2**20, 1), pages=len(PdfReader(io.BytesIO(pdf)).pages),
      secs=round(secs, 2), peak_mb=round(peak / 2**20), before_render_mb=round(base / 2**20), pdf_mb=round(len(pdf) / 2**20, 2))))
