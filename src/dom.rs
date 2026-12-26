// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! A compact, forgiving HTML parser. Nodes live in one Vec and point into the original HTML string instead of
//! copying it, so a 16 MB document costs a few bytes per element on top of the string itself.
//!
//! It handles what generated (template) HTML needs: nested elements, attributes (quoted or not), void elements,
//! comments, doctype, raw text in <style>/<script>, a closing tag that does not match the open element
//! (it closes the nearest matching ancestor, and </td> and </th> close either cell), and the implicit closing
//! of cells and rows (<td> after an open <td>, <tr> after an open <tr>). Entities are decoded when text is read.

use std::borrow::Cow;
use std::collections::HashMap;

const NONE: u32 = u32::MAX;

#[derive(Clone, Copy)]
struct Span {
    start: u32,
    len: u32,
}

struct N {
    first: u32,
    last: u32,
    next: u32,
    prev: u32,
    /// element: index into `tags`; text: NONE; root: NONE - 1
    tag: u32,
    /// text: the raw text; element: range in `attrs`
    span: Span,
}

struct Attr {
    name: Span,
    value: Span,
}

pub struct Doc<'s> {
    src: &'s str,
    nodes: Vec<N>,
    attrs: Vec<Attr>,
    tags: Vec<String>,
}

/// Deepest element nesting kept. Elements opened deeper than this are added at this depth instead of inside
/// each other, so layout (which recurses once per level) has a fixed stack bound, whatever the input.
pub const MAX_DEPTH: usize = 256;

const VOID: &[&str] =
    &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
const RAW: &[&str] = &["style", "script", "title", "textarea"];

impl<'s> Doc<'s> {
    pub fn parse(src: &'s str) -> Doc<'s> {
        let mut d = Doc {
            src,
            nodes: Vec::with_capacity(src.len() / 40),
            attrs: Vec::with_capacity(src.len() / 60),
            tags: Vec::new(),
        };
        let mut tag_ids: HashMap<String, u32> = HashMap::new();
        d.nodes.push(N {
            first: NONE,
            last: NONE,
            next: NONE,
            prev: NONE,
            tag: NONE - 1,
            span: Span { start: 0, len: 0 },
        });
        let b = src.as_bytes();
        let mut stack: Vec<u32> = vec![0];
        let mut i = 0usize;
        let mut lower = String::new();
        // html, head, body already created: a second one (from an included template) is merged away
        let (mut seen_html, mut seen_head, mut seen_body) = (false, false, false);
        while i < b.len() {
            let lt = match memchr(b'<', &b[i..]) {
                Some(k) => i + k,
                None => b.len(),
            };
            if lt > i {
                d.add_text(*stack.last().unwrap(), i, lt - i);
            }
            if lt >= b.len() {
                break;
            }
            i = lt;
            let rest = &b[i..];
            if rest.starts_with(b"<!--") {
                i = find(b, i + 4, b"-->").map_or(b.len(), |k| k + 3);
            } else if rest.starts_with(b"<!") || rest.starts_with(b"<?") {
                i = memchr(b'>', &b[i..]).map_or(b.len(), |k| i + k + 1);
            } else if rest.starts_with(b"</") {
                let name_start = i + 2;
                let mut j = name_start;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-') {
                    j += 1;
                }
                lower.clear();
                lower.push_str(&src[name_start..j].to_ascii_lowercase());
                i = memchr(b'>', &b[j..]).map_or(b.len(), |k| j + k + 1);
                // </body> and </html> are ignored, as browsers keep adding later content to the body
                if !matches!(lower.as_str(), "body" | "html") {
                    if let Some(&id) = tag_ids.get(lower.as_str()) {
                        d.close(&mut stack, &[id], lower.as_str());
                    }
                }
            } else if rest.len() > 1 && rest[1].is_ascii_alphabetic() {
                // start tag
                let name_start = i + 1;
                let mut j = name_start;
                while j < b.len() && (b[j].is_ascii_alphanumeric() || b[j] == b'-' || b[j] == b':') {
                    j += 1;
                }
                lower.clear();
                lower.push_str(&src[name_start..j].to_ascii_lowercase());
                let tag = match tag_ids.get(lower.as_str()) {
                    Some(&t) => t,
                    None => {
                        let t = d.tags.len() as u32;
                        d.tags.push(lower.clone());
                        tag_ids.insert(lower.clone(), t);
                        t
                    }
                };
                // attributes
                let attr_start = d.attrs.len() as u32;
                let mut self_closing = false;
                loop {
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    if j >= b.len() {
                        break;
                    }
                    if b[j] == b'>' {
                        j += 1;
                        break;
                    }
                    if b[j] == b'/' && j + 1 < b.len() && b[j + 1] == b'>' {
                        self_closing = true;
                        j += 2;
                        break;
                    }
                    let ns = j;
                    while j < b.len()
                        && !b[j].is_ascii_whitespace()
                        && b[j] != b'='
                        && b[j] != b'>'
                        && !(b[j] == b'/' && b.get(j + 1) == Some(&b'>'))
                    {
                        j += 1;
                    }
                    let name = Span { start: ns as u32, len: (j - ns) as u32 };
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    let mut value = Span { start: j as u32, len: 0 };
                    if j < b.len() && b[j] == b'=' {
                        j += 1;
                        while j < b.len() && b[j].is_ascii_whitespace() {
                            j += 1;
                        }
                        if j < b.len() && (b[j] == b'"' || b[j] == b'\'') {
                            let q = b[j];
                            let vs = j + 1;
                            let ve = memchr(q, &b[vs..]).map_or(b.len(), |k| vs + k);
                            value = Span { start: vs as u32, len: (ve - vs) as u32 };
                            j = (ve + 1).min(b.len());
                        } else {
                            let vs = j;
                            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                                j += 1;
                            }
                            value = Span { start: vs as u32, len: (j - vs) as u32 };
                        }
                    }
                    if name.len > 0 {
                        d.attrs.push(Attr { name, value });
                    } else if j == ns {
                        j += 1; // never stall on an unexpected byte
                    }
                }
                i = j;
                let attr_len = d.attrs.len() as u32 - attr_start;
                // like a browser: a second <html>, <head> or <body> (from an included template) is merged into
                // the first one, i.e. ignored
                let skip = match lower.as_str() {
                    "html" => std::mem::replace(&mut seen_html, true),
                    "head" => std::mem::replace(&mut seen_head, true) || seen_body,
                    "body" => std::mem::replace(&mut seen_body, true),
                    _ => false,
                };
                if skip {
                    continue;
                }
                // implicit closes for table parts
                match lower.as_str() {
                    "td" | "th" => d.close_within_table(&mut stack, &["td", "th"], &["tr", "table"]),
                    "tr" => d.close_within_table(&mut stack, &["td", "th", "tr"], &["table"]),
                    "tbody" | "thead" | "tfoot" => {
                        d.close_within_table(&mut stack, &["td", "th", "tr", "tbody", "thead", "tfoot"], &["table"])
                    }
                    // <li> closes the open item of its own list; <p> and a block start close an open <p>
                    "li" => d.close_within_table(&mut stack, &["li"], &["ul", "ol", "table", "td", "th"]),
                    "p" | "div" | "ul" | "ol" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" => d
                        .close_within_table(
                            &mut stack,
                            &["p"],
                            &["div", "li", "td", "th", "table", "body", "blockquote"],
                        ),
                    _ => {}
                }
                let mut parent = *stack.last().unwrap();
                // a cell directly inside a table (template output sometimes drops the <tr>): add the row a
                // browser would add
                if (lower == "td" || lower == "th")
                    && matches!(d.tag_name(parent), "table" | "tbody" | "thead" | "tfoot")
                {
                    let tr = match tag_ids.get("tr") {
                        Some(&t) => t,
                        None => {
                            let t = d.tags.len() as u32;
                            d.tags.push("tr".to_string());
                            tag_ids.insert("tr".to_string(), t);
                            t
                        }
                    };
                    let empty = Span { start: d.attrs.len() as u32, len: 0 };
                    parent = d.append(parent, tr, empty);
                    if stack.len() < MAX_DEPTH {
                        stack.push(parent);
                    }
                }
                let id = d.append(parent, tag, Span { start: attr_start, len: attr_len });
                let name = d.tags[tag as usize].as_str();
                if RAW.contains(&name) && !self_closing {
                    let end_pat = format!("</{name}");
                    let end = find_ci(b, i, end_pat.as_bytes()).unwrap_or(b.len());
                    if end > i {
                        d.add_text(id, i, end - i);
                    }
                    i = memchr(b'>', &b[end..]).map_or(b.len(), |k| end + k + 1);
                } else if !VOID.contains(&name) && !self_closing && stack.len() < MAX_DEPTH {
                    stack.push(id);
                }
            } else {
                // a lone '<' is text
                d.add_text(*stack.last().unwrap(), i, 1);
                i += 1;
            }
        }
        d.attrs.shrink_to_fit();
        d.nodes.shrink_to_fit();
        d
    }

    fn append(&mut self, parent: u32, tag: u32, span: Span) -> u32 {
        let id = self.nodes.len() as u32;
        let prev = self.nodes[parent as usize].last;
        self.nodes.push(N { first: NONE, last: NONE, next: NONE, prev, tag, span });
        if prev == NONE {
            self.nodes[parent as usize].first = id;
        } else {
            self.nodes[prev as usize].next = id;
        }
        self.nodes[parent as usize].last = id;
        id
    }

    fn add_text(&mut self, parent: u32, start: usize, len: usize) {
        // whitespace directly inside table structure is never drawn (browsers drop it too): don't store it
        if matches!(self.tag_name(parent), "table" | "tbody" | "thead" | "tfoot" | "tr" | "html" | "head")
            && self.src.as_bytes()[start..start + len].iter().all(|b| b.is_ascii_whitespace())
        {
            return;
        }
        // merge with a text node just before it
        let last = self.nodes[parent as usize].last;
        if last != NONE && self.nodes[last as usize].tag == NONE {
            let sp = self.nodes[last as usize].span;
            if (sp.start + sp.len) as usize == start {
                self.nodes[last as usize].span.len += len as u32;
                return;
            }
        }
        self.append(parent, NONE, Span { start: start as u32, len: len as u32 });
    }

    fn tag_name(&self, id: u32) -> &str {
        let t = self.nodes[id as usize].tag;
        if t >= NONE - 1 {
            ""
        } else {
            &self.tags[t as usize]
        }
    }

    /// Closes the nearest open element with one of `ids` (a closing tag); </td> and </th> close either cell.
    fn close(&mut self, stack: &mut Vec<u32>, ids: &[u32], name: &str) {
        let is_cell = name == "td" || name == "th";
        for k in (1..stack.len()).rev() {
            let n = self.nodes[stack[k] as usize].tag;
            let tn = self.tag_name(stack[k]);
            if ids.contains(&n) || (is_cell && (tn == "td" || tn == "th")) {
                stack.truncate(k);
                return;
            }
            if is_cell && (tn == "tr" || tn == "table") {
                return;
            }
        }
    }

    /// Closes open elements named in `close`, outward from the innermost, without crossing one named in `stop`
    /// (a <tr> closes the open cell and then the open row, but not the table around them).
    fn close_within_table(&mut self, stack: &mut Vec<u32>, close: &[&str], stop: &[&str]) {
        let mut k = stack.len();
        while k > 1 {
            k -= 1;
            let tn = self.tag_name(stack[k]);
            if stop.contains(&tn) {
                return;
            }
            if close.contains(&tn) {
                stack.truncate(k);
            }
        }
    }

    pub fn root(&self) -> NodeRef<'_, 's> {
        NodeRef { doc: self, id: 0 }
    }
}

#[derive(Clone, Copy)]
pub struct NodeRef<'d, 's> {
    doc: &'d Doc<'s>,
    id: u32,
}

impl<'d, 's> NodeRef<'d, 's> {
    fn n(&self) -> &'d N {
        &self.doc.nodes[self.id as usize]
    }

    pub fn is_element(&self) -> bool {
        self.n().tag < NONE - 1
    }

    pub fn is_text(&self) -> bool {
        self.n().tag == NONE
    }

    /// Tag name in lower case ("" for text and the root).
    pub fn tag(&self) -> &'d str {
        self.doc.tag_name(self.id)
    }

    /// Text with entities decoded.
    pub fn text(&self) -> Cow<'s, str> {
        let sp = self.n().span;
        decode(&self.doc.src[sp.start as usize..(sp.start + sp.len) as usize])
    }

    pub fn attr(&self, name: &str) -> Option<Cow<'s, str>> {
        if !self.is_element() {
            return None;
        }
        let sp = self.n().span;
        let src: &'s str = self.doc.src;
        for a in &self.doc.attrs[sp.start as usize..(sp.start + sp.len) as usize] {
            let an = &src[a.name.start as usize..(a.name.start + a.name.len) as usize];
            if an.eq_ignore_ascii_case(name) {
                return Some(decode(&src[a.value.start as usize..(a.value.start + a.value.len) as usize]));
            }
        }
        None
    }

    /// Every attribute as (name as written, decoded value).
    pub fn attrs(&self) -> impl Iterator<Item = (&'s str, Cow<'s, str>)> + 'd {
        let src: &'s str = self.doc.src;
        let range = if self.is_element() {
            let sp = self.n().span;
            sp.start as usize..(sp.start + sp.len) as usize
        } else {
            0..0
        };
        self.doc.attrs[range].iter().map(move |a| {
            (
                &src[a.name.start as usize..(a.name.start + a.name.len) as usize],
                decode(&src[a.value.start as usize..(a.value.start + a.value.len) as usize]),
            )
        })
    }

    pub fn children(&self) -> Children<'d, 's> {
        Children { doc: self.doc, next: self.n().first }
    }

    pub fn has_element_before(&self) -> bool {
        let mut p = self.n().prev;
        while p != NONE {
            if self.doc.nodes[p as usize].tag < NONE - 1 {
                return true;
            }
            p = self.doc.nodes[p as usize].prev;
        }
        false
    }

    pub fn has_element_after(&self) -> bool {
        let mut p = self.n().next;
        while p != NONE {
            if self.doc.nodes[p as usize].tag < NONE - 1 {
                return true;
            }
            p = self.doc.nodes[p as usize].next;
        }
        false
    }
}

pub struct Children<'d, 's> {
    doc: &'d Doc<'s>,
    next: u32,
}

impl<'d, 's> Iterator for Children<'d, 's> {
    type Item = NodeRef<'d, 's>;
    fn next(&mut self) -> Option<Self::Item> {
        if self.next == NONE {
            return None;
        }
        let id = self.next;
        self.next = self.doc.nodes[id as usize].next;
        Some(NodeRef { doc: self.doc, id })
    }
}

fn memchr(c: u8, s: &[u8]) -> Option<usize> {
    s.iter().position(|&x| x == c)
}

fn find(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if from >= b.len() {
        return None;
    }
    b[from..].windows(pat.len()).position(|w| w == pat).map(|k| from + k)
}

fn find_ci(b: &[u8], from: usize, pat: &[u8]) -> Option<usize> {
    if from >= b.len() {
        return None;
    }
    b[from..].windows(pat.len()).position(|w| w.eq_ignore_ascii_case(pat)).map(|k| from + k)
}

/// The named character references of HTML 4 (Latin-1, symbols, Greek, typography), sorted by name.
const ENTITIES: &[(&str, char)] = &[
    ("AElig", '\u{c6}'),
    ("Aacute", '\u{c1}'),
    ("Acirc", '\u{c2}'),
    ("Agrave", '\u{c0}'),
    ("Alpha", '\u{391}'),
    ("Aring", '\u{c5}'),
    ("Atilde", '\u{c3}'),
    ("Auml", '\u{c4}'),
    ("Beta", '\u{392}'),
    ("Ccedil", '\u{c7}'),
    ("Chi", '\u{3a7}'),
    ("Dagger", '\u{2021}'),
    ("Delta", '\u{394}'),
    ("ETH", '\u{d0}'),
    ("Eacute", '\u{c9}'),
    ("Ecirc", '\u{ca}'),
    ("Egrave", '\u{c8}'),
    ("Epsilon", '\u{395}'),
    ("Eta", '\u{397}'),
    ("Euml", '\u{cb}'),
    ("Gamma", '\u{393}'),
    ("Iacute", '\u{cd}'),
    ("Icirc", '\u{ce}'),
    ("Igrave", '\u{cc}'),
    ("Iota", '\u{399}'),
    ("Iuml", '\u{cf}'),
    ("Kappa", '\u{39a}'),
    ("Lambda", '\u{39b}'),
    ("Mu", '\u{39c}'),
    ("Ntilde", '\u{d1}'),
    ("Nu", '\u{39d}'),
    ("OElig", '\u{152}'),
    ("Oacute", '\u{d3}'),
    ("Ocirc", '\u{d4}'),
    ("Ograve", '\u{d2}'),
    ("Omega", '\u{3a9}'),
    ("Omicron", '\u{39f}'),
    ("Oslash", '\u{d8}'),
    ("Otilde", '\u{d5}'),
    ("Ouml", '\u{d6}'),
    ("Phi", '\u{3a6}'),
    ("Pi", '\u{3a0}'),
    ("Prime", '\u{2033}'),
    ("Psi", '\u{3a8}'),
    ("Rho", '\u{3a1}'),
    ("Scaron", '\u{160}'),
    ("Sigma", '\u{3a3}'),
    ("THORN", '\u{de}'),
    ("Tau", '\u{3a4}'),
    ("Theta", '\u{398}'),
    ("Uacute", '\u{da}'),
    ("Ucirc", '\u{db}'),
    ("Ugrave", '\u{d9}'),
    ("Upsilon", '\u{3a5}'),
    ("Uuml", '\u{dc}'),
    ("Xi", '\u{39e}'),
    ("Yacute", '\u{dd}'),
    ("Yuml", '\u{178}'),
    ("Zeta", '\u{396}'),
    ("aacute", '\u{e1}'),
    ("acirc", '\u{e2}'),
    ("acute", '\u{b4}'),
    ("aelig", '\u{e6}'),
    ("agrave", '\u{e0}'),
    ("alefsym", '\u{2135}'),
    ("alpha", '\u{3b1}'),
    ("amp", '\u{26}'),
    ("and", '\u{2227}'),
    ("ang", '\u{2220}'),
    ("apos", '\u{27}'),
    ("aring", '\u{e5}'),
    ("asymp", '\u{2248}'),
    ("atilde", '\u{e3}'),
    ("auml", '\u{e4}'),
    ("bdquo", '\u{201e}'),
    ("beta", '\u{3b2}'),
    ("brvbar", '\u{a6}'),
    ("bull", '\u{2022}'),
    ("cap", '\u{2229}'),
    ("ccedil", '\u{e7}'),
    ("cedil", '\u{b8}'),
    ("cent", '\u{a2}'),
    ("chi", '\u{3c7}'),
    ("circ", '\u{2c6}'),
    ("clubs", '\u{2663}'),
    ("cong", '\u{2245}'),
    ("copy", '\u{a9}'),
    ("crarr", '\u{21b5}'),
    ("cup", '\u{222a}'),
    ("curren", '\u{a4}'),
    ("dArr", '\u{21d3}'),
    ("dagger", '\u{2020}'),
    ("darr", '\u{2193}'),
    ("deg", '\u{b0}'),
    ("delta", '\u{3b4}'),
    ("diams", '\u{2666}'),
    ("divide", '\u{f7}'),
    ("eacute", '\u{e9}'),
    ("ecirc", '\u{ea}'),
    ("egrave", '\u{e8}'),
    ("empty", '\u{2205}'),
    ("emsp", '\u{2003}'),
    ("ensp", '\u{2002}'),
    ("epsilon", '\u{3b5}'),
    ("equiv", '\u{2261}'),
    ("eta", '\u{3b7}'),
    ("eth", '\u{f0}'),
    ("euml", '\u{eb}'),
    ("euro", '\u{20ac}'),
    ("exist", '\u{2203}'),
    ("fnof", '\u{192}'),
    ("forall", '\u{2200}'),
    ("frac12", '\u{bd}'),
    ("frac14", '\u{bc}'),
    ("frac34", '\u{be}'),
    ("frasl", '\u{2044}'),
    ("gamma", '\u{3b3}'),
    ("ge", '\u{2265}'),
    ("gt", '\u{3e}'),
    ("hArr", '\u{21d4}'),
    ("harr", '\u{2194}'),
    ("hearts", '\u{2665}'),
    ("hellip", '\u{2026}'),
    ("iacute", '\u{ed}'),
    ("icirc", '\u{ee}'),
    ("iexcl", '\u{a1}'),
    ("igrave", '\u{ec}'),
    ("image", '\u{2111}'),
    ("infin", '\u{221e}'),
    ("int", '\u{222b}'),
    ("iota", '\u{3b9}'),
    ("iquest", '\u{bf}'),
    ("isin", '\u{2208}'),
    ("iuml", '\u{ef}'),
    ("kappa", '\u{3ba}'),
    ("lArr", '\u{21d0}'),
    ("lambda", '\u{3bb}'),
    ("lang", '\u{2329}'),
    ("laquo", '\u{ab}'),
    ("larr", '\u{2190}'),
    ("lceil", '\u{2308}'),
    ("ldquo", '\u{201c}'),
    ("le", '\u{2264}'),
    ("lfloor", '\u{230a}'),
    ("lowast", '\u{2217}'),
    ("loz", '\u{25ca}'),
    ("lrm", '\u{200e}'),
    ("lsaquo", '\u{2039}'),
    ("lsquo", '\u{2018}'),
    ("lt", '\u{3c}'),
    ("macr", '\u{af}'),
    ("mdash", '\u{2014}'),
    ("micro", '\u{b5}'),
    ("middot", '\u{b7}'),
    ("minus", '\u{2212}'),
    ("mu", '\u{3bc}'),
    ("nabla", '\u{2207}'),
    ("nbsp", '\u{a0}'),
    ("ndash", '\u{2013}'),
    ("ne", '\u{2260}'),
    ("ni", '\u{220b}'),
    ("not", '\u{ac}'),
    ("notin", '\u{2209}'),
    ("nsub", '\u{2284}'),
    ("ntilde", '\u{f1}'),
    ("nu", '\u{3bd}'),
    ("oacute", '\u{f3}'),
    ("ocirc", '\u{f4}'),
    ("oelig", '\u{153}'),
    ("ograve", '\u{f2}'),
    ("oline", '\u{203e}'),
    ("omega", '\u{3c9}'),
    ("omicron", '\u{3bf}'),
    ("oplus", '\u{2295}'),
    ("or", '\u{2228}'),
    ("ordf", '\u{aa}'),
    ("ordm", '\u{ba}'),
    ("oslash", '\u{f8}'),
    ("otilde", '\u{f5}'),
    ("otimes", '\u{2297}'),
    ("ouml", '\u{f6}'),
    ("para", '\u{b6}'),
    ("part", '\u{2202}'),
    ("permil", '\u{2030}'),
    ("perp", '\u{22a5}'),
    ("phi", '\u{3c6}'),
    ("pi", '\u{3c0}'),
    ("piv", '\u{3d6}'),
    ("plusmn", '\u{b1}'),
    ("pound", '\u{a3}'),
    ("prime", '\u{2032}'),
    ("prod", '\u{220f}'),
    ("prop", '\u{221d}'),
    ("psi", '\u{3c8}'),
    ("quot", '\u{22}'),
    ("rArr", '\u{21d2}'),
    ("radic", '\u{221a}'),
    ("rang", '\u{232a}'),
    ("raquo", '\u{bb}'),
    ("rarr", '\u{2192}'),
    ("rceil", '\u{2309}'),
    ("rdquo", '\u{201d}'),
    ("real", '\u{211c}'),
    ("reg", '\u{ae}'),
    ("rfloor", '\u{230b}'),
    ("rho", '\u{3c1}'),
    ("rlm", '\u{200f}'),
    ("rsaquo", '\u{203a}'),
    ("rsquo", '\u{2019}'),
    ("sbquo", '\u{201a}'),
    ("scaron", '\u{161}'),
    ("sdot", '\u{22c5}'),
    ("sect", '\u{a7}'),
    ("shy", '\u{ad}'),
    ("sigma", '\u{3c3}'),
    ("sigmaf", '\u{3c2}'),
    ("sim", '\u{223c}'),
    ("spades", '\u{2660}'),
    ("sub", '\u{2282}'),
    ("sube", '\u{2286}'),
    ("sum", '\u{2211}'),
    ("sup", '\u{2283}'),
    ("sup1", '\u{b9}'),
    ("sup2", '\u{b2}'),
    ("sup3", '\u{b3}'),
    ("supe", '\u{2287}'),
    ("szlig", '\u{df}'),
    ("tau", '\u{3c4}'),
    ("there4", '\u{2234}'),
    ("theta", '\u{3b8}'),
    ("thetasym", '\u{3d1}'),
    ("thinsp", '\u{2009}'),
    ("thorn", '\u{fe}'),
    ("tilde", '\u{2dc}'),
    ("times", '\u{d7}'),
    ("trade", '\u{2122}'),
    ("uArr", '\u{21d1}'),
    ("uacute", '\u{fa}'),
    ("uarr", '\u{2191}'),
    ("ucirc", '\u{fb}'),
    ("ugrave", '\u{f9}'),
    ("uml", '\u{a8}'),
    ("upsih", '\u{3d2}'),
    ("upsilon", '\u{3c5}'),
    ("uuml", '\u{fc}'),
    ("weierp", '\u{2118}'),
    ("xi", '\u{3be}'),
    ("yacute", '\u{fd}'),
    ("yen", '\u{a5}'),
    ("yuml", '\u{ff}'),
    ("zeta", '\u{3b6}'),
    ("zwj", '\u{200d}'),
    ("zwnj", '\u{200c}'),
];

fn named_entity(name: &str) -> Option<char> {
    ENTITIES.binary_search_by(|(n, _)| n.cmp(&name)).ok().map(|i| ENTITIES[i].1)
}

/// Decodes common HTML entities (named, decimal and hex); anything unknown is kept as written.
pub fn decode(s: &str) -> Cow<'_, str> {
    if !s.contains('&') {
        return Cow::Borrowed(s);
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(k) = rest.find('&') {
        out.push_str(&rest[..k]);
        rest = &rest[k..];
        let end = rest[1..].find(|c: char| c == ';' || c == '&' || c.is_whitespace() || c == '<').map(|e| e + 1);
        let decoded = match end {
            Some(e) if rest.as_bytes().get(e) == Some(&b';') => {
                let ent = &rest[1..e];
                let ch = match ent {
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                        u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32)
                    }
                    _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => named_entity(ent),
                };
                ch.map(|c| (c, e + 1))
            }
            _ => None,
        };
        match decoded {
            Some((c, used)) => {
                out.push(c);
                rest = &rest[used..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// Debug helper: prints the element tree (tag and child count) down to `depth`.
pub fn dump(n: NodeRef, depth: usize, max: usize) {
    for c in n.children().filter(|c| c.is_element()) {
        let kids = c.children().filter(|k| k.is_element()).count();
        println!("{}{} ({} children)", "  ".repeat(depth), c.tag(), kids);
        if depth + 1 < max && kids < 40 {
            dump(c, depth + 1, max);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tree(html: &str) -> String {
        fn walk(n: NodeRef, out: &mut String) {
            for c in n.children() {
                if c.is_element() {
                    out.push_str(c.tag());
                    out.push('(');
                    walk(c, out);
                    out.push(')');
                } else if c.is_text() && !c.text().trim().is_empty() {
                    out.push_str(c.text().trim());
                }
            }
        }
        let d = Doc::parse(html);
        let mut s = String::new();
        walk(d.root(), &mut s);
        s
    }

    #[test]
    fn adds_a_missing_row() {
        assert_eq!(tree("<table><tr><td>a</td></tr><td>b</td></table>"), "table(tr(td(a))tr(td(b)))");
    }

    #[test]
    fn cells_and_rows_close_implicitly() {
        assert_eq!(tree("<table><tr><td>a<td>b<tr><td>c</table>"), "table(tr(td(a)td(b))tr(td(c)))");
    }

    #[test]
    fn th_end_tag_closes_a_td() {
        assert_eq!(tree("<table><tr><td>a</th><td>b</td></tr></table>"), "table(tr(td(a)td(b)))");
    }

    #[test]
    fn nested_html_and_body_are_merged() {
        assert_eq!(
            tree("<html><body><div>x</div><html><head></head><body><p>y</p></body></html><p>z</p></body></html>"),
            "html(body(div(x)p(y)p(z)))"
        );
    }

    #[test]
    fn void_raw_and_comments() {
        assert_eq!(
            tree("<div>a<br>b<!-- <td>no</td> --><img src=x.png width=250px></div><style>td > p {}</style>"),
            "div(abr()bimg())style(td > p {})"
        );
    }

    #[test]
    fn entities_and_attributes() {
        let d =
            Doc::parse("<a title='x &amp; y' data-x=1 style=\"a:b\">Tom &amp; Jerry &#39;s &lt;3 & co &unknown;</a>");
        let a = d.root().children().next().unwrap();
        assert_eq!(a.attr("title").unwrap(), "x & y");
        assert_eq!(a.attr("data-x").unwrap(), "1");
        assert_eq!(a.attr("STYLE").unwrap(), "a:b");
        assert_eq!(a.children().next().unwrap().text(), "Tom & Jerry 's <3 & co &unknown;");
    }

    #[test]
    fn named_entities() {
        assert!(ENTITIES.windows(2).all(|w| w[0].0 < w[1].0), "ENTITIES must stay sorted for the binary search");
        assert_eq!(
            decode(
                "a &middot; b &hellip; &ldquo;q&rdquo; &eacute;t&eacute; 5&deg; &alpha;&Omega; &rarr; &trade; &yuml;"
            ),
            "a \u{b7} b \u{2026} \u{201c}q\u{201d} \u{e9}t\u{e9} 5\u{b0} \u{3b1}\u{3a9} \u{2192} \u{2122} \u{ff}"
        );
        assert_eq!(decode("&Middot; &middot &bogus;"), "&Middot; &middot &bogus;");
    }

    /// The attributes of the first element, as (name, value).
    fn attrs_of(html: &str) -> Vec<(String, String)> {
        let d = Doc::parse(html);
        let e = d.root().children().find(|c| c.is_element()).unwrap();
        e.attrs().map(|(n, v)| (n.to_string(), v.into_owned())).collect()
    }

    #[test]
    fn attribute_syntax() {
        let a = |n: &str, v: &str| (n.to_string(), v.to_string());
        assert_eq!(
            attrs_of("<p a = 'x y' b= \"z\" c =u d>t</p>"),
            [a("a", "x y"), a("b", "z"), a("c", "u"), a("d", "")]
        );
        // self-closing, with and without a space, and right after an unquoted value
        assert_eq!(attrs_of("<br a/>"), [a("a", "")]);
        assert_eq!(attrs_of("<img src=x.png/>"), [a("src", "x.png/")]);
        assert_eq!(tree("<div/><p>x</p>"), "div()p(x)");
        assert_eq!(tree("<span a=1 />y"), "span()y");
        // an attribute with no name is dropped, and a stray byte never stalls the parser
        assert_eq!(attrs_of("<p =x b>t</p>"), [a("b", "")]);
        assert_eq!(attrs_of("<p ==b>t</p>"), []);
        // unterminated: a quote that never closes, a tag cut off at the end
        assert_eq!(attrs_of("<p a='never closed"), [a("a", "never closed")]);
        assert_eq!(attrs_of("<p a=1   "), [a("a", "1")]);
        assert_eq!(attrs_of("<p a="), [a("a", "")]);
        assert_eq!(tree("<p"), "p()");
    }

    #[test]
    fn markup_that_is_not_an_element() {
        assert_eq!(tree("<!DOCTYPE html><?xml version='1.0'?><p>a</p>"), "p(a)");
        assert_eq!(tree("<p>a<!-- never closed"), "p(a)");
        assert_eq!(tree("<!doctype"), "");
        // a lone '<' and '< ' are text, and merge with the text around them
        assert_eq!(tree("<p>1 < 2 <3 a<</p>"), "p(1 < 2 <3 a<)");
        let d = Doc::parse("<p>a < b</p>");
        assert_eq!(d.root().children().next().unwrap().children().count(), 1);
        // end tags: unknown ones are ignored, </body> and </html> too, and one cut off at the end
        assert_eq!(tree("<body><p>a</nothing>b</body>c</html>d"), "body(p(abcd))");
        assert_eq!(tree("<div>a</div"), "div(a)");
    }

    #[test]
    fn raw_text_elements() {
        assert_eq!(tree("<script>if (a < b) { x() }</SCRIPT><p>after</p>"), "script(if (a < b) { x() })p(after)");
        assert_eq!(tree("<style>p{}"), "style(p{})");
        assert_eq!(tree("<textarea></textarea>x"), "textarea()x");
        assert_eq!(tree("<script/><p>x</p>"), "script()p(x)");
    }

    #[test]
    fn head_after_body_and_cells_without_rows() {
        // a <head> after <body> has started is ignored; its content goes into the body
        assert_eq!(tree("<body><p>a</p><head><title>t</title></head></body>"), "body(p(a)title(t))");
        // a cell directly in a table section gets a row, even before any <tr> has been seen
        assert_eq!(tree("<table><tbody><th>h</th></tbody></table>"), "table(tbody(tr(th(h))))");
        // whitespace inside table structure is dropped, other text is kept
        assert_eq!(tree("<table>\n <tr> <td> a </td> </tr>x</table>"), "table(tr(td(a))x)");
    }

    #[test]
    fn end_tags_close_the_nearest_match() {
        // </td> never closes a cell outside the current row or table
        assert_eq!(tree("<table><tr><td><table><tr></td>x</table>y</td></tr></table>"), "table(tr(td(table(tr(x))y)))");
        assert_eq!(tree("<div><span>a</div>b"), "div(span(a))b");
        // <li> closes the open item, <p> closes an open paragraph, but not across a cell
        assert_eq!(tree("<ul><li>a<li>b</ul>"), "ul(li(a)li(b))");
        assert_eq!(tree("<p>a<div>b</div>"), "p(a)div(b)");
        assert_eq!(tree("<p><table><tr><td>a<p>b<p>c</td></tr></table>"), "p()table(tr(td(ap(b)p(c))))");
    }

    #[test]
    fn nesting_is_capped() {
        let html = "<div>".repeat(MAX_DEPTH + 50) + "deep";
        let d = Doc::parse(&html);
        let (mut parent, mut n, mut depth) = (d.root(), d.root(), 0);
        while let Some(c) = n.children().find(|c| c.is_element()) {
            (parent, n) = (n, c);
            depth += 1;
        }
        assert_eq!(depth, MAX_DEPTH);
        // the elements opened deeper are siblings at the deepest level, with the text after the last of them
        assert_eq!(parent.children().filter(|c| c.is_element()).count(), 51);
        assert!(parent.children().last().unwrap().is_text());
        // tables at the depth cap still get their implicit row
        let html = "<div>".repeat(MAX_DEPTH) + "<table><td>x</td></table>";
        assert!(Doc::parse(&html).nodes.len() > MAX_DEPTH);
    }

    #[test]
    fn siblings_text_and_attributes_of_non_elements() {
        let d = Doc::parse("<div>x<p>a</p> <p>b</p>y</div>");
        let div = d.root().children().next().unwrap();
        let kids: Vec<NodeRef> = div.children().collect();
        assert_eq!(kids.len(), 5);
        let (text, p1, p2) = (kids[0], kids[1], kids[3]);
        assert!(text.is_text() && !text.is_element() && text.tag().is_empty());
        assert!(!p1.has_element_before() && p1.has_element_after());
        assert!(p2.has_element_before() && !p2.has_element_after());
        assert_eq!(text.attr("id"), None);
        assert_eq!(text.attrs().count(), 0);
        assert!(!d.root().is_element() && !d.root().is_text());
    }

    #[test]
    fn numeric_entities() {
        assert_eq!(decode("&#65;&#x42;&#X43;&#xD800;&#99999999;&#x;&;& &amp"), "ABC&#xD800;&#99999999;&#x;&;& &amp");
        assert_eq!(decode("a&b&amp;c"), "a&b&c");
        assert!(matches!(decode("plain"), Cow::Borrowed("plain")));
    }

    #[test]
    fn searching() {
        assert_eq!(find(b"abc", 3, b"c"), None);
        assert_eq!(find(b"abcabc", 1, b"a"), Some(3));
        assert_eq!(find_ci(b"abc", 5, b"c"), None);
        assert_eq!(find_ci(b"xx</STYLE>", 0, b"</style"), Some(2));
        assert_eq!(memchr(b'z', b"abc"), None);
    }
}
