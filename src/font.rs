//! Fonts: the PDF built-in Helvetica pair (nothing embedded, Windows-1252 text only), or a caller-supplied
//! TrueType pair (any script the font covers), embedded as a subset that keeps only the glyphs used.
//!
//! Text is stored already encoded for the font that draws it: WinAnsi bytes for Helvetica, 2-byte glyph IDs
//! (Identity-H) for TrueType. Glyph IDs are kept as they are in the font: the subset just empties the glyphs
//! that were not used, so pages can be written while layout is still running.

use crate::metrics::{BOLD, REGULAR};
use pdf_writer::types::{CidFontType, FontFlags, SystemInfo, UnicodeCmap};
use pdf_writer::{Filter, Finish, Name, Pdf, Rect, Ref, Str};

/// A TrueType font parsed once: metrics, a character map and the glyph data needed for the subset.
pub struct TrueType {
    data: Vec<u8>,
    ps_name: String,
    /// hhea ascender, descender (positive) and line gap, in em
    pub ascent: f32,
    pub descent: f32,
    pub line_gap: f32,
    bbox: [f32; 4],
    cap_height: f32,
    italic_angle: f32,
    /// Basic Multilingual Plane character -> glyph ID (0: not in the font)
    cmap: Vec<u16>,
    /// glyph ID -> advance width in em
    advance: Vec<f32>,
    /// glyph ID -> the first character drawn with it (for copy and paste), 0 when unused
    used: Vec<u32>,
}

/// Tables a PDF TrueType font program needs (cmap is not needed with Identity CID-to-glyph mapping).
const KEEP: [&[u8; 4]; 10] = [b"OS/2", b"cvt ", b"fpgm", b"glyf", b"head", b"hhea", b"hmtx", b"loca", b"maxp", b"prep"];
const MAX_FONT_BYTES: usize = 64 << 20;

impl TrueType {
    pub fn parse(data: Vec<u8>) -> Option<TrueType> {
        if data.len() > MAX_FONT_BYTES {
            return None;
        }
        let face = ttf_parser::Face::parse(&data, 0).ok()?;
        // TrueType outlines only (the subset below rewrites glyf/loca)
        face.raw_face().table(ttf_parser::Tag::from_bytes(b"glyf"))?;
        let upem = face.units_per_em() as f32;
        let hhea = face.tables().hhea;
        let n = face.number_of_glyphs() as usize;
        let mut cmap = vec![0u16; 0x10000];
        if let Some(table) = face.tables().cmap {
            for sub in table.subtables.into_iter().filter(|s| s.is_unicode()) {
                sub.codepoints(|cp| {
                    if cp <= 0xFFFF && cmap[cp as usize] == 0 {
                        if let Some(g) = sub.glyph_index(cp) {
                            if (g.0 as usize) < n {
                                cmap[cp as usize] = g.0;
                            }
                        }
                    }
                });
            }
        }
        let advance = (0..n as u16).map(|g| face.glyph_hor_advance(ttf_parser::GlyphId(g)).unwrap_or(0) as f32 / upem).collect();
        let b = face.global_bounding_box();
        let ps_name = face
            .names()
            .into_iter()
            .find(|n| n.name_id == ttf_parser::name_id::POST_SCRIPT_NAME)
            .and_then(|n| n.to_string())
            .unwrap_or_else(|| "Font".into())
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
            .take(60)
            .collect();
        Some(TrueType {
            ps_name,
            ascent: hhea.ascender as f32 / upem,
            descent: -(hhea.descender as f32) / upem,
            line_gap: hhea.line_gap as f32 / upem,
            bbox: [b.x_min as f32 / upem, b.y_min as f32 / upem, b.x_max as f32 / upem, b.y_max as f32 / upem],
            cap_height: face.capital_height().map(|h| h as f32 / upem).unwrap_or(hhea.ascender as f32 / upem),
            italic_angle: face.italic_angle(),
            cmap,
            advance,
            used: vec![0; n],
            data,
        })
    }

    fn glyph(&self, c: char) -> u16 {
        let c = match c {
            '\t' | '\n' | '\r' | '\u{a0}' => ' ',
            c => c,
        };
        if (c as u32) < 0x10000 { self.cmap[c as usize] } else { 0 }
    }

    fn encode(&mut self, s: &str, out: &mut Vec<u8>) {
        for c in s.chars() {
            let g = self.glyph(c);
            if self.used[g as usize] == 0 {
                self.used[g as usize] = c as u32;
            }
            out.extend_from_slice(&g.to_be_bytes());
        }
    }

    fn width(&self, text: &[u8]) -> f32 {
        text.as_chunks::<2>().0.iter().map(|g| self.advance.get(u16::from_be_bytes(*g) as usize).copied().unwrap_or(0.0)).sum()
    }

    /// The font program with every glyph not drawn (or needed by a drawn composite glyph) left empty.
    fn subset(&self) -> Option<Vec<u8>> {
        let face = ttf_parser::RawFace::parse(&self.data, 0).ok()?;
        let table = |t: &[u8; 4]| face.table(ttf_parser::Tag::from_bytes(t));
        let head = table(b"head")?;
        let (loca, glyf) = (table(b"loca")?, table(b"glyf")?);
        let n = self.used.len();
        let long = i16::from_be_bytes(*head.get(50..52)?.first_chunk()?) != 0;
        let offset = |g: usize| -> Option<usize> {
            if long {
                Some(u32::from_be_bytes(*loca.get(g * 4..g * 4 + 4)?.first_chunk()?) as usize)
            } else {
                Some(u16::from_be_bytes(*loca.get(g * 2..g * 2 + 2)?.first_chunk()?) as usize * 2)
            }
        };
        let glyph = |g: usize| -> &[u8] {
            match (offset(g), offset(g + 1)) {
                (Some(a), Some(b)) if a <= b => glyf.get(a..b).unwrap_or(&[]),
                _ => &[],
            }
        };
        // keep .notdef, every glyph used, and the components of kept composite glyphs
        let mut keep = vec![false; n];
        let mut todo: Vec<usize> = (0..n).filter(|&g| g == 0 || self.used[g] != 0).collect();
        while let Some(g) = todo.pop() {
            if g >= n || keep[g] {
                continue;
            }
            keep[g] = true;
            let d = glyph(g);
            if d.len() >= 10 && i16::from_be_bytes([d[0], d[1]]) < 0 {
                let mut p = 10;
                while p + 4 <= d.len() {
                    let flags = u16::from_be_bytes([d[p], d[p + 1]]);
                    todo.push(u16::from_be_bytes([d[p + 2], d[p + 3]]) as usize);
                    p += 4 + if flags & 1 != 0 { 4 } else { 2 };
                    p += if flags & 8 != 0 { 2 } else if flags & 0x40 != 0 { 4 } else if flags & 0x80 != 0 { 8 } else { 0 };
                    if flags & 0x20 == 0 {
                        break;
                    }
                }
            }
        }
        let mut new_glyf = Vec::new();
        let mut new_loca = Vec::with_capacity((n + 1) * 4);
        for (g, &k) in keep.iter().enumerate() {
            new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
            if k {
                new_glyf.extend_from_slice(glyph(g));
                while new_glyf.len() % 4 != 0 {
                    new_glyf.push(0);
                }
            }
        }
        new_loca.extend_from_slice(&(new_glyf.len() as u32).to_be_bytes());
        let mut new_head = head.to_vec();
        new_head[8..12].copy_from_slice(&[0; 4]); // checkSumAdjustment: not checked by PDF readers
        new_head[50..52].copy_from_slice(&1i16.to_be_bytes()); // long loca
        let mut tables: Vec<(&[u8; 4], Vec<u8>)> = Vec::new();
        for tag in KEEP {
            let data = match tag {
                b"glyf" => std::mem::take(&mut new_glyf),
                b"loca" => std::mem::take(&mut new_loca),
                b"head" => std::mem::take(&mut new_head),
                _ => match table(tag) {
                    Some(d) => d.to_vec(),
                    None => continue,
                },
            };
            tables.push((tag, data));
        }
        Some(sfnt(tables))
    }
}

/// Writes a TrueType file from (tag, data) tables, already in tag order.
fn sfnt(tables: Vec<(&[u8; 4], Vec<u8>)>) -> Vec<u8> {
    let num = tables.len() as u16;
    let pow = 1u16 << (15 - num.leading_zeros().min(15));
    let mut out = Vec::new();
    out.extend_from_slice(&0x0001_0000u32.to_be_bytes());
    out.extend_from_slice(&num.to_be_bytes());
    out.extend_from_slice(&(pow * 16).to_be_bytes());
    out.extend_from_slice(&(pow.trailing_zeros() as u16).to_be_bytes());
    out.extend_from_slice(&(num * 16 - pow * 16).to_be_bytes());
    let mut offset = 12 + 16 * tables.len();
    let mut body = Vec::new();
    for (tag, data) in &tables {
        let sum = data.chunks(4).fold(0u32, |s, c| {
            let mut w = [0u8; 4];
            w[..c.len()].copy_from_slice(c);
            s.wrapping_add(u32::from_be_bytes(w))
        });
        out.extend_from_slice(*tag);
        out.extend_from_slice(&sum.to_be_bytes());
        out.extend_from_slice(&(offset as u32).to_be_bytes());
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        body.extend_from_slice(data);
        while body.len() % 4 != 0 {
            body.push(0);
        }
        offset = 12 + 16 * tables.len() + body.len();
    }
    out.extend_from_slice(&body);
    out
}

pub enum Fonts {
    /// Helvetica and Helvetica-Bold, the PDF built-in fonts
    Builtin,
    TrueType { regular: Box<TrueType>, bold: Box<TrueType> },
}

/// Font sizes, line heights and borders snapped to whole device pixels the way WebKit-based renderers
/// (wkhtmltopdf) do at a zoom: `Some(zoom)`. `None` lays out with exact values.
#[derive(Clone, Copy)]
pub struct Snap(pub Option<f32>);

impl Snap {
    /// The size text of `size` CSS px is drawn and measured at.
    pub fn font_size(self, size: f32) -> f32 {
        match self.0 {
            Some(z) if size > 0.0 => (size * z).round().max(1.0) / z,
            _ => size,
        }
    }
    /// The width a 1px border takes up.
    pub fn border(self) -> f32 {
        match self.0 {
            Some(z) if z < 1.0 => 1.0 / z,
            _ => 1.0,
        }
    }
}

impl Fonts {
    pub fn encode(&mut self, s: &str, bold: bool, out: &mut Vec<u8>) {
        match self {
            Fonts::Builtin => crate::layout::to_winansi(s, out),
            Fonts::TrueType { regular, bold: b } => if bold { b } else { regular }.encode(s, out),
        }
    }

    /// Width in CSS px of encoded text at `size` px (already snapped).
    pub fn width(&self, text: &[u8], size: f32, bold: bool) -> f32 {
        match self {
            Fonts::Builtin => {
                let table = if bold { &BOLD } else { &REGULAR };
                text.iter().map(|&b| table[b as usize] as u32).sum::<u32>() as f32 * size / 1000.0
            }
            Fonts::TrueType { regular, bold: b } => if bold { b } else { regular }.width(text) * size,
        }
    }

    /// Width in CSS px of a space at `size` px.
    pub fn space_width(&self, size: f32, bold: bool) -> f32 {
        match self {
            Fonts::Builtin => (if bold { BOLD[32] } else { REGULAR[32] }) as f32 * size / 1000.0,
            Fonts::TrueType { regular, bold: b } => {
                let f = if bold { b } else { regular };
                f.advance.get(f.glyph(' ') as usize).copied().unwrap_or(0.0) * size
            }
        }
    }

    pub fn space(&mut self, bold: bool) -> Vec<u8> {
        let mut v = Vec::with_capacity(2);
        self.encode(" ", bold, &mut v);
        v
    }

    /// (line height, baseline from the top of the line) for text of `size` CSS px.
    pub fn line(&self, size: f32, snap: Snap) -> (f32, f32) {
        let (a, d, gap) = match self {
            Fonts::Builtin => (0.905, 0.212, 0.033),
            Fonts::TrueType { regular, .. } => (regular.ascent, regular.descent, regular.line_gap),
        };
        match snap.0 {
            Some(z) => {
                // WebKit on FreeType: the pixel size is rounded, then ascent and descent are each rounded up
                let px = (size * z).round().max(1.0);
                let (asc, desc, g) = ((a * px).ceil(), (d * px).ceil(), (gap * px).round());
                ((asc + desc + g) / z, (asc + (g / 2.0).floor()) / z)
            }
            None => (size * (a + d + gap), size * (a + gap / 2.0)),
        }
    }

    /// Writes the font objects for /F1 (regular) and /F2 (bold).
    pub fn write(&self, pdf: &mut Pdf, refs: [Ref; 2], alloc: &mut impl FnMut() -> Ref) {
        match self {
            Fonts::Builtin => {
                pdf.type1_font(refs[0]).base_font(Name(b"Helvetica")).encoding_predefined(Name(b"WinAnsiEncoding"));
                pdf.type1_font(refs[1]).base_font(Name(b"Helvetica-Bold")).encoding_predefined(Name(b"WinAnsiEncoding"));
            }
            Fonts::TrueType { regular, bold } => {
                for (i, (font, id)) in [(regular, refs[0]), (bold, refs[1])].into_iter().enumerate() {
                    write_truetype(pdf, font, id, i, alloc);
                }
            }
        }
    }
}

fn write_truetype(pdf: &mut Pdf, font: &TrueType, type0: Ref, index: usize, alloc: &mut impl FnMut() -> Ref) {
    let (cid, desc, file, cmap) = (alloc(), alloc(), alloc(), alloc());
    // subset fonts get a six-letter tag before their name
    let name = format!("{}+{}", ["LEANAA", "LEANAB"][index], font.ps_name);
    pdf.type0_font(type0)
        .base_font(Name(name.as_bytes()))
        .encoding_predefined(Name(b"Identity-H"))
        .descendant_font(cid)
        .to_unicode(cmap);
    let info = SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"Identity"), supplement: 0 };
    let mut c = pdf.cid_font(cid);
    c.subtype(CidFontType::Type2).base_font(Name(name.as_bytes())).system_info(info).font_descriptor(desc);
    c.default_width(0.0).cid_to_gid_map_predefined(Name(b"Identity"));
    {
        let mut w = c.widths();
        let mut g = 0;
        while g < font.used.len() {
            if font.used[g] == 0 && g != 0 {
                g += 1;
                continue;
            }
            let start = g;
            while g < font.used.len() && (font.used[g] != 0 || g == 0) {
                g += 1;
            }
            w.consecutive(start as u16, font.advance[start..g].iter().map(|a| a * 1000.0));
        }
    }
    c.finish();
    let s = 1000.0;
    pdf.font_descriptor(desc)
        .name(Name(name.as_bytes()))
        .flags(FontFlags::NON_SYMBOLIC)
        .bbox(Rect::new(font.bbox[0] * s, font.bbox[1] * s, font.bbox[2] * s, font.bbox[3] * s))
        .italic_angle(font.italic_angle)
        .ascent(font.ascent * s)
        .descent(-font.descent * s)
        .cap_height(font.cap_height * s)
        .stem_v(80.0)
        .font_file2(file);
    let program = font.subset().unwrap_or_default();
    let packed = miniz_oxide::deflate::compress_to_vec_zlib(&program, 6);
    pdf.stream(file, &packed).filter(Filter::FlateDecode).pair(Name(b"Length1"), program.len() as i32);
    let mut map = UnicodeCmap::new(Name(b"Custom"), SystemInfo { registry: Str(b"Adobe"), ordering: Str(b"UCS"), supplement: 0 });
    for (g, &c) in font.used.iter().enumerate() {
        if let (true, Some(ch)) = (c != 0, char::from_u32(c)) {
            map.pair(g as u16, ch);
        }
    }
    pdf.cmap(cmap, &map.finish());
}
