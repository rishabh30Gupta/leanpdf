// SPDX-FileCopyrightText: 2026 The leanpdf contributors
// SPDX-License-Identifier: MIT OR Apache-2.0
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
