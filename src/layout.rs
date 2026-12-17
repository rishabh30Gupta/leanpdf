//! Lays the document out in CSS px on one continuous strip, and hands finished pieces ("atoms": a text line,
//! a table row, or a group of rows that must stay together) to the paginator as soon as they are complete,
//! so memory holds the parsed HTML plus one row or group at a time, never the whole laid-out document.

use crate::css::{ua_defaults, Align, Display, ElemInfo, Len, Style, Stylesheet};
use crate::metrics::{BOLD, REGULAR};
use crate::pdf::Paginator;
use crate::dom::NodeRef;

/// Normal line height of Helvetica/Arial as a factor of the font size, and the baseline offset in a line box.
const LINE: f32 = 1.149;
const BASELINE: f32 = 0.921;
/// Rows read to size table columns (long generated tables repeat one row shape).
const SAMPLE_ROWS: usize = 100;
/// Most columns a table can have, and the largest colspan (browsers use the same cap).
const MAX_COLS: usize = 1000;

/// <img src> -> (image index, natural width px, natural height px)
pub type ImageLookup<'b> = dyn Fn(&str) -> Option<(usize, f32, f32)> + 'b;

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

pub fn text_width(bytes: &[u8], size: f32, bold: bool) -> f32 {
    let table = if bold { &BOLD } else { &REGULAR };
    bytes.iter().map(|&b| table[b as usize] as u32).sum::<u32>() as f32 * size / 1000.0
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
    pub fn flow(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, w: f32, mut y: f32) -> f32 {
        let mut items: Vec<Item> = Vec::new();
        self.pending_space = false;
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
                            y = self.lines(&mut items, st, x, w, y);
                            self.anc.push(el);
                            y = self.block(child, &cs, x, w, y).0;
                            self.anc.pop();
                            self.pending_space = false;
                        }
                    }
                }
                _ => {}
            }
        }
        self.lines(&mut items, st, x, w, y)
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
            let mut text = Vec::with_capacity(word.len());
            to_winansi(word, &mut text);
            let w = text_width(&text, st.size, st.bold);
            let space = self.pending_space && !items.is_empty() && !matches!(items.last(), Some(Item::Break { .. }));
            items.push(Item::Word { text, w, size: st.size, bold: st.bold, space });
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
                        let spw = if *space { REGULAR[32] as f32 * size / 1000.0 * if *bold { BOLD[32] as f32 / REGULAR[32] as f32 } else { 1.0 } } else { 0.0 };
                        (*w, spw, size * LINE)
                    }
                    Item::Image { w, h, space, .. } => (*w, if *space { 4.4 } else { 0.0 }, *h),
                    Item::Break { size } => {
                        line_h = line_h.max(size * LINE);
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
                            cx += REGULAR[32] as f32 * *size / 1000.0;
                        }
                        // baseline: text of this size sits at the bottom of the line box
                        let base = y + line_h - *size * LINE + *size * BASELINE;
                        // continue the previous word's text run when the font matches: one PDF text command per
                        // run instead of per word (the space is drawn by the font, same width as measured)
                        if let (true, Some(Op::Text { size: ps, bold: pb, text: pt, .. })) = (spaced, ops.last_mut()) {
                            if *ps == *size && *pb == *bold && run_end.is_some() {
                                pt.push(b' ');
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

    /// Lays out a block-level element at (x, y) in a containing block of width `avail`.
    /// Returns the y below it (after its bottom margin) and its outer width.
    pub fn block(&mut self, node: NodeRef<'a, 'a>, st: &Style, x: f32, avail: f32, y: f32) -> (f32, f32) {
        let bw = |i: usize| if st.border[i] { 1.0 } else { 0.0 };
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
        let bx = x + ml;
        let by = y + mt;
        let cx = bx + bw(3) + st.padding[3];
        let cy = by + bw(0) + st.padding[0];

        let grouping = st.avoid_break && self.cur.is_none() && self.group.is_none();
        if grouping {
            self.group = Some(Vec::new());
        }
        let end = match st.display {
            Display::Table => self.table(node, st, cx, w, cy),
            Display::Flex => self.flex(node, st, cx, w, cy),
            _ => self.flow(node, st, cx, w, cy),
        };
        let ch = st.height.resolve(0.0).unwrap_or(end - cy);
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
        (bottom + mb, ml + (right - bx) + mr)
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
                    for (k, word) in t.split_ascii_whitespace().enumerate() {
                        buf.clear();
                        to_winansi(word, &mut buf);
                        let ww = text_width(&buf, st.size, st.bold);
                        acc.0 = acc.0.max(ww);
                        if acc.2 > 0.0 && (acc.3 || k > 0) {
                            acc.2 += REGULAR[32] as f32 * st.size / 1000.0;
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
                                + if cs.border[1] { 1.0 } else { 0.0 } + if cs.border[3] { 1.0 } else { 0.0 };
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
                let pad = cs.padding[1] + cs.padding[3] + 1.0;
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
        let total: f32 = widths.iter().sum();
        if total > w && total > 0.0 {
            widths.iter_mut().for_each(|v| *v *= w / total);
        }

        let mut y = y;
        let table_border = st.border;
        let nrows = rows.len();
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
            for cell in cells(r) {
                let n = span(cell);
                // cells past the column cap get no width
                let cw: f32 = if c < ncols { widths[c..(c + n).min(ncols)].iter().sum() } else { 0.0 };
                let (cs, cel) = self.style_of(cell, &rs);
                self.anc.push(cel);
                let start = self.cur.as_ref().unwrap().ops.len();
                let inner_x = cx + cs.padding[3];
                let inner_w = (cw - cs.padding[1] - cs.padding[3]).max(0.0);
                let top = y + cs.padding[0];
                let end = self.flow(cell, &cs, inner_x, inner_w, top);
                self.anc.pop();
                let content_h = end - top;
                let h = cs.height.resolve(0.0).unwrap_or(0.0).max(content_h) + cs.padding[0] + cs.padding[2];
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
                let (l, t, rgt, b) = (px, y, px + pw, y + row_h);
                if border[0] { cur.ops.push(Op::Line { x1: l, y1: t, x2: rgt, y2: t }); }
                if border[2] { cur.ops.push(Op::Line { x1: l, y1: b, x2: rgt, y2: b }); }
                if border[3] { cur.ops.push(Op::Line { x1: l, y1: t, x2: l, y2: b }); }
                if border[1] { cur.ops.push(Op::Line { x1: rgt, y1: t, x2: rgt, y2: b }); }
            }
            // the table's own border (visible where cells have none), drawn per row so it splits across pages
            let (tl, tr_) = (x, x + w);
            if table_border[3] { cur.ops.push(Op::Line { x1: tl, y1: y, x2: tl, y2: y + row_h }); }
            if table_border[1] { cur.ops.push(Op::Line { x1: tr_, y1: y, x2: tr_, y2: y + row_h }); }
            if ri == 0 && table_border[0] { cur.ops.push(Op::Line { x1: tl, y1: y, x2: tr_, y2: y }); }
            if ri + 1 == nrows && table_border[2] { cur.ops.push(Op::Line { x1: tl, y1: y + row_h, x2: tr_, y2: y + row_h }); }
            y += row_h;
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
