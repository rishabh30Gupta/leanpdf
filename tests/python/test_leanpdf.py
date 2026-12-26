# SPDX-FileCopyrightText: 2026 The leanpdf contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
"""Smoke tests for the Python module, run in CI against the built wheel: python tests/python/test_leanpdf.py"""
import pathlib
import re
import threading

import leanpdf

ROOT = pathlib.Path(__file__).resolve().parents[2]


def pages(pdf: bytes) -> int:
    return len(re.findall(rb"/Type /Page[\n /]", pdf))


def media_box(pdf: bytes) -> str:
    return re.search(rb"/MediaBox \[([^\]]*)\]", pdf).group(1).decode()


def test_examples_render():
    for name in ["invoice.html", "statement.html"]:
        pdf = leanpdf.html_to_pdf((ROOT / "examples" / name).read_text(), zoom=0.75)
        assert pdf.startswith(b"%PDF-") and pages(pdf) == 1, name


def test_page_options():
    html = "<p>x</p>"
    assert media_box(leanpdf.html_to_pdf(html)) == "0 0 595.28 841.89"
    assert media_box(leanpdf.html_to_pdf(html, page_size="Letter")) == "0 0 612 792"
    assert media_box(leanpdf.html_to_pdf(html, page_size="a4", landscape=True)) == "0 0 841.89 595.28"


def test_bad_input_raises_value_error():
    for kwargs in [dict(page_size="B9"), dict(margin_mm=500), dict(zoom=0), dict(compression=11),
                   dict(images={"x.png": b"not an image"})]:
        try:
            leanpdf.html_to_pdf("<img src=x.png>", **kwargs)
        except ValueError:
            continue
        raise AssertionError("no ValueError for %r" % kwargs)


def test_renders_in_threads():
    # the GIL is released while rendering: threads must not interfere with each other
    rows = "".join("<tr><td>%d</td></tr>" % i for i in range(2000))
    out = []
    threads = [threading.Thread(target=lambda: out.append(leanpdf.html_to_pdf("<table>%s</table>" % rows)))
               for _ in range(4)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert len(out) == 4 and len(set(out)) == 1


def test_version():
    assert re.fullmatch(r"\d+\.\d+\.\d+", leanpdf.__version__)


if __name__ == "__main__":
    for name, fn in sorted(globals().items()):
        if name.startswith("test_"):
            fn()
            print("ok", name)
