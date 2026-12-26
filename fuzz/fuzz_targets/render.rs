// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Any input must render to a PDF or fail with an error: never panic, hang or run out of memory.
//! The first byte picks options, so zoom, pixel snapping and the page size are covered too.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&flags, rest)) = data.split_first() else { return };
    let html = String::from_utf8_lossy(rest);
    let (page_width, page_height) = if flags & 4 != 0 { (612.0, 792.0) } else { (595.28, 841.89) };
    let opts = leanpdf::Options {
        zoom: [0.4, 1.0, 0.75, 2.0][(flags & 3) as usize],
        pixel_snap: flags & 8 != 0,
        page_width,
        page_height,
        // small limits keep each run fast; the limits themselves are what is being tested
        max_pages: 200,
        max_input_bytes: 1 << 20,
        ..Default::default()
    };
    if let Ok(pdf) = leanpdf::render(&html, &opts) {
        assert!(pdf.starts_with(b"%PDF-"));
    }
});
