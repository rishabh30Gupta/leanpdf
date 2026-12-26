# SPDX-FileCopyrightText: 2026 The leanpdf contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
# Benchmark image: leanpdf built from this repository, plus the renderers it is compared with.
# Build from the repository root:  docker build -f bench/Dockerfile -t leanbench .

# base images pinned by digest; Dependabot proposes updates
FROM rust:1-slim-trixie@sha256:ad7ede69a91f2774ba938f9beeb7971568f056854f269b7be7b27cfb4d72062e AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY tests ./tests
RUN PYO3_NO_PYTHON=1 cargo build --locked --release --lib --features python

FROM python:3.12-slim@sha256:df5f432ededef71dda688441d1e57f631b2427541ac6cce5cf65da41745d3f76
# wkhtmltopdf has no Debian 13 package; its last release (bookworm build) is used, checked against its SHA-256
ARG WKHTMLTOX_SHA256=98ba0d157b50d36f23bd0dedf4c0aa28c7b0c50fcdcdc54aa5b6bbba81a3941d
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates libatomic1 \
        libpango-1.0-0 libpangoft2-1.0-0 libharfbuzz-subset0 \
    && curl -fsSL -o /tmp/w.deb https://github.com/wkhtmltopdf/packaging/releases/download/0.12.6.1-3/wkhtmltox_0.12.6.1-3.bookworm_amd64.deb \
    && echo "$WKHTMLTOX_SHA256  /tmp/w.deb" | sha256sum -c - \
    && apt-get install -y --no-install-recommends /tmp/w.deb && rm /tmp/w.deb \
    && rm -rf /var/lib/apt/lists/*
# every Python package, dependencies included, is pinned to a version and checked against its hashes
COPY bench/requirements.txt /tmp/requirements.txt
RUN pip install --no-cache-dir --require-hashes -r /tmp/requirements.txt \
    && playwright install --with-deps chromium \
    && rm -rf /var/lib/apt/lists/*
COPY --from=build /src/target/release/libleanpdf.so /usr/local/lib/python3.12/site-packages/leanpdf.abi3.so
COPY bench/bench.py /bench/bench.py
WORKDIR /bench
