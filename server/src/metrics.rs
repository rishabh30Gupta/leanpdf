// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Prometheus metrics in the text exposition format, kept in atomics: no metrics library needed.
use std::collections::BTreeMap;
use std::fmt::Write;
use std::sync::atomic::{AtomicU64, Ordering::Relaxed};
use std::sync::Mutex;
use std::time::Duration;

/// Upper bounds of the render-time histogram, in seconds.
const BUCKETS: [f64; 12] = [0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0, 30.0];

#[derive(Default)]
pub struct Metrics {
    /// (route, status code) -> count
    requests: Mutex<BTreeMap<(&'static str, u16), u64>>,
    /// render outcome -> count: ok, bad_request, too_large, busy, timeout
    renders: Mutex<BTreeMap<&'static str, u64>>,
    buckets: [AtomicU64; BUCKETS.len()],
    duration_count: AtomicU64,
    /// microseconds, so the sum can live in an integer atomic
    duration_sum_us: AtomicU64,
    input_bytes: AtomicU64,
    output_bytes: AtomicU64,
    in_flight: AtomicU64,
}

impl Metrics {
    pub fn request(&self, route: &'static str, code: u16) {
        *self.requests.lock().unwrap_or_else(|e| e.into_inner()).entry((route, code)).or_default() += 1;
    }

    pub fn outcome(&self, outcome: &'static str) {
        *self.renders.lock().unwrap_or_else(|e| e.into_inner()).entry(outcome).or_default() += 1;
    }

    pub fn rendered(&self, took: Duration, input: usize, output: usize) {
        let secs = took.as_secs_f64();
        for (bucket, le) in self.buckets.iter().zip(BUCKETS) {
            if secs <= le {
                bucket.fetch_add(1, Relaxed);
            }
        }
        self.duration_count.fetch_add(1, Relaxed);
        self.duration_sum_us.fetch_add(took.as_micros() as u64, Relaxed);
        self.input_bytes.fetch_add(input as u64, Relaxed);
        self.output_bytes.fetch_add(output as u64, Relaxed);
    }

    /// Counts a render as running until the guard is dropped.
    pub fn start(&self) -> InFlight<'_> {
        self.in_flight.fetch_add(1, Relaxed);
        InFlight(self)
    }

    pub fn render_text(&self, concurrency: usize) -> String {
        let mut s = String::with_capacity(2048);
        let head = |s: &mut String, name: &str, kind: &str, help: &str| {
            let _ = writeln!(s, "# HELP {name} {help}\n# TYPE {name} {kind}");
        };
        head(&mut s, "leanpdf_build_info", "gauge", "Version of the running server.");
        let _ = writeln!(s, "leanpdf_build_info{{version=\"{}\"}} 1", env!("CARGO_PKG_VERSION"));

        head(&mut s, "leanpdf_http_requests_total", "counter", "HTTP requests by route and status code.");
        for ((route, code), n) in self.requests.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let _ = writeln!(s, "leanpdf_http_requests_total{{route=\"{route}\",code=\"{code}\"}} {n}");
        }

        head(&mut s, "leanpdf_renders_total", "counter", "Render requests by outcome.");
        for (outcome, n) in self.renders.lock().unwrap_or_else(|e| e.into_inner()).iter() {
            let _ = writeln!(s, "leanpdf_renders_total{{outcome=\"{outcome}\"}} {n}");
        }

        head(&mut s, "leanpdf_render_duration_seconds", "histogram", "Time spent turning HTML into PDF.");
        for (bucket, le) in self.buckets.iter().zip(BUCKETS) {
            let _ = writeln!(s, "leanpdf_render_duration_seconds_bucket{{le=\"{le}\"}} {}", bucket.load(Relaxed));
        }
        let count = self.duration_count.load(Relaxed);
        let _ = writeln!(s, "leanpdf_render_duration_seconds_bucket{{le=\"+Inf\"}} {count}");
        let sum = self.duration_sum_us.load(Relaxed) as f64 / 1e6;
        let _ = writeln!(s, "leanpdf_render_duration_seconds_sum {sum}\nleanpdf_render_duration_seconds_count {count}");

        head(&mut s, "leanpdf_input_bytes_total", "counter", "Bytes of HTML rendered.");
        let _ = writeln!(s, "leanpdf_input_bytes_total {}", self.input_bytes.load(Relaxed));
        head(&mut s, "leanpdf_output_bytes_total", "counter", "Bytes of PDF produced.");
        let _ = writeln!(s, "leanpdf_output_bytes_total {}", self.output_bytes.load(Relaxed));
        head(&mut s, "leanpdf_renders_in_flight", "gauge", "Renders running now.");
        let _ = writeln!(s, "leanpdf_renders_in_flight {}", self.in_flight.load(Relaxed));
        head(&mut s, "leanpdf_render_slots", "gauge", "Renders allowed at the same time.");
        let _ = writeln!(s, "leanpdf_render_slots {concurrency}");
        if let Some(rss) = resident_bytes() {
            head(&mut s, "process_resident_memory_bytes", "gauge", "Resident memory size in bytes.");
            let _ = writeln!(s, "process_resident_memory_bytes {rss}");
        }
        s
    }
}

pub struct InFlight<'a>(&'a Metrics);

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        self.0.in_flight.fetch_sub(1, Relaxed);
    }
}

/// Resident memory from /proc (Linux only).
fn resident_bytes() -> Option<u64> {
    let statm = std::fs::read_to_string("/proc/self/statm").ok()?;
    let pages: u64 = statm.split_whitespace().nth(1)?.parse().ok()?;
    Some(pages * 4096)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn histogram_is_cumulative() {
        let m = Metrics::default();
        m.rendered(Duration::from_millis(3), 10, 20);
        m.rendered(Duration::from_millis(300), 10, 20);
        let text = m.render_text(4);
        assert!(text.contains("leanpdf_render_duration_seconds_bucket{le=\"0.005\"} 1\n"));
        assert!(text.contains("leanpdf_render_duration_seconds_bucket{le=\"0.5\"} 2\n"));
        assert!(text.contains("leanpdf_render_duration_seconds_bucket{le=\"+Inf\"} 2\n"));
        assert!(text.contains("leanpdf_render_duration_seconds_count 2\n"));
        assert!(text.contains("leanpdf_input_bytes_total 20\n"));
        assert!(text.contains("leanpdf_render_slots 4\n"));
    }

    #[test]
    fn in_flight_guard() {
        let m = Metrics::default();
        let g = m.start();
        assert!(m.render_text(1).contains("leanpdf_renders_in_flight 1\n"));
        drop(g);
        assert!(m.render_text(1).contains("leanpdf_renders_in_flight 0\n"));
    }
}
