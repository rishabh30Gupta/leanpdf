// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Settings, read once at start-up from environment variables.
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct Config {
    /// LEANPDF_ADDR: where to listen (default 0.0.0.0:8080)
    pub addr: SocketAddr,
    /// LEANPDF_MAX_BODY_BYTES: largest HTML accepted (default 10 MiB)
    pub max_body_bytes: usize,
    /// LEANPDF_MAX_PAGES: most pages one document may have (default 2,000)
    pub max_pages: usize,
    /// LEANPDF_CONCURRENCY: renders at the same time (default: one per CPU)
    pub concurrency: usize,
    /// LEANPDF_QUEUE_TIMEOUT_MS: how long a request waits for a free slot before 503 (default 5,000)
    pub queue_timeout: Duration,
    /// LEANPDF_RENDER_TIMEOUT_MS: how long one render may take before 504 (default 30,000)
    pub render_timeout: Duration,
    /// LEANPDF_SHUTDOWN_GRACE_MS: after SIGTERM, how long /readyz reports 503 before the listener closes,
    /// so a load balancer stops sending new requests first (default 5,000)
    pub shutdown_grace: Duration,
    /// LEANPDF_FONT and LEANPDF_BOLD_FONT: paths of a TrueType pair to draw text with (both or neither)
    pub font: Option<(Vec<u8>, Vec<u8>)>,
    /// LEANPDF_TLS_CERT and LEANPDF_TLS_KEY: PEM files of the certificate chain and private key; when set, the
    /// service serves HTTPS (TLS 1.2 and 1.3) only (both or neither)
    pub tls: Option<(PathBuf, PathBuf)>,
    /// LEANPDF_ALLOW_HTTP=true: serve plain HTTP when no certificate is set, for running behind a proxy or
    /// ingress that terminates TLS. Without a certificate and without this, the service refuses to start.
    pub allow_http: bool,
}

impl Config {
    pub fn from_env() -> Result<Config, String> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    pub fn from_lookup(get: impl Fn(&str) -> Option<String>) -> Result<Config, String> {
        fn num<T: std::str::FromStr>(
            get: &impl Fn(&str) -> Option<String>,
            key: &str,
            default: T,
        ) -> Result<T, String> {
            match get(key) {
                None => Ok(default),
                Some(v) => v.trim().parse().map_err(|_| format!("{key} must be a whole number, got {v:?}")),
            }
        }
        let cpus = std::thread::available_parallelism().map_or(1, |n| n.get());
        let addr = get("LEANPDF_ADDR").unwrap_or_else(|| "0.0.0.0:8080".into());
        let addr = addr.parse().map_err(|_| format!("LEANPDF_ADDR must be host:port, got {addr:?}"))?;
        let ms = |key, default| num(&get, key, default).map(Duration::from_millis);
        let font = match (get("LEANPDF_FONT"), get("LEANPDF_BOLD_FONT")) {
            (None, None) => None,
            (Some(r), Some(b)) => {
                let read = |p: &str| std::fs::read(p).map_err(|e| format!("cannot read font {p}: {e}"));
                Some((read(&r)?, read(&b)?))
            }
            _ => return Err("set both LEANPDF_FONT and LEANPDF_BOLD_FONT, or neither".into()),
        };
        let tls = match (get("LEANPDF_TLS_CERT"), get("LEANPDF_TLS_KEY")) {
            (None, None) => None,
            (Some(c), Some(k)) => Some((PathBuf::from(c), PathBuf::from(k))),
            _ => return Err("set both LEANPDF_TLS_CERT and LEANPDF_TLS_KEY, or neither".into()),
        };
        let allow_http = match get("LEANPDF_ALLOW_HTTP").as_deref().map(str::trim) {
            None | Some("false") => false,
            Some("true") => true,
            Some(v) => return Err(format!("LEANPDF_ALLOW_HTTP must be true or false, got {v:?}")),
        };
        if tls.is_none() && !allow_http {
            return Err("plain HTTP is off by default: set LEANPDF_TLS_CERT and LEANPDF_TLS_KEY to serve HTTPS, \
                        or LEANPDF_ALLOW_HTTP=true to serve HTTP behind a proxy that terminates TLS"
                .into());
        }
        let config = Config {
            addr,
            max_body_bytes: num(&get, "LEANPDF_MAX_BODY_BYTES", 10 << 20)?,
            max_pages: num(&get, "LEANPDF_MAX_PAGES", 2_000)?,
            concurrency: num(&get, "LEANPDF_CONCURRENCY", cpus)?,
            queue_timeout: ms("LEANPDF_QUEUE_TIMEOUT_MS", 5_000)?,
            render_timeout: ms("LEANPDF_RENDER_TIMEOUT_MS", 30_000)?,
            shutdown_grace: ms("LEANPDF_SHUTDOWN_GRACE_MS", 5_000)?,
            font,
            tls,
            allow_http,
        };
        if config.concurrency == 0 || config.max_body_bytes == 0 || config.max_pages == 0 {
            return Err("LEANPDF_CONCURRENCY, LEANPDF_MAX_BODY_BYTES and LEANPDF_MAX_PAGES must be above 0".into());
        }
        Ok(config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The settings given, plus LEANPDF_ALLOW_HTTP=true unless a TLS or HTTP setting is given.
    fn with(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let mut pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
        if !pairs.iter().any(|(k, _)| k.starts_with("LEANPDF_TLS_") || k == "LEANPDF_ALLOW_HTTP") {
            pairs.push(("LEANPDF_ALLOW_HTTP".into(), "true".into()));
        }
        Config::from_lookup(move |k| pairs.iter().find(|(key, _)| key == k).map(|(_, v)| v.clone()))
    }

    #[test]
    fn defaults() {
        let c = with(&[]).unwrap();
        assert_eq!(c.addr.port(), 8080);
        assert_eq!(c.max_body_bytes, 10 << 20);
        assert_eq!(c.render_timeout, Duration::from_secs(30));
        assert!(c.concurrency >= 1 && c.font.is_none());
    }

    #[test]
    fn bad_values_are_errors() {
        assert!(with(&[("LEANPDF_ADDR", "nope")]).is_err());
        assert!(with(&[("LEANPDF_CONCURRENCY", "0")]).is_err());
        assert!(with(&[("LEANPDF_MAX_PAGES", "-3")]).is_err());
        assert!(with(&[("LEANPDF_FONT", "/a.ttf")]).is_err());
        assert!(with(&[("LEANPDF_FONT", "/missing/a.ttf"), ("LEANPDF_BOLD_FONT", "/missing/b.ttf")]).is_err());
    }

    #[test]
    fn https_by_default_and_plain_http_only_when_asked() {
        let err = Config::from_lookup(|_| None).unwrap_err();
        assert!(err.contains("LEANPDF_TLS_CERT") && err.contains("LEANPDF_ALLOW_HTTP"), "{err}");
        let c = with(&[("LEANPDF_TLS_CERT", "/tls/cert.pem"), ("LEANPDF_TLS_KEY", "/tls/key.pem")]).unwrap();
        assert_eq!(c.tls, Some((PathBuf::from("/tls/cert.pem"), PathBuf::from("/tls/key.pem"))));
        assert!(!c.allow_http);
        let c = with(&[("LEANPDF_ALLOW_HTTP", "true")]).unwrap();
        assert!(c.tls.is_none() && c.allow_http);
        assert!(with(&[("LEANPDF_ALLOW_HTTP", "false")]).is_err());
        assert!(with(&[("LEANPDF_ALLOW_HTTP", "yes")]).is_err());
        assert!(with(&[("LEANPDF_TLS_CERT", "/tls/cert.pem")]).is_err());
        assert!(with(&[("LEANPDF_TLS_KEY", "/tls/key.pem"), ("LEANPDF_ALLOW_HTTP", "true")]).is_err());
    }
}
