// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
//! The part of CSS that generated documents typically use: inline styles, <style> blocks with tag, class, id,
//! descendant and :first-child/:last-child selectors, and the properties layout needs; and `@page` margin boxes
//! (running headers and footers with page numbers).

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

/// An sRGB colour.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rgb(pub u8, pub u8, pub u8);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0, 0, 0);
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum VAlign {
    Top,
    Middle,
    Bottom,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Transform {
    None,
    Upper,
    Lower,
    Capitalize,
}

/// line-height: `normal` uses the font's own line spacing.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum LineHeight {
    Normal,
    /// a multiple of the font size (inherited as the multiple)
    Factor(f32),
    Px(f32),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum ListStyle {
    None,
    Disc,
    Circle,
    Square,
    Decimal,
    LowerAlpha,
    UpperAlpha,
    LowerRoman,
    UpperRoman,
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
    /// border widths in CSS px (a border is drawn when `border` is on for that side)
    pub border_width: [f32; 4],
    pub border_color: [Rgb; 4],
    pub align: Align,
    pub bold: bool,
    pub size: f32,
    pub avoid_break: bool,
    /// float or overflow other than visible: a new block formatting context, so child margins stay inside
    pub bfc: bool,
    // inherited
    pub color: Rgb,
    pub line_height: LineHeight,
    pub nowrap: bool,
    pub transform: Transform,
    /// text-decoration: underline (propagates to the text inside, like a browser draws it)
    pub underline: bool,
    pub list_style: ListStyle,
    // not inherited
    pub background: Option<Rgb>,
    pub valign: VAlign,
    pub break_before: bool,
    pub break_after: bool,
    /// space between flex items (`gap`, `column-gap`)
    pub gap: Len,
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
            border_width: [1.0; 4],
            border_color: [Rgb::BLACK; 4],
            bold: false,
            size: 16.0,
            avoid_break: false,
            bfc: false,
            color: Rgb::BLACK,
            line_height: LineHeight::Normal,
            nowrap: false,
            transform: Transform::None,
            underline: false,
            list_style: ListStyle::Disc,
            background: None,
            valign: VAlign::Middle,
            break_before: false,
            break_after: false,
            gap: Len::Px(0.0),
        }
    }

    /// A child's starting style: inherited properties from the parent, the rest reset.
    pub fn inherit(&self) -> Style {
        Style {
            align: self.align,
            bold: self.bold,
            size: self.size,
            color: self.color,
            line_height: self.line_height,
            nowrap: self.nowrap,
            transform: self.transform,
            underline: self.underline,
            list_style: self.list_style,
            ..Style::root()
        }
    }

    /// The line height in CSS px for text of `size` px, or None for `normal` (the font's own spacing).
    pub fn line_px(&self, size: f32) -> Option<f32> {
        match self.line_height {
            LineHeight::Normal => None,
            LineHeight::Factor(f) => Some(f * size),
            LineHeight::Px(v) => Some(v),
        }
    }

    /// Whether any border or background is drawn for this box.
    pub fn decorated(&self) -> bool {
        self.background.is_some() || self.border.iter().any(|&b| b)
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
    decls: Vec<Decl>,
}

#[derive(Default)]
pub struct Stylesheet {
    rules: Vec<Rule>,
    /// the `@page` margin boxes: headers and footers
    pub page: PageBoxes,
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

/// The declarations of a style attribute or rule body that this renderer uses (others are dropped here).
pub fn parse_decls(text: &str) -> Vec<Decl> {
    text.split(';')
        .filter_map(|d| {
            let (p, v) = d.split_once(':')?;
            let prop = Prop::from_name(&p.trim().to_ascii_lowercase())?;
            let val = v.trim().trim_end_matches("!important").trim().to_ascii_lowercase();
            // a border shorthand is parsed once here, unless its width depends on the font size
            let border = (matches!(
                prop,
                Prop::Border | Prop::BorderTop | Prop::BorderRight | Prop::BorderBottom | Prop::BorderLeft
            ) && !val.contains("em"))
            .then(|| border_parts(&val, 16.0));
            Some(Decl { prop, val, border })
        })
        .collect()
}

/// One declaration: the property, its value, and a border shorthand already parsed.
#[derive(Clone, Debug)]
pub struct Decl {
    pub prop: Prop,
    pub val: String,
    border: Option<(bool, Option<f32>, Option<Rgb>)>,
}

impl Decl {
    pub fn new(prop: Prop, val: &str) -> Decl {
        Decl { prop, val: val.to_string(), border: None }
    }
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
        let text = self.page.take_from(&text);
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
                for d in &r.decls {
                    apply(style, d);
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
/// The six page margin boxes this renderer draws, in the order `PageBoxes` stores them.
pub const MARGIN_BOXES: [&str; 6] =
    ["top-left", "top-center", "top-right", "bottom-left", "bottom-center", "bottom-right"];
/// Most `@page` rules read from one document, and most pieces (strings and counters) in one box's `content`.
pub const MAX_PAGE_RULES: usize = 64;
pub const MAX_CONTENT_PIECES: usize = 32;
/// Most characters of text in one box's `content`.
pub const MAX_CONTENT_CHARS: usize = 512;

/// One part of a margin box's `content`.
#[derive(Clone, Debug, PartialEq)]
pub enum Piece {
    Text(String),
    /// `counter(page)`: the number of this page
    Page(ListStyle),
    /// `counter(pages)`: how many pages the document has
    Pages(ListStyle),
}

/// What the `@page` rules say about one margin box: its `content` (when set; empty for `none`) and its other
/// declarations (font size, weight, colour), applied in order.
#[derive(Clone, Debug, Default)]
struct BoxRule {
    content: Option<Vec<Piece>>,
    decls: Vec<Decl>,
}

/// A margin box ready to draw: what it says and how.
#[derive(Clone, Debug, PartialEq)]
pub struct MarginBox {
    pub content: Vec<Piece>,
    /// font size in CSS px
    pub size: f32,
    pub bold: bool,
    pub color: Rgb,
}

/// The margin boxes of `@page` rules: for every page, and changes for the first page (`@page :first`).
#[derive(Clone, Debug, Default)]
pub struct PageBoxes {
    all: [BoxRule; 6],
    first: [BoxRule; 6],
    rules: usize,
}

impl PageBoxes {
    /// True when no page has a margin box to draw.
    pub fn is_empty(&self) -> bool {
        (0..6).all(|i| self.get(i, true).is_none() && self.get(i, false).is_none())
    }

    /// Margin box `i` (an index into `MARGIN_BOXES`) on the first page or the others, if it shows anything.
    pub fn get(&self, i: usize, first: bool) -> Option<MarginBox> {
        let (all, f) = (&self.all[i], &self.first[i]);
        let content = if first { f.content.as_ref().or(all.content.as_ref()) } else { all.content.as_ref() }?;
        if content.is_empty() {
            return None;
        }
        let mut st = Style::root();
        let decls = all.decls.iter().chain(if first { f.decls.iter() } else { [].iter() });
        for d in decls {
            if matches!(d.prop, Prop::FontSize | Prop::FontWeight | Prop::Color) {
                apply(&mut st, d);
            }
        }
        Some(MarginBox { content: content.clone(), size: st.size, bold: st.bold, color: st.color })
    }

    /// Reads every top-level `@page` rule out of `css` (comments already removed) and returns the rest.
    pub fn take_from(&mut self, css: &str) -> String {
        let b = css.as_bytes();
        let mut out = String::with_capacity(css.len());
        let (mut i, mut kept, mut depth) = (0, 0, 0usize);
        while i < b.len() {
            match b[i] {
                b'"' | b'\'' => i = skip_string(b, i),
                b'{' => {
                    depth += 1;
                    i += 1;
                }
                b'}' => {
                    depth = depth.saturating_sub(1);
                    i += 1;
                }
                b'@' if depth == 0 && css[i..].get(..5).is_some_and(|w| w.eq_ignore_ascii_case("@page")) => {
                    let Some(open) = css[i..].find('{').map(|o| i + o) else { break };
                    let close = block_end(b, open);
                    out.push_str(&css[kept..i]);
                    if self.rules < MAX_PAGE_RULES {
                        self.rules += 1;
                        let sel = css[i + 5..open].trim().to_ascii_lowercase();
                        match sel.as_str() {
                            "" => self.read_page(&css[open + 1..close], false),
                            ":first" => self.read_page(&css[open + 1..close], true),
                            _ => {} // :left, :right, :blank and named pages are not supported
                        }
                    }
                    i = (close + 1).min(b.len());
                    kept = i;
                }
                _ => i += 1,
            }
        }
        out.push_str(&css[kept.min(css.len())..]);
        out
    }

    /// The body of one `@page` rule: its margin boxes (its own declarations, such as size and margin, are not
    /// read: the page size and margins come from the options).
    fn read_page(&mut self, body: &str, first: bool) {
        let b = body.as_bytes();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'"' | b'\'' => i = skip_string(b, i),
                b'@' => {
                    let Some(open) = body[i..].find('{').map(|o| i + o) else { return };
                    let close = block_end(b, open);
                    let name = body[i + 1..open].trim().to_ascii_lowercase();
                    if let Some(k) = MARGIN_BOXES.iter().position(|n| *n == name) {
                        let rule = if first { &mut self.first[k] } else { &mut self.all[k] };
                        read_box(&body[open + 1..close], rule);
                    }
                    i = close + 1;
                }
                _ => i += 1,
            }
        }
    }
}

/// The index just past the quoted string starting at `start`.
fn skip_string(b: &[u8], start: usize) -> usize {
    let q = b[start];
    let mut i = start + 1;
    while i < b.len() && b[i] != q {
        i += if b[i] == b'\\' { 2 } else { 1 };
    }
    (i + 1).min(b.len())
}

/// The index of the `}` closing the block opened at `open` (or the end of the text).
fn block_end(b: &[u8], open: usize) -> usize {
    let (mut i, mut depth) = (open + 1, 1usize);
    while i < b.len() {
        match b[i] {
            b'"' | b'\'' => {
                i = skip_string(b, i);
                continue;
            }
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
        i += 1;
    }
    b.len()
}

/// The declarations of one margin box.
fn read_box(body: &str, rule: &mut BoxRule) {
    let b = body.as_bytes();
    let (mut start, mut i) = (0, 0);
    while i <= b.len() {
        if i < b.len() && (b[i] == b'"' || b[i] == b'\'') {
            i = skip_string(b, i);
            continue;
        }
        if i == b.len() || b[i] == b';' {
            let decl = &body[start..i];
            if let Some((p, v)) = decl.split_once(':') {
                if p.trim().eq_ignore_ascii_case("content") {
                    rule.content = Some(parse_content(v.trim().trim_end_matches("!important")));
                } else if rule.decls.len() < 16 {
                    rule.decls.extend(parse_decls(decl));
                }
            }
            start = i + 1;
        }
        i += 1;
    }
}

/// A `content` value: strings, `counter(page)` and `counter(pages)` (with an optional list style); `none` and
/// `normal` give nothing. Anything else in it is skipped.
fn parse_content(v: &str) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    let mut chars = 0;
    let b = v.as_bytes();
    let mut i = 0;
    while i < b.len() && out.len() < MAX_CONTENT_PIECES {
        match b[i] {
            b'"' | b'\'' => {
                let end = skip_string(b, i);
                let inner = &v[i + 1..end.saturating_sub(1).max(i + 1)];
                let mut text = String::new();
                let mut it = inner.chars();
                while let Some(c) = it.next() {
                    match c {
                        '\\' => match it.next() {
                            Some('A' | 'a') => text.push(' '),
                            Some(c) => text.push(c),
                            None => {}
                        },
                        c if c.is_control() => text.push(' '),
                        c => text.push(c),
                    }
                }
                let room = MAX_CONTENT_CHARS.saturating_sub(chars);
                let text: String = text.chars().take(room).collect();
                chars += text.chars().count();
                if !text.is_empty() {
                    out.push(Piece::Text(text));
                }
                i = end;
            }
            _ if v[i..].get(..8).is_some_and(|w| w.eq_ignore_ascii_case("counter(")) => {
                let end = v[i..].find(')').map_or(b.len(), |e| i + e);
                let args = v[i + 8..end].to_ascii_lowercase();
                let mut parts = args.split(',').map(str::trim);
                let name = parts.next().unwrap_or("");
                let style = match parts.next().unwrap_or("decimal") {
                    "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha,
                    "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha,
                    "lower-roman" => ListStyle::LowerRoman,
                    "upper-roman" => ListStyle::UpperRoman,
                    _ => ListStyle::Decimal,
                };
                match name {
                    "page" => out.push(Piece::Page(style)),
                    "pages" => out.push(Piece::Pages(style)),
                    _ => {}
                }
                i = end + 1;
            }
            _ => i += 1,
        }
    }
    out
}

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

/// A border width: a length or thin / medium / thick. Capped so a border can never swallow the page.
fn border_width(v: &str, size: f32) -> Option<f32> {
    match v {
        "thin" => Some(1.0),
        "medium" => Some(3.0),
        "thick" => Some(5.0),
        _ => match parse_len(v, size)? {
            Len::Px(x) => Some(x.clamp(0.0, 100.0)),
            _ => None,
        },
    }
}

/// The parts of a `border` shorthand: (on, width, colour); parts not given are None.
fn border_parts(v: &str, size: f32) -> (bool, Option<f32>, Option<Rgb>) {
    // color: None not given, Some(None) transparent
    let mut width = None;
    let mut color = None;
    for t in split_values(v) {
        if let Some(w) = border_width(t, size) {
            width = Some(w);
        } else if let Some(c) = parse_color(t) {
            color = Some(c);
        }
    }
    let on = border_on(v) && width != Some(0.0) && color != Some(None);
    (on, width, color.flatten())
}

/// Splits a value at whitespace outside parentheses ("1px solid rgb(0, 0, 0)" -> 3 parts).
fn split_values(v: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut depth, mut start) = (0i32, None);
    for (i, ch) in v.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            c if c.is_ascii_whitespace() && depth <= 0 => {
                if let Some(s) = start.take() {
                    out.push(&v[s..i]);
                }
                continue;
            }
            _ => {}
        }
        if start.is_none() {
            start = Some(i);
        }
    }
    if let Some(s) = start {
        out.push(&v[s..]);
    }
    out
}

/// CSS colour: #rgb, #rgba, #rrggbb, #rrggbbaa, rgb()/rgba() and the common named colours. Returns None when
/// `v` is not a colour, Some(None) for `transparent` or alpha 0 (nothing is drawn); other alpha is ignored.
pub fn parse_color(v: &str) -> Option<Option<Rgb>> {
    const CLEAR: Option<Rgb> = None;
    let v = v.trim();
    if let Some(h) = v.strip_prefix('#') {
        if !h.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let x = |s: &str| u8::from_str_radix(s, 16).ok();
        return match h.len() {
            3 | 4 => {
                let d = |i: usize| x(&h[i..i + 1]).map(|n| n * 17);
                if h.len() == 4 && d(3)? == 0 {
                    return Some(CLEAR);
                }
                Some(Some(Rgb(d(0)?, d(1)?, d(2)?)))
            }
            6 | 8 => {
                if h.len() == 8 && x(&h[6..8])? == 0 {
                    return Some(CLEAR);
                }
                Some(Some(Rgb(x(&h[0..2])?, x(&h[2..4])?, x(&h[4..6])?)))
            }
            _ => None,
        };
    }
    if let Some(args) = v.strip_prefix("rgba(").or_else(|| v.strip_prefix("rgb(")).and_then(|r| r.strip_suffix(')')) {
        let parts: Vec<&str> = args.split([',', ' ', '/']).filter(|p| !p.is_empty()).collect();
        if parts.len() < 3 {
            return None;
        }
        let c = |p: &str| -> Option<u8> {
            let f = if let Some(pc) = p.strip_suffix('%') {
                pc.parse::<f32>().ok()? * 2.55
            } else {
                p.parse::<f32>().ok()?
            };
            f.is_finite().then(|| f.clamp(0.0, 255.0).round() as u8)
        };
        if let Some(a) = parts.get(3) {
            let a = if let Some(pc) = a.strip_suffix('%') {
                pc.parse::<f32>().ok()? / 100.0
            } else {
                a.parse::<f32>().ok()?
            };
            if a <= 0.0 {
                return Some(CLEAR);
            }
        }
        return Some(Some(Rgb(c(parts[0])?, c(parts[1])?, c(parts[2])?)));
    }
    Some(Some(match v {
        "transparent" => return Some(CLEAR),
        "black" => Rgb(0, 0, 0),
        "white" => Rgb(255, 255, 255),
        "red" => Rgb(255, 0, 0),
        "green" => Rgb(0, 128, 0),
        "blue" => Rgb(0, 0, 255),
        "gray" | "grey" => Rgb(128, 128, 128),
        "darkgray" | "darkgrey" => Rgb(169, 169, 169),
        "lightgray" | "lightgrey" => Rgb(211, 211, 211),
        "dimgray" | "dimgrey" => Rgb(105, 105, 105),
        "gainsboro" => Rgb(220, 220, 220),
        "whitesmoke" => Rgb(245, 245, 245),
        "silver" => Rgb(192, 192, 192),
        "maroon" => Rgb(128, 0, 0),
        "darkred" => Rgb(139, 0, 0),
        "purple" => Rgb(128, 0, 128),
        "fuchsia" | "magenta" => Rgb(255, 0, 255),
        "lime" => Rgb(0, 255, 0),
        "darkgreen" => Rgb(0, 100, 0),
        "olive" => Rgb(128, 128, 0),
        "yellow" => Rgb(255, 255, 0),
        "lightyellow" => Rgb(255, 255, 224),
        "navy" => Rgb(0, 0, 128),
        "darkblue" => Rgb(0, 0, 139),
        "teal" => Rgb(0, 128, 128),
        "aqua" | "cyan" => Rgb(0, 255, 255),
        "orange" => Rgb(255, 165, 0),
        "darkorange" => Rgb(255, 140, 0),
        "brown" => Rgb(165, 42, 42),
        "pink" => Rgb(255, 192, 203),
        "gold" => Rgb(255, 215, 0),
        "beige" => Rgb(245, 245, 220),
        "ivory" => Rgb(255, 255, 240),
        "lightblue" => Rgb(173, 216, 230),
        "steelblue" => Rgb(70, 130, 180),
        "lightgreen" => Rgb(144, 238, 144),
        "crimson" => Rgb(220, 20, 60),
        "indigo" => Rgb(75, 0, 130),
        "slategray" | "slategrey" => Rgb(112, 128, 144),
        _ => return None,
    }))
}

fn set_border(s: &mut Style, sides: &[usize], parts: (bool, Option<f32>, Option<Rgb>)) {
    let (on, width, color) = parts;
    for &i in sides {
        s.border[i] = on;
        // no width given: CSS says "medium"; this renderer has always drawn 1px there, and templates rely on it
        s.border_width[i] = width.unwrap_or(1.0);
        // no colour given: the text colour (currentColor)
        s.border_color[i] = color.unwrap_or(s.color);
    }
}

/// A CSS property this renderer uses. Names are resolved once, when a declaration is parsed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Prop {
    Display,
    Width,
    Height,
    Margin,
    MarginTop,
    MarginRight,
    MarginBottom,
    MarginLeft,
    Padding,
    PaddingTop,
    PaddingRight,
    PaddingBottom,
    PaddingLeft,
    Border,
    BorderTop,
    BorderRight,
    BorderBottom,
    BorderLeft,
    BorderStyle,
    BorderWidth,
    BorderColor,
    BorderTopColor,
    BorderRightColor,
    BorderBottomColor,
    BorderLeftColor,
    BorderTopWidth,
    BorderRightWidth,
    BorderBottomWidth,
    BorderLeftWidth,
    Color,
    BackgroundColor,
    Background,
    VerticalAlign,
    LineHeight,
    WhiteSpace,
    TextTransform,
    TextDecoration,
    TextDecorationLine,
    ListStyleType,
    ListStyle,
    PageBreakBefore,
    BreakBefore,
    PageBreakAfter,
    BreakAfter,
    TextAlign,
    FontWeight,
    FontSize,
    PageBreakInside,
    BreakInside,
    Float,
    Overflow,
    OverflowY,
    Gap,
    ColumnGap,
}

impl Prop {
    pub fn from_name(name: &str) -> Option<Prop> {
        Some(match name {
            "display" => Prop::Display,
            "width" => Prop::Width,
            "height" => Prop::Height,
            "margin" => Prop::Margin,
            "margin-top" => Prop::MarginTop,
            "margin-right" => Prop::MarginRight,
            "margin-bottom" => Prop::MarginBottom,
            "margin-left" => Prop::MarginLeft,
            "padding" => Prop::Padding,
            "padding-top" => Prop::PaddingTop,
            "padding-right" => Prop::PaddingRight,
            "padding-bottom" => Prop::PaddingBottom,
            "padding-left" => Prop::PaddingLeft,
            "border" => Prop::Border,
            "border-top" => Prop::BorderTop,
            "border-right" => Prop::BorderRight,
            "border-bottom" => Prop::BorderBottom,
            "border-left" => Prop::BorderLeft,
            "border-style" => Prop::BorderStyle,
            "border-width" => Prop::BorderWidth,
            "border-color" => Prop::BorderColor,
            "border-top-color" => Prop::BorderTopColor,
            "border-right-color" => Prop::BorderRightColor,
            "border-bottom-color" => Prop::BorderBottomColor,
            "border-left-color" => Prop::BorderLeftColor,
            "border-top-width" => Prop::BorderTopWidth,
            "border-right-width" => Prop::BorderRightWidth,
            "border-bottom-width" => Prop::BorderBottomWidth,
            "border-left-width" => Prop::BorderLeftWidth,
            "color" => Prop::Color,
            "background-color" => Prop::BackgroundColor,
            "background" => Prop::Background,
            "vertical-align" => Prop::VerticalAlign,
            "line-height" => Prop::LineHeight,
            "white-space" => Prop::WhiteSpace,
            "text-transform" => Prop::TextTransform,
            "text-decoration" => Prop::TextDecoration,
            "text-decoration-line" => Prop::TextDecorationLine,
            "list-style-type" => Prop::ListStyleType,
            "list-style" => Prop::ListStyle,
            "page-break-before" => Prop::PageBreakBefore,
            "break-before" => Prop::BreakBefore,
            "page-break-after" => Prop::PageBreakAfter,
            "break-after" => Prop::BreakAfter,
            "text-align" => Prop::TextAlign,
            "font-weight" => Prop::FontWeight,
            "font-size" => Prop::FontSize,
            "page-break-inside" => Prop::PageBreakInside,
            "break-inside" => Prop::BreakInside,
            "float" => Prop::Float,
            "overflow" => Prop::Overflow,
            "overflow-y" => Prop::OverflowY,
            "gap" => Prop::Gap,
            "column-gap" => Prop::ColumnGap,
            _ => return None,
        })
    }

    pub fn name(self) -> &'static str {
        match self {
            Prop::Display => "display",
            Prop::Width => "width",
            Prop::Height => "height",
            Prop::Margin => "margin",
            Prop::MarginTop => "margin-top",
            Prop::MarginRight => "margin-right",
            Prop::MarginBottom => "margin-bottom",
            Prop::MarginLeft => "margin-left",
            Prop::Padding => "padding",
            Prop::PaddingTop => "padding-top",
            Prop::PaddingRight => "padding-right",
            Prop::PaddingBottom => "padding-bottom",
            Prop::PaddingLeft => "padding-left",
            Prop::Border => "border",
            Prop::BorderTop => "border-top",
            Prop::BorderRight => "border-right",
            Prop::BorderBottom => "border-bottom",
            Prop::BorderLeft => "border-left",
            Prop::BorderStyle => "border-style",
            Prop::BorderWidth => "border-width",
            Prop::BorderColor => "border-color",
            Prop::BorderTopColor => "border-top-color",
            Prop::BorderRightColor => "border-right-color",
            Prop::BorderBottomColor => "border-bottom-color",
            Prop::BorderLeftColor => "border-left-color",
            Prop::BorderTopWidth => "border-top-width",
            Prop::BorderRightWidth => "border-right-width",
            Prop::BorderBottomWidth => "border-bottom-width",
            Prop::BorderLeftWidth => "border-left-width",
            Prop::Color => "color",
            Prop::BackgroundColor => "background-color",
            Prop::Background => "background",
            Prop::VerticalAlign => "vertical-align",
            Prop::LineHeight => "line-height",
            Prop::WhiteSpace => "white-space",
            Prop::TextTransform => "text-transform",
            Prop::TextDecoration => "text-decoration",
            Prop::TextDecorationLine => "text-decoration-line",
            Prop::ListStyleType => "list-style-type",
            Prop::ListStyle => "list-style",
            Prop::PageBreakBefore => "page-break-before",
            Prop::BreakBefore => "break-before",
            Prop::PageBreakAfter => "page-break-after",
            Prop::BreakAfter => "break-after",
            Prop::TextAlign => "text-align",
            Prop::FontWeight => "font-weight",
            Prop::FontSize => "font-size",
            Prop::PageBreakInside => "page-break-inside",
            Prop::BreakInside => "break-inside",
            Prop::Float => "float",
            Prop::Overflow => "overflow",
            Prop::OverflowY => "overflow-y",
            Prop::Gap => "gap",
            Prop::ColumnGap => "column-gap",
        }
    }
}

/// Applies one declaration to `s`.
pub fn apply(s: &mut Style, d: &Decl) {
    let sides: &[usize] = match d.prop {
        Prop::Border => &[0, 1, 2, 3],
        Prop::BorderTop => &[0],
        Prop::BorderRight => &[1],
        Prop::BorderBottom => &[2],
        Prop::BorderLeft => &[3],
        _ => return apply_decl(s, d.prop, &d.val),
    };
    let parts = d.border.unwrap_or_else(|| border_parts(&d.val, s.size));
    set_border(s, sides, parts);
}

fn apply_decl(s: &mut Style, prop: Prop, val: &str) {
    let size = s.size;
    let lens = || -> Vec<Len> { val.split_whitespace().filter_map(|x| parse_len(x, size)).collect() };
    match prop {
        Prop::Display => {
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
        Prop::Width => s.width = parse_len(val, size).unwrap_or(s.width),
        // `gap: row column` or `gap: both`; only the column gap matters in a single flex row. `normal` is 0.
        Prop::Gap | Prop::ColumnGap => {
            let v = if prop == Prop::Gap { val.split_whitespace().last().unwrap_or("") } else { val };
            s.gap = match v {
                "normal" => Len::Px(0.0),
                _ => match parse_len(v, size) {
                    Some(Len::Px(x)) => Len::Px(x.max(0.0)),
                    Some(Len::Pct(x)) => Len::Pct(x.max(0.0)),
                    _ => s.gap,
                },
            };
        }
        Prop::Height => s.height = parse_len(val, size).unwrap_or(s.height),
        Prop::Margin => {
            if let Some(m) = four(&lens()) {
                s.margin = m;
            }
        }
        Prop::MarginTop => s.margin[0] = parse_len(val, size).unwrap_or(s.margin[0]),
        Prop::MarginRight => s.margin[1] = parse_len(val, size).unwrap_or(s.margin[1]),
        Prop::MarginBottom => s.margin[2] = parse_len(val, size).unwrap_or(s.margin[2]),
        Prop::MarginLeft => s.margin[3] = parse_len(val, size).unwrap_or(s.margin[3]),
        Prop::Padding => {
            let px: Vec<f32> = lens().iter().map(|l| l.or_zero(0.0)).collect();
            if let Some(p) = four(&px) {
                s.padding = p;
            }
        }
        Prop::PaddingTop => s.padding[0] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        Prop::PaddingRight => s.padding[1] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        Prop::PaddingBottom => s.padding[2] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        Prop::PaddingLeft => s.padding[3] = parse_len(val, size).map_or(0.0, |l| l.or_zero(0.0)),
        Prop::BorderStyle => {
            // one to four styles, top right bottom left like margin; a side is drawn unless it is none or hidden
            // (every other style is drawn solid). An unknown keyword drops the whole declaration.
            let on: Option<Vec<bool>> = split_values(val)
                .into_iter()
                .map(|t| match t {
                    "none" | "hidden" => Some(false),
                    "solid" | "dashed" | "dotted" | "double" | "groove" | "ridge" | "inset" | "outset" => Some(true),
                    _ => None,
                })
                .collect();
            if let Some(on) = on.as_deref().and_then(four) {
                for i in 0..4 {
                    s.border[i] = on[i] && s.border_width[i] > 0.0;
                }
            }
        }
        Prop::BorderWidth => {
            let w: Vec<f32> = split_values(val).into_iter().filter_map(|t| border_width(t, size)).collect();
            if let Some(w) = four(&w) {
                s.border_width = w;
                for i in 0..4 {
                    if w[i] == 0.0 {
                        s.border[i] = false;
                    }
                }
            }
        }
        Prop::BorderColor => {
            let c: Vec<Rgb> = split_values(val)
                .into_iter()
                .filter_map(parse_color)
                .map(|c| c.unwrap_or(Rgb(255, 255, 255)))
                .collect();
            if let Some(c) = four(&c) {
                s.border_color = c;
            }
        }
        Prop::BorderTopColor | Prop::BorderRightColor | Prop::BorderBottomColor | Prop::BorderLeftColor => {
            let i = ["top", "right", "bottom", "left"].iter().position(|d| prop.name().contains(d)).unwrap_or(0);
            if let Some(Some(c)) = parse_color(val) {
                s.border_color[i] = c;
            }
        }
        Prop::BorderTopWidth | Prop::BorderRightWidth | Prop::BorderBottomWidth | Prop::BorderLeftWidth => {
            let i = ["top", "right", "bottom", "left"].iter().position(|d| prop.name().contains(d)).unwrap_or(0);
            if let Some(w) = border_width(val, size) {
                s.border_width[i] = w;
                if w == 0.0 {
                    s.border[i] = false;
                }
            }
        }
        Prop::Color => {
            if let Some(Some(c)) = parse_color(val) {
                s.color = c;
            }
        }
        Prop::BackgroundColor => s.background = parse_color(val).unwrap_or(s.background),
        Prop::Background => {
            if val == "none" {
                s.background = None;
            } else if let Some(c) = split_values(val).into_iter().find_map(parse_color) {
                s.background = c;
            }
        }
        Prop::VerticalAlign => {
            s.valign = match val {
                "top" | "text-top" => VAlign::Top,
                "bottom" | "text-bottom" => VAlign::Bottom,
                "middle" => VAlign::Middle,
                _ => s.valign,
            }
        }
        Prop::LineHeight => {
            s.line_height = match val {
                "normal" => LineHeight::Normal,
                _ => match val.parse::<f32>() {
                    Ok(f) if f.is_finite() && f >= 0.0 => LineHeight::Factor(f.min(100.0)),
                    _ => match parse_len(val, size) {
                        Some(Len::Px(v)) if v >= 0.0 => LineHeight::Px(v.min(MAX_FONT * 100.0)),
                        Some(Len::Pct(p)) if p >= 0.0 => LineHeight::Px(size * p / 100.0),
                        _ => s.line_height,
                    },
                },
            }
        }
        Prop::WhiteSpace => s.nowrap = matches!(val, "nowrap" | "pre"),
        Prop::TextTransform => {
            s.transform = match val {
                "uppercase" => Transform::Upper,
                "lowercase" => Transform::Lower,
                "capitalize" => Transform::Capitalize,
                "none" => Transform::None,
                _ => s.transform,
            }
        }
        Prop::TextDecoration | Prop::TextDecorationLine => {
            if val.contains("underline") {
                s.underline = true;
            } else if val.contains("none") {
                s.underline = false;
            }
        }
        Prop::ListStyleType | Prop::ListStyle => {
            for t in val.split_whitespace() {
                s.list_style = match t {
                    "none" => ListStyle::None,
                    "disc" => ListStyle::Disc,
                    "circle" => ListStyle::Circle,
                    "square" => ListStyle::Square,
                    "decimal" => ListStyle::Decimal,
                    "lower-alpha" | "lower-latin" => ListStyle::LowerAlpha,
                    "upper-alpha" | "upper-latin" => ListStyle::UpperAlpha,
                    "lower-roman" => ListStyle::LowerRoman,
                    "upper-roman" => ListStyle::UpperRoman,
                    _ => continue,
                };
            }
        }
        Prop::PageBreakBefore | Prop::BreakBefore => {
            s.break_before = matches!(val, "always" | "page" | "left" | "right")
        }
        Prop::PageBreakAfter | Prop::BreakAfter => s.break_after = matches!(val, "always" | "page" | "left" | "right"),
        Prop::TextAlign => {
            s.align = match val {
                "right" | "end" => Align::Right,
                "center" => Align::Center,
                "left" | "start" | "justify" => Align::Left,
                _ => s.align,
            }
        }
        Prop::FontWeight => s.bold = val == "bold" || val == "bolder" || val.parse::<u32>().is_ok_and(|w| w >= 600),
        Prop::FontSize => {
            if let Some(Len::Px(v)) = parse_len(val, size) {
                s.size = v.clamp(0.0, MAX_FONT);
            } else if let Some(Len::Pct(p)) = parse_len(val, size) {
                s.size = (size * p / 100.0).clamp(0.0, MAX_FONT);
            }
        }
        Prop::PageBreakInside | Prop::BreakInside => s.avoid_break = val.starts_with("avoid"),
        Prop::Float => s.bfc = matches!(val, "left" | "right"),
        Prop::Overflow | Prop::OverflowY => s.bfc = !matches!(val, "visible" | ""),
        // border shorthands are handled by apply()
        Prop::Border | Prop::BorderTop | Prop::BorderRight | Prop::BorderBottom | Prop::BorderLeft => {}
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
        "span" | "i" | "em" | "small" | "font" | "label" | "sup" | "sub" | "img" | "br" | "code" | "abbr" | "cite"
        | "mark" | "q" | "s" | "time" | "var" | "kbd" | "samp" | "bdi" | "bdo" | "data" => s.display = Display::Inline,
        "a" => s.display = Display::Inline,
        "u" | "ins" => {
            s.display = Display::Inline;
            s.underline = true;
        }
        "ul" | "ol" | "menu" => {
            s.margin = [Len::Px(s.size), Len::Px(0.0), Len::Px(s.size), Len::Px(0.0)];
            s.padding[3] = 40.0;
            s.list_style = if tag == "ol" { ListStyle::Decimal } else { ListStyle::Disc };
        }
        "hr" => {
            s.margin = [Len::Px(8.0), Len::Auto, Len::Px(8.0), Len::Auto];
            s.border = [true, false, true, false];
            s.border_color = [Rgb(170, 170, 170); 4];
        }
        "blockquote" => s.margin = [Len::Px(s.size), Len::Px(40.0), Len::Px(s.size), Len::Px(40.0)],
        "dd" => s.margin[3] = Len::Px(40.0),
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

#[cfg(test)]
mod tests {
    use super::*;

    /// The style a declaration list gives an element whose parent has the root style.
    fn styled(decls: &str) -> Style {
        let mut s = Style::root().inherit();
        for d in parse_decls(decls) {
            apply(&mut s, &d);
        }
        s
    }

    fn el<'a>(tag: &'a str, id: &'a str, class: &'a str) -> ElemInfo<'a> {
        ElemInfo { tag, id: id.into(), class: class.into(), first: false, last: false }
    }

    #[test]
    fn every_property_name_round_trips() {
        let names = [
            "display",
            "width",
            "height",
            "margin",
            "margin-top",
            "margin-right",
            "margin-bottom",
            "margin-left",
            "padding",
            "padding-top",
            "padding-right",
            "padding-bottom",
            "padding-left",
            "border",
            "border-top",
            "border-right",
            "border-bottom",
            "border-left",
            "border-style",
            "border-width",
            "border-color",
            "border-top-color",
            "border-right-color",
            "border-bottom-color",
            "border-left-color",
            "border-top-width",
            "border-right-width",
            "border-bottom-width",
            "border-left-width",
            "color",
            "background-color",
            "background",
            "vertical-align",
            "line-height",
            "white-space",
            "text-transform",
            "text-decoration",
            "text-decoration-line",
            "list-style-type",
            "list-style",
            "page-break-before",
            "break-before",
            "page-break-after",
            "break-after",
            "text-align",
            "font-weight",
            "font-size",
            "page-break-inside",
            "break-inside",
            "float",
            "overflow",
            "overflow-y",
            "gap",
            "column-gap",
        ];
        for n in names {
            let p = Prop::from_name(n).unwrap_or_else(|| panic!("{n} is not known"));
            assert_eq!(p.name(), n);
        }
        assert_eq!(Prop::from_name("font-family"), None);
        // unknown properties and declarations without a colon are dropped
        assert!(parse_decls("font-family: serif; nonsense; color red").is_empty());
    }

    #[test]
    fn lengths_in_every_unit() {
        let p = |v: &str| parse_len(v, 20.0);
        assert_eq!(p("auto"), Some(Len::Auto));
        assert_eq!(p("10px"), Some(Len::Px(10.0)));
        assert_eq!(p("50%"), Some(Len::Pct(50.0)));
        assert_eq!(p("2rem"), Some(Len::Px(32.0)));
        assert_eq!(p("2em"), Some(Len::Px(40.0)));
        assert_eq!(p("12pt"), Some(Len::Px(16.0)));
        assert_eq!(p("25.4mm"), Some(Len::Px(96.0)));
        assert_eq!(p(" 7 "), Some(Len::Px(7.0)));
        assert_eq!(p("NaNpx"), None);
        assert_eq!(p("infpx"), None);
        assert_eq!(p("wide"), None);
        // clamped either way
        assert_eq!(p("1e9px"), Some(Len::Px(MAX_LEN)));
        assert_eq!(p("-1e9px"), Some(Len::Px(-MAX_LEN)));
        assert_eq!(p("5000%"), Some(Len::Pct(1000.0)));
        assert_eq!(Len::Pct(50.0).resolve(300.0), Some(150.0));
        assert_eq!(Len::Auto.or_zero(300.0), 0.0);
    }

    #[test]
    fn colours_in_every_notation() {
        assert_eq!(parse_color("#f00"), Some(Some(Rgb(255, 0, 0))));
        assert_eq!(parse_color("#0f08"), Some(Some(Rgb(0, 255, 0))));
        assert_eq!(parse_color("#0f00"), Some(None));
        assert_eq!(parse_color("#102030"), Some(Some(Rgb(16, 32, 48))));
        assert_eq!(parse_color("#10203080"), Some(Some(Rgb(16, 32, 48))));
        assert_eq!(parse_color("#10203000"), Some(None));
        assert_eq!(parse_color("#12345"), None);
        assert_eq!(parse_color("#ggg"), None);
        assert_eq!(parse_color("rgb(1, 2, 3)"), Some(Some(Rgb(1, 2, 3))));
        assert_eq!(parse_color("rgb(100% 0% 50%)"), Some(Some(Rgb(255, 0, 128))));
        assert_eq!(parse_color("rgb(300, -5, 0)"), Some(Some(Rgb(255, 0, 0))));
        assert_eq!(parse_color("rgba(1, 2, 3, 0.5)"), Some(Some(Rgb(1, 2, 3))));
        assert_eq!(parse_color("rgba(1, 2, 3, 0)"), Some(None));
        assert_eq!(parse_color("rgb(1 2 3 / 0%)"), Some(None));
        assert_eq!(parse_color("rgb(1 2 3 / 40%)"), Some(Some(Rgb(1, 2, 3))));
        assert_eq!(parse_color("rgba(1, 2, 3, x)"), None);
        assert_eq!(parse_color("rgba(1, 2, 3, x%)"), None);
        assert_eq!(parse_color("rgb(1, 2)"), None);
        assert_eq!(parse_color("rgb(a, 2, 3)"), None);
        assert_eq!(parse_color("rgb(a%, 2, 3)"), None);
        assert_eq!(parse_color("rgb(inf, 2, 3)"), None);
        assert_eq!(parse_color("transparent"), Some(None));
        assert_eq!(parse_color("grey"), parse_color("gray"));
        assert_eq!(parse_color("cyan"), Some(Some(Rgb(0, 255, 255))));
        assert_eq!(parse_color("chartreuse"), None);
    }

    #[test]
    fn values_split_outside_parentheses() {
        assert_eq!(split_values("1px  solid rgb(0, 0, 0) "), vec!["1px", "solid", "rgb(0, 0, 0)"]);
        assert!(split_values("   ").is_empty());
    }

    #[test]
    fn border_shorthands() {
        let s = styled("border: 2px dashed red");
        assert_eq!(s.border, [true; 4]);
        assert_eq!(s.border_width, [2.0; 4]);
        assert_eq!(s.border_color, [Rgb(255, 0, 0); 4]);
        // no colour: the text colour; no width: 1px
        let s = styled("color: blue; border-top: solid");
        assert_eq!(s.border, [true, false, false, false]);
        assert_eq!((s.border_width[0], s.border_color[0]), (1.0, Rgb(0, 0, 255)));
        let s = styled("border-right: thick solid; border-bottom: medium solid; border-left: thin solid");
        assert_eq!(s.border, [false, true, true, true]);
        assert_eq!(s.border_width, [1.0, 5.0, 3.0, 1.0]);
        // widths depending on the font size are worked out when applied
        let s = styled("font-size: 10px; border: 0.5em solid");
        assert_eq!(s.border_width, [5.0; 4]);
        // off: none, hidden, 0, a 0 width, a transparent colour
        for off in ["none", "hidden solid", "0", "0px solid", "solid 0", "1px solid transparent", ""] {
            assert_eq!(styled(&format!("border: {off}")).border, [false; 4], "{off}");
        }
        // capped widths
        assert_eq!(styled("border: 1000px solid").border_width, [100.0; 4]);
        assert_eq!(styled("border: -3px solid").border_width, [0.0; 4]);
        assert_eq!(border_width("50%", 16.0), None);
    }

    #[test]
    fn border_longhands() {
        let s = styled("border-style: solid none dotted");
        assert_eq!(s.border, [true, false, true, false]);
        // an unknown keyword drops the whole declaration
        assert_eq!(styled("border-style: solid wavy").border, [false; 4]);
        let s = styled("border-style: solid; border-width: 2px 0 thick");
        assert_eq!(s.border_width, [2.0, 0.0, 5.0, 0.0]);
        assert_eq!(s.border, [true, false, true, false]);
        // a zero width turns the side off even when the style comes after
        assert_eq!(styled("border-width: 0 1px; border-style: solid").border, [false, true, false, true]);
        assert_eq!(styled("border-width: wide").border_width, [1.0; 4]);
        let s = styled("border-color: red green blue white");
        assert_eq!(s.border_color, [Rgb(255, 0, 0), Rgb(0, 128, 0), Rgb(0, 0, 255), Rgb(255, 255, 255)]);
        // transparent is drawn as white
        assert_eq!(styled("border-color: transparent").border_color, [Rgb(255, 255, 255); 4]);
        let s = styled("border-left-color: red; border-bottom-color: #00f; border-top-color: nope");
        assert_eq!(s.border_color, [Rgb::BLACK, Rgb::BLACK, Rgb(0, 0, 255), Rgb(255, 0, 0)]);
        let s = styled("border: solid; border-right-width: 4px; border-top-width: 0; border-left-width: bad");
        assert_eq!(s.border_width, [0.0, 4.0, 1.0, 1.0]);
        assert_eq!(s.border, [false, true, true, true]);
    }

    #[test]
    fn box_properties() {
        let s = styled("margin: 1px 2px 3px; padding: 4px 5px");
        assert_eq!(s.margin, [Len::Px(1.0), Len::Px(2.0), Len::Px(3.0), Len::Px(2.0)]);
        assert_eq!(s.padding, [4.0, 5.0, 4.0, 5.0]);
        let s = styled("margin: 1px 2px 3px 4px 5px; padding: 1px 2px 3px 4px");
        assert_eq!(s.margin, [Len::Px(1.0), Len::Px(2.0), Len::Px(3.0), Len::Px(4.0)]);
        assert_eq!(s.padding, [1.0, 2.0, 3.0, 4.0]);
        // nothing usable: unchanged
        assert_eq!(styled("margin: x; padding: y").padding, [0.0; 4]);
        let s = styled("margin-top: 1px; margin-right: auto; margin-bottom: 10%; margin-left: 2em");
        assert_eq!(s.margin, [Len::Px(1.0), Len::Auto, Len::Pct(10.0), Len::Px(32.0)]);
        let s = styled("padding-top: 1px; padding-right: 2px; padding-bottom: 3px; padding-left: 4px");
        assert_eq!(s.padding, [1.0, 2.0, 3.0, 4.0]);
        // percentages and junk give no padding
        assert_eq!(styled("padding-left: 10%; padding-top: junk").padding, [0.0; 4]);
        let s = styled("width: 50%; height: 2em");
        assert_eq!((s.width, s.height), (Len::Pct(50.0), Len::Px(32.0)));
        assert_eq!(styled("width: junk").width, Len::Auto);
    }

    #[test]
    fn display_and_flow_properties() {
        let d = |v: &str| styled(&format!("display: {v}")).display;
        assert_eq!(d("none"), Display::None);
        assert_eq!(d("inline-block"), Display::Inline);
        assert_eq!(d("-webkit-box"), Display::Flex);
        assert_eq!(d("table"), Display::Table);
        assert_eq!(d("table-row"), Display::Row);
        assert_eq!(d("table-cell"), Display::Cell);
        assert_eq!(d("list-item"), Display::Block);
        assert_eq!(d("grid"), Display::Block);
        assert!(styled("float: left").bfc);
        assert!(!styled("float: none").bfc);
        assert!(styled("overflow: hidden").bfc);
        assert!(styled("overflow-y: auto").bfc);
        assert!(!styled("overflow: visible").bfc);
        assert!(styled("page-break-inside: avoid").avoid_break);
        assert!(styled("break-inside: avoid-page").avoid_break);
        assert!(styled("break-before: page").break_before);
        assert!(!styled("page-break-before: auto").break_before);
        assert!(styled("page-break-after: always").break_after);
        assert!(styled("break-after: left").break_after);
        let g = |v: &str| styled(v).gap;
        assert_eq!(g("gap: 10px 20px"), Len::Px(20.0));
        assert_eq!(g("gap: normal"), Len::Px(0.0));
        assert_eq!(g("column-gap: 5%"), Len::Pct(5.0));
        assert_eq!(g("column-gap: -5%"), Len::Pct(0.0));
        assert_eq!(g("column-gap: -5px"), Len::Px(0.0));
        assert_eq!(g("gap: 4px; gap: auto"), Len::Px(4.0));
    }

    #[test]
    fn text_properties() {
        let s = styled("color: red; color: nonsense; color: transparent");
        assert_eq!(s.color, Rgb(255, 0, 0));
        assert_eq!(styled("background-color: #eee").background, Some(Rgb(238, 238, 238)));
        assert_eq!(styled("background-color: #eee; background-color: bad").background, Some(Rgb(238, 238, 238)));
        assert_eq!(styled("background: url(x.png) no-repeat #abc").background, Some(Rgb(170, 187, 204)));
        assert_eq!(styled("background: red; background: none").background, None);
        assert_eq!(styled("background: red; background: transparent").background, None);
        assert_eq!(styled("background: red; background: url(x.png)").background, Some(Rgb(255, 0, 0)));
        let v = |v: &str| styled(&format!("vertical-align: {v}")).valign;
        assert_eq!(v("text-top"), VAlign::Top);
        assert_eq!(v("bottom"), VAlign::Bottom);
        assert_eq!(v("middle"), VAlign::Middle);
        assert_eq!(v("baseline"), VAlign::Middle);
        let lh = |v: &str| styled(&format!("font-size: 20px; line-height: {v}")).line_height;
        assert_eq!(lh("normal"), LineHeight::Normal);
        assert_eq!(lh("1.5"), LineHeight::Factor(1.5));
        assert_eq!(lh("500"), LineHeight::Factor(100.0));
        assert_eq!(lh("30px"), LineHeight::Px(30.0));
        assert_eq!(lh("150%"), LineHeight::Px(30.0));
        assert_eq!(lh("-2"), LineHeight::Normal);
        assert_eq!(lh("-2px"), LineHeight::Normal);
        let s = styled("line-height: 2");
        assert_eq!(s.line_px(10.0), Some(20.0));
        assert_eq!(styled("line-height: 7px").line_px(10.0), Some(7.0));
        assert_eq!(styled("").line_px(10.0), None);
        assert!(styled("white-space: pre").nowrap);
        assert!(!styled("white-space: nowrap; white-space: normal").nowrap);
        let t = |v: &str| styled(&format!("text-transform: uppercase; text-transform: {v}")).transform;
        assert_eq!(t("lowercase"), Transform::Lower);
        assert_eq!(t("capitalize"), Transform::Capitalize);
        assert_eq!(t("none"), Transform::None);
        assert_eq!(t("full-width"), Transform::Upper);
        assert!(styled("text-decoration-line: underline").underline);
        assert!(!styled("text-decoration: underline; text-decoration: none").underline);
        assert!(styled("text-decoration: underline; text-decoration: overline").underline);
        let a = |v: &str| styled(&format!("text-align: center; text-align: {v}")).align;
        assert_eq!(a("end"), Align::Right);
        assert_eq!(a("justify"), Align::Left);
        assert_eq!(a("start"), Align::Left);
        assert_eq!(a("inherit"), Align::Center);
        assert!(styled("font-weight: bolder").bold);
        assert!(styled("font-weight: 700").bold);
        assert!(!styled("font-weight: 500").bold);
        assert_eq!(styled("font-size: 150%").size, 24.0);
        assert_eq!(styled("font-size: 2em").size, 32.0);
        assert_eq!(styled("font-size: 99999px").size, MAX_FONT);
        assert_eq!(styled("font-size: auto").size, 16.0);
    }

    #[test]
    fn list_styles() {
        let l = |v: &str| styled(&format!("list-style: {v}")).list_style;
        assert_eq!(l("none"), ListStyle::None);
        assert_eq!(l("circle inside"), ListStyle::Circle);
        assert_eq!(l("square"), ListStyle::Square);
        assert_eq!(l("decimal"), ListStyle::Decimal);
        assert_eq!(l("lower-latin"), ListStyle::LowerAlpha);
        assert_eq!(l("upper-alpha"), ListStyle::UpperAlpha);
        assert_eq!(l("lower-roman"), ListStyle::LowerRoman);
        assert_eq!(l("outside upper-roman"), ListStyle::UpperRoman);
        assert_eq!(styled("list-style-type: square; list-style-type: georgian").list_style, ListStyle::Square);
        assert_eq!(l("disc"), ListStyle::Disc);
    }

    #[test]
    fn user_agent_defaults() {
        let ua = |tag: &str| {
            let mut s = Style::root().inherit();
            ua_defaults(tag, &mut s);
            s
        };
        assert_eq!(ua("noscript").display, Display::None);
        assert!(ua("strong").bold && ua("strong").display == Display::Inline);
        assert!(ua("ins").underline);
        assert_eq!(ua("kbd").display, Display::Inline);
        assert_eq!(ua("a").display, Display::Inline);
        assert_eq!(ua("ol").list_style, ListStyle::Decimal);
        assert_eq!(ua("menu").padding[3], 40.0);
        let hr = ua("hr");
        assert_eq!(hr.border, [true, false, true, false]);
        assert_eq!(hr.margin[1], Len::Auto);
        assert_eq!(ua("blockquote").margin[3], Len::Px(40.0));
        assert_eq!(ua("dd").margin[3], Len::Px(40.0));
        assert_eq!(ua("body").margin, [Len::Px(8.0); 4]);
        for (tag, size) in [("h1", 32.0), ("h2", 24.0), ("h3", 18.72), ("h4", 16.0), ("h5", 13.28), ("h6", 10.72)] {
            let s = ua(tag);
            assert!((s.size - size).abs() < 0.01 && s.bold, "{tag}: {}", s.size);
        }
        assert_eq!(ua("tfoot").display, Display::RowGroup);
        assert_eq!(ua("tr").display, Display::Row);
        let th = ua("th");
        assert!(th.bold && th.align == Align::Center && th.display == Display::Cell);
        assert_eq!(ua("td").padding, [1.0; 4]);
        assert_eq!(ua("section").display, Display::Block);
    }

    #[test]
    fn selectors_match_and_order_by_specificity() {
        let mut sheet = Stylesheet::default();
        sheet.add(
            "/* a comment */ @media print { p { color: red } }
             #main p.note { color: #010101 }
             p.note { color: #020202; font-weight: bold }
             div p { color: #030303 }
             p { color: #040404 }
             *.x:first-child { width: 10px }
             li:last-child { height: 5px }
             p:hover { color: #050505 }
             p::before { color: #060606 }
             , { color: #070707 }
             /* unterminated comment",
        );
        let mut s = Style::root().inherit();
        let main = el("div", "main", "");
        sheet.apply(&mut s, &el("p", "", "note big"), &[el("body", "", ""), main.clone()]);
        assert_eq!(s.color, Rgb(1, 1, 1));
        assert!(s.bold);
        // the id rule needs the ancestor: without it, the class rule wins
        let mut s = Style::root().inherit();
        sheet.apply(&mut s, &el("p", "", "note"), &[el("div", "other", "")]);
        assert_eq!(s.color, Rgb(2, 2, 2));
        let mut s = Style::root().inherit();
        sheet.apply(&mut s, &el("p", "", ""), &[el("div", "", "")]);
        assert_eq!(s.color, Rgb(3, 3, 3));
        let mut s = Style::root().inherit();
        sheet.apply(&mut s, &el("p", "", ""), &[]);
        assert_eq!(s.color, Rgb(4, 4, 4));
        // :first-child and :last-child, on any tag and on one tag
        assert!(sheet.needs_position("li") && sheet.needs_position("span"));
        let mut s = Style::root().inherit();
        sheet.apply(&mut s, &ElemInfo { first: true, last: true, ..el("li", "", "x") }, &[]);
        assert_eq!((s.width, s.height), (Len::Px(10.0), Len::Px(5.0)));
        let mut s = Style::root().inherit();
        sheet.apply(&mut s, &el("li", "", "x"), &[]);
        assert_eq!((s.width, s.height), (Len::Auto, Len::Auto));

        let mut sheet = Stylesheet::default();
        sheet.add("p { color: red }");
        assert!(!sheet.needs_position("p"));
    }

    #[test]
    fn rule_count_is_capped() {
        let mut sheet = Stylesheet::default();
        let css: String = (0..MAX_RULES + 10).map(|i| format!(".c{i} {{ color: red }}")).collect();
        sheet.add(&css);
        assert_eq!(sheet.rules.len(), MAX_RULES);
        let mut s = Style::root().inherit();
        sheet.apply(&mut s, &el("p", "", &format!("c{}", MAX_RULES + 5)), &[]);
        assert_eq!(s.color, Rgb::BLACK);
    }

    #[test]
    fn decorated_and_inherited() {
        assert!(!styled("").decorated());
        assert!(styled("background: red").decorated());
        assert!(styled("border-left: 1px solid").decorated());
        let parent = styled("color: red; font-weight: bold; background: blue; margin: 4px; text-align: right");
        let child = parent.inherit();
        assert_eq!((child.color, child.bold, child.align), (Rgb(255, 0, 0), true, Align::Right));
        assert_eq!((child.background, child.margin[0]), (None, Len::Px(0.0)));
        // !important is accepted and ignored
        assert_eq!(styled("color: red !important").color, Rgb(255, 0, 0));
        assert_eq!(Decl::new(Prop::Color, "red").val, "red");
    }

    #[test]
    fn page_rules_and_margin_box_content() {
        let mut sheet = Stylesheet::default();
        sheet.add(
            "@media print { p { color: red } }
             @PAGE { size: A4; @Bottom-Center { content: 'Page ' counter(page) ' of ' counter(pages, upper-roman);
                     font-size: 10px; font-weight: bold; color: #ff0000; width: 5px }
                     @top-left { content: \"a\\\"b\\A c\" counter(chapter) url(x) } @nonsense { content: 'n' } }
             @page :first { @bottom-center { content: normal } @top-left { color: #00ff00 } }
             @page :left { @top-right { content: 'left' } }
             p { color: #0000ff }",
        );
        let b = sheet.page.get(4, false).unwrap();
        assert_eq!(
            b.content,
            [
                Piece::Text("Page ".into()),
                Piece::Page(ListStyle::Decimal),
                Piece::Text(" of ".into()),
                Piece::Pages(ListStyle::UpperRoman)
            ]
        );
        assert_eq!((b.size, b.bold, b.color), (10.0, true, Rgb(255, 0, 0)));
        assert_eq!(sheet.page.get(4, true), None);
        assert_eq!(sheet.page.get(0, false).unwrap().content, [Piece::Text("a\"b  c".into())]);
        assert_eq!(sheet.page.get(0, true).unwrap().color, Rgb(0, 255, 0));
        assert!((1..4).all(|i| sheet.page.get(i, false).is_none() && sheet.page.get(i, true).is_none()));
        assert!(!sheet.page.is_empty());
        let mut st = Style::root();
        sheet.apply(&mut st, &ElemInfo { tag: "p", ..ElemInfo::default() }, &[]);
        assert_eq!(st.color, Rgb(0, 0, 255));

        // limits: pieces and characters per box, rules per document
        let long =
            format!("@page {{ @top-left {{ content: '{}' {} }} }}", "x".repeat(5000), "counter(page) ".repeat(100));
        let mut sheet = Stylesheet::default();
        sheet.add(&long);
        let c = sheet.page.get(0, false).unwrap().content;
        assert_eq!(c.len(), MAX_CONTENT_PIECES);
        assert!(matches!(&c[0], Piece::Text(t) if t.len() == MAX_CONTENT_CHARS));
        let mut sheet = Stylesheet::default();
        sheet.add(&"@page { }".repeat(MAX_PAGE_RULES));
        sheet.add("@page { @top-left { content: 'late' } }");
        assert!(sheet.page.is_empty());
        assert!(Stylesheet::default().page.is_empty());
    }
}
