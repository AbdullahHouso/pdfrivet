//! A page's fonts: which characters their codes show, how wide they are, and
//! what the font is called.

use std::collections::{HashMap, HashSet};

use super::content::Operand;
use super::heights::Program;
use lopdf::{Dictionary, Document, Object};
use skrifa::raw::TableProvider;
use skrifa::{FontRef, GlyphId};

use crate::fonts::LoadedFont;

/// Stands for a letter (or letters) the file draws without saying which.
pub(super) const UNREADABLE: &str = "\u{FFFD}";

/// A font as the page's content uses it.
pub(super) struct PageFont {
    /// Its name in the file (`ABCDEF+TimesNewRomanPS-BoldMT`).
    pub raw_name: String,
    pub name: FontName,
    /// It has serifs (or is a book-style naskh), as far as the file says.
    pub serif: bool,
    /// Bytes per code: 1, or 2 for composite fonts.
    pub code_bytes: usize,
    /// Only some of the font's glyphs are in the file.
    pub subset: bool,
    /// How far letters reach above and below the baseline, in font sizes.
    pub ascent: f32,
    pub descent: f32,
    widths: HashMap<u32, f32>,
    default_width: f32,
    text: HashMap<u32, String>,
    /// Codes known to have a glyph with a shape, when that could be checked.
    drawn: Option<HashSet<u32>>,
    /// The font itself, when its glyphs can be looked up.
    program: Option<Program>,
}

/// A font's name taken apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct FontName {
    /// The family, spaced for reading ("Times New Roman"); `None` when the
    /// file's name says nothing ("F1", "CIDFont+F2").
    pub family: Option<String>,
    /// The name without the subset prefix, to look the exact face up.
    pub postscript: String,
    pub bold: bool,
    pub italic: bool,
}

impl PageFont {
    /// Reads a font; `Err` says why its text can't be edited.
    pub fn read(doc: &Document, dict: &Dictionary) -> Result<Self, &'static str> {
        let get =
            |d: &Dictionary, key: &[u8]| -> Option<Object> { d.get_deref(key, doc).ok().cloned() };
        let name_of = |d: &Dictionary, key: &[u8]| {
            get(d, key)
                .and_then(|o| o.as_name().ok().map(<[u8]>::to_vec))
                .unwrap_or_default()
        };
        let subtype = name_of(dict, b"Subtype");
        let composite = subtype == b"Type0";
        if subtype == b"Type3" {
            return Err("type 3 font");
        }
        // Which glyph id (CID) each code means, when they aren't the same.
        let mut cids: Option<HashMap<u32, u32>> = None;
        // Composite fonts keep their widths and description one level down.
        let inner = if composite {
            cids = match get(dict, b"Encoding") {
                Some(Object::Name(name)) if name == b"Identity-H" => None,
                Some(Object::Stream(cmap)) => Some(
                    cmap.get_plain_content()
                        .ok()
                        .and_then(|c| read_cmap(&c))
                        .ok_or("composite font with an unusual encoding")?,
                ),
                _ => return Err("composite font with a predefined encoding"),
            };
            let descendants = get(dict, b"DescendantFonts").ok_or("no descendant font")?;
            let first = descendants
                .as_array()
                .ok()
                .and_then(|a| a.first())
                .ok_or("no descendant font")?;
            doc.dereference(first)
                .ok()
                .and_then(|(_, o)| o.as_dict().ok())
                .ok_or("no descendant font")?
                .clone()
        } else {
            dict.clone()
        };
        let descriptor = get(&inner, b"FontDescriptor").and_then(|o| o.as_dict().ok().cloned());
        let number = |d: Option<&Dictionary>, key: &[u8]| {
            d.and_then(|d| get(d, key)).and_then(|o| o.as_float().ok())
        };
        let flags = number(descriptor.as_ref(), b"Flags").unwrap_or(0.0) as u32;

        let raw_name = String::from_utf8_lossy(&name_of(dict, b"BaseFont")).into_owned();
        let mut name = FontName::parse(&raw_name);
        name.bold |= flags & (1 << 18) != 0
            || number(descriptor.as_ref(), b"FontWeight").unwrap_or(0.0) >= 600.0;
        name.italic |= flags & (1 << 6) != 0;

        let mut widths = HashMap::new();
        let default_width;
        if composite {
            default_width = number(Some(&inner), b"DW").unwrap_or(1000.0);
            if let Some(Object::Array(items)) = get(&inner, b"W") {
                read_cid_widths(doc, &items, &mut widths);
            }
            if let Some(cids) = &cids {
                widths = cids
                    .iter()
                    .filter_map(|(&code, cid)| Some((code, *widths.get(cid)?)))
                    .collect();
            }
        } else {
            default_width = number(descriptor.as_ref(), b"MissingWidth").unwrap_or(0.0);
            let first = number(Some(dict), b"FirstChar").unwrap_or(0.0) as u32;
            if let Some(Object::Array(items)) = get(dict, b"Widths") {
                for (i, item) in items.iter().take(256).enumerate() {
                    if let Ok(w) = doc.dereference(item).and_then(|(_, o)| o.as_float()) {
                        widths.insert(first + i as u32, w);
                    }
                }
            }
        }

        let code_bytes = if composite { 2 } else { 1 };
        let mut text = HashMap::new();
        // A composite font without a map from codes to characters can't be read.
        if composite && get(dict, b"ToUnicode").is_none() {
            return Err("no map from codes to characters");
        }
        // The encoding first (simple fonts), then the font's own map over it.
        if !composite && let Ok(encoding) = dict.get_font_encoding(doc) {
            for code in 0..=0xFF {
                if let Ok(t) = encoding.bytes_to_string(&[code as u8]) {
                    text.insert(code, t);
                }
            }
        }
        if let Some(Object::Stream(map)) = get(dict, b"ToUnicode")
            && let Ok(map) = map.get_plain_content()
        {
            text.extend(read_to_unicode(&map));
        }
        // The standard fonts may leave their widths out: every reader knows them.
        if !composite && widths.is_empty() {
            let standard = standard_widths(&name).ok_or("no widths")?;
            for (&code, shown) in &text {
                if let Some(&w) = shown.chars().next().and_then(|c| standard.get(&c)) {
                    widths.insert(code, w);
                }
            }
        }
        // Some programs write "unknown" for shapes they can't name (ligatures).
        text.retain(|_, t| !t.is_empty() && !t.contains(['\u{FFFD}', '\0']));

        let stored = descriptor.as_ref().and_then(|d| {
            [b"FontFile2".as_slice(), b"FontFile3", b"FontFile"]
                .into_iter()
                .find_map(|key| get(d, key))
        });
        let drawn = (composite && cids.is_none() && name_of(&inner, b"Subtype") == b"CIDFontType2")
            .then(|| match (&stored, get(&inner, b"CIDToGIDMap")) {
                (_, Some(Object::Stream(_))) => None,
                (Some(Object::Stream(s)), _) => drawn_glyphs(&s.get_plain_content().ok()?),
                _ => None,
            })
            .flatten();

        let program = Program::read(doc, dict, &inner, cids.is_none());
        // Files get these wrong often enough to keep them within reason.
        let reach = |key: &[u8], usual: f32, least: f32, most: f32| {
            let found = number(descriptor.as_ref(), key).map_or(0.0, |n| n.abs() / 1000.0);
            if found == 0.0 { usual } else { found }.clamp(least, most)
        };
        let ascent = reach(b"Ascent", 0.9, 0.7, 1.2);
        let descent = reach(b"Descent", 0.25, 0.2, 0.6);

        Ok(Self {
            ascent,
            descent,
            subset: raw_name.as_bytes().get(6) == Some(&b'+'),
            raw_name,
            serif: flags & (1 << 1) != 0,
            name,
            code_bytes,
            widths,
            default_width,
            text,
            drawn,
            program,
        })
    }

    /// How far a code moves the pen, in thousandths of the font size.
    pub fn width(&self, code: u32) -> f32 {
        self.widths
            .get(&code)
            .copied()
            .unwrap_or(self.default_width)
    }

    /// The characters a code shows; [`UNREADABLE`] for a shape the file
    /// doesn't say the characters of.
    pub fn text(&self, code: u32) -> &str {
        match (self.text.get(&code), &self.drawn) {
            (Some(text), _) => text,
            (None, Some(drawn)) if !drawn.contains(&code) => "",
            (None, _) if self.width(code) == 0.0 => "",
            (None, _) => UNREADABLE,
        }
    }

    /// How much bigger `other` has to be written for `text` to look as tall as
    /// this font's letters. 1 if that can't be told.
    pub fn size_match(&self, other: &LoadedFont, text: &str) -> f32 {
        let program = self.program.as_ref();
        let found = program.and_then(|p| p.size_match(&self.text, other, text));
        found.unwrap_or(1.0).clamp(0.6, 1.6)
    }

    /// The codes that write `text` in this font, if it certainly has a glyph
    /// for every character (`seen`: codes the page already draws). Spaces the
    /// font lacks are `None`.
    pub fn encode(&self, text: &str, seen: &HashSet<u32>) -> Option<Vec<Option<u32>>> {
        let mut codes: HashMap<char, u32> = HashMap::new();
        for (&code, shown) in &self.text {
            let mut chars = shown.chars();
            let (Some(c), None) = (chars.next(), chars.next()) else {
                continue;
            };
            let sure = seen.contains(&code)
                || match &self.drawn {
                    Some(drawn) => c == ' ' || drawn.contains(&code),
                    // An embedded subset lists only what it was made with, but
                    // its encoding may promise more: go by the widths.
                    None => !self.subset || self.widths.get(&code).is_some_and(|&w| w > 0.0),
                };
            if !sure {
                continue;
            }
            // Prefer codes the page uses; then the lowest, so results repeat.
            let rank = |code: u32| (!seen.contains(&code), code);
            codes
                .entry(c)
                .and_modify(|best| {
                    if rank(code) < rank(*best) {
                        *best = code;
                    }
                })
                .or_insert(code);
        }
        text.chars()
            .map(|c| match codes.get(&c) {
                Some(&code) => Some(Some(code)),
                None if c == ' ' => Some(None),
                None => None,
            })
            .collect()
    }
}

/// The widths of a standard font (or a common name for one), by character.
fn standard_widths(name: &FontName) -> Option<HashMap<char, f32>> {
    const WIDTHS: &str = include_str!("standard_widths.txt");
    let family = name.family.as_deref()?;
    let column = match (family, name.bold, name.italic) {
        ("Courier" | "Courier New", ..) => None,
        ("Helvetica" | "Arial", bold, _) => Some(usize::from(bold)),
        ("Times" | "Times New Roman", bold, italic) => {
            Some(2 + usize::from(bold) + 2 * usize::from(italic))
        }
        _ => return None,
    };
    Some(
        WIDTHS
            .lines()
            .filter_map(|line| {
                let mut parts = line.split(' ');
                let c = char::from_u32(u32::from_str_radix(parts.next()?, 16).ok()?)?;
                let width = match column {
                    Some(column) => parts.nth(column)?.parse().ok()?,
                    None => 600.0,
                };
                Some((c, width))
            })
            .collect(),
    )
}

pub(super) fn code_to_bytes(code: u32, bytes: usize) -> Vec<u8> {
    match bytes {
        1 => vec![code as u8],
        _ => (code as u16).to_be_bytes().to_vec(),
    }
}

/// The glyphs of a TrueType program that have a shape, by index.
fn drawn_glyphs(program: &[u8]) -> Option<HashSet<u32>> {
    let font = FontRef::new(program).ok()?;
    let loca = font.loca(None).ok()?;
    let glyf = font.glyf().ok()?;
    let count = font.maxp().ok()?.num_glyphs();
    // `get_glyf` gives `None` for a glyph without an outline.
    Some(
        (0..u32::from(count))
            .filter(|&g| matches!(loca.get_glyf(GlyphId::new(g), &glyf), Ok(Some(_))))
            .collect(),
    )
}

/// Reads a `ToUnicode` map: the characters each code stands for. (lopdf's own
/// reader takes neighbouring codes with the same text for a range, and gets
/// the second one wrong: the two shapes of lam-alef, for one.)
fn read_to_unicode(cmap: &[u8]) -> HashMap<u32, String> {
    let code = |o: &Operand| match o {
        Operand::Text(t) if t.len() <= 4 => Some(t.iter().fold(0, |c, &b| c * 256 + u32::from(b))),
        _ => None,
    };
    let units = |o: &Operand| match o {
        Operand::Text(t) => Some(
            t.chunks(2)
                .map(|u| u.iter().fold(0, |c, &b| c * 256 + u16::from(b)))
                .collect::<Vec<u16>>(),
        ),
        _ => None,
    };
    let mut out = HashMap::new();
    for op in super::content::parse(cmap) {
        match op.name.as_slice() {
            b"endbfchar" => {
                for [from, to] in op.args.as_chunks::<2>().0 {
                    if let (Some(from), Some(to)) = (code(from), units(to)) {
                        out.insert(from, String::from_utf16_lossy(&to));
                    }
                }
            }
            b"endbfrange" => {
                for [first, last, to] in op.args.as_chunks::<3>().0 {
                    let (Some(first), Some(last)) = (code(first), code(last)) else {
                        continue;
                    };
                    let codes = first..=last.min(first.saturating_add(0xFFFF));
                    if let Operand::Array(each) = to {
                        for (code, to) in codes.zip(each) {
                            if let Some(to) = units(to) {
                                out.insert(code, String::from_utf16_lossy(&to));
                            }
                        }
                    } else if let Some(mut to) = units(to) {
                        for code in codes {
                            out.insert(code, String::from_utf16_lossy(&to));
                            if let Some(last) = to.last_mut() {
                                *last = last.wrapping_add(1);
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// Reads an embedded CMap from two-byte codes to CIDs. `None` when it uses
/// other code lengths or builds on another CMap.
fn read_cmap(cmap: &[u8]) -> Option<HashMap<u32, u32>> {
    let code = |o: &Operand| match o {
        Operand::Text(t) if t.len() == 2 => Some(u32::from(t[0]) * 256 + u32::from(t[1])),
        _ => None,
    };
    let cid = |o: &Operand| match o {
        Operand::Number(n) => Some(*n as u32),
        _ => None,
    };
    let mut out = HashMap::new();
    for op in super::content::parse(cmap) {
        match op.name.as_slice() {
            b"usecmap" => return None,
            b"endcodespacerange" => {
                op.args.iter().map(code).collect::<Option<Vec<_>>>()?;
            }
            b"endcidchar" => {
                for pair in op.args.as_chunks::<2>().0 {
                    out.insert(code(&pair[0])?, cid(&pair[1])?);
                }
            }
            b"endcidrange" => {
                for range in op.args.as_chunks::<3>().0 {
                    let (first, last) = (code(&range[0])?, code(&range[1])?);
                    let start = cid(&range[2])?;
                    out.extend((first..=last).map(|c| (c, start + (c - first))));
                }
            }
            _ => {}
        }
    }
    (!out.is_empty()).then_some(out)
}

/// Reads a composite font's `/W`: `first [w w w]` and `first last w`.
fn read_cid_widths(doc: &Document, items: &[Object], out: &mut HashMap<u32, f32>) {
    let at = |i: usize| {
        items
            .get(i)
            .and_then(|o| doc.dereference(o).ok())
            .map(|r| r.1)
    };
    let number = |i: usize| at(i).and_then(|o| o.as_float().ok());
    let mut i = 0;
    while let Some(first) = number(i) {
        let first = first as u32;
        if let Some(Object::Array(widths)) = at(i + 1) {
            for (n, w) in widths.iter().enumerate() {
                if let Ok(w) = doc.dereference(w).and_then(|(_, o)| o.as_float()) {
                    out.insert(first + n as u32, w);
                }
            }
            i += 2;
        } else if let (Some(last), Some(w)) = (number(i + 1), number(i + 2)) {
            for cid in first..=(last as u32).min(0xFFFF) {
                out.insert(cid, w);
            }
            i += 3;
        } else {
            break;
        }
    }
}

impl FontName {
    /// Takes a name from a PDF apart: `ABCDEF+TimesNewRomanPS-BoldMT` is
    /// Times New Roman, bold.
    pub fn parse(raw: &str) -> Self {
        let postscript = match raw.split_once('+') {
            Some((prefix, rest))
                if prefix.len() == 6 && prefix.bytes().all(|b| b.is_ascii_uppercase()) =>
            {
                rest
            }
            _ => raw,
        };
        // Some programs add the encoding's name.
        let postscript = postscript.strip_suffix("-Identity-H").unwrap_or(postscript);
        let (mut family, style) = match postscript.find([',', '-']) {
            Some(at) => (&postscript[..at], &postscript[at + 1..]),
            None => (postscript, ""),
        };
        let mut bold = false;
        let mut italic = false;
        let style = style.to_lowercase();
        for word in ["bold", "black", "heavy"] {
            bold |= style.contains(word);
        }
        for word in ["italic", "oblique"] {
            italic |= style.contains(word);
        }
        // Names without a separator: "ArialMT", "TahomaBold".
        loop {
            let before = family.len();
            for (suffix, is_bold, is_italic) in [
                ("PSMT", false, false),
                ("MT", false, false),
                ("PS", false, false),
                ("Regular", false, false),
                ("Bold", true, false),
                ("Italic", false, true),
                ("Oblique", false, true),
            ] {
                if let Some(rest) = family.strip_suffix(suffix)
                    && rest.len() > 2
                {
                    family = rest;
                    bold |= is_bold;
                    italic |= is_italic;
                }
            }
            if family.len() == before {
                break;
            }
        }
        // "F1", "TT2", "CIDFont+F2", "Font 3": a number, not a name.
        let core = family.rsplit('+').next().unwrap_or(family);
        let letters = core.chars().filter(|c| c.is_alphabetic()).count();
        let nameless = letters < 3
            || ["font", "cidfont", "unknown", "unnamed"].contains(
                &core
                    .trim_end_matches(|c: char| !c.is_alphabetic())
                    .to_lowercase()
                    .as_str(),
            );
        Self {
            family: (!nameless).then(|| spaced(core)),
            postscript: postscript.to_owned(),
            bold,
            italic,
        }
    }
}

/// "TimesNewRoman" as "Times New Roman".
fn spaced(name: &str) -> String {
    let mut out = String::new();
    let mut last_lower = false;
    for c in name.chars() {
        if c.is_uppercase() && last_lower {
            out.push(' ');
        }
        last_lower = c.is_lowercase();
        out.push(if c == '_' { ' ' } else { c });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_characters_of_codes() {
        let map = read_to_unicode(
            b"2 beginbfchar <01D8> <06440627>\n<01D9> <06440627> endbfchar\n\
              2 beginbfrange <0003> <0005> <0041> <0010> <0011> [<0058> <00590059>] endbfrange",
        );
        let text = |code| map.get(&code).map(String::as_str);
        assert_eq!(text(0x1D8), Some("لا"));
        assert_eq!(text(0x1D9), Some("لا"), "the same text, not the next letter");
        assert_eq!(
            [text(3), text(4), text(5)],
            [Some("A"), Some("B"), Some("C")]
        );
        assert_eq!([text(0x10), text(0x11)], [Some("X"), Some("YY")]);
    }

    #[test]
    fn knows_the_standard_fonts() {
        let width = |raw: &str, c| standard_widths(&FontName::parse(raw)).map(|w| w[&c]);
        assert_eq!(width("Helvetica", 'A'), Some(667.0));
        assert_eq!(width("Helvetica-BoldOblique", 'A'), Some(722.0));
        assert_eq!(width("Times-Roman", 'A'), Some(722.0));
        assert_eq!(width("Times-Italic", 'A'), Some(611.0));
        assert_eq!(width("Times-BoldItalic", 'A'), Some(667.0));
        assert_eq!(width("CourierNewPSMT", 'A'), Some(600.0));
        assert_eq!(width("ZapfDingbats", 'A'), None);
    }

    #[test]
    fn takes_font_names_apart() {
        let check = |raw: &str, family: Option<&str>, bold: bool, italic: bool| {
            let n = FontName::parse(raw);
            assert_eq!(
                (n.family.as_deref(), n.bold, n.italic),
                (family, bold, italic),
                "{raw}"
            );
        };
        check(
            "ABCDEF+TimesNewRomanPS-BoldMT",
            Some("Times New Roman"),
            true,
            false,
        );
        check("TimesNewRomanPSMT", Some("Times New Roman"), false, false);
        check("ArialMT", Some("Arial"), false, false);
        check("Arial,BoldItalic", Some("Arial"), true, true);
        check(
            "XYZABC+TraditionalArabic",
            Some("Traditional Arabic"),
            false,
            false,
        );
        check("Calibri", Some("Calibri"), false, false);
        check("F1", None, false, false);
        check("CIDFont+F2", None, false, false);
        check("ABCDEF+Font3", None, false, false);
    }
}
