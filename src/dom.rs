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

const VOID: &[&str] = &["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "source", "track", "wbr"];
const RAW: &[&str] = &["style", "script", "title", "textarea"];

impl<'s> Doc<'s> {
    pub fn parse(src: &'s str) -> Doc<'s> {
        let mut d = Doc { src, nodes: Vec::with_capacity(src.len() / 40), attrs: Vec::with_capacity(src.len() / 60), tags: Vec::new() };
        let mut tag_ids: HashMap<String, u32> = HashMap::new();
        d.nodes.push(N { first: NONE, last: NONE, next: NONE, prev: NONE, tag: NONE - 1, span: Span { start: 0, len: 0 } });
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
                    while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'=' && b[j] != b'>' && !(b[j] == b'/' && b.get(j + 1) == Some(&b'>')) {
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
                    "tbody" | "thead" | "tfoot" => d.close_within_table(&mut stack, &["td", "th", "tr", "tbody", "thead", "tfoot"], &["table"]),
                    // <li> closes the open item of its own list; <p> and a block start close an open <p>
                    "li" => d.close_within_table(&mut stack, &["li"], &["ul", "ol", "table", "td", "th"]),
                    "p" | "div" | "ul" | "ol" | "table" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "hr" => {
                        d.close_within_table(&mut stack, &["p"], &["div", "li", "td", "th", "table", "body", "blockquote"])
                    }
                    _ => {}
                }
                let mut parent = *stack.last().unwrap();
                // a cell directly inside a table (template output sometimes drops the <tr>): add the row a
                // browser would add
                if (lower == "td" || lower == "th") && matches!(d.tag_name(parent), "table" | "tbody" | "thead" | "tfoot") {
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
        if t >= NONE - 1 { "" } else { &self.tags[t as usize] }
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
            (&src[a.name.start as usize..(a.name.start + a.name.len) as usize],
             decode(&src[a.value.start as usize..(a.value.start + a.value.len) as usize]))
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
                    "amp" => Some('&'),
                    "lt" => Some('<'),
                    "gt" => Some('>'),
                    "quot" => Some('"'),
                    "apos" => Some('\''),
                    "nbsp" => Some('\u{a0}'),
                    "euro" => Some('€'),
                    "copy" => Some('©'),
                    "reg" => Some('®'),
                    "ndash" => Some('–'),
                    "mdash" => Some('—'),
                    _ if ent.starts_with("#x") || ent.starts_with("#X") => u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32),
                    _ if ent.starts_with('#') => ent[1..].parse::<u32>().ok().and_then(char::from_u32),
                    _ => None,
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
        assert_eq!(tree("<html><body><div>x</div><html><head></head><body><p>y</p></body></html><p>z</p></body></html>"),
                   "html(body(div(x)p(y)p(z)))");
    }

    #[test]
    fn void_raw_and_comments() {
        assert_eq!(tree("<div>a<br>b<!-- <td>no</td> --><img src=x.png width=250px></div><style>td > p {}</style>"),
                   "div(abr()bimg())style(td > p {})");
    }

    #[test]
    fn entities_and_attributes() {
        let d = Doc::parse("<a title='x &amp; y' data-x=1 style=\"a:b\">Tom &amp; Jerry &#39;s &lt;3 & co &unknown;</a>");
        let a = d.root().children().next().unwrap();
        assert_eq!(a.attr("title").unwrap(), "x & y");
        assert_eq!(a.attr("data-x").unwrap(), "1");
        assert_eq!(a.attr("STYLE").unwrap(), "a:b");
        assert_eq!(a.children().next().unwrap().text(), "Tom & Jerry 's <3 & co &unknown;");
    }
}
