// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Settings, read once at start-up from environment variables.
use std::net::SocketAddr;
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
        let config = Config {
            addr,
            max_body_bytes: num(&get, "LEANPDF_MAX_BODY_BYTES", 10 << 20)?,
            max_pages: num(&get, "LEANPDF_MAX_PAGES", 2_000)?,
            concurrency: num(&get, "LEANPDF_CONCURRENCY", cpus)?,
            queue_timeout: ms("LEANPDF_QUEUE_TIMEOUT_MS", 5_000)?,
            render_timeout: ms("LEANPDF_RENDER_TIMEOUT_MS", 30_000)?,
            shutdown_grace: ms("LEANPDF_SHUTDOWN_GRACE_MS", 5_000)?,
            font,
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

    fn with(pairs: &[(&str, &str)]) -> Result<Config, String> {
        let pairs: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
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
}
