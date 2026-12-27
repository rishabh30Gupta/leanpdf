// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! leanpdf-server: an HTTP service around leanpdf.
//!
//!   GET  /         a demo page: edit HTML, render it, see the PDF, and the endpoint list
//!   POST /render   HTML in the body, options in the query string; returns application/pdf
//!   GET  /healthz  liveness: the process is up
//!   GET  /readyz   readiness: 503 while shutting down
//!   GET  /metrics  Prometheus metrics
//!   GET  /version  the version, as JSON
//!
//! Settings come from environment variables: see config.rs.
mod config;
mod metrics;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use axum::body::{Body, Bytes};
use axum::extract::{DefaultBodyLimit, RawQuery, Request, State};
use axum::http::{header, HeaderValue, Method, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use tokio::sync::Semaphore;

use config::Config;
use metrics::Metrics;

pub struct AppState {
    config: Config,
    metrics: Metrics,
    slots: Arc<Semaphore>,
    ready: AtomicBool,
}

impl AppState {
    pub fn new(config: Config) -> Arc<AppState> {
        let slots = Arc::new(Semaphore::new(config.concurrency));
        Arc::new(AppState { config, metrics: Metrics::default(), slots, ready: AtomicBool::new(true) })
    }
}

pub fn app(state: Arc<AppState>) -> Router {
    Router::new()
        .route("/render", post(render))
        .route("/", get(demo))
        .route("/healthz", get(|| async { "ok\n" }))
        .route("/readyz", get(readyz))
        .route("/metrics", get(metrics))
        .route(
            "/version",
            get(|| async { json(StatusCode::OK, &format!("{{\"version\":\"{}\"}}", env!("CARGO_PKG_VERSION"))) }),
        )
        .layer(DefaultBodyLimit::max(state.config.max_body_bytes))
        .layer(middleware::from_fn_with_state(state.clone(), observe))
        .with_state(state)
}

#[tokio::main]
async fn main() {
    // `leanpdf-server healthcheck`: for container HEALTHCHECK, since the image has no shell or curl
    if std::env::args().nth(1).as_deref() == Some("healthcheck") {
        std::process::exit(if healthcheck() { 0 } else { 1 });
    }
    let config = Config::from_env().unwrap_or_else(|e| {
        log("error", &format!("\"msg\":{}", quote(&e)));
        std::process::exit(2)
    });
    let tls = match &config.tls {
        Some((cert, key)) => Some(load_tls(cert, key).await.unwrap_or_else(|e| {
            log("error", &format!("\"msg\":{}", quote(&e)));
            std::process::exit(2)
        })),
        None => None,
    };
    let state = AppState::new(config.clone());
    let listener = tokio::net::TcpListener::bind(config.addr).await.unwrap_or_else(|e| {
        log("error", &format!("\"msg\":{}", quote(&format!("cannot listen on {}: {e}", config.addr))));
        std::process::exit(1)
    });
    log(
        "info",
        &format!(
            "\"msg\":\"listening\",\"addr\":\"{}\",\"tls\":{},\"version\":\"{}\",\"concurrency\":{},\"custom_font\":{}",
            config.addr,
            tls.is_some(),
            env!("CARGO_PKG_VERSION"),
            config.concurrency,
            config.font.is_some()
        ),
    );
    let shutdown = {
        let state = state.clone();
        async move {
            stop_signal().await;
            // fail readiness first, so the load balancer stops sending traffic, then stop accepting connections;
            // requests already running are allowed to finish
            state.ready.store(false, Ordering::SeqCst);
            log("info", &format!("\"msg\":\"shutting down\",\"grace_ms\":{}", state.config.shutdown_grace.as_millis()));
            tokio::time::sleep(state.config.shutdown_grace).await;
        }
    };
    let served = match tls {
        Some(tls) => {
            // stop accepting once the shutdown signal and grace period are over, then let running requests finish
            let handle = axum_server::Handle::new();
            let stopper = handle.clone();
            tokio::spawn(async move {
                shutdown.await;
                stopper.graceful_shutdown(None);
            });
            let listener = listener.into_std().and_then(|l| l.set_nonblocking(true).map(|()| l));
            match listener {
                Ok(l) => match axum_server::from_tcp_rustls(l, tls) {
                    Ok(server) => server.handle(handle).serve(app(state).into_make_service()).await,
                    Err(e) => Err(e),
                },
                Err(e) => Err(e),
            }
        }
        None => axum::serve(listener, app(state)).with_graceful_shutdown(shutdown).await,
    };
    if let Err(e) = served {
        log("error", &format!("\"msg\":{}", quote(&format!("server error: {e}"))));
        std::process::exit(1)
    }
    log("info", "\"msg\":\"stopped\"");
}

/// The certificate chain and key for HTTPS, with TLS 1.2 and 1.3 only (rustls supports nothing older).
async fn load_tls(
    cert: &std::path::Path,
    key: &std::path::Path,
) -> Result<axum_server::tls_rustls::RustlsConfig, String> {
    // aws-lc-rs is the only crypto provider compiled in (with post-quantum key exchange); installing it twice is
    // harmless
    let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();
    axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
        .await
        .map_err(|e| format!("cannot load the TLS certificate {} and key {}: {e}", cert.display(), key.display()))
}

/// GET /healthz on this container's own port; true on 200. With HTTPS on, a successful connection is enough:
/// the image has no CA certificates to check its own certificate against.
fn healthcheck() -> bool {
    use std::io::{Read, Write};
    use std::net::{SocketAddr, TcpStream};
    use std::time::Duration;
    let port = std::env::var("LEANPDF_ADDR").ok().and_then(|a| a.parse::<SocketAddr>().ok()).map_or(8080, |a| a.port());
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(2)) else { return false };
    if std::env::var_os("LEANPDF_TLS_CERT").is_some() {
        return true;
    }
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    if s.write_all(b"GET /healthz HTTP/1.1\r\nHost: localhost\r\nConnection: close\r\n\r\n").is_err() {
        return false;
    }
    let mut head = [0u8; 12];
    s.read_exact(&mut head).is_ok() && &head[9..12] == b"200"
}

async fn stop_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let term = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut s) => {
                s.recv().await;
            }
            Err(_) => std::future::pending::<()>().await,
        }
    };
    #[cfg(not(unix))]
    let term = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = term => {} }
}

/// The demo page, built into the binary. Self-contained: no external fonts, scripts or requests.
async fn demo() -> Response {
    let mut r = include_str!("demo.html").into_response();
    let h = r.headers_mut();
    h.insert(header::CONTENT_TYPE, HeaderValue::from_static("text/html; charset=utf-8"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; connect-src 'self'; \
             frame-src blob:; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
    );
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    r
}

async fn readyz(State(state): State<Arc<AppState>>) -> Response {
    if state.ready.load(Ordering::SeqCst) {
        (StatusCode::OK, "ready\n").into_response()
    } else {
        (StatusCode::SERVICE_UNAVAILABLE, "shutting down\n").into_response()
    }
}

async fn metrics(State(state): State<Arc<AppState>>) -> Response {
    let mut r = state.metrics.render_text(state.config.concurrency).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("text/plain; version=0.0.4; charset=utf-8"));
    r
}

async fn render(State(state): State<Arc<AppState>>, RawQuery(query): RawQuery, body: Bytes) -> Response {
    let m = &state.metrics;
    let mut opts = match options(query.as_deref().unwrap_or(""), &state.config) {
        Ok(o) => o,
        Err(e) => {
            m.outcome("bad_request");
            return error(StatusCode::BAD_REQUEST, &e);
        }
    };
    let html = match String::from_utf8(body.to_vec()) {
        Ok(h) => h,
        Err(_) => {
            m.outcome("bad_request");
            return error(StatusCode::BAD_REQUEST, "the body must be UTF-8 HTML");
        }
    };
    // wait a little for a free render slot, then give up so callers can retry elsewhere
    let permit = match tokio::time::timeout(state.config.queue_timeout, state.slots.clone().acquire_owned()).await {
        Ok(Ok(p)) => p,
        _ => {
            m.outcome("busy");
            let mut r = error(StatusCode::SERVICE_UNAVAILABLE, "all render slots are busy, retry shortly");
            r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("1"));
            return r;
        }
    };
    if let Some((regular, bold)) = &state.config.font {
        opts.font = Some(regular.clone());
        opts.bold_font = Some(bold.clone());
    }
    let input = html.len();
    let worker = {
        let state = state.clone();
        // the permit moves into the blocking task: the slot stays taken until the render really ends,
        // even when the caller has already been sent a timeout
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let _running = state.metrics.start();
            let start = Instant::now();
            let result = leanpdf::render(&html, &opts);
            (result, start.elapsed())
        })
    };
    match tokio::time::timeout(state.config.render_timeout, worker).await {
        Ok(Ok((Ok(pdf), took))) => {
            m.outcome("ok");
            m.rendered(took, input, pdf.len());
            let mut r = Response::new(Body::from(pdf));
            r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/pdf"));
            r
        }
        Ok(Ok((Err(e), _))) => {
            let code = match e {
                leanpdf::Error::InputTooLarge { .. } => StatusCode::PAYLOAD_TOO_LARGE,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            };
            m.outcome(if code == StatusCode::PAYLOAD_TOO_LARGE { "too_large" } else { "unprocessable" });
            error(code, &e.to_string())
        }
        Ok(Err(_)) => {
            m.outcome("crashed");
            error(StatusCode::INTERNAL_SERVER_ERROR, "the render failed unexpectedly")
        }
        Err(_) => {
            m.outcome("timeout");
            error(StatusCode::GATEWAY_TIMEOUT, "the render took too long")
        }
    }
}

/// Render options from the query string: page_size, landscape, margin_mm, zoom, compression, pixel_snap.
fn options(query: &str, config: &Config) -> Result<leanpdf::Options, String> {
    let mut opts =
        leanpdf::Options { max_input_bytes: config.max_body_bytes, max_pages: config.max_pages, ..Default::default() };
    let (mut size, mut landscape) = ((opts.page_width, opts.page_height), false);
    let flag = |k: &str, v: &str| match v {
        "" | "1" | "true" => Ok(true),
        "0" | "false" => Ok(false),
        _ => Err(format!("{k} must be true or false")),
    };
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
        let number = |what: &str| v.parse::<f32>().ok().filter(|n| n.is_finite()).ok_or(format!("{k} must be {what}"));
        match k {
            "page_size" => {
                size = leanpdf::page_size(v).ok_or(format!(
                    "unknown page_size {v:?}: use A3, A4, A5, A6, B5, Letter, Legal, Tabloid or Executive"
                ))?
            }
            "landscape" => landscape = flag(k, v)?,
            "margin_mm" => opts.margin = number("a number of millimetres")? * 72.0 / 25.4,
            "zoom" => opts.zoom = number("a number")?,
            "compression" => {
                opts.compression = v.parse().ok().filter(|c| *c <= 10).ok_or("compression must be 0-10")?
            }
            "pixel_snap" => opts.pixel_snap = flag(k, v)?,
            _ => return Err(format!("unknown option {k:?}")),
        }
    }
    (opts.page_width, opts.page_height) = if landscape { (size.1, size.0) } else { size };
    Ok(opts)
}

/// Counts every request, and logs it as one JSON line (health checks and scrapes are not logged).
async fn observe(State(state): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let start = Instant::now();
    let (method, path) = (req.method().clone(), req.uri().path().to_string());
    let route = match path.as_str() {
        "/" => "/",
        "/render" => "/render",
        "/healthz" => "/healthz",
        "/readyz" => "/readyz",
        "/metrics" => "/metrics",
        "/version" => "/version",
        _ => "other",
    };
    let mut response = next.run(req).await;
    let headers = response.headers_mut();
    headers.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    if state.config.tls.is_some() {
        headers.insert(header::STRICT_TRANSPORT_SECURITY, HeaderValue::from_static("max-age=31536000"));
    }
    let code = response.status().as_u16();
    state.metrics.request(route, code);
    // the demo page polls /readyz every 5 s, so probes and scrapes stay out of the log
    let probe = method == Method::GET && matches!(route, "/healthz" | "/readyz" | "/metrics");
    if !probe {
        log(
            if code >= 500 { "error" } else { "info" },
            &format!(
                "\"msg\":\"request\",\"method\":\"{method}\",\"path\":{},\"status\":{code},\"ms\":{:.1}",
                quote(&path),
                start.elapsed().as_secs_f64() * 1000.0
            ),
        );
    }
    response
}

fn error(code: StatusCode, msg: &str) -> Response {
    json(code, &format!("{{\"error\":{}}}", quote(msg)))
}

fn json(code: StatusCode, body: &str) -> Response {
    let mut r = (code, body.to_string()).into_response();
    r.headers_mut().insert(header::CONTENT_TYPE, HeaderValue::from_static("application/json"));
    r
}

/// One JSON log line on stdout, for log collectors.
fn log(level: &str, fields: &str) {
    let ts = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0.0, |d| d.as_secs_f64());
    println!("{{\"ts\":{ts:.3},\"level\":\"{level}\",{fields}}}");
}

/// A JSON string literal.
fn quote(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use http_body_util::BodyExt;
    use tower::ServiceExt;

    fn test_config(pairs: &[(&str, &str)]) -> Config {
        let mut pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        pairs.push(("LEANPDF_ALLOW_HTTP".into(), "true".into()));
        Config::from_lookup(move |k| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone())).unwrap()
    }

    async fn call(app: Router, method: &str, uri: &str, body: &str) -> (StatusCode, Vec<u8>, Option<String>) {
        let req = Request::builder().method(method).uri(uri).body(Body::from(body.to_string())).unwrap();
        let res = app.oneshot(req).await.unwrap();
        let status = res.status();
        let kind = res.headers().get(header::CONTENT_TYPE).map(|v| v.to_str().unwrap().to_string());
        (status, res.into_body().collect().await.unwrap().to_bytes().to_vec(), kind)
    }

    #[tokio::test]
    async fn renders_a_pdf() {
        let app = app(AppState::new(test_config(&[])));
        let (code, body, kind) =
            call(app, "POST", "/render?page_size=Letter&landscape&margin_mm=5", "<h1>Hello</h1>").await;
        assert_eq!(code, StatusCode::OK);
        assert_eq!(kind.as_deref(), Some("application/pdf"));
        assert!(body.starts_with(b"%PDF-"));
    }

    #[tokio::test]
    async fn rejects_bad_input() {
        let state = AppState::new(test_config(&[("LEANPDF_MAX_BODY_BYTES", "64")]));
        let (code, body, _) = call(app(state.clone()), "POST", "/render?zoom=abc", "<p>x</p>").await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        assert!(String::from_utf8(body).unwrap().contains("zoom must be a number"));
        let (code, ..) = call(app(state.clone()), "POST", "/render?colour=red", "<p>x</p>").await;
        assert_eq!(code, StatusCode::BAD_REQUEST);
        let (code, ..) = call(app(state.clone()), "POST", "/render?zoom=-1", "<p>x</p>").await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
        let (code, ..) = call(app(state.clone()), "POST", "/render", &"x".repeat(200)).await;
        assert_eq!(code, StatusCode::PAYLOAD_TOO_LARGE);
        let (code, ..) = call(app(state), "GET", "/render", "").await;
        assert_eq!(code, StatusCode::METHOD_NOT_ALLOWED);
    }

    #[tokio::test]
    async fn too_many_pages() {
        let state = AppState::new(test_config(&[("LEANPDF_MAX_PAGES", "2")]));
        let html = "<p style=\"page-break-before:always\">x</p>".repeat(5);
        let (code, ..) = call(app(state), "POST", "/render", &html).await;
        assert_eq!(code, StatusCode::UNPROCESSABLE_ENTITY);
    }

    #[tokio::test]
    async fn busy_when_no_slot_is_free() {
        let state = AppState::new(test_config(&[("LEANPDF_CONCURRENCY", "1"), ("LEANPDF_QUEUE_TIMEOUT_MS", "10")]));
        let _held = state.slots.clone().acquire_owned().await.unwrap();
        let req = Request::builder().method("POST").uri("/render").body(Body::from("<p>x</p>")).unwrap();
        let res = app(state).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(res.headers().get(header::RETRY_AFTER).unwrap(), "1");
    }

    #[tokio::test]
    async fn health_ready_and_metrics() {
        let state = AppState::new(test_config(&[]));
        assert_eq!(call(app(state.clone()), "GET", "/healthz", "").await.0, StatusCode::OK);
        assert_eq!(call(app(state.clone()), "GET", "/readyz", "").await.0, StatusCode::OK);
        call(app(state.clone()), "POST", "/render", "<p>hi</p>").await;
        let (code, body, _) = call(app(state.clone()), "GET", "/metrics", "").await;
        let text = String::from_utf8(body).unwrap();
        assert_eq!(code, StatusCode::OK);
        assert!(text.contains("leanpdf_renders_total{outcome=\"ok\"} 1"));
        assert!(text.contains("leanpdf_http_requests_total{route=\"/render\",code=\"200\"} 1"));
        state.ready.store(false, Ordering::SeqCst);
        assert_eq!(call(app(state), "GET", "/readyz", "").await.0, StatusCode::SERVICE_UNAVAILABLE);
    }

    #[tokio::test]
    async fn demo_page() {
        let req = Request::builder().uri("/").body(Body::empty()).unwrap();
        let res = app(AppState::new(test_config(&[]))).oneshot(req).await.unwrap();
        assert_eq!(res.status(), StatusCode::OK);
        assert_eq!(res.headers()[header::CONTENT_TYPE], "text/html; charset=utf-8");
        assert!(res.headers()[header::CONTENT_SECURITY_POLICY].to_str().unwrap().contains("frame-ancestors 'none'"));
        let body = String::from_utf8(res.into_body().collect().await.unwrap().to_bytes().to_vec()).unwrap();
        assert!(body.contains("POST /render") && body.contains("fetch(\"/render?\""));
        // nothing is loaded from elsewhere
        assert!(!body.contains("src=\"http") && !body.contains("<link"));
    }

    #[test]
    fn json_quoting() {
        assert_eq!(quote("a\"b\\c\nd\u{1}"), "\"a\\\"b\\\\c\\nd\\u0001\"");
    }

    #[tokio::test]
    async fn every_response_has_hardening_headers() {
        for uri in ["/version", "/healthz", "/nope"] {
            let req = Request::builder().uri(uri).body(Body::empty()).unwrap();
            let res = app(AppState::new(test_config(&[]))).oneshot(req).await.unwrap();
            assert_eq!(res.headers()[header::X_CONTENT_TYPE_OPTIONS], "nosniff", "{uri}");
            assert_eq!(res.headers()[header::CACHE_CONTROL], "no-store", "{uri}");
            // plain HTTP (allowed in tests) never claims HSTS
            assert!(res.headers().get(header::STRICT_TRANSPORT_SECURITY).is_none(), "{uri}");
        }
    }

    #[tokio::test]
    async fn a_missing_certificate_is_a_clear_error() {
        let dir = std::env::temp_dir().join(format!("leanpdf-no-tls-{}", std::process::id()));
        let err = load_tls(&dir.join("cert.pem"), &dir.join("key.pem")).await.err().unwrap();
        assert!(err.contains("cannot load the TLS certificate") && err.contains("cert.pem"), "{err}");
    }
}
