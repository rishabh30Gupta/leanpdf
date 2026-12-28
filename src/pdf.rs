// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Places finished atoms on pages (moving an atom that would cross a page edge to the next page) and writes
//! each page to the PDF as soon as it is full. Fonts are written at the end (see font.rs).
//!
//! Everything is placed on one continuous strip of pages. `shift` is how far content has been pushed down so far
//! (to keep rows whole, to repeat table headers, for forced page breaks); a layout y plus `shift` is a position on
//! that strip ("page space"), and page `p` covers page space [p * page_px, (p + 1) * page_px).

use crate::css::{MarginBox, PageBoxes, Piece, Rgb};
use crate::font::{Fonts, Snap};
use crate::layout::{counter_text, Atom, Deco, Op};
use pdf_writer::types::{ActionType, AnnotationType};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str, TextStr};

pub enum ImageData {
    /// zlib-compressed 8-bit samples
    Flate { data: Vec<u8>, gray: bool },
    /// a JPEG file, passed through to the PDF as it is (the viewer decodes it)
    Jpeg { data: Vec<u8>, components: u8 },
}

pub struct Image {
    pub width: u32,
    pub height: u32,
    pub data: ImageData,
}

/// The parts of [lo, hi] on each page: (page, top, bottom). Walks whole page numbers, so it ends however large
/// (and imprecise) the values are, and stops at the page limit.
fn pieces(lo: f32, hi: f32, h: f32, max_pages: usize) -> impl Iterator<Item = (usize, f32, f32)> {
    let ok = lo.is_finite() && hi.is_finite() && hi > lo;
    let first = (lo / h).floor().max(0.0) as usize;
    let last = if ok { ((hi / h).ceil() as usize).saturating_sub(1).max(first).min(max_pages) } else { 0 };
    let range = if ok { first.min(max_pages)..last + 1 } else { 0..0 };
    range.filter_map(move |p| {
        let (t, b) = (lo.max(p as f32 * h), hi.min((p + 1) as f32 * h));
        (b > t).then_some((p, t, b))
    })
}

/// A box (block border and background) still open: drawn page by page as pages fill, finished when it closes.
struct OpenDeco {
    d: Deco,
    /// page-space top, fixed when the first content inside it is placed
    top: Option<f32>,
}

pub struct Paginator {
    pub fonts: Fonts,
    pub snap: Snap,
    pdf: Pdf,
    next: i32,
    tree: Ref,
    font_regular: Ref,
    font_bold: Ref,
    image_refs: Vec<Ref>,
    pages: Vec<Ref>,
    /// px per page (content height) and pt per px
    page_px: f32,
    scale: f32,
    page_w: f32,
    page_h: f32,
    margin: f32,
    shift: f32,
    page: usize,
    lines: Content,
    text: Content,
    images: Content,
    /// background fills of the current page: (stacking order, x, y, w, h in pt, colour)
    fills: Vec<(u32, f32, f32, f32, f32, Rgb)>,
    /// link areas of the current page: (rect in pt, index into `uris`)
    links: Vec<(Rect, u32)>,
    pub uris: Vec<String>,
    pub title: Option<String>,
    /// `@page` headers and footers, drawn in the margins once the number of pages is known
    pub page_boxes: PageBoxes,
    /// per page so far, the content stream its margin boxes go into
    furniture: Vec<Ref>,
    has_lines: bool,
    has_text: bool,
    font: Option<(bool, f32)>,
    fill: Rgb,
    stroke: Option<(f32, Rgb)>,
    compress: u8,
    max_pages: usize,
    /// set once the document needs more than `max_pages`; nothing more is drawn
    overflow: bool,
    /// an atom has been placed
    started: bool,
    /// the page the last atom went on
    last_page: Option<usize>,
    decos: Vec<OpenDeco>,
    z: u32,
}

impl Paginator {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        page_w: f32,
        page_h: f32,
        margin: f32,
        zoom: f32,
        images: Vec<Image>,
        compress: u8,
        max_pages: usize,
        fonts: Fonts,
        snap: Snap,
    ) -> Paginator {
        let mut pdf = Pdf::new();
        let mut next = 1;
        let mut alloc = || {
            let r = Ref::new(next);
            next += 1;
            r
        };
        let tree = alloc();
        let font_regular = alloc();
        let font_bold = alloc();
        let image_refs: Vec<Ref> = images.iter().map(|_| alloc()).collect();
        for (img, &r) in images.iter().zip(&image_refs) {
            let data = match &img.data {
                ImageData::Flate { data, .. } | ImageData::Jpeg { data, .. } => data,
            };
            let mut x = pdf.image_xobject(r, data);
            x.filter(match img.data {
                ImageData::Flate { .. } => Filter::FlateDecode,
                ImageData::Jpeg { .. } => Filter::DctDecode,
            });
            x.width(img.width as i32);
            x.height(img.height as i32);
            match img.data {
                ImageData::Flate { gray, .. } => {
                    if gray {
                        x.color_space().device_gray()
                    } else {
                        x.color_space().device_rgb()
                    };
                }
                ImageData::Jpeg { components, .. } => {
                    match components {
                        1 => x.color_space().device_gray(),
                        4 => {
                            // Adobe CMYK JPEGs are stored inverted
                            x.color_space().device_cmyk();
                            x.decode([1.0, 0.0, 1.0, 0.0, 1.0, 0.0, 1.0, 0.0]);
                        }
                        _ => x.color_space().device_rgb(),
                    }
                }
            }
            x.bits_per_component(8);
            x.finish();
        }
        let scale = zoom * 0.75;
        Paginator {
            fonts,
            snap,
            pdf,
            next,
            tree,
            font_regular,
            font_bold,
            image_refs,
            pages: Vec::new(),
            page_px: (page_h - 2.0 * margin) / scale,
            scale,
            page_w,
            page_h,
            margin,
            shift: 0.0,
            page: 0,
            lines: Content::new(),
            text: Content::new(),
            images: Content::new(),
            fills: Vec::new(),
            links: Vec::new(),
            uris: Vec::new(),
            title: None,
            page_boxes: PageBoxes::default(),
            furniture: Vec::new(),
            has_lines: false,
            has_text: false,
            font: None,
            fill: Rgb::BLACK,
            stroke: None,
            compress,
            max_pages,
            overflow: false,
            started: false,
            last_page: None,
            decos: Vec::new(),
            z: 0,
        }
    }

    fn alloc(&mut self) -> Ref {
        let r = Ref::new(self.next);
        self.next += 1;
        r
    }

    /// A new stacking order for a background: later ones are drawn over earlier ones.
    pub fn next_z(&mut self) -> u32 {
        self.z += 1;
        self.z
    }

    /// Finds the page for an atom spanning [top, bottom], moving it (and everything after it) down to the next
    /// page when it would cross a page edge and fits on one page.
    fn place(&mut self, top: f32, bottom: f32, movable: bool) -> Option<usize> {
        if self.overflow {
            return None;
        }
        let h = self.page_px;
        let t = top + self.shift;
        let b = bottom + self.shift;
        let mut p = (t / h).floor().max(0.0) as usize;
        if movable && b > (p + 1) as f32 * h + 0.01 && b - t <= h {
            self.shift += (p + 1) as f32 * h - t;
            p += 1;
        }
        let p = p.max(self.page);
        self.go_to(p, t)?;
        Some(p)
    }

    /// Flushes pages up to page `p` (checking the page limit); boxes still waiting for content start at `t`.
    fn go_to(&mut self, p: usize, t: f32) -> Option<()> {
        if p >= self.max_pages || !t.is_finite() || !self.shift.is_finite() {
            self.overflow = true;
            return None;
        }
        // a box that is still empty starts with the content now placed (after any move)
        let shift = self.shift;
        for d in self.decos.iter_mut().filter(|d| d.top.is_none()) {
            d.top = Some(d.d.top + shift);
        }
        while self.page < p {
            self.flush();
        }
        Some(())
    }

    /// wkhtmltopdf starts the first page at the first content: space above it (the body margin) is dropped.
    fn first_content(&mut self, top: f32) {
        if !self.started {
            self.started = true;
            if self.snap.0.is_some() {
                self.shift = -top;
            }
        }
    }

    pub fn atom(&mut self, a: Atom) {
        self.first_content(a.top);
        if a.bottom - a.top > self.page_px + 0.01 {
            return self.fragment(a);
        }
        let Some(mut p) = self.place(a.top, a.bottom, true) else { return };
        if let Some(hd) = a.header.as_deref() {
            // the first row on a new page: the table's header rows go above it
            let fits = hd.height + (a.bottom - a.top) <= self.page_px;
            if fits && self.last_page.is_some_and(|l| l < p) {
                let pt = p as f32 * self.page_px;
                self.draw(&hd.ops, p, pt - hd.top);
                let need = pt + hd.height - (a.top + self.shift);
                if need > 0.0 {
                    self.shift += need;
                }
                // the row still fits on this page: it was at most one page minus the header tall
                p = self.page.max(p);
            }
        }
        let shift = self.shift;
        self.draw(&a.ops, p, shift);
        self.last_page = Some(p);
    }

    /// Lays a piece taller than a page (a table row with a very tall cell) over as many pages as it needs. Lines
    /// of text and images are never cut: one that would cross a page edge moves to the next page, and everything
    /// below it in the row moves down with it. Borders and backgrounds are split at the page edges.
    fn fragment(&mut self, a: Atom) {
        let h = self.page_px;
        // unbreakable pieces, by top: (top, bottom) in layout px
        let mut solid: Vec<(f32, f32)> = a
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Text { y, size, .. } => {
                    let (lh, bl) = self.fonts.line(*size, self.snap);
                    Some((y - bl, y - bl + lh))
                }
                Op::Image { y, h, .. } => Some((*y, y + h)),
                _ => None,
            })
            .collect();
        solid.sort_by(|x, y| x.0.total_cmp(&y.0));
        // gaps inserted above a layout y: (y, gap)
        let mut gaps: Vec<(f32, f32)> = Vec::new();
        let mut total = 0.0f32;
        for (t, b) in solid {
            if b - t > h {
                continue;
            }
            let pt = t + self.shift + total;
            let pb = b + self.shift + total;
            let edge = ((pt / h).floor() + 1.0) * h;
            if pb > edge + 0.01 {
                let add = edge - pt;
                gaps.push((t, add));
                total += add;
            }
        }
        let shift = self.shift;
        // gap below each y, as running totals, so mapping a y is a binary search
        let mut sum = 0.0f32;
        let acc: Vec<(f32, f32)> = gaps
            .iter()
            .map(|g| {
                sum += g.1;
                (g.0, sum)
            })
            .collect();
        let map = |y: f32| {
            let k = acc.partition_point(|g| g.0 <= y + 0.001);
            y + shift + if k == 0 { 0.0 } else { acc[k - 1].1 }
        };
        // ops in page space, each on the page(s) it falls on
        let mut placed: Vec<(usize, Op)> = Vec::new();
        let max = self.max_pages;
        let page_of = |y: f32| (y / h).floor().max(0.0) as usize;
        for op in a.ops {
            match op {
                Op::Text { x, y, size, bold, color, text } => {
                    let (_, bl) = self.fonts.line(size, self.snap);
                    let top = map(y - bl);
                    placed.push((page_of(top + 0.01), Op::Text { x, y: top + bl, size, bold, color, text }));
                }
                Op::Image { x, y, w, h: ih, idx } => {
                    let top = map(y);
                    placed.push((page_of(top + 0.01), Op::Image { x, y: top, w, h: ih, idx }));
                }
                Op::Link { x, y, w, h: lh, uri } => {
                    let top = map(y);
                    placed.push((page_of(top + 0.01), Op::Link { x, y: top, w, h: lh, uri }));
                }
                Op::Line { x1, y1, x2, y2, width, color } => {
                    let (a1, a2) = (map(y1), map(y2));
                    let (lo, hi) = (a1.min(a2), a1.max(a2));
                    if hi - lo < 0.01 {
                        placed.push((page_of(lo), Op::Line { x1, y1: a1, x2, y2: a2, width, color }));
                    } else {
                        // vertical: one piece per page
                        for (p, t, b) in pieces(lo, hi, h, max) {
                            placed.push((p, Op::Line { x1, y1: t, x2, y2: b, width, color }));
                        }
                    }
                }
                Op::Rect { x, y, w, h: rh, color, z } => {
                    for (p, t, b) in pieces(map(y), map(y + rh), h, max) {
                        placed.push((p, Op::Rect { x, y: t, w, h: b - t, color, z }));
                    }
                }
            }
        }
        placed.sort_by_key(|(p, _)| *p);
        let first = page_of(a.top + shift).max(self.page);
        if self.go_to(first, a.top + shift).is_none() {
            return;
        }
        let mut i = 0;
        while i < placed.len() {
            let p = placed[i].0.max(self.page);
            let mut j = i;
            while j < placed.len() && placed[j].0.max(self.page) == p {
                j += 1;
            }
            if self.go_to(p, 0.0).is_none() {
                return;
            }
            let ops: Vec<Op> = placed[i..j].iter().map(|(_, op)| op.clone()).collect();
            self.draw(&ops, p, 0.0);
            self.last_page = Some(p);
            i = j;
        }
        self.shift += total;
    }

    /// Rows that should stay together: one unit if they fit on a page, else row by row.
    pub fn group(&mut self, atoms: Vec<Atom>) {
        if let Some(a) = atoms.first() {
            self.first_content(a.top);
        }
        if atoms.is_empty() {
            return;
        }
        let top = atoms.iter().map(|a| a.top).fold(f32::MAX, f32::min);
        let bottom = atoms.iter().map(|a| a.bottom).fold(f32::MIN, f32::max);
        if bottom - top <= self.page_px {
            if let Some(p) = self.place(top, bottom, true) {
                let shift = self.shift;
                for a in &atoms {
                    match &a.deco {
                        Some(d) => self.draw(&d.ops(a.top, a.bottom, true, true), p, shift),
                        None => self.draw(&a.ops, p, shift),
                    }
                }
                self.last_page = Some(p);
            }
        } else {
            // too tall to keep together: boxes are drawn page by page around the rows
            let mut closes = Vec::new();
            let mut rest = Vec::new();
            for a in atoms {
                match a.deco {
                    Some(d) => {
                        closes.push(a.bottom);
                        self.open_deco(*d);
                    }
                    None => rest.push(a),
                }
            }
            for a in rest {
                self.atom(a);
            }
            for b in closes.into_iter().rev() {
                self.close_deco(b);
            }
        }
    }

    /// Starts a box (border and background) whose bottom is not known yet.
    pub fn open_deco(&mut self, d: Deco) {
        self.decos.push(OpenDeco { d, top: None });
    }

    /// Ends the innermost open box at layout y `bottom` and draws what is left of it.
    pub fn close_deco(&mut self, bottom: f32) {
        let Some(od) = self.decos.pop() else { return };
        if self.overflow {
            return;
        }
        let h = self.page_px;
        let top = od.top.unwrap_or(od.d.top + self.shift);
        let start = (top / h).floor().max(0.0) as usize;
        if self.go_to(start.max(self.page), top).is_none() {
            return;
        }
        // the part below what was already drawn, down to its bottom (kept on this page)
        let page_top = self.page as f32 * h;
        let b = (bottom + self.shift).min(page_top + h).max(top);
        let t = top.max(page_top);
        let ops = od.d.ops(t, b, top >= page_top - 0.01, true);
        let p = self.page;
        self.draw(&ops, p, 0.0);
    }

    /// Draws the part of every open box that falls on the page about to be written.
    fn draw_open_decos(&mut self) {
        let h = self.page_px;
        let (pt, pb) = (self.page as f32 * h, (self.page + 1) as f32 * h);
        let mut ops = Vec::new();
        for od in &self.decos {
            let Some(top) = od.top else { continue };
            if top >= pb {
                continue;
            }
            ops.extend(od.d.ops(top.max(pt), pb, top >= pt - 0.01, false));
        }
        let p = self.page;
        self.draw(&ops, p, 0.0);
    }

    /// Moves what follows layout y `y` to the top of the next page (page-break-before / after), unless `y` is
    /// already at the top of a page.
    pub fn break_page(&mut self, y: f32) {
        if !self.started || self.overflow {
            return;
        }
        let h = self.page_px;
        let t = y + self.shift;
        let p = (t / h).floor().max(0.0);
        if t - p * h > 0.01 {
            self.shift += (p + 1.0) * h - t;
        }
    }

    /// Draws ops whose layout y plus `off` is in page space, on page `p`.
    fn draw(&mut self, ops: &[Op], p: usize, off: f32) {
        let off = off - p as f32 * self.page_px;
        let s = self.scale;
        let (m, ph) = (self.margin, self.page_h);
        let px = |x: f32| m + x * s;
        let py = |y: f32| ph - m - (y + off) * s;
        for op in ops {
            match op {
                Op::Text { x, y, size, bold, color, text } => {
                    if !self.has_text {
                        self.text.begin_text();
                        self.has_text = true;
                    }
                    if *color != self.fill {
                        let Rgb(r, g, b) = *color;
                        self.text.set_fill_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                        self.fill = *color;
                    }
                    let fs = size * s;
                    if self.font != Some((*bold, fs)) {
                        self.text.set_font(Name(if *bold { b"F2" } else { b"F1" }), fs);
                        self.font = Some((*bold, fs));
                    }
                    self.text.set_text_matrix([1.0, 0.0, 0.0, 1.0, px(*x), py(*y)]);
                    self.text.show(Str(text));
                }
                Op::Line { x1, y1, x2, y2, width, color } => {
                    // the stroke is set again only when the border's width or colour changes
                    if self.stroke != Some((*width, *color)) {
                        let lw = if (width - 1.0).abs() < 0.001 {
                            if self.snap.0.is_some() {
                                self.snap.border() * s
                            } else {
                                0.75 * s.max(0.4)
                            }
                        } else {
                            self.snap.px(*width) * s
                        };
                        if self.has_lines {
                            self.lines.stroke();
                        }
                        self.lines.set_line_width(lw);
                        if *color != Rgb::BLACK || self.stroke.is_some_and(|(_, c)| c != Rgb::BLACK) {
                            let Rgb(r, g, b) = *color;
                            self.lines.set_stroke_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                        }
                        self.stroke = Some((*width, *color));
                    }
                    self.has_lines = true;
                    self.lines.move_to(px(*x1), py(*y1));
                    self.lines.line_to(px(*x2), py(*y2));
                }
                Op::Rect { x, y, w, h, color, z } => {
                    self.fills.push((*z, px(*x), py(*y + *h), w * s, h * s, *color));
                }
                Op::Image { x, y, w, h, idx } => {
                    let name = format!("Im{idx}");
                    self.images.save_state();
                    self.images.transform([w * s, 0.0, 0.0, h * s, px(*x), py(*y + *h)]);
                    self.images.x_object(Name(name.as_bytes()));
                    self.images.restore_state();
                }
                Op::Link { x, y, w, h, uri } => {
                    let (x0, y0) = (px(*x), py(*y + *h));
                    self.links.push((Rect::new(x0, y0, x0 + w * s, y0 + h * s), *uri));
                }
            }
        }
    }

    fn flush(&mut self) {
        if !self.decos.is_empty() {
            self.draw_open_decos();
        }
        let mut data: Vec<u8> = Vec::new();
        if !self.fills.is_empty() {
            let mut fills = std::mem::take(&mut self.fills);
            fills.sort_by_key(|f| f.0);
            let mut c = Content::new();
            for (_, x, y, w, h, Rgb(r, g, b)) in fills {
                c.set_fill_rgb(r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
                c.rect(x, y, w, h);
                c.fill_nonzero();
            }
            data.extend_from_slice(&c.finish());
            data.push(b'\n');
        }
        let images = std::mem::replace(&mut self.images, Content::new());
        data.extend_from_slice(&images.finish());
        data.push(b'\n');
        let mut lines = std::mem::replace(&mut self.lines, Content::new());
        if self.has_lines {
            lines.stroke();
        }
        data.extend_from_slice(&lines.finish());
        data.push(b'\n');
        let mut text = std::mem::replace(&mut self.text, Content::new());
        if self.has_text {
            text.end_text();
        }
        data.extend_from_slice(&text.finish());
        self.has_lines = false;
        self.has_text = false;
        self.font = None;
        self.fill = Rgb::BLACK;
        self.stroke = None;

        let content_ref = self.alloc();
        let page_ref = self.alloc();
        let links = std::mem::take(&mut self.links);
        let link_refs: Vec<Ref> = links.iter().map(|_| self.alloc()).collect();
        for ((rect, uri), &r) in links.iter().zip(&link_refs) {
            let mut a = self.pdf.annotation(r);
            a.subtype(AnnotationType::Link).rect(*rect).border(0.0, 0.0, 0.0, None);
            a.action().action_type(ActionType::Uri).uri(Str(self.uris[*uri as usize].as_bytes()));
        }
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&data, self.compress);
        self.pdf.stream(content_ref, &compressed).filter(Filter::FlateDecode);
        let mut page = self.pdf.page(page_ref);
        page.media_box(Rect::new(0.0, 0.0, self.page_w, self.page_h));
        page.parent(self.tree);
        if self.page_boxes.is_empty() {
            page.contents(content_ref);
        } else {
            // the headers and footers are written at the end, when the number of pages is known
            let furniture = Ref::new(self.next);
            self.next += 1;
            page.contents_array([content_ref, furniture]);
            self.furniture.push(furniture);
        }
        if !link_refs.is_empty() {
            page.annotations(link_refs);
        }
        let mut res = page.resources();
        res.fonts().pair(Name(b"F1"), self.font_regular).pair(Name(b"F2"), self.font_bold);
        if !self.image_refs.is_empty() {
            let mut xo = res.x_objects();
            for (i, r) in self.image_refs.iter().enumerate() {
                let name = format!("Im{i}");
                xo.pair(Name(name.as_bytes()), *r);
            }
        }
        res.finish();
        page.finish();
        self.pages.push(page_ref);
        self.page += 1;
    }

    /// Draws the `@page` margin boxes of every page: each centred in its margin, at the left, centre or right.
    fn write_page_boxes(&mut self) {
        let total = self.furniture.len() as i64;
        let boxes: [[Option<MarginBox>; 6]; 2] =
            [0, 1].map(|first| std::array::from_fn(|i| self.page_boxes.get(i, first == 1)));
        let s = self.scale;
        let m = self.margin;
        for (p, r) in std::mem::take(&mut self.furniture).into_iter().enumerate() {
            let mut c = Content::new();
            c.begin_text();
            for (i, b) in boxes[(p == 0) as usize].iter().enumerate() {
                let Some(b) = b else { continue };
                let mut text = String::new();
                for piece in &b.content {
                    match piece {
                        Piece::Text(t) => text.push_str(t),
                        Piece::Page(st) => text.push_str(&counter_text(*st, p as i64 + 1)),
                        Piece::Pages(st) => text.push_str(&counter_text(*st, total)),
                    }
                }
                let size = self.snap.font_size(b.size);
                let mut enc = Vec::new();
                self.fonts.encode(&text, b.bold, &mut enc);
                let w = self.fonts.width(&enc, size, b.bold) * s;
                let x = match i % 3 {
                    0 => m,
                    1 => (self.page_w - w) / 2.0,
                    _ => self.page_w - m - w,
                };
                // the line box is centred in the margin; the baseline sits where it would in that line
                let (lh, base) = self.fonts.line(size, self.snap);
                let top = if i < 3 { (m - lh * s) / 2.0 } else { self.page_h - m + (m - lh * s) / 2.0 };
                let y = self.page_h - top - base * s;
                let Rgb(cr, cg, cb) = b.color;
                c.set_fill_rgb(cr as f32 / 255.0, cg as f32 / 255.0, cb as f32 / 255.0);
                c.set_font(Name(if b.bold { b"F2" } else { b"F1" }), size * s);
                c.set_text_matrix([1.0, 0.0, 0.0, 1.0, x, y]);
                c.show(Str(&enc));
            }
            c.end_text();
            let data = miniz_oxide::deflate::compress_to_vec_zlib(&c.finish(), self.compress);
            self.pdf.stream(r, &data).filter(Filter::FlateDecode);
        }
    }

    /// The PDF, or None when the document needed more than `max_pages` pages.
    pub fn finish(mut self) -> Option<Vec<u8>> {
        // boxes left open by broken HTML end here
        while !self.decos.is_empty() {
            let b = self.decos.last().map_or(0.0, |d| d.d.top);
            self.close_deco(b);
        }
        if self.overflow {
            return None;
        }
        self.flush();
        self.write_page_boxes();
        let catalog = self.alloc();
        self.pdf.catalog(catalog).pages(self.tree);
        let count = self.pages.len() as i32;
        self.pdf.pages(self.tree).kids(self.pages.iter().copied()).count(count);
        if let Some(t) = self.title.take() {
            let info = self.alloc();
            self.pdf.document_info(info).title(TextStr(&t)).producer(TextStr("leanpdf"));
        }
        let next = &mut self.next;
        let mut alloc = || {
            let r = Ref::new(*next);
            *next += 1;
            r
        };
        self.fonts.write(&mut self.pdf, [self.font_regular, self.font_bold], &mut alloc);
        Some(self.pdf.finish())
    }
}
