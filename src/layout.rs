//! Lays the document out in CSS px on one continuous strip, and hands finished pieces ("atoms": a text line,
//! a table row, or a group of rows that must stay together) to the paginator as soon as they are complete,
//! so memory holds the parsed HTML plus one row or group at a time, never the whole laid-out document.

use crate::css::{ua_defaults, Align, Display, ElemInfo, Len, Style, Stylesheet};
use crate::pdf::Paginator;
use crate::dom::NodeRef;

/// Rows read to size table columns (long generated tables repeat one row shape).
const SAMPLE_ROWS: usize = 100;
/// Most columns a table can have, and the largest colspan (browsers use the same cap).
const MAX_COLS: usize = 1000;

/// <img src> -> (image index, natural width px, natural height px)
pub type ImageLookup<'b> = dyn Fn(&str) -> Option<(usize, f32, f32)> + 'b;

/// A collapsed vertical margin: the largest positive and the most negative of the margins that adjoin.
#[derive(Clone, Copy, Default, Debug)]
pub struct Margin {
    pos: f32,
    neg: f32,
}

impl Margin {
    fn of(v: f32) -> Margin {
        Margin { pos: v.max(0.0), neg: v.min(0.0) }
    }
    fn join(self, o: Margin) -> Margin {
        Margin { pos: self.pos.max(o.pos), neg: self.neg.min(o.neg) }
    }
    fn get(self) -> f32 {
        self.pos + self.neg
    }
}

pub enum Op {
    Text { x: f32, y: f32, size: f32, bold: bool, text: Vec<u8> },
    Line { x1: f32, y1: f32, x2: f32, y2: f32 },
    Image { x: f32, y: f32, w: f32, h: f32, idx: usize },
}

pub struct Atom {
    pub top: f32,
    pub bottom: f32,
    pub ops: Vec<Op>,
    /// Never moved to the next page (borders of a block that spans many pieces).
    pub fixed: bool,
}

impl Atom {
    fn new(top: f32) -> Atom {
        Atom { top, bottom: top, ops: Vec::new(), fixed: false }
    }
}

/// UTF-8 to the WinAnsi (cp1252) bytes the built-in PDF fonts use; anything else becomes '?'.
pub fn to_winansi(s: &str, out: &mut Vec<u8>) {
    for c in s.chars() {
        let b = match c as u32 {
            0x20..=0x7E | 0xA0..=0xFF => c as u32 as u8,
            _ => match c {
                '€' => 0x80, '‚' => 0x82, 'ƒ' => 0x83, '„' => 0x84, '…' => 0x85, '†' => 0x86, '‡' => 0x87,
                'ˆ' => 0x88, '‰' => 0x89, 'Š' => 0x8A, '‹' => 0x8B, 'Œ' => 0x8C, 'Ž' => 0x8E, '‘' => 0x91,
                '’' => 0x92, '“' => 0x93, '”' => 0x94, '•' => 0x95, '–' => 0x96, '—' => 0x97, '˜' => 0x98,
                '™' => 0x99, 'š' => 0x9A, '›' => 0x9B, 'œ' => 0x9C, 'ž' => 0x9E, 'Ÿ' => 0x9F,
                '\t' | '\n' | '\r' => b' ',
                _ => b'?',
            },
        };
        out.push(b);
    }
}

/// Splits a word after each hyphen between two letters or digits ("2026-11-03" -> "2026-", "11-", "03"):
/// browsers may break a line there.
fn hyphen_pieces(word: &str) -> impl Iterator<Item = &str> {
    let b = word.as_bytes();
    let mut start = 0;
    let mut i = 1;
    std::iter::from_fn(move || {
        while i + 1 < b.len() {
            let k = i;
            i += 1;
            if b[k] == b'-' && b[k - 1].is_ascii_alphanumeric() && b[k + 1].is_ascii_alphanumeric() {
                let piece = &word[start..=k];
                start = k + 1;
                return Some(piece);
            }
        }
        if start < word.len() {
            let piece = &word[start..];
            start = word.len();
            return Some(piece);
        }
        None
    })
}

enum Item {
    Word { text: Vec<u8>, w: f32, size: f32, bold: bool, space: bool },
    Break { size: f32 },
    Image { w: f32, h: f32, idx: Option<usize>, space: bool },
}

pub struct Layouter<'a> {
    pub sheet: Stylesheet,
    pub sink: Paginator,
    /// Ancestors of the element whose style is being computed.
    anc: Vec<ElemInfo<'a>>,
    /// The table row being built: everything inside a row goes into it.
    cur: Option<Atom>,
    /// Rows of a page-break-inside: avoid table, kept until the table ends.
    group: Option<Vec<Atom>>,
    pending_space: bool,
    pub image_lookup: &'a ImageLookup<'a>,
}

fn cells<'n>(r: NodeRef<'n, 'n>) -> impl Iterator<Item = NodeRef<'n, 'n>> + 'n {
    r.children().filter(|c| c.tag() == "td" || c.tag() == "th")
}

fn info<'a>(node: NodeRef<'a, 'a>, sheet: &Stylesheet) -> ElemInfo<'a> {
    let tag = node.tag();
    let pos = sheet.needs_position(tag);
    ElemInfo {
        tag,
        id: node.attr("id").unwrap_or_default(),
        class: node.attr("class").unwrap_or_default(),
        first: pos && !node.has_element_before(),
        last: pos && !node.has_element_after(),
    }
}

impl<'a> Layouter<'a> {
    pub fn new(sheet: Stylesheet, sink: Paginator, image_lookup: &'a ImageLookup<'a>) -> Self {
        Layouter { sheet, sink, anc: Vec::new(), cur: None, group: None, pending_space: false, image_lookup }
    }

    pub fn style_of(&self, node: NodeRef<'a, 'a>, parent: &Style) -> (Style, ElemInfo<'a>) {
        let el = info(node, &self.sheet);
        let mut s = parent.inherit();
        ua_defaults(el.tag, &mut s);
        self.sheet.apply(&mut s, &el, &self.anc);
        if node.is_element() {
            if let Some(st) = node.attr("style") {
                for (p, v) in crate::css::parse_decls(&st) {
                    crate::css::apply_decl(&mut s, &p, &v);
                }
            }
            // presentational attributes
            if s.width == Len::Auto {
                if let Some(w) = node.attr("width") {
                    let w = w.trim().trim_end_matches(';');
                    s.width = if let Some(p) = w.strip_suffix('%') {
                        p.parse().map(Len::Pct).unwrap_or(Len::Auto)
                    } else {
                        w.trim_end_matches("px").parse().map(Len::Px).unwrap_or(Len::Auto)
                    };
                }
            }
            if let Some(a) = node.attr("align") {
                s.align = match a.to_ascii_lowercase().as_str() {
                    "right" => Align::Right,
                    "center" => Align::Center,
                    _ => Align::Left,
                };
            }
        }
        if let Some(z) = self.sink.snap.0 {
            // WebKit (wkhtmltopdf) lays out in whole device pixels
            let px = |v: f32| (v * z).round() / z;
            let len = |l: Len| if let Len::Px(v) = l { Len::Px(px(v)) } else { l };
            s.width = len(s.width);
            s.height = len(s.height);
            s.margin = s.margin.map(len);
            s.padding = s.padding.map(px);
        }
        (s, el)
    }

    // ---- output ---------------------------------------------------------------------------------------------

    fn emit(&mut self, top: f32, bottom: f32, ops: Vec<Op>, fixed: bool) {
        if ops.is_empty() {
            return;
        }
        if let Some(cur) = self.cur.as_mut() {
            cur.top = cur.top.min(top);
            cur.bottom = cur.bottom.max(bottom);
            cur.ops.extend(ops);
        } else {
            self.finish_atom(Atom { top, bottom, ops, fixed });
        }
    }

    fn finish_atom(&mut self, a: Atom) {
        if let Some(g) = self.group.as_mut() {
            g.push(a);
        } else {
            self.sink.atom(a);
        }
    }

    // ---- block flow -------------------------------------------------------------------------------------------

    /// Lays out the children of `node` in normal flow; returns the y below the last one.
    /// Lays out the content of a block formatting context root (the document, a table cell): margins of the
    /// content stay inside it.
    pub fn flow(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, y: f32) -> f32 {
        let (y, m) = self.flow_m(node, st, x, w, y, false);
        y + m.get()
    }

    /// Lays out a block's content: line boxes and child blocks, collapsing adjoining vertical margins.
    /// `first_consumed`: the first child's top margin was already applied by the parent (it collapsed through).
    /// Returns the y below the content and the bottom margin still pending (it may collapse further out).
    fn flow_m(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, mut y: f32, first_consumed: bool) -> (f32, Margin) {
        let mut items: Vec<Item> = Vec::new();
        self.pending_space = false;
        let mut pending = Margin::default();
        let mut consumed = first_consumed;
        for child in node.children() {
            match () {
                _ if child.is_text() => self.collect_text(&child.text(), st, &mut items),
                _ if child.is_element() => {
                    let (cs, el) = self.style_of(child, st);
                    match cs.display {
                        Display::None => {}
                        Display::Inline => {
                            self.anc.push(el);
                            self.collect_inline(child, &cs, &mut items);
                            self.anc.pop();
                        }
                        _ => {
                            if !items.is_empty() {
                                // a line box separates the margins around it
                                y += pending.get();
                                pending = Margin::default();
                                consumed = false;
                                y = self.lines(&mut items, st, x, w, y);
                            }
                            self.anc.push(el);
                            let carried = if consumed { None } else { Some(pending) };
                            let (bottom, mb, _) = self.block_m(child, &cs, x, w, y, carried);
                            self.anc.pop();
                            y = bottom;
                            pending = mb;
                            consumed = false;
                            self.pending_space = false;
                        }
                    }
                }
                _ => {}
            }
        }
        if !items.is_empty() {
            y += pending.get();
            pending = Margin::default();
            y = self.lines(&mut items, st, x, w, y);
        }
        (y, pending)
    }

    /// Whether a block's top (or bottom) margin collapses with its first (last) child's: a plain block with no
    /// border or padding on that side. Tables, flex containers and cells contain their children's margins.
    fn collapses_through(st: &Style, side: usize) -> bool {
        matches!(st.display, Display::Block) && !st.bfc && !st.border[side] && st.padding[side] == 0.0
            && (side == 0 || st.height == Len::Auto)
    }

    /// The top margins of the chain of first children that collapse with this block's top margin.
    fn first_child_margin(&mut self, node: NodeRef<'a, 'a>, st: &Style, avail: f32) -> Margin {
        if !Self::collapses_through(st, 0) {
            return Margin::default();
        }
        for child in node.children() {
            if child.is_text() {
                if child.text().trim_ascii().is_empty() {
                    continue;
                }
                return Margin::default();
            }
            if !child.is_element() {
                continue;
            }
            let (cs, el) = self.style_of(child, st);
            match cs.display {
                Display::None => continue,
                Display::Inline => return Margin::default(),
                _ if cs.bfc => return Margin::default(),
                _ => {
                    self.anc.push(el);
                    let m = Margin::of(cs.margin[0].or_zero(avail)).join(self.first_child_margin(child, &cs, avail));
                    self.anc.pop();
                    return m;
                }
            }
        }
        Margin::default()
    }

    fn collect_text(&mut self, t: &str, st: &Style, items: &mut Vec<Item>) {
        let mut first = true;
        if t.starts_with(|c: char| c.is_ascii_whitespace()) {
            self.pending_space = true;
        }
        for word in t.split_ascii_whitespace() {
            if !first {
                self.pending_space = true;
            }
            first = false;
            let size = self.sink.snap.font_size(st.size);
            for (k, piece) in hyphen_pieces(word).enumerate() {
                let mut text = Vec::with_capacity(piece.len() * 2);
                self.sink.fonts.encode(piece, st.bold, &mut text);
                let w = self.sink.fonts.width(&text, size, st.bold);
                let space = k == 0 && self.pending_space && !items.is_empty() && !matches!(items.last(), Some(Item::Break { .. }));
                items.push(Item::Word { text, w, size, bold: st.bold, space });
            }
            self.pending_space = false;
        }
        if t.ends_with(|c: char| c.is_ascii_whitespace()) {
            self.pending_space = true;
        }
    }

    fn collect_inline(&mut self, node: NodeRef<'a, 'a>, st: &Style, items: &mut Vec<Item>) {
        match node.tag() {
            "br" => {
                items.push(Item::Break { size: st.size });
                self.pending_space = false;
                return;
            }
            "img" => {
                let src = node.attr("src").unwrap_or_default();
                let found = (self.image_lookup)(&src);
                let w = st.width.resolve(0.0).or(found.map(|f| f.1)).unwrap_or(0.0);
                let h = st.height.resolve(0.0).unwrap_or(match found {
                    Some((_, iw, ih)) if iw > 0.0 => w * ih / iw,
                    _ => 0.0,
                });
                let space = self.pending_space && !items.is_empty();
                items.push(Item::Image { w, h, idx: found.map(|f| f.0), space });
                self.pending_space = false;
                return;
            }
            _ => {}
        }
        for child in node.children() {
            match () {
                _ if child.is_text() => self.collect_text(&child.text(), st, items),
                _ if child.is_element() => {
                    let (cs, el) = self.style_of(child, st);
                    if cs.display != Display::None {
                        self.anc.push(el);
                        self.collect_inline(child, &cs, items);
                        self.anc.pop();
                    }
                }
                _ => {}
            }
        }
    }

    /// Breaks inline items into lines of width `w` and emits them; returns the y below them.
    fn lines(&mut self, items: &mut Vec<Item>, st: &Style, x: f32, w: f32, mut y: f32) -> f32 {
        if items.is_empty() {
            return y;
        }
        let mut i = 0;
        while i < items.len() {
            // pick the items of one line
            let start = i;
            let mut lw = 0.0f32;
            let mut line_h = 0.0f32;
            let mut ended_by_break = false;
            while i < items.len() {
                let (iw, sp, h) = match &items[i] {
                    Item::Word { w, size, space, bold, .. } => {
                        let spw = if *space { self.sink.fonts.space_width(*size, *bold) } else { 0.0 };
                        (*w, spw, self.sink.fonts.line(*size, self.sink.snap).0)
                    }
                    Item::Image { w, h, space, .. } => (*w, if *space { 4.4 } else { 0.0 }, *h),
                    Item::Break { size } => {
                        line_h = line_h.max(self.sink.fonts.line(self.sink.snap.font_size(*size), self.sink.snap).0);
                        i += 1;
                        ended_by_break = true;
                        break;
                    }
                };
                let add = if i == start { iw } else { sp + iw };
                if i > start && lw + add > w + 0.01 {
                    break;
                }
                lw += add;
                line_h = line_h.max(h);
                i += 1;
            }
            let _ = ended_by_break;
            // place them
            let shift = match st.align {
                Align::Left => 0.0,
                Align::Right => (w - lw).max(0.0),
                Align::Center => ((w - lw) / 2.0).max(0.0),
            };
            let mut ops = Vec::new();
            let mut cx = x + shift;
            let mut run_end: Option<f32> = None;
            for (k, it) in items[start..i].iter_mut().enumerate() {
                match it {
                    Item::Word { text, w: iw, size, bold, space } => {
                        let spaced = k > 0 && *space;
                        if spaced {
                            cx += self.sink.fonts.space_width(*size, *bold);
                        }
                        // baseline: text of this size sits at the bottom of the line box
                        let (lh, bl) = self.sink.fonts.line(*size, self.sink.snap);
                        let base = y + line_h - lh + bl;
                        // continue the previous word's text run when the font matches: one PDF text command per
                        // run instead of per word (the space is drawn by the font, same width as measured)
                        if let (true, Some(Op::Text { size: ps, bold: pb, text: pt, .. })) = (spaced, ops.last_mut()) {
                            if *ps == *size && *pb == *bold && run_end.is_some() {
                                let sp = self.sink.fonts.space(*bold);
                                pt.extend_from_slice(&sp);
                                pt.extend_from_slice(text);
                                cx += *iw;
                                run_end = Some(cx);
                                continue;
                            }
                        }
                        ops.push(Op::Text { x: cx, y: base, size: *size, bold: *bold, text: std::mem::take(text) });
                        cx += *iw;
                        run_end = Some(cx);
                    }
                    Item::Image { w: iw, h, idx, space } => {
                        if k > 0 && *space {
                            cx += 4.4;
                        }
                        run_end = None;
                        if let Some(idx) = idx {
                            ops.push(Op::Image { x: cx, y: y + line_h - *h, w: *iw, h: *h, idx: *idx });
                        }
                        cx += *iw;
                    }
                    Item::Break { .. } => {}
                }
            }
            self.emit(y, y + line_h, ops, false);
            y += line_h;
        }
        items.clear();
        y
    }

    /// Lays out a block-level element at (x, y) in a containing block of width `avail`, with nothing to collapse
    /// its margins with. Returns the y below it (after its bottom margin) and its outer width.
    pub fn block(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, avail: f32, y: f32) -> (f32, f32) {
        let (bottom, mb, w) = self.block_m(node, st, x, avail, y, Some(Margin::default()));
        (bottom + mb.get(), w)
    }

    /// Lays out a block-level element. `carried`: the margin above it to collapse with its top margin, or None when
    /// its top margin was already applied (it collapsed through its parent). Returns the y of its bottom border
    /// edge, its bottom margin (with any child margins that collapse through it), and its outer width.
    fn block_m(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, avail: f32, y: f32, carried: Option<Margin>) -> (f32, Margin, f32) {
        let bwidth = self.sink.snap.border();
        let bw = |i: usize| if st.border[i] { bwidth } else { 0.0 };
        let mut ml = st.margin[3].or_zero(avail);
        let mr = st.margin[1].or_zero(avail);
        let mt = st.margin[0].or_zero(avail);
        let mb = st.margin[2].or_zero(avail);
        let extra = st.padding[1] + st.padding[3] + bw(1) + bw(3);
        let w = match st.width.resolve(avail) {
            Some(v) => v,
            None => (avail - ml - mr - extra).max(0.0),
        };
        if st.margin[1] == Len::Auto && st.margin[3] == Len::Auto && st.width != Len::Auto {
            ml = ((avail - w - extra) / 2.0).max(0.0);
        }
        let through_top = Self::collapses_through(st, 0);
        let top_margin = match carried {
            // a float's margin never joined its parent's (first_child_margin stops at it)
            None if st.bfc => mt,
            None => 0.0,
            // a float's margins do not collapse with anything around it
            Some(c) if st.bfc => c.get() + mt,
            Some(c) => {
                let chain = if through_top { self.first_child_margin(node, st, avail) } else { Margin::default() };
                c.join(Margin::of(mt)).join(chain).get()
            }
        };
        let bx = x + ml;
        let by = y + top_margin;
        let cx = bx + bw(3) + st.padding[3];
        let cy = by + bw(0) + st.padding[0];

        let grouping = st.avoid_break && self.cur.is_none() && self.group.is_none();
        if grouping {
            self.group = Some(Vec::new());
        }
        let (end, pending) = match st.display {
            Display::Table => (self.table(node, st, cx, w, cy), Margin::default()),
            Display::Flex => (self.flex(node, st, cx, w, cy), Margin::default()),
            _ => self.flow_m(node, st, cx, w, cy, through_top),
        };
        let (end, mb_out) = if Self::collapses_through(st, 2) {
            (end, Margin::of(mb).join(pending))
        } else {
            (end + pending.get(), Margin::of(mb))
        };
        // content height never goes below zero (children with negative margins can end above the top)
        let ch = st.height.resolve(0.0).unwrap_or((end - cy).max(0.0));
        let bottom = cy + ch + st.padding[2] + bw(2);
        let right = cx + w + st.padding[1] + bw(1);
        if st.border.iter().any(|&b| b) && st.display != Display::Table {
            let mut ops = Vec::new();
            if st.border[0] { ops.push(Op::Line { x1: bx, y1: by, x2: right, y2: by }); }
            if st.border[2] { ops.push(Op::Line { x1: bx, y1: bottom, x2: right, y2: bottom }); }
            if st.border[3] { ops.push(Op::Line { x1: bx, y1: by, x2: bx, y2: bottom }); }
            if st.border[1] { ops.push(Op::Line { x1: right, y1: by, x2: right, y2: bottom }); }
            self.emit(by, bottom, ops, true);
        }
        if grouping {
            let rows = self.group.take().unwrap();
            self.sink.group(rows);
        }
        (bottom, mb_out, ml + (right - bx) + mr)
    }

    /// display: flex: children side by side in one row.
    fn flex(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, y: f32) -> f32 {
        let mut cx = x;
        let mut bottom = y;
        for child in node.children() {
            if !child.is_element() {
                continue;
            }
            let (cs, el) = self.style_of(child, st);
            if cs.display == Display::None {
                continue;
            }
            self.anc.push(el);
            let avail = (x + w - cx).max(0.0);
            let (b, ow) = self.block(child, &cs, cx, avail, y);
            self.anc.pop();
            cx += ow;
            bottom = bottom.max(b);
        }
        bottom
    }

    /// (min-content, max-content) width of an element's content: the widest word, and the widest unbroken line.
    fn measure(&mut self, node: NodeRef<'a, 'a>, st: &Style) -> (f32, f32) {
        let mut acc = (0.0f32, 0.0f32, 0.0f32, false); // min, max, current line, space pending
        self.measure_into(node, st, &mut acc);
        (acc.0, acc.1.max(acc.2))
    }

    fn measure_into(&mut self, node: NodeRef<'a, 'a>, st: &Style, acc: &mut (f32, f32, f32, bool)) {
        for child in node.children() {
            match () {
                _ if child.is_text() => {
                    let t = child.text();
                    if t.starts_with(|c: char| c.is_ascii_whitespace()) {
                        acc.3 = true;
                    }
                    let mut buf = Vec::new();
                    let size = self.sink.snap.font_size(st.size);
                    for (k, word) in t.split_ascii_whitespace().enumerate() {
                        let mut ww = 0.0f32;
                        for piece in hyphen_pieces(word) {
                            buf.clear();
                            self.sink.fonts.encode(piece, st.bold, &mut buf);
                            let pw = self.sink.fonts.width(&buf, size, st.bold);
                            acc.0 = acc.0.max(pw);
                            ww += pw;
                        }
                        if acc.2 > 0.0 && (acc.3 || k > 0) {
                            acc.2 += self.sink.fonts.space_width(size, st.bold);
                        }
                        acc.2 += ww;
                        acc.3 = false;
                    }
                    if t.ends_with(|c: char| c.is_ascii_whitespace()) {
                        acc.3 = true;
                    }
                }
                _ if child.is_element() => {
                    let (cs, el) = self.style_of(child, st);
                    match cs.display {
                        Display::None => {}
                        Display::Inline => {
                            if child.tag() == "br" {
                                acc.1 = acc.1.max(acc.2);
                                acc.2 = 0.0;
                                acc.3 = false;
                            } else if child.tag() == "img" {
                                let iw = cs.width.resolve(0.0).unwrap_or(0.0);
                                acc.0 = acc.0.max(iw);
                                acc.2 += iw;
                            } else {
                                self.anc.push(el);
                                self.measure_into(child, &cs, acc);
                                self.anc.pop();
                            }
                        }
                        _ => {
                            acc.1 = acc.1.max(acc.2);
                            acc.2 = 0.0;
                            acc.3 = false;
                            let extra = cs.padding[1] + cs.padding[3] + cs.margin[1].or_zero(0.0) + cs.margin[3].or_zero(0.0)
                                + if cs.border[1] { self.sink.snap.border() } else { 0.0 } + if cs.border[3] { self.sink.snap.border() } else { 0.0 };
                            let (mn, mx) = if let Some(px) = match cs.width { Len::Px(v) => Some(v), _ => None } {
                                (px, px)
                            } else {
                                self.anc.push(el);
                                let r = self.measure(child, &cs);
                                self.anc.pop();
                                r
                            };
                            acc.0 = acc.0.max(mn + extra);
                            acc.1 = acc.1.max(mx + extra);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    // ---- tables -----------------------------------------------------------------------------------------------

    fn table(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, y: f32) -> f32 {
        // rows, directly or inside thead/tbody/tfoot (html5ever adds the tbody)
        let mut rows: Vec<NodeRef<'a, 'a>> = Vec::new();
        for child in node.children() {
            match child.tag() {
                "tr" => rows.push(child),
                "thead" | "tbody" | "tfoot" => rows.extend(child.children().filter(|r| r.tag() == "tr")),
                _ => {}
            }
        }
        // colspan is capped like browsers do (1000), and so is the column count
        let span = |c: NodeRef<'a, 'a>| c.attr("colspan").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_COLS);
        let ncols = rows.iter().map(|r| cells(*r).map(span).fold(0usize, |a, n| a.saturating_add(n))).max().unwrap_or(0).min(MAX_COLS);
        if ncols == 0 {
            return y;
        }
        // WebKit (wkhtmltopdf) splits a collapsed 1-pixel border 0 / 1: the table's right border takes a whole
        // device pixel inside it, so the columns share one pixel less
        let snapping = self.sink.snap.0.is_some();
        let w = if snapping && st.border[1] { (w - self.sink.snap.border()).max(0.0) } else { w };

        // column widths, like a browser's automatic table layout: explicit widths win; other columns get their
        // content's preferred (max-content) width, shrunk toward their min-content width when the table is too
        // narrow, or grown in proportion when there is room left. Content is sampled from the first rows.
        let mut fixed: Vec<Option<f32>> = vec![None; ncols];
        let mut minw = vec![0.0f32; ncols];
        let mut maxw = vec![0.0f32; ncols];
        // cells spanning several columns: (first column, span, min, max), applied after single-column cells
        let mut spanning: Vec<(usize, usize, f32, f32)> = Vec::new();
        // first, explicit widths only: when every column has one, there is nothing to measure
        for r in rows.iter().take(SAMPLE_ROWS) {
            let (rs, rel) = self.style_of(*r, st);
            self.anc.push(rel);
            let mut c = 0;
            for cell in cells(*r) {
                let n = span(cell);
                if c >= ncols {
                    break;
                }
                if n == 1 && fixed[c].is_none() {
                    fixed[c] = self.style_of(cell, &rs).0.width.resolve(w);
                } else if n > 1 {
                    // a spanning cell's explicit width is shared by the columns it covers that have none
                    let end = (c + n).min(ncols);
                    if fixed[c..end].iter().all(Option::is_none) {
                        if let Some(v) = self.style_of(cell, &rs).0.width.resolve(w) {
                            fixed[c..end].iter_mut().for_each(|f| *f = Some(v / n as f32));
                        }
                    }
                }
                c = c.saturating_add(n);
            }
            self.anc.pop();
            if fixed.iter().all(Option::is_some) {
                break;
            }
        }
        let sample = if fixed.iter().all(Option::is_some) { 0 } else { SAMPLE_ROWS };
        for r in rows.iter().take(sample) {
            let (rs, rel) = self.style_of(*r, st);
            self.anc.push(rel);
            let mut c = 0;
            for cell in cells(*r) {
                let n = span(cell);
                if c >= ncols {
                    break;
                }
                let (cs, cel) = self.style_of(cell, &rs);
                let pad = cs.padding[1] + cs.padding[3] + self.sink.snap.border();
                self.anc.push(cel);
                let (mn, mx) = self.measure(cell, &cs);
                self.anc.pop();
                if n == 1 {
                    if fixed[c].is_none() {
                        fixed[c] = cs.width.resolve(w);
                    }
                    minw[c] = minw[c].max(mn + pad);
                    maxw[c] = maxw[c].max(mx + pad);
                } else if c + n <= ncols {
                    spanning.push((c, n, mn + pad, mx + pad));
                }
                c = c.saturating_add(n);
            }
            self.anc.pop();
        }
        for (c, n, mn, mx) in spanning {
            let cur_min: f32 = minw[c..c + n].iter().sum();
            let cur_max: f32 = maxw[c..c + n].iter().sum();
            if mn > cur_min {
                minw[c..c + n].iter_mut().for_each(|v| *v += (mn - cur_min) / n as f32);
            }
            if mx > cur_max {
                maxw[c..c + n].iter_mut().for_each(|v| *v += (mx - cur_max) / n as f32);
            }
        }
        let fixed_total: f32 = fixed.iter().flatten().sum();
        let room = (w - fixed_total).max(0.0);
        let auto: Vec<usize> = (0..ncols).filter(|&c| fixed[c].is_none()).collect();
        let sum_max: f32 = auto.iter().map(|&c| maxw[c]).sum();
        let sum_min: f32 = auto.iter().map(|&c| minw[c]).sum();
        let mut widths: Vec<f32> = fixed.iter().map(|f| f.unwrap_or(0.0)).collect();
        if !auto.is_empty() {
            if sum_max <= 0.0 {
                auto.iter().for_each(|&c| widths[c] = room / auto.len() as f32);
            } else if sum_max <= room {
                // everything fits on one line: hand out the spare room in proportion to max-content
                auto.iter().for_each(|&c| widths[c] = maxw[c] + (room - sum_max) * maxw[c] / sum_max);
            } else if sum_min >= room {
                auto.iter().for_each(|&c| widths[c] = if sum_min > 0.0 { room * minw[c] / sum_min } else { 0.0 });
            } else {
                let flex: f32 = auto.iter().map(|&c| maxw[c] - minw[c]).sum();
                auto.iter().for_each(|&c| {
                    widths[c] = minw[c] + if flex > 0.0 { (room - sum_min) * (maxw[c] - minw[c]) / flex } else { 0.0 }
                });
            }
        }
        if let Some(z) = self.sink.snap.0 {
            widths = webkit_widths(&fixed, &minw, &maxw, w, z);
        }
        let total: f32 = widths.iter().sum();
        if total > w && total > 0.0 {
            widths.iter_mut().for_each(|v| *v *= w / total);
        }

        let mut y = y;
        let table_border = st.border;
        let nrows = rows.len();
        // collapsed borders: each row takes up the border above it; the table's own top and bottom borders lie
        // half outside it (in whole device pixels when snapping, so a 1-pixel outer border takes up none)
        let bwidth = self.sink.snap.border();
        let outer = if self.sink.snap.0.is_some() { 0.0 } else { bwidth / 2.0 };
        for (ri, r) in rows.into_iter().enumerate() {
            let (rs, rel) = self.style_of(r, st);
            if rs.display == Display::None {
                continue;
            }
            self.anc.push(rel);
            let own_atom = self.cur.is_none();
            if own_atom {
                self.cur = Some(Atom::new(y));
            }
            let mut c = 0;
            let mut cx = x;
            // (x, width, height, ops range, borders)
            let mut placed: Vec<(f32, f32, f32, usize, usize, [bool; 4])> = Vec::new();
            let mut rb = match (table_border[0] || table_border[2], ri) {
                (false, _) => 0.0,
                (true, 0) => outer,
                (true, _) => bwidth,
            };
            for cell in cells(r) {
                let n = span(cell);
                // cells past the column cap get no width
                let cw: f32 = if c < ncols { widths[c..(c + n).min(ncols)].iter().sum() } else { 0.0 };
                let (cs, cel) = self.style_of(cell, &rs);
                self.anc.push(cel);
                let start = self.cur.as_ref().unwrap().ops.len();
                let inner_x = cx + cs.padding[3];
                // ... and each cell's right border takes its pixel from the cell's content box
                let right_b = if snapping && cs.border[1] { self.sink.snap.border() } else { 0.0 };
                let inner_w = (cw - cs.padding[1] - cs.padding[3] - right_b).max(0.0);
                let cb = match (cs.border[0] || cs.border[2], ri) {
                    (false, _) => 0.0,
                    (true, 0) => outer,
                    (true, _) => bwidth,
                };
                rb = rb.max(cb);
                let top = y + cb + cs.padding[0];
                let end = self.flow(cell, &cs, inner_x, inner_w, top);
                self.anc.pop();
                let content_h = end - top;
                let h = cs.height.resolve(0.0).unwrap_or(0.0).max(content_h) + cs.padding[0] + cs.padding[2] + cb;
                let stop = self.cur.as_ref().unwrap().ops.len();
                placed.push((cx, cw, h, start, stop, cs.border));
                cx += cw;
                c = c.saturating_add(n);
            }
            let row_h = placed.iter().map(|p| p.2).fold(0.0, f32::max);
            let cur = self.cur.as_mut().unwrap();
            for &(px, pw, h, start, stop, border) in &placed {
                // vertical-align: middle
                let dy = (row_h - h) / 2.0;
                if dy > 0.01 {
                    for op in &mut cur.ops[start..stop] {
                        match op {
                            Op::Text { y, .. } | Op::Image { y, .. } => *y += dy,
                            Op::Line { y1, y2, .. } => {
                                *y1 += dy;
                                *y2 += dy
                            }
                        }
                    }
                }
                // lines are centred on the border they draw
                let (l, t, rgt, b) = (px, y + rb / 2.0, px + pw, y + row_h + rb / 2.0);
                if border[0] { cur.ops.push(Op::Line { x1: l, y1: t, x2: rgt, y2: t }); }
                if border[2] { cur.ops.push(Op::Line { x1: l, y1: b, x2: rgt, y2: b }); }
                if border[3] { cur.ops.push(Op::Line { x1: l, y1: t, x2: l, y2: b }); }
                if border[1] { cur.ops.push(Op::Line { x1: rgt, y1: t, x2: rgt, y2: b }); }
            }
            // the table's own border (visible where cells have none), drawn per row so it splits across pages
            let (tl, tr_) = (x, x + w);
            let (t, b) = (y + rb / 2.0, y + row_h + rb / 2.0);
            if table_border[3] { cur.ops.push(Op::Line { x1: tl, y1: t, x2: tl, y2: b }); }
            if table_border[1] { cur.ops.push(Op::Line { x1: tr_, y1: t, x2: tr_, y2: b }); }
            if ri == 0 && table_border[0] { cur.ops.push(Op::Line { x1: tl, y1: t, x2: tr_, y2: t }); }
            if ri + 1 == nrows && table_border[2] { cur.ops.push(Op::Line { x1: tl, y1: b, x2: tr_, y2: b }); }
            y += row_h;
            if ri + 1 == nrows && rb > 0.0 {
                y += outer;
            }
            cur.bottom = cur.bottom.max(y);
            self.anc.pop();
            if own_atom {
                let a = self.cur.take().unwrap();
                self.finish_atom(a);
            }
        }
        y
    }
}

/// Column widths as WebKit's automatic table layout (wkhtmltopdf) computes them, in whole device pixels:
/// every column starts at its minimum; explicit widths (at least the minimum) are taken; auto columns, one at a time,
/// get the larger of their minimum and their max-content share of what is left; if that is too much, auto columns
/// give back width from the last one in proportion to how far they are above their minimum; pixels still left are
/// spread over all columns from the last.
fn webkit_widths(fixed: &[Option<f32>], minw: &[f32], maxw: &[f32], w: f32, z: f32) -> Vec<f32> {
    let px = |v: f32| (v * z).round() as i64;
    let n = fixed.len();
    let min: Vec<i64> = minw.iter().map(|&v| px(v)).collect();
    let max: Vec<i64> = maxw.iter().map(|&v| px(v).max(px(0.0))).collect();
    let mut out = vec![0i64; n];
    let mut avail = px(w);
    for c in 0..n {
        if let Some(f) = fixed[c] {
            out[c] = px(f).max(min[c]);
            avail -= out[c];
        }
    }
    let auto: Vec<usize> = (0..n).filter(|&c| fixed[c].is_none()).collect();
    let mut total: i64 = auto.iter().map(|&c| max[c].max(min[c])).sum();
    for &c in &auto {
        let m = max[c].max(min[c]);
        // measured against wkhtmltopdf: the share rounds to the nearest pixel
        let share = if total > 0 { (avail.max(0) as f64 * m as f64 / total as f64).round() as i64 } else { 0 };
        out[c] = share.max(min[c]);
        avail -= out[c];
        total -= m;
    }
    if avail < 0 {
        let mut beyond: i64 = auto.iter().map(|&c| out[c] - min[c]).sum();
        for &c in auto.iter().rev() {
            if beyond <= 0 {
                break;
            }
            let diff = out[c] - min[c];
            let reduce = (avail as i128 * diff as i128 / beyond as i128) as i64; // negative, truncated toward zero
            out[c] += reduce;
            avail -= reduce;
            beyond -= diff;
            if avail >= 0 {
                break;
            }
        }
    }
    if avail > 0 && n > 0 {
        let mut left = n as i64;
        for c in (0..n).rev() {
            let add = avail / left;
            out[c] += add;
            avail -= add;
            left -= 1;
        }
    }
    out.into_iter().map(|v| v as f32 / z).collect()
}
