# SPDX-FileCopyrightText: 2026 The leanpdf contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
# leanpdf-server container image: a static binary on distroless, running as a non-root user.
#
#   docker build -t leanpdf-server .
#   docker run --rm -p 8080:8080 --read-only -v "$PWD/tls:/tls:ro" \
#     -e LEANPDF_TLS_CERT=/tls/cert.pem -e LEANPDF_TLS_KEY=/tls/key.pem leanpdf-server
#   curl --data-binary @examples/report.html https://localhost:8080/render -o report.pdf
#
# Base images are pinned by digest; Dependabot proposes updates.

FROM rust:1.100-alpine3.23@sha256:3157e5819a3f58357087727fe303b55d8a135258d965fc99ad6060f33dd870c3 AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY server server
# cargo-auditable embeds the list of crates (and their versions) in the binary, so image scanners such as Trivy
# can check the Rust dependencies inside the shipped image, not only the base image
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    cargo install --locked cargo-auditable@0.7.8
# musl links statically: the binary needs nothing from the base image
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo auditable build --locked --release -p leanpdf-server \
    && cp target/release/leanpdf-server /leanpdf-server

FROM gcr.io/distroless/static-debian13:nonroot@sha256:8ce6dd87e9823c5b48dcfb2c8604714ccb351ce59607327bcc4957448da279b5
LABEL org.opencontainers.image.title="leanpdf-server" \
      org.opencontainers.image.description="HTML to PDF over HTTP, without a browser" \
      org.opencontainers.image.source="https://github.com/rishabh30Gupta/leanpdf" \
      org.opencontainers.image.licenses="MIT OR Apache-2.0"
COPY --from=build /leanpdf-server /leanpdf-server
USER 65532:65532
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=3s --start-period=2s CMD ["/leanpdf-server", "healthcheck"]
ENTRYPOINT ["/leanpdf-server"]
