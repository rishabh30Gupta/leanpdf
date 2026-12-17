//! Places finished atoms on pages (moving an atom that would cross a page edge to the next page) and writes
//! each page to the PDF as soon as it is full. Fonts are written at the end (see font.rs).

use crate::font::{Fonts, Snap};
use crate::layout::{Atom, Op};
use pdf_writer::{Content, Filter, Finish, Name, Pdf, Rect, Ref, Str};

pub struct Image {
    pub width: u32,
    pub height: u32,
    /// zlib-compressed 8-bit RGB
    pub data: Vec<u8>,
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
    has_lines: bool,
    has_text: bool,
    font: Option<(bool, f32)>,
    compress: u8,
    max_pages: usize,
    /// set once the document needs more than `max_pages`; nothing more is drawn
    overflow: bool,
    /// an atom has been placed
    started: bool,
}

impl Paginator {
    #[allow(clippy::too_many_arguments)]
    pub fn new(page_w: f32, page_h: f32, margin: f32, zoom: f32, images: Vec<Image>, compress: u8, max_pages: usize, fonts: Fonts, snap: Snap) -> Paginator {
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
            let mut x = pdf.image_xobject(r, &img.data);
            x.filter(Filter::FlateDecode);
            x.width(img.width as i32);
            x.height(img.height as i32);
            x.color_space().device_rgb();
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
            has_lines: false,
            has_text: false,
            font: None,
            compress,
            max_pages,
            overflow: false,
            started: false,
        }
    }


    fn alloc(&mut self) -> Ref {
        let r = Ref::new(self.next);
        self.next += 1;
        r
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
        if p >= self.max_pages || !t.is_finite() {
            self.overflow = true;
            return None;
        }
        while self.page < p {
            self.flush();
        }
        Some(p)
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
        if let Some(p) = self.place(a.top, a.bottom, !a.fixed) {
            self.draw(&a.ops, p);
        }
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
                for a in &atoms {
                    self.draw(&a.ops, p);
                }
            }
        } else {
            for a in atoms {
                self.atom(a);
            }
        }
    }

    fn draw(&mut self, ops: &[Op], p: usize) {
        let off = self.shift - p as f32 * self.page_px;
        let s = self.scale;
        let (m, ph) = (self.margin, self.page_h);
        let px = |x: f32| m + x * s;
        let py = |y: f32| ph - m - (y + off) * s;
        for op in ops {
            match op {
                Op::Text { x, y, size, bold, text } => {
                    if !self.has_text {
                        self.text.begin_text();
                        self.has_text = true;
                    }
                    let fs = size * s;
                    if self.font != Some((*bold, fs)) {
                        self.text.set_font(Name(if *bold { b"F2" } else { b"F1" }), fs);
                        self.font = Some((*bold, fs));
                    }
                    self.text.set_text_matrix([1.0, 0.0, 0.0, 1.0, px(*x), py(*y)]);
                    self.text.show(Str(text));
                }
                Op::Line { x1, y1, x2, y2 } => {
                    if !self.has_lines {
                        self.lines.set_line_width(if self.snap.0.is_some() { self.snap.border() * s } else { 0.75 * s.max(0.4) });
                        self.has_lines = true;
                    }
                    self.lines.move_to(px(*x1), py(*y1));
                    self.lines.line_to(px(*x2), py(*y2));
                }
                Op::Image { x, y, w, h, idx } => {
                    let name = format!("Im{idx}");
                    self.images.save_state();
                    self.images.transform([w * s, 0.0, 0.0, h * s, px(*x), py(*y + *h)]);
                    self.images.x_object(Name(name.as_bytes()));
                    self.images.restore_state();
                }
            }
        }
    }

    fn flush(&mut self) {
        let mut data: Vec<u8> = Vec::new();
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

        let content_ref = self.alloc();
        let page_ref = self.alloc();
        let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&data, self.compress);
        self.pdf.stream(content_ref, &compressed).filter(Filter::FlateDecode);
        let mut page = self.pdf.page(page_ref);
        page.media_box(Rect::new(0.0, 0.0, self.page_w, self.page_h));
        page.parent(self.tree);
        page.contents(content_ref);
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

    /// The PDF, or None when the document needed more than `max_pages` pages.
    pub fn finish(mut self) -> Option<Vec<u8>> {
        if self.overflow {
            return None;
        }
        self.flush();
        let catalog = self.alloc();
        self.pdf.catalog(catalog).pages(self.tree);
        let count = self.pages.len() as i32;
        self.pdf.pages(self.tree).kids(self.pages.iter().copied()).count(count);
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
