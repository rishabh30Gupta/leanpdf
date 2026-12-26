#!/bin/bash
# SPDX-FileCopyrightText: 2026 The leanpdf contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
# Runs every renderer on all three document shapes, each in its own container limited to 2 CPUs.
# Usage (from the repository root): bench/run.sh   -> bench/results.jsonl
set -u
cd "$(dirname "$0")/.."
docker build -q -f bench/Dockerfile -t leanbench . >/dev/null || exit 1
OUT=bench/results.jsonl; : > "$OUT"
r() {
  local line
  line=$(timeout 900 docker run --rm --cpus=2 --shm-size=1g leanbench python bench.py "$@" 2>&1 | grep '^{' | tail -1)
  [ -n "$line" ] || line="{\"shape\": \"$1\", \"engine\": \"$2\", \"n\": $3, \"note\": \"failed or took over 15 min\"}"
  echo "$line" | tee -a "$OUT"
}
for n in 1000 10000 50000; do for e in leanpdf wkhtmltopdf chromium plutoprint; do r statement $e $n; done; done
for n in 1000 10000; do r statement weasyprint $n; done
r statement xhtml2pdf 1000
for n in 1000 8000; do for e in leanpdf wkhtmltopdf chromium plutoprint; do r itemised $e $n; done; done
r itemised weasyprint 1000
r itemised xhtml2pdf 1000
for n in 200 2000; do for e in leanpdf wkhtmltopdf chromium plutoprint weasyprint; do r report $e $n; done; done
r report xhtml2pdf 200
