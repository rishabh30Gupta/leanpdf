// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! Lays the document out in CSS px on one continuous strip, and hands finished pieces ("atoms": a text line,
//! a table row, or a group of rows that must stay together) to the paginator as soon as they are complete,
//! so memory holds the parsed HTML plus one row or group at a time, never the whole laid-out document.

use crate::css::{ua_defaults, Align, Display, ElemInfo, Len, ListStyle, Rgb, Style, Stylesheet, Transform, VAlign};
use crate::dom::NodeRef;
use crate::pdf::Paginator;
use std::borrow::Cow;
use std::rc::Rc;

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

/// One drawing operation, in CSS px on the layout strip (y grows downwards). Text y is the baseline.
#[derive(Clone)]
pub enum Op {
    Text {
        x: f32,
        y: f32,
        size: f32,
        bold: bool,
        color: Rgb,
        text: Vec<u8>,
    },
    /// `width` in CSS px
    Line {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: Rgb,
    },
    /// a background; `z` orders backgrounds (an outer box's is drawn under an inner one's)
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        color: Rgb,
        z: u32,
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        idx: usize,
    },
    /// a clickable area for the link `uri` (an index into the paginator's list)
    Link {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        uri: u32,
    },
}

/// A table's header rows, drawn again at the top of every page the table continues on.
pub struct Header {
    pub ops: Vec<Op>,
    pub top: f32,
    pub height: f32,
}

/// A block's border and background. Its bottom is known only once its content is laid out, so a block that
/// spans pages is drawn by the paginator page by page.
#[derive(Clone)]
pub struct Deco {
    pub x0: f32,
    pub x1: f32,
    pub top: f32,
    pub bg: Option<Rgb>,
    /// width in CSS px and colour of each border drawn (top, right, bottom, left)
    pub sides: [Option<(f32, Rgb)>; 4],
    pub z: u32,
}

impl Deco {
    /// The background and borders between y `t` and `b`, with the top and bottom borders when asked.
    pub fn ops(&self, t: f32, b: f32, top_line: bool, bottom_line: bool) -> Vec<Op> {
        let mut v = Vec::new();
        if let Some(c) = self.bg {
            v.push(Op::Rect { x: self.x0, y: t, w: self.x1 - self.x0, h: (b - t).max(0.0), color: c, z: self.z });
        }
        // a line is drawn centred on where a 1px border is; wider borders are moved inside the box
        let inset = |w: f32| (w - 1.0).max(0.0) / 2.0;
        let (l, r) = (self.x0, self.x1);
        if let (true, Some((w, c))) = (top_line, self.sides[0]) {
            v.push(Op::Line { x1: l, y1: t + inset(w), x2: r, y2: t + inset(w), width: w, color: c });
        }
        if let (true, Some((w, c))) = (bottom_line, self.sides[2]) {
            v.push(Op::Line { x1: l, y1: b - inset(w), x2: r, y2: b - inset(w), width: w, color: c });
        }
        if let Some((w, c)) = self.sides[3] {
            v.push(Op::Line { x1: l + inset(w), y1: t, x2: l + inset(w), y2: b, width: w, color: c });
        }
        if let Some((w, c)) = self.sides[1] {
            v.push(Op::Line { x1: r - inset(w), y1: t, x2: r - inset(w), y2: b, width: w, color: c });
        }
        v
    }
}

pub struct Atom {
    pub top: f32,
    pub bottom: f32,
    pub ops: Vec<Op>,
    /// the header rows to repeat above it when it starts a new page
    pub header: Option<Rc<Header>>,
    /// a box drawn around atoms placed before it (inside a page-break-inside: avoid group); boxed, since it is
    /// rare and an Atom is moved around a lot
    pub deco: Option<Box<Deco>>,
}

impl Atom {
    fn new(top: f32) -> Atom {
        Atom { top, bottom: top, ops: Vec::new(), header: None, deco: None }
    }
}

/// UTF-8 to the WinAnsi (cp1252) bytes the built-in PDF fonts use; anything else becomes '?'.
pub fn to_winansi(s: &str, out: &mut Vec<u8>) {
    for c in s.chars() {
        let b = match c as u32 {
            0x20..=0x7E | 0xA0..=0xFF => c as u32 as u8,
            _ => match c {
                '€' => 0x80,
                '‚' => 0x82,
                'ƒ' => 0x83,
                '„' => 0x84,
                '…' => 0x85,
                '†' => 0x86,
                '‡' => 0x87,
                'ˆ' => 0x88,
                '‰' => 0x89,
                'Š' => 0x8A,
                '‹' => 0x8B,
                'Œ' => 0x8C,
                'Ž' => 0x8E,
                '‘' => 0x91,
                '’' => 0x92,
                '“' => 0x93,
                '”' => 0x94,
                '•' => 0x95,
                '–' => 0x96,
                '—' => 0x97,
                '˜' => 0x98,
                '™' => 0x99,
                'š' => 0x9A,
                '›' => 0x9B,
                'œ' => 0x9C,
                'ž' => 0x9E,
                'Ÿ' => 0x9F,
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

/// How a run of text is drawn: everything about a word except the word.
#[derive(Clone, Copy, PartialEq)]
struct Look {
    size: f32,
    bold: bool,
    color: Rgb,
    underline: bool,
    /// line height in CSS px when not `normal`
    line: Option<f32>,
    link: Option<u32>,
}

enum Item {
    Word { text: Vec<u8>, w: f32, look: Look, space: bool, nowrap: bool },
    Break { size: f32 },
    Image { w: f32, h: f32, idx: Option<usize>, space: bool },
}

/// A list marker waiting for the first line of its list item.
struct Marker {
    text: Vec<u8>,
    w: f32,
    look: Look,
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
    /// the open lists: (style, next number)
    lists: Vec<(ListStyle, i64)>,
    marker: Option<Marker>,
    /// the link being collected (<a href>), as an index into the paginator's list
    link: Option<u32>,
    /// for each open table: its `border` attribute is on (cells get borders), and its `cellpadding`
    tables: Vec<(bool, Option<f32>)>,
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
        Layouter {
            sheet,
            sink,
            anc: Vec::new(),
            cur: None,
            group: None,
            pending_space: false,
            image_lookup,
            lists: Vec::new(),
            marker: None,
            link: None,
            tables: Vec::new(),
        }
    }

    pub fn style_of(&self, node: NodeRef<'a, 'a>, parent: &Style) -> (Style, ElemInfo<'a>) {
        let el = info(node, &self.sheet);
        let mut s = parent.inherit();
        ua_defaults(el.tag, &mut s);
        if node.is_element() {
            // presentational attributes come before the style sheet (CSS overrides them)
            self.attributes(node, &mut s);
        }
        self.sheet.apply(&mut s, &el, &self.anc);
        if node.is_element() {
            if let Some(st) = node.attr("style") {
                for d in crate::css::parse_decls(&st) {
                    crate::css::apply(&mut s, &d);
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

    /// HTML attributes that set style: bgcolor, valign, a table's border and cellpadding, <font color>.
    fn attributes(&self, node: NodeRef<'a, 'a>, s: &mut Style) {
        let tag = node.tag();
        let cell = matches!(tag, "td" | "th");
        if cell {
            if let Some(&(border, pad)) = self.tables.last() {
                if border {
                    s.border = [true; 4];
                }
                if let Some(p) = pad {
                    s.padding = [p; 4];
                }
            }
        }
        if tag == "a" && node.attr("href").is_some() {
            // browsers show a link blue and underlined (a style sheet can change both)
            s.color = Rgb(0, 0, 238);
            s.underline = true;
        }
        let color = |v: &str| crate::css::parse_color(&v.trim().to_ascii_lowercase()).flatten();
        for (name, v) in node.attrs() {
            match name.to_ascii_lowercase().as_str() {
                "bgcolor" => {
                    if let Some(c) = color(&v) {
                        s.background = Some(c);
                    }
                }
                "valign" => crate::css::apply(
                    s,
                    &crate::css::Decl::new(crate::css::Prop::VerticalAlign, &v.trim().to_ascii_lowercase()),
                ),
                "border" if tag == "table" => {
                    if v.trim().parse::<f32>().is_ok_and(|b| b > 0.0) {
                        s.border = [true; 4];
                    }
                }
                "color" if tag == "font" => {
                    if let Some(c) = color(&v) {
                        s.color = c;
                    }
                }
                _ => {}
            }
        }
    }

    // ---- output ---------------------------------------------------------------------------------------------

    fn emit(&mut self, top: f32, bottom: f32, ops: Vec<Op>) {
        if ops.is_empty() {
            return;
        }
        if let Some(cur) = self.cur.as_mut() {
            cur.top = cur.top.min(top);
            cur.bottom = cur.bottom.max(bottom);
            cur.ops.extend(ops);
        } else {
            self.finish_atom(Atom { top, bottom, ops, header: None, deco: None });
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
    fn flow_m(
        &mut self,
        node: NodeRef<'a, 'a>,
        st: &Style,
        x: f32,
        w: f32,
        mut y: f32,
        first_consumed: bool,
    ) -> (f32, Margin) {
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
                            let free = self.cur.is_none() && self.group.is_none();
                            if cs.break_before && free {
                                self.sink.break_page(y + pending.get());
                            }
                            self.anc.push(el);
                            let carried = if consumed { None } else { Some(pending) };
                            let (bottom, mb, _) = self.block_m(child, &cs, x, w, y, carried);
                            self.anc.pop();
                            y = bottom;
                            pending = mb;
                            consumed = false;
                            self.pending_space = false;
                            if cs.break_after && free {
                                self.sink.break_page(y);
                            }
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
        matches!(st.display, Display::Block)
            && !st.bfc
            && !st.border[side]
            && st.padding[side] == 0.0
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

    /// How text in style `st` is drawn.
    fn look(&self, st: &Style) -> Look {
        let size = self.sink.snap.font_size(st.size);
        Look {
            size,
            bold: st.bold,
            color: st.color,
            underline: st.underline,
            line: st.line_px(size).map(|v| self.sink.snap.px(v)),
            link: self.link,
        }
    }

    fn collect_text(&mut self, t: &str, st: &Style, items: &mut Vec<Item>) {
        let t = transform(t, st.transform);
        let t = t.as_ref();
        let look = self.look(st);
        let mut first = true;
        if t.starts_with(|c: char| c.is_ascii_whitespace()) {
            self.pending_space = true;
        }
        for word in t.split_ascii_whitespace() {
            if !first {
                self.pending_space = true;
            }
            first = false;
            let size = look.size;
            for (k, piece) in hyphen_pieces(word).enumerate() {
                let mut text = Vec::with_capacity(piece.len() * 2);
                self.sink.fonts.encode(piece, st.bold, &mut text);
                let w = self.sink.fonts.width(&text, size, st.bold);
                let space = k == 0
                    && self.pending_space
                    && !items.is_empty()
                    && !matches!(items.last(), Some(Item::Break { .. }));
                // white-space: nowrap: no line break before this piece
                items.push(Item::Word { text, w, look, space, nowrap: st.nowrap });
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
        let outer_link = self.link;
        if node.tag() == "a" {
            if let Some(uri) = node.attr("href").and_then(|h| safe_uri(&h)) {
                self.link = Some(self.sink.uris.len() as u32);
                self.sink.uris.push(uri);
            }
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
        self.link = outer_link;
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
                let mut keep = false;
                let (iw, sp, h) = match &items[i] {
                    Item::Word { w, look, space, nowrap, .. } => {
                        keep = *nowrap;
                        let spw = if *space { self.sink.fonts.space_width(look.size, look.bold) } else { 0.0 };
                        (*w, spw, look.line.unwrap_or_else(|| self.sink.fonts.line(look.size, self.sink.snap).0))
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
                if i > start && lw + add > w + 0.01 && !keep {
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
            // underlines and link areas, drawn after the text: (x0, x1, baseline, look)
            let mut deco: Vec<(f32, f32, f32, Look)> = Vec::new();
            let mut cx = x + shift;
            let mut run_end: Option<f32> = None;
            if let Some(m) = self.marker.take() {
                // the list marker sits outside the item, before its first line
                let (lh, bl) = self.sink.fonts.line(m.look.size, self.sink.snap);
                let base = y + line_h - lh + bl;
                let mx = x - m.w - m.look.size * 0.5;
                ops.push(Op::Text {
                    x: mx,
                    y: base,
                    size: m.look.size,
                    bold: m.look.bold,
                    color: m.look.color,
                    text: m.text,
                });
            }
            for (k, it) in items[start..i].iter_mut().enumerate() {
                match it {
                    Item::Word { text, w: iw, look, space, .. } => {
                        let Look { size, bold, color, .. } = *look;
                        let spaced = k > 0 && *space;
                        let word_x = cx;
                        if spaced {
                            cx += self.sink.fonts.space_width(size, bold);
                        }
                        // baseline: text of this size sits at the bottom of the line box; with a line-height,
                        // it is centred in it (half the extra space above, half below)
                        let (lh, bl) = self.sink.fonts.line(size, self.sink.snap);
                        let base = match look.line {
                            None => y + line_h - lh + bl,
                            Some(l) => y + line_h - l + (l - lh) / 2.0 + bl,
                        };
                        if look.underline || look.link.is_some() {
                            // join with the previous word's when the look continues (covering the space)
                            match deco.last_mut() {
                                Some(d) if spaced && d.3 == *look && (d.1 - word_x).abs() < 0.01 => d.1 = cx + *iw,
                                _ => deco.push((cx, cx + *iw, base, *look)),
                            }
                        }
                        // continue the previous word's text run when the font matches: one PDF text command per
                        // run instead of per word (the space is drawn by the font, same width as measured)
                        if let (true, Some(Op::Text { size: ps, bold: pb, color: pc, text: pt, .. })) =
                            (spaced, ops.last_mut())
                        {
                            if *ps == size && *pb == bold && *pc == color && run_end.is_some() {
                                let sp = self.sink.fonts.space(bold);
                                pt.extend_from_slice(&sp);
                                pt.extend_from_slice(text);
                                cx += *iw;
                                run_end = Some(cx);
                                continue;
                            }
                        }
                        ops.push(Op::Text { x: cx, y: base, size, bold, color, text: std::mem::take(text) });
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
            for (x0, x1, base, look) in deco {
                if look.underline {
                    let uy = base + look.size * 0.1;
                    let width = (look.size / 16.0).max(1.0);
                    ops.push(Op::Line { x1: x0, y1: uy, x2: x1, y2: uy, width, color: look.color });
                }
                if let Some(uri) = look.link {
                    ops.push(Op::Link { x: x0, y, w: x1 - x0, h: line_h, uri });
                }
            }
            self.emit(y, y + line_h, ops);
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
    fn block_m(
        &mut self,
        node: NodeRef<'a, 'a>,
        st: &Style,
        x: f32,
        avail: f32,
        y: f32,
        carried: Option<Margin>,
    ) -> (f32, Margin, f32) {
        let bwidth = self.sink.snap.border();
        // the space each border takes: 1px borders exactly as before, wider ones in whole device pixels
        let bws: [f32; 4] = std::array::from_fn(|i| match (st.border[i], st.border_width[i]) {
            (false, _) => 0.0,
            (true, w) if w <= 1.0 => bwidth,
            (true, w) => self.sink.snap.px(w),
        });
        let bw = |i: usize| bws[i];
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
        // border and background (a table draws its own)
        let right = cx + w + st.padding[1] + bw(1);
        let deco = (st.decorated() && st.display != Display::Table).then(|| Deco {
            x0: bx,
            x1: right,
            top: by,
            bg: st.background,
            sides: std::array::from_fn(|i| st.border[i].then_some((st.border_width[i], st.border_color[i]))),
            z: self.sink.next_z(),
        });
        // outside a table row and outside a group, the paginator draws it page by page as the content goes down
        let streamed = deco.is_some() && self.cur.is_none() && self.group.is_none();
        if streamed {
            self.sink.open_deco(deco.clone().unwrap());
        }
        // lists: numbering, and the marker for an item's first line
        let tag = node.tag();
        let is_list = matches!(tag, "ul" | "ol" | "menu");
        if is_list {
            let start = if tag == "ol" {
                node.attr("start").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(1)
            } else {
                1
            };
            self.lists.push((st.list_style, start));
        }
        if tag == "li" && st.list_style != ListStyle::None {
            let n = match self.lists.last_mut() {
                Some(l) => {
                    let v = node.attr("value").and_then(|v| v.trim().parse::<i64>().ok()).unwrap_or(l.1);
                    l.1 = v.saturating_add(1);
                    v
                }
                None => 1,
            };
            let look = Look { link: None, underline: false, ..self.look(st) };
            let mut text = Vec::new();
            self.sink.fonts.encode(&marker_text(st.list_style, n), st.bold, &mut text);
            let w = self.sink.fonts.width(&text, look.size, st.bold);
            self.marker = Some(Marker { text, w, look });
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
        if is_list {
            self.lists.pop();
        }
        if let (true, Some(m)) = (tag == "li", self.marker.take()) {
            // an item with no line of its own (only a table, say): its marker goes at its top
            let (_, bl) = self.sink.fonts.line(m.look.size, self.sink.snap);
            let op = Op::Text {
                x: cx - m.w - m.look.size * 0.5,
                y: cy + bl,
                size: m.look.size,
                bold: m.look.bold,
                color: m.look.color,
                text: m.text,
            };
            self.emit(cy, cy + bl, vec![op]);
        }
        if let Some(d) = deco {
            if streamed {
                self.sink.close_deco(bottom);
            } else if self.cur.is_some() {
                self.emit(by, bottom, d.ops(by, bottom, true, true));
            } else {
                // inside a group: drawn with it, or page by page if the group is split
                self.finish_atom(Atom { top: by, bottom, ops: Vec::new(), header: None, deco: Some(Box::new(d)) });
            }
        }
        if grouping {
            let rows = self.group.take().unwrap();
            self.sink.group(rows);
        }
        (bottom, mb_out, ml + (right - bx) + mr)
    }

    /// With a `gap`, how much to scale the items' widths so that they and the gaps fit in `w`, the way a browser
    /// shrinks flex items (in proportion to their widths). Only when every item has a set width and they overflow.
    fn flex_shrink(&mut self, node: NodeRef<'a, 'a>, st: &Style, w: f32, gap: f32) -> f32 {
        let (mut widths, mut extras, mut n) = (0.0f32, 0.0f32, 0usize);
        for child in node.children().filter(|c| c.is_element()) {
            let (cs, _) = self.style_of(child, st);
            if cs.display == Display::None {
                continue;
            }
            let Some(cw) = cs.width.resolve(w) else { return 1.0 };
            let side = |i: usize| {
                cs.margin[i].or_zero(w) + cs.padding[i] + if cs.border[i] { cs.border_width[i] } else { 0.0 }
            };
            widths += cw;
            extras += side(1) + side(3);
            n += 1;
        }
        let room = w - extras - gap * n.saturating_sub(1) as f32;
        if n == 0 || widths <= 0.0 || widths <= room {
            1.0
        } else {
            (room / widths).max(0.0)
        }
    }

    /// display: flex: children side by side in one row.
    fn flex(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, y: f32) -> f32 {
        let mut cx = x;
        let mut bottom = y;
        // `gap` between items; without one, layout is exactly as before
        let gap = st.gap.or_zero(w).max(0.0);
        let shrink = if gap > 0.0 { self.flex_shrink(node, st, w, gap) } else { 1.0 };
        let mut placed = false;
        // text directly inside the container: an anonymous item as wide as its text (up to the room left)
        let mut items: Vec<Item> = Vec::new();
        self.pending_space = false;
        let text_item = |me: &mut Self, items: &mut Vec<Item>, cx: &mut f32, bottom: &mut f32, placed: &mut bool| {
            if items.is_empty() {
                return;
            }
            if *placed {
                *cx += gap;
            }
            let iw = me.items_width(items).min((x + w - *cx).max(0.0));
            let end = me.lines(items, st, *cx, iw, y);
            *cx += iw;
            *bottom = bottom.max(end);
            *placed = true;
            me.pending_space = false;
        };
        for child in node.children() {
            if child.is_text() {
                self.collect_text(&child.text(), st, &mut items);
                continue;
            }
            if !child.is_element() {
                continue;
            }
            let (cs, el) = self.style_of(child, st);
            if cs.display == Display::None {
                continue;
            }
            text_item(self, &mut items, &mut cx, &mut bottom, &mut placed);
            // percentages in a flex item are of the container, not of the room left after the items before it
            let mut cs = cs;
            cs.width = of_width(cs.width, w);
            cs.margin = cs.margin.map(|m| of_width(m, w));
            if shrink < 1.0 {
                if let Len::Px(v) = cs.width {
                    cs.width = Len::Px(v * shrink);
                }
            }
            if placed {
                cx += gap;
            }
            self.anc.push(el);
            let avail = (x + w - cx).max(0.0);
            let (b, ow) = self.block(child, &cs, cx, avail, y);
            self.anc.pop();
            cx += ow;
            bottom = bottom.max(b);
            placed = true;
        }
        text_item(self, &mut items, &mut cx, &mut bottom, &mut placed);
        bottom
    }

    /// The width of inline items laid out on one line (the widest piece between forced breaks).
    fn items_width(&self, items: &[Item]) -> f32 {
        let (mut best, mut cur) = (0.0f32, 0.0f32);
        for (k, it) in items.iter().enumerate() {
            match it {
                Item::Word { w, look, space, .. } => {
                    if k > 0 && *space {
                        cur += self.sink.fonts.space_width(look.size, look.bold);
                    }
                    cur += w;
                }
                Item::Image { w, space, .. } => cur += w + if k > 0 && *space { 4.4 } else { 0.0 },
                Item::Break { .. } => {
                    best = best.max(cur);
                    cur = 0.0;
                }
            }
        }
        best.max(cur) + 0.01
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
                    let raw = child.text();
                    let t = transform(&raw, st.transform);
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
                    if st.nowrap {
                        // no break inside: the whole run is the narrowest the content gets
                        acc.0 = acc.0.max(acc.2);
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
                            let extra = cs.padding[1]
                                + cs.padding[3]
                                + cs.margin[1].or_zero(0.0)
                                + cs.margin[3].or_zero(0.0)
                                + if cs.border[1] { self.sink.snap.border() } else { 0.0 }
                                + if cs.border[3] { self.sink.snap.border() } else { 0.0 };
                            let (mn, mx) = if let Some(px) = match cs.width {
                                Len::Px(v) => Some(v),
                                _ => None,
                            } {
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
        let border_attr = node.attr("border").and_then(|v| v.trim().parse::<f32>().ok()).is_some_and(|b| b > 0.0);
        let pad_attr = node
            .attr("cellpadding")
            .and_then(|v| v.trim().parse::<f32>().ok())
            .filter(|p| p.is_finite() && *p >= 0.0)
            .map(|p| p.min(1000.0));
        self.tables.push((border_attr, pad_attr));
        let end = self.table_inner(node, st, x, w, y);
        self.tables.pop();
        end
    }

    fn table_inner(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, y: f32) -> f32 {
        // rows, directly or inside thead/tbody/tfoot; header rows (in a <thead> before any body row) repeat on
        // every page the table continues on
        let mut rows: Vec<(NodeRef<'a, 'a>, bool)> = Vec::new();
        for child in node.children() {
            match child.tag() {
                "tr" => rows.push((child, false)),
                "thead" | "tbody" | "tfoot" => {
                    let head = child.tag() == "thead" && rows.iter().all(|r| r.1);
                    rows.extend(child.children().filter(|r| r.tag() == "tr").map(|r| (r, head)));
                }
                _ => {}
            }
        }
        // colspan and rowspan are capped like browsers do (1000 and 65534), and so is the column count
        let span = |c: NodeRef<'a, 'a>| {
            c.attr("colspan").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, MAX_COLS)
        };
        let rspan = |c: NodeRef<'a, 'a>| {
            c.attr("rowspan").and_then(|v| v.trim().parse::<usize>().ok()).unwrap_or(1).clamp(1, 65_534)
        };
        // the column of each cell: the next column not taken by a cell from a row above (rowspan). Fills `out`
        // with (cell, column, colspan, rowspan); `taken` counts, per column, the rows still covered from above.
        // Without any rowspan in the table, rowspan attributes are not even looked up.
        let assign = |r: NodeRef<'a, 'a>,
                      taken: &mut Vec<usize>,
                      rows_left: usize,
                      spans_rows: bool,
                      out: &mut Vec<(NodeRef<'a, 'a>, usize, usize, usize)>| {
            out.clear();
            let mut c = 0usize;
            for cell in cells(r) {
                while c < taken.len() && taken[c] > 0 {
                    c += 1;
                }
                if c >= MAX_COLS {
                    break;
                }
                let n = span(cell);
                let rs = if spans_rows { rspan(cell).min(rows_left.max(1)) } else { 1 };
                out.push((cell, c, n, rs));
                c = c.saturating_add(n);
            }
            if !spans_rows {
                return;
            }
            for t in taken.iter_mut() {
                *t = t.saturating_sub(1);
            }
            for &(_, c, n, rs) in out.iter().filter(|o| o.3 > 1) {
                let end = (c + n).min(MAX_COLS);
                if taken.len() < end {
                    taken.resize(end, 0);
                }
                taken[c..end].iter_mut().for_each(|t| *t = (*t).max(rs - 1));
            }
        };
        let nrows = rows.len();
        let spans_rows = rows.iter().any(|r| cells(r.0).any(|c| c.attr("rowspan").is_some()));
        let mut buf = Vec::new();
        let ncols = {
            let mut taken = Vec::new();
            let mut most = 0usize;
            for (ri, r) in rows.iter().enumerate() {
                assign(r.0, &mut taken, nrows - ri, spans_rows, &mut buf);
                most = most.max(buf.iter().map(|&(_, c, n, _)| c.saturating_add(n)).max().unwrap_or(0));
            }
            most.min(MAX_COLS)
        };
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
        let mut taken = Vec::new();
        for (ri, r) in rows.iter().take(SAMPLE_ROWS).enumerate() {
            let (rs, rel) = self.style_of(r.0, st);
            self.anc.push(rel);
            assign(r.0, &mut taken, nrows - ri, spans_rows, &mut buf);
            for &(cell, c, n, _) in &buf {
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
            }
            self.anc.pop();
            if fixed.iter().all(Option::is_some) {
                break;
            }
        }
        let sample = if fixed.iter().all(Option::is_some) { 0 } else { SAMPLE_ROWS };
        let mut taken = Vec::new();
        for (ri, r) in rows.iter().take(sample).enumerate() {
            let (rs, rel) = self.style_of(r.0, st);
            self.anc.push(rel);
            assign(r.0, &mut taken, nrows - ri, spans_rows, &mut buf);
            for &(cell, c, n, _) in &buf {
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
        // x of each column's left edge
        let mut col_x = Vec::with_capacity(ncols + 1);
        col_x.push(x);
        for wd in &widths {
            col_x.push(col_x.last().unwrap() + wd);
        }

        let mut y = y;
        let table_border = st.border;
        let tb = |i: usize| (st.border_width[i], st.border_color[i]);
        let table_z = st.background.map(|_| self.sink.next_z());
        // collapsed borders: each row takes up the border above it; the table's own top and bottom borders lie
        // half outside it (in whole device pixels when snapping, so a 1-pixel outer border takes up none)
        let bwidth = self.sink.snap.border();
        let outer = if self.sink.snap.0.is_some() { 0.0 } else { bwidth / 2.0 };
        // a cell spanning rows: laid out in its first row, finished in its last
        struct Spanning {
            x: f32,
            w: f32,
            h: f32,
            top: f32,
            ops: (usize, usize),
            rows_left: usize,
            st: Style,
        }
        let mut spans: Vec<Spanning> = Vec::new();
        // whether this table started the atom it is drawing into (rows spanned by a cell share one atom)
        let mut owns_atom = false;
        let mut taken = Vec::new();
        let mut header: Option<Rc<Header>> = None;
        let mut head_ops: Option<(Vec<Op>, f32, f32)> = None;
        for (ri, (r, is_head)) in rows.into_iter().enumerate() {
            let (rs, rel) = self.style_of(r, st);
            assign(r, &mut taken, nrows - ri, spans_rows, &mut buf);
            let row_cells = std::mem::take(&mut buf);
            if rs.display == Display::None {
                buf = row_cells;
                continue;
            }
            self.anc.push(rel);
            if self.cur.is_none() {
                self.cur = Some(Atom::new(y));
                owns_atom = true;
            }
            let row_z = rs.background.map(|_| self.sink.next_z());
            // (x, width, height, ops range, style)
            let mut placed: Vec<(f32, f32, f32, usize, usize, Style)> = Vec::new();
            let mut rb = match (table_border[0] || table_border[2], ri) {
                (false, _) => 0.0,
                (true, 0) => outer,
                (true, _) => bwidth,
            };
            for &(cell, c, n, rspan_n) in &row_cells {
                // cells past the column cap get no width
                let cx = col_x[c.min(ncols)];
                let cw: f32 = if c < ncols { widths[c..(c + n).min(ncols)].iter().sum() } else { 0.0 };
                let (cs, cel) = self.style_of(cell, &rs);
                // the stacking order is taken before the cell's content draws anything
                let cell_z = cs.background.map(|_| self.sink.next_z());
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
                if let (Some(z), Some(color)) = (cell_z, cs.background) {
                    // a background placeholder (height -1), sized when the row (or the rows it spans) is done
                    self.cur.as_mut().unwrap().ops.insert(start, Op::Rect { x: cx, y, w: cw, h: -1.0, color, z });
                }
                let stop = stop + cell_z.is_some() as usize;
                if rspan_n > 1 {
                    spans.push(Spanning {
                        x: cx,
                        w: cw,
                        h,
                        top: y,
                        ops: (start, stop),
                        rows_left: rspan_n - 1,
                        st: cs,
                    });
                } else {
                    placed.push((cx, cw, h, start, stop, cs));
                }
            }
            buf = row_cells;
            let mut row_h = placed.iter().map(|p| p.2).fold(0.0, f32::max);
            // cells spanning down to this row: the rows together are at least as tall as the cell
            for sp in spans.iter().filter(|sp| sp.rows_left == 0) {
                let need = sp.h - (y + row_h - sp.top);
                if need > 0.0 {
                    row_h += need;
                }
            }
            let cur = self.cur.as_mut().unwrap();
            // a cell's ops, its content height `h`, and the box it fills: [top, bottom] (computed by the caller in
            // the same order as always: at y of millions of px, f32 sums in another order round differently)
            let finish = |cur: &mut Atom,
                          px: f32,
                          pw: f32,
                          h: f32,
                          start: usize,
                          stop: usize,
                          cs: &Style,
                          top: f32,
                          bottom: f32,
                          height: f32| {
                // vertical-align (middle unless set)
                let dy = match cs.valign {
                    VAlign::Top => 0.0,
                    VAlign::Middle => (height - h) / 2.0,
                    VAlign::Bottom => height - h,
                };
                for op in &mut cur.ops[start..stop] {
                    match op {
                        Op::Rect { y, h: rh, .. } if *rh == -1.0 => {
                            *y = top;
                            *rh = bottom - top;
                        }
                        _ if dy <= 0.01 => {}
                        Op::Text { y, .. } | Op::Image { y, .. } | Op::Link { y, .. } | Op::Rect { y, .. } => *y += dy,
                        Op::Line { y1, y2, .. } => {
                            *y1 += dy;
                            *y2 += dy
                        }
                    }
                }
                // lines are centred on the border they draw
                let (l, t, rgt, b) = (px, top, px + pw, bottom);
                let line = |i: usize, x1: f32, y1: f32, x2: f32, y2: f32| Op::Line {
                    x1,
                    y1,
                    x2,
                    y2,
                    width: cs.border_width[i],
                    color: cs.border_color[i],
                };
                if cs.border[0] {
                    cur.ops.push(line(0, l, t, rgt, t));
                }
                if cs.border[2] {
                    cur.ops.push(line(2, l, b, rgt, b));
                }
                if cs.border[3] {
                    cur.ops.push(line(3, l, t, l, b));
                }
                if cs.border[1] {
                    cur.ops.push(line(1, rgt, t, rgt, b));
                }
            };
            if let (Some(z), Some(color)) = (row_z, rs.background) {
                cur.ops.push(Op::Rect { x, y: y + rb / 2.0, w: col_x[ncols] - x, h: row_h, color, z });
            }
            if let (Some(z), Some(color)) = (table_z, st.background) {
                cur.ops.push(Op::Rect { x, y: y + rb / 2.0, w, h: row_h, color, z });
            }
            for (px, pw, h, start, stop, cs) in &placed {
                finish(cur, *px, *pw, *h, *start, *stop, cs, y + rb / 2.0, y + row_h + rb / 2.0, row_h);
            }
            for sp in spans.iter().filter(|sp| sp.rows_left == 0) {
                let height = y + row_h - sp.top;
                finish(
                    cur,
                    sp.x,
                    sp.w,
                    sp.h,
                    sp.ops.0,
                    sp.ops.1,
                    &sp.st,
                    sp.top + rb / 2.0,
                    y + row_h + rb / 2.0,
                    height,
                );
            }
            spans.retain(|sp| sp.rows_left > 0);
            spans.iter_mut().for_each(|sp| sp.rows_left -= 1);
            // the table's own border (visible where cells have none), drawn per row so it splits across pages
            let (tl, tr_) = (x, x + w);
            let (t, b) = (y + rb / 2.0, y + row_h + rb / 2.0);
            let tline = |i: usize, x1: f32, y1: f32, x2: f32, y2: f32| Op::Line {
                x1,
                y1,
                x2,
                y2,
                width: tb(i).0,
                color: tb(i).1,
            };
            if table_border[3] {
                cur.ops.push(tline(3, tl, t, tl, b));
            }
            if table_border[1] {
                cur.ops.push(tline(1, tr_, t, tr_, b));
            }
            if ri == 0 && table_border[0] {
                cur.ops.push(tline(0, tl, t, tr_, t));
            }
            if ri + 1 == nrows && table_border[2] {
                cur.ops.push(tline(2, tl, b, tr_, b));
            }
            y += row_h;
            if ri + 1 == nrows && rb > 0.0 {
                y += outer;
            }
            cur.bottom = cur.bottom.max(y);
            self.anc.pop();
            if owns_atom && spans.is_empty() {
                let mut a = self.cur.take().unwrap();
                owns_atom = false;
                if is_head {
                    let hd = head_ops.get_or_insert_with(|| (Vec::new(), a.top, a.top));
                    hd.0.extend(a.ops.iter().cloned());
                    hd.2 = hd.2.max(a.bottom);
                } else {
                    if let Some((ops, top, bottom)) = head_ops.take() {
                        header = Some(Rc::new(Header { ops, top, height: bottom - top }));
                    }
                    a.header = header.clone();
                }
                self.finish_atom(a);
            }
        }
        if owns_atom {
            // rows still held by a rowspan past the last row
            if let Some(a) = self.cur.take() {
                self.finish_atom(a);
            }
        }
        y
    }
}

/// A percentage length as px of `w`; other lengths as they are.
fn of_width(l: Len, w: f32) -> Len {
    if let Len::Pct(p) = l {
        Len::Px(w * p / 100.0)
    } else {
        l
    }
}

/// text-transform applied to a piece of text.
fn transform(t: &str, how: Transform) -> Cow<'_, str> {
    match how {
        Transform::None => Cow::Borrowed(t),
        Transform::Upper => Cow::Owned(t.to_uppercase()),
        Transform::Lower => Cow::Owned(t.to_lowercase()),
        Transform::Capitalize => {
            let mut out = String::with_capacity(t.len());
            let mut start = true;
            for c in t.chars() {
                if start && c.is_alphanumeric() {
                    out.extend(c.to_uppercase());
                } else {
                    out.push(c);
                }
                start = c.is_whitespace();
            }
            Cow::Owned(out)
        }
    }
}

/// A link target that is safe to put in a PDF: web and mail links only (no javascript:, file: or relative paths,
/// which a PDF viewer would resolve against the reader's own machine).
fn safe_uri(href: &str) -> Option<String> {
    let h = href.trim();
    let lower = h.to_ascii_lowercase();
    let ok = ["http://", "https://", "mailto:"].iter().any(|p| lower.starts_with(p));
    (ok && h.len() <= 2048 && !h.chars().any(|c| c.is_control())).then(|| h.to_string())
}

/// The text of a list marker.
fn marker_text(style: ListStyle, n: i64) -> String {
    match style {
        ListStyle::None => String::new(),
        ListStyle::Disc | ListStyle::Circle | ListStyle::Square => "\u{2022}".to_string(),
        _ => format!("{}.", counter_text(style, n)),
    }
}

/// A number written in a list style (decimal, letters or roman numerals), as `counter()` writes it.
pub fn counter_text(style: ListStyle, n: i64) -> String {
    fn alpha(mut n: i64, upper: bool) -> String {
        if n < 1 {
            return n.to_string();
        }
        let mut s = Vec::new();
        while n > 0 {
            n -= 1;
            s.push(b'a' + (n % 26) as u8);
            n /= 26;
        }
        s.reverse();
        let s = String::from_utf8(s).unwrap_or_default();
        if upper {
            s.to_uppercase()
        } else {
            s
        }
    }
    fn roman(n: i64, upper: bool) -> String {
        if !(1..4000).contains(&n) {
            return n.to_string();
        }
        let table = [
            (1000, "m"),
            (900, "cm"),
            (500, "d"),
            (400, "cd"),
            (100, "c"),
            (90, "xc"),
            (50, "l"),
            (40, "xl"),
            (10, "x"),
            (9, "ix"),
            (5, "v"),
            (4, "iv"),
            (1, "i"),
        ];
        let (mut n, mut s) = (n, String::new());
        for (v, r) in table {
            while n >= v {
                s.push_str(r);
                n -= v;
            }
        }
        if upper {
            s.to_uppercase()
        } else {
            s
        }
    }
    match style {
        ListStyle::LowerAlpha => alpha(n, false),
        ListStyle::UpperAlpha => alpha(n, true),
        ListStyle::LowerRoman => roman(n, false),
        ListStyle::UpperRoman => roman(n, true),
        _ => n.to_string(),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn winansi_maps_cp1252_and_replaces_the_rest() {
        let mut out = Vec::new();
        to_winansi("A\u{e9}\u{a0}~", &mut out);
        assert_eq!(out, [b'A', 0xE9, 0xA0, b'~']);
        let specials = "€‚ƒ„…†‡ˆ‰Š‹ŒŽ‘’“”•–—˜™š›œžŸ";
        let codes = [
            0x80, 0x82, 0x83, 0x84, 0x85, 0x86, 0x87, 0x88, 0x89, 0x8A, 0x8B, 0x8C, 0x8E, 0x91, 0x92, 0x93, 0x94, 0x95,
            0x96, 0x97, 0x98, 0x99, 0x9A, 0x9B, 0x9C, 0x9E, 0x9F,
        ];
        out.clear();
        to_winansi(specials, &mut out);
        assert_eq!(out, codes);
        out.clear();
        to_winansi("\t\n\r\u{3b1}\u{1f600}\u{7f}", &mut out);
        assert_eq!(out, b"   ???");
    }

    #[test]
    fn hyphens_between_letters_or_digits_allow_a_break() {
        let p = |w: &'static str| hyphen_pieces(w).collect::<Vec<_>>();
        assert_eq!(p("2026-11-03"), ["2026-", "11-", "03"]);
        assert_eq!(p("well-known"), ["well-", "known"]);
        assert_eq!(p("-x"), ["-x"]);
        assert_eq!(p("x-"), ["x-"]);
        assert_eq!(p("a--b"), ["a--b"]);
        assert_eq!(p("a"), ["a"]);
        assert!(p("").is_empty());
    }

    #[test]
    fn text_transforms() {
        assert_eq!(transform("Ab c", Transform::None), "Ab c");
        assert_eq!(transform("Ab c", Transform::Upper), "AB C");
        assert_eq!(transform("Ab C", Transform::Lower), "ab c");
        assert_eq!(transform("hello big  world-wide 3d", Transform::Capitalize), "Hello Big  World-wide 3d");
        assert_eq!(transform("\u{e9}t\u{e9}", Transform::Capitalize), "\u{c9}t\u{e9}");
    }

    #[test]
    fn only_web_and_mail_links_are_kept() {
        assert_eq!(safe_uri(" https://example.com/a ").as_deref(), Some("https://example.com/a"));
        assert_eq!(safe_uri("HTTP://EXAMPLE.COM").as_deref(), Some("HTTP://EXAMPLE.COM"));
        assert_eq!(safe_uri("mailto:someone@example.com").as_deref(), Some("mailto:someone@example.com"));
        assert_eq!(safe_uri("javascript:alert(1)"), None);
        assert_eq!(safe_uri("file:///etc/passwd"), None);
        assert_eq!(safe_uri("/relative/path"), None);
        assert_eq!(safe_uri("https://example.com/\nx"), None);
        assert_eq!(safe_uri(&format!("https://example.com/{}", "a".repeat(2100))), None);
    }

    #[test]
    fn list_markers() {
        assert_eq!(marker_text(ListStyle::None, 3), "");
        for s in [ListStyle::Disc, ListStyle::Circle, ListStyle::Square] {
            assert_eq!(marker_text(s, 3), "\u{2022}");
        }
        assert_eq!(marker_text(ListStyle::Decimal, -2), "-2.");
        assert_eq!(marker_text(ListStyle::LowerAlpha, 1), "a.");
        assert_eq!(marker_text(ListStyle::LowerAlpha, 26), "z.");
        assert_eq!(marker_text(ListStyle::LowerAlpha, 27), "aa.");
        assert_eq!(marker_text(ListStyle::UpperAlpha, 703), "AAA.");
        assert_eq!(marker_text(ListStyle::UpperAlpha, 0), "0.");
        assert_eq!(marker_text(ListStyle::LowerRoman, 4), "iv.");
        assert_eq!(marker_text(ListStyle::LowerRoman, 1994), "mcmxciv.");
        assert_eq!(marker_text(ListStyle::UpperRoman, 3999), "MMMCMXCIX.");
        assert_eq!(marker_text(ListStyle::UpperRoman, 4000), "4000.");
        assert_eq!(marker_text(ListStyle::LowerRoman, 0), "0.");
    }

    #[test]
    fn webkit_column_widths_are_whole_pixels_that_fill_the_table() {
        // room to spare: shared by max-content, the rest spread from the last column
        let w = webkit_widths(&[None, None], &[10.0, 10.0], &[30.0, 90.0], 241.0, 1.0);
        assert_eq!(w, [60.0, 181.0]);
        // an explicit width is kept, and never below the column's minimum
        let w = webkit_widths(&[Some(50.0), Some(5.0), None], &[0.0, 20.0, 10.0], &[0.0, 0.0, 10.0], 100.0, 1.0);
        assert_eq!(w, [50.0, 20.0, 30.0]);
        // too narrow: auto columns give width back from the last one, down to their minimum
        let w = webkit_widths(&[None, None], &[40.0, 40.0], &[100.0, 100.0], 100.0, 1.0);
        assert_eq!(w.iter().sum::<f32>(), 100.0);
        assert!(w.iter().all(|&v| v >= 40.0), "{w:?}");
        // even the minimums do not fit: they are all the columns get
        assert_eq!(webkit_widths(&[None, None], &[80.0, 80.0], &[90.0, 90.0], 100.0, 1.0), [80.0, 80.0]);
        // no content at all: the room is spread evenly
        assert_eq!(webkit_widths(&[None, None, None], &[0.0; 3], &[0.0; 3], 90.0, 1.0), [30.0, 30.0, 30.0]);
        // device pixels at zoom 2 are half a CSS px
        let w = webkit_widths(&[None], &[0.0], &[10.25], 10.5, 2.0);
        assert_eq!(w, [10.5]);
        assert!(webkit_widths(&[], &[], &[], 100.0, 1.0).is_empty());
    }

    #[test]
    fn box_decorations() {
        let d = Deco {
            x0: 0.0,
            x1: 100.0,
            top: 0.0,
            bg: Some(Rgb(1, 2, 3)),
            sides: [Some((3.0, Rgb::BLACK)), Some((1.0, Rgb::BLACK)), Some((1.0, Rgb::BLACK)), None],
            z: 7,
        };
        let ops = d.ops(10.0, 50.0, true, false);
        // background, top border moved inside by half its extra width, right border; no bottom border
        assert_eq!(ops.len(), 3);
        assert!(matches!(ops[0], Op::Rect { y: 10.0, h: 40.0, w: 100.0, z: 7, .. }));
        assert!(matches!(ops[1], Op::Line { y1: 11.0, y2: 11.0, width: 3.0, .. }));
        assert!(matches!(ops[2], Op::Line { x1: 100.0, y1: 10.0, y2: 50.0, .. }));
        let ops = d.ops(50.0, 10.0, false, true);
        assert!(matches!(ops[0], Op::Rect { h: 0.0, .. }));
        assert!(matches!(ops[1], Op::Line { y1: 10.0, x1: 0.0, x2: 100.0, .. }));
        assert_eq!(of_width(Len::Pct(10.0), 300.0), Len::Px(30.0));
        assert_eq!(of_width(Len::Auto, 300.0), Len::Auto);
    }

    #[test]
    fn collapsed_margins() {
        let m = Margin::of(10.0).join(Margin::of(-4.0)).join(Margin::of(6.0)).join(Margin::of(-9.0));
        assert_eq!(m.get(), 1.0);
        assert_eq!(Margin::default().get(), 0.0);
    }

    #[test]
    fn layout_types_stay_small() {
        // made per drawing operation and per row: keep them from growing by accident
        let (op, atom) = (std::mem::size_of::<super::Op>(), std::mem::size_of::<super::Atom>());
        eprintln!("Op {op} bytes, Atom {atom} bytes");
        assert!(op <= 48 && atom <= 64, "Op {op}, Atom {atom}");
    }
}
