#!/usr/bin/env bash
# SPDX-FileCopyrightText: 2026 The leanpdf contributors
# SPDX-License-Identifier: MIT OR Apache-2.0
# Smoke test for the leanpdf-server image: run it locked down, check every endpoint, then stop it with SIGTERM.
#   server/smoke-test.sh IMAGE
set -euo pipefail

image=${1:?usage: smoke-test.sh IMAGE}
name=leanpdf-smoke-$$
port=${PORT:-18080}
out=$(mktemp -d)
cleanup() { docker rm -f "$name" >/dev/null 2>&1 || true; rm -rf "$out"; }
trap cleanup EXIT

fail() { echo "FAIL: $*" >&2; docker logs "$name" >&2 || true; exit 1; }
pass() { echo "ok   $*"; }

# without a certificate, and without LEANPDF_ALLOW_HTTP=true, the service refuses to start
status=0
refused=$(docker run --rm --read-only --cap-drop ALL "$image" 2>&1) || status=$?
[ "$status" = 2 ] && grep -q 'LEANPDF_TLS_CERT' <<<"$refused" || fail "started without TLS or LEANPDF_ALLOW_HTTP (exit $status)"
pass "refuses plain HTTP unless asked"

# a throwaway self-signed certificate, readable by the image's non-root user
openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:P-256 -nodes -days 1 -subj /CN=localhost \
  -addext 'subjectAltName=DNS:localhost' -keyout "$out/key.pem" -out "$out/cert.pem" 2>/dev/null
chmod 755 "$out" && chmod 644 "$out/key.pem" "$out/cert.pem"

# the same hardening a Kubernetes pod would use: read-only root, no capabilities, no privilege escalation
docker run -d --name "$name" -p "127.0.0.1:$port:8080" \
  --read-only --cap-drop ALL --security-opt no-new-privileges --memory 256m --pids-limit 64 \
  -v "$out:/tls:ro" -e LEANPDF_TLS_CERT=/tls/cert.pem -e LEANPDF_TLS_KEY=/tls/key.pem \
  -e LEANPDF_SHUTDOWN_GRACE_MS=500 "$image" >/dev/null

# every request below is HTTPS, checked against the certificate
curl() { command curl --cacert "$out/cert.pem" "$@"; }
for _ in $(seq 50); do
  curl -fsS "https://localhost:$port/healthz" >/dev/null 2>&1 && break
  sleep 0.1
done
grep -qx ok <<<"$(curl -fsS "https://localhost:$port/healthz")" || fail "/healthz"
pass "/healthz"
grep -qx ready <<<"$(curl -fsS "https://localhost:$port/readyz")" || fail "/readyz"
pass "/readyz"
grep -q '"version"' <<<"$(curl -fsS "https://localhost:$port/version")" || fail "/version"
pass "/version"
grep -q 'HTML in, PDF out' <<<"$(curl -fsS "https://localhost:$port/")" || fail "/ (demo page)"
pass "/ (demo page)"

here=$(cd "$(dirname "$0")/.." && pwd)
code=$(curl -sS -o "$out/report.pdf" -w '%{http_code}' --data-binary @"$here/examples/report.html" \
  -H 'Content-Type: text/html' "https://localhost:$port/render?page_size=A4&margin_mm=10")
[ "$code" = 200 ] || fail "/render returned $code"
[ "$(head -c 5 "$out/report.pdf")" = "%PDF-" ] || fail "/render did not return a PDF"
pass "/render -> $(wc -c <"$out/report.pdf") byte PDF"

code=$(curl -sS -o /dev/null -w '%{http_code}' --data-binary '<p>x</p>' "https://localhost:$port/render?nope=1")
[ "$code" = 400 ] || fail "unknown option returned $code, expected 400"
pass "bad option -> 400"

metrics=$(curl -fsS "https://localhost:$port/metrics")
grep -q 'leanpdf_renders_total{outcome="ok"} 1' <<<"$metrics" || fail "/metrics has no ok render"
grep -q 'leanpdf_render_duration_seconds_count 1' <<<"$metrics" || fail "/metrics has no render duration"
pass "/metrics"

headers=$(curl -fsS -o /dev/null -D - "https://localhost:$port/version")
grep -qi '^strict-transport-security: max-age=' <<<"$headers" || fail "no Strict-Transport-Security header"
grep -qi '^x-content-type-options: nosniff' <<<"$headers" || fail "no X-Content-Type-Options header"
pass "security headers"
command curl -sS --max-time 3 -o /dev/null "http://localhost:$port/healthz" 2>/dev/null &&
  fail "plain HTTP was answered on the HTTPS port"
command curl -sS --max-time 3 -o /dev/null --cacert "$out/cert.pem" --tls-max 1.1 "https://localhost:$port/healthz" 2>/dev/null &&
  fail "TLS 1.1 was accepted"
pass "no plain HTTP, no TLS below 1.2"

docker exec "$name" /leanpdf-server healthcheck || fail "built-in healthcheck"
pass "built-in healthcheck"
user=$(docker inspect -f '{{.Config.User}}' "$image")
[ "$user" = "65532:65532" ] || fail "image runs as '$user', expected 65532:65532"
pass "runs as non-root ($user)"

docker stop -t 10 "$name" >/dev/null
status=$(docker inspect -f '{{.State.ExitCode}}' "$name")
[ "$status" = 0 ] || fail "exit code $status after SIGTERM"
grep -q '"msg":"stopped"' <<<"$(docker logs "$name")" || fail "no clean shutdown in the logs"
pass "graceful shutdown on SIGTERM"

size=$(docker image inspect -f '{{.Size}}' "$image")
echo "image size: $((size / 1024 / 1024)) MB"
echo "all checks passed"
