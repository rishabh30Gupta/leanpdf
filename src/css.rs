//! The part of CSS that generated documents typically use: inline styles, <style> blocks with tag, class, id,
//! descendant and :first-child/:last-child selectors, and the properties layout needs.

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Display {
    Block,
    Inline,
    Flex,
    Table,
    Row,
    Cell,
    RowGroup,
    None,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Len {
    Px(f32),
    Pct(f32),
    Auto,
}

impl Len {
    pub fn resolve(self, base: f32) -> Option<f32> {
        match self {
            Len::Px(v) => Some(v),
            Len::Pct(p) => Some(base * p / 100.0),
            Len::Auto => None,
        }
    }
    pub fn or_zero(self, base: f32) -> f32 {
        self.resolve(base).unwrap_or(0.0)
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Left,
    Right,
    Center,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub display: Display,
    pub width: Len,
    pub height: Len,
    /// top, right, bottom, left
    pub margin: [Len; 4],
    pub padding: [f32; 4],
    pub border: [bool; 4],
    pub align: Align,
    pub bold: bool,
    pub size: f32,
    pub avoid_break: bool,
    /// float or overflow other than visible: a new block formatting context, so child margins stay inside
    pub bfc: bool,
}

impl Style {
    pub fn root() -> Style {
        Style {
            display: Display::Block,
            width: Len::Auto,
            height: Len::Auto,
            margin: [Len::Px(0.0); 4],
            padding: [0.0; 4],
            border: [false; 4],
            align: Align::Left,
            bold: false,
            size: 16.0,
            avoid_break: false,
            bfc: false,
        }
    }

    /// A child's starting style: inherited properties from the parent, the rest reset.
    pub fn inherit(&self) -> Style {
        Style { align: self.align, bold: self.bold, size: self.size, ..Style::root() }
    }
}

/// What a selector needs to know about an element.
#[derive(Clone, Debug, Default)]
pub struct ElemInfo<'a> {
    pub tag: &'a str,
    pub id: std::borrow::Cow<'a, str>,
    /// the class attribute, space separated
    pub class: std::borrow::Cow<'a, str>,
    pub first: bool,
    pub last: bool,
}

#[derive(Debug, Default)]
struct Compound {
    tag: Option<String>,
    id: Option<String>,
    classes: Vec<String>,
    first: bool,
    last: bool,
}

impl Compound {
    fn matches(&self, e: &ElemInfo) -> bool {
        self.tag.as_deref().is_none_or(|t| t == e.tag)
            && self.id.as_deref().is_none_or(|i| i == e.id)
            && self.classes.iter().all(|c| e.class.split_ascii_whitespace().any(|x| x == c))
            && (!self.first || e.first)
            && (!self.last || e.last)
    }
}

struct Rule {
    parts: Vec<Compound>,
    specificity: u32,
    order: usize,
    decls: Vec<(String, String)>,
}

#[derive(Default)]
pub struct Stylesheet {
    rules: Vec<Rule>,
    /// tags that some :first-child / :last-child selector tests (working that out walks the siblings)
    position_tags: Vec<String>,
    position_any: bool,
}

fn parse_compound(s: &str) -> Option<Compound> {
    let mut c = Compound::default();
    let mut rest = s;
    // tag first, then .class, #id and :pseudo parts
    let end = rest.find(['.', '#', ':']).unwrap_or(rest.len());
    let tag = &rest[..end];
    if !tag.is_empty() && tag != "*" {
        c.tag = Some(tag.to_ascii_lowercase());
    }
    rest = &rest[end..];
    while !rest.is_empty() {
        let kind = rest.as_bytes()[0];
        let body = &rest[1..];
        let end = body.find(['.', '#', ':']).unwrap_or(body.len());
        let name = &body[..end];
        match kind {
            b'.' => c.classes.push(name.to_string()),
            b'#' => c.id = Some(name.to_string()),
            b':' => match name {
                "last-child" => c.last = true,
                "first-child" => c.first = true,
                _ => return None, // unsupported pseudo-class: never matches
            },
            _ => return None,
        }
        rest = &body[end..];
    }
    Some(c)
}

pub fn parse_decls(text: &str) -> Vec<(String, String)> {
    text.split(';')
        .filter_map(|d| {
            let (p, v) = d.split_once(':')?;
            let p = p.trim().to_ascii_lowercase();
            let v = v.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
            (!p.is_empty()).then_some((p, v))
        })
        .collect()
}

impl Stylesheet {
    pub fn add(&mut self, css: &str) {
        // strip comments
        let mut text = String::with_capacity(css.len());
        let mut rest = css;
        while let Some(i) = rest.find("/*") {
            text.push_str(&rest[..i]);
            rest = rest[i..].find("*/").map_or("", |j| &rest[i + j + 2..]);
        }
        text.push_str(rest);
        for block in text.split('}') {
            let Some((sels, body)) = block.split_once('{') else { continue };
            if sels.trim_start().starts_with('@') {
                continue;
            }
            let decls = parse_decls(body);
            for sel in sels.split(',') {
                if self.rules.len() >= MAX_RULES {
                    break;
                }
                let parts: Option<Vec<Compound>> = sel.split_whitespace().map(parse_compound).collect();
                let Some(parts) = parts else { continue };
                if parts.is_empty() {
                    continue;
                }
                let specificity = parts.iter().fold(0, |acc, c| {
                    acc + c.id.is_some() as u32 * 10000
                        + (c.classes.len() as u32 + c.first as u32 + c.last as u32) * 100
                        + c.tag.is_some() as u32
                });
                for c in parts.iter().filter(|c| c.first || c.last) {
                    match &c.tag {
                        Some(t) => self.position_tags.push(t.clone()),
                        None => self.position_any = true,
                    }
                }
                let order = self.rules.len();
                self.rules.push(Rule { parts, specificity, order, decls: decls.clone() });
            }
        }
        self.rules.sort_by_key(|r| (r.specificity, r.order));
    }

    pub fn needs_position(&self, tag: &str) -> bool {
        self.position_any || self.position_tags.iter().any(|t| t == tag)
    }

    /// Applies matching rules (lowest specificity first) to `style`.
    pub fn apply(&self, style: &mut Style, el: &ElemInfo, ancestors: &[ElemInfo]) {
        for r in &self.rules {
            let (last, others) = r.parts.split_last().unwrap();
            if !last.matches(el) {
                continue;
            }
            // descendant combinators, right to left, greedy
            let mut i = ancestors.len();
            let mut ok = true;
            for part in others.iter().rev() {
                loop {
                    if i == 0 {
                        ok = false;
                        break;
                    }
                    i -= 1;
                    if part.matches(&ancestors[i]) {
                        break;
                    }
                }
                if !ok {
                    break;
                }
            }
            if ok {
                for (p, v) in &r.decls {
                    apply_decl(style, p, v);
                }
            }
        }
    }
}

/// Lengths are clamped to this many px either way, so no value can push layout to absurd sizes.
pub const MAX_LEN: f32 = 100_000.0;
/// Font sizes are clamped to this many px.
pub const MAX_FONT: f32 = 1_000.0;
/// Style rules beyond this many are ignored (each rule is tested against every element).
pub const MAX_RULES: usize = 2_000;

fn parse_len(v: &str, size: f32) -> Option<Len> {
    parse_len_raw(v, size).map(|l| match l {
        Len::Px(x) => Len::Px(x.clamp(-MAX_LEN, MAX_LEN)),
        Len::Pct(x) => Len::Pct(x.clamp(-1000.0, 1000.0)),
        Len::Auto => Len::Auto,
    })
}

fn parse_len_raw(v: &str, size: f32) -> Option<Len> {
    let v = v.trim();
    if v == "auto" {
        return Some(Len::Auto);
    }
    // finite numbers only: "NaN" and "inf" parse as f32 but must not reach layout
    let num = |s: &str| s.trim().parse::<f32>().ok().filter(|x| x.is_finite());
    if let Some(n) = v.strip_suffix("px") {
        return num(n).map(Len::Px);
    }
    if let Some(n) = v.strip_suffix('%') {
        return num(n).map(Len::Pct);
    }
    if let Some(n) = v.strip_suffix("rem") {
        return num(n).map(|n| Len::Px(n * 16.0));
    }
    if let Some(n) = v.strip_suffix("em") {
        return num(n).map(|n| Len::Px(n * size));
    }
    if let Some(n) = v.strip_suffix("pt") {
        return num(n).map(|n| Len::Px(n * 4.0 / 3.0));
    }
    if let Some(n) = v.strip_suffix("mm") {
        return num(n).map(|n| Len::Px(n * 96.0 / 25.4));
    }
    num(v).map(Len::Px)
}

/// 1 to 4 values, CSS order top right bottom left.
fn four<T: Copy>(vals: &[T]) -> Option<[T; 4]> {
    match *vals {
        [a] => Some([a, a, a, a]),
        [a, b] => Some([a, b, a, b]),
        [a, b, c] => Some([a, b, c, b]),
        [a, b, c, d, ..] => Some([a, b, c, d]),
        _ => None,
    }
}

fn border_on(v: &str) -> bool {
    let v = v.trim();
    !(v.is_empty() || v.contains("none") || v.contains("hidden") || v == "0" || v.starts_with("0px"))
}

pub fn apply_decl(s: &mut Style, prop: &str, val: &str) {
    let size = s.size;
    let lens = || -> Vec<Len> { val.split_whitespace().filter_map(|x| parse_len(x, size)).collect() };
    match prop {
        "display" => {
            s.display = match val {
                "none" => Display::None,
                "inline" | "inline-block" => Display::Inline,
                "flex" | "-webkit-box" | "-webkit-flex" | "inline-flex" => Display::Flex,
                "table" => Display::Table,
                "table-row" => Display::Row,
                "table-cell" => Display::Cell,
                "block" | "list-item" => Display::Block,
                _ => s.display,
            }
        }
        "width" => s.width = parse_len(val, size).unwrap_or(s.width),
        "height" => s.height = parse_len(val, size).unwrap_or(s.height),
        "margin" => {
            if let Some(m) = four(&lens()) {
                s.margin = m;
            }
        }
        "margin-top" => s.margin[0] = parse_len(val, size).unwrap_or(s.margin[0]),
        "margin-right" => s.margin[1] = parse_len(val, size).unwrap_or(s.margin[1]),
        "margin-bottom" => s.margin[2] = parse_len(val, size).unwrap_or(s.margin[2]),
        "margin-left" => s.margin[3] = parse_len(val, size).unwrap_or(s.margin[3]),
        "padding" => {
            let px: Vec<f32> = lens().iter().map(|l| l.or_zero(0.0)).collect();
            if let Some(p) = four(&px) {
                s.padding = p;
            }
        }
        "padding-top" => s.padding[0] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        "padding-right" => s.padding[1] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        "padding-bottom" => s.padding[2] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        "padding-left" => s.padding[3] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        "border" => s.border = [border_on(val); 4],
        "border-top" => s.border[0] = border_on(val),
        "border-right" => s.border[1] = border_on(val),
        "border-bottom" => s.border[2] = border_on(val),
        "border-left" => s.border[3] = border_on(val),
        "border-style" => {
            if val.contains("none") {
                s.border = [false; 4]
            }
        }
        "text-align" => {
            s.align = match val {
                "right" | "end" => Align::Right,
                "center" => Align::Center,
                "left" | "start" | "justify" => Align::Left,
                _ => s.align,
            }
        }
        "font-weight" => s.bold = val == "bold" || val == "bolder" || val.parse::<u32>().is_ok_and(|w| w >= 600),
        "font-size" => {
            if let Some(Len::Px(v)) = parse_len(val, size) {
                s.size = v.clamp(0.0, MAX_FONT);
            } else if let Some(Len::Pct(p)) = parse_len(val, size) {
                s.size = (size * p / 100.0).clamp(0.0, MAX_FONT);
            }
        }
        "page-break-inside" | "break-inside" => s.avoid_break = val.starts_with("avoid"),
        "float" => s.bfc = matches!(val, "left" | "right"),
        "overflow" | "overflow-y" => s.bfc = !matches!(val, "visible" | ""),
        _ => {}
    }
}

/// Browser default styles for common tags.
pub fn ua_defaults(tag: &str, s: &mut Style) {
    match tag {
        "head" | "style" | "script" | "title" | "meta" | "link" | "template" | "noscript" => s.display = Display::None,
        "b" | "strong" => {
            s.display = Display::Inline;
            s.bold = true
        }
        "span" | "a" | "i" | "em" | "u" | "small" | "font" | "label" | "sup" | "sub" | "img" | "br" | "code" => {
            s.display = Display::Inline
        }
        "body" => s.margin = [Len::Px(8.0); 4],
        "p" => s.margin = [Len::Px(s.size), Len::Px(0.0), Len::Px(s.size), Len::Px(0.0)],
        "h1" | "h2" | "h3" | "h4" | "h5" | "h6" => {
            let (scale, m) = match tag {
                "h1" => (2.0, 0.67),
                "h2" => (1.5, 0.83),
                "h3" => (1.17, 1.0),
                "h4" => (1.0, 1.33),
                "h5" => (0.83, 1.67),
                _ => (0.67, 2.33),
            };
            s.size = (s.size * scale).min(MAX_FONT);
            s.bold = true;
            s.margin = [Len::Px(s.size * m), Len::Px(0.0), Len::Px(s.size * m), Len::Px(0.0)];
        }
        "table" => s.display = Display::Table,
        "thead" | "tbody" | "tfoot" => s.display = Display::RowGroup,
        "tr" => s.display = Display::Row,
        "td" => {
            s.display = Display::Cell;
            s.padding = [1.0; 4];
        }
        "th" => {
            s.display = Display::Cell;
            s.padding = [1.0; 4];
            s.bold = true;
            s.align = Align::Center;
        }
        _ => {}
    }
}
