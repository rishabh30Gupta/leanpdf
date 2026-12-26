#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 The leanpdf contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Every source file must carry the project's copyright and licence lines near the top (checked in CI).
# Usage: tools/check-headers.sh
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
missing=0
while IFS= read -r f; do
  head -n 5 "$f" | grep -q 'SPDX-License-Identifier: MIT OR Apache-2.0' &&
    head -n 5 "$f" | grep -q 'SPDX-FileCopyrightText: .* The leanpdf contributors' && continue
  echo "missing copyright or licence header: $f"
  missing=1
done < <(git ls-files '*.rs' '*.py' '*.sh' 'Dockerfile' '*/Dockerfile' '*.html' ':!:examples/*' ':!:bench/*.html')
exit "$missing"
