//! How tall a file's font draws its letters, so new text in another font can
//! be made to look the same size: fonts of one size differ by a third or more.

use std::collections::HashMap;

use lopdf::{Dictionary, Document, Object, Stream};
use skrifa::instance::{LocationRef, Size};
use skrifa::raw::ps::cff::CffFontRef;
use skrifa::{FontRef, GlyphId, MetadataProvider};

use crate::direction;
use crate::fonts::LoadedFont;

/// A font program in the file, and how its glyphs are found.
pub(super) struct Program {
    /// As stored: it's rarely needed.
    stream: Stream,
    kind: Kind,
    /// The names an encoding gives codes (fonts with one-byte codes).
    names: HashMap<u32, Vec<u8>>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// TrueType whose glyphs are numbered by the codes.
    Numbered,
    /// TrueType with a map from characters.
    Mapped,
    /// Bare PostScript outlines; `composite`: with two-byte codes.
    Cff { composite: bool },
}

impl Program {
    /// The program of a font: `font` is its dictionary, and `inner` the one
    /// with its description. `None` when its glyphs can't be told for sure.
    pub fn read(
        doc: &Document,
        font: &Dictionary,
        inner: &Dictionary,
        identity: bool,
    ) -> Option<Self> {
        let composite = inner.has(b"CIDSystemInfo");
        let descriptor = inner
            .get_deref(b"FontDescriptor", doc)
            .ok()?
            .as_dict()
            .ok()?;
        let stream = |key: &[u8]| descriptor.get_deref(key, doc).ok()?.as_stream().ok();
        let (stream, kind) = if let Some(stream) = stream(b"FontFile2") {
            let mapped = matches!(inner.get_deref(b"CIDToGIDMap", doc), Ok(Object::Stream(_)));
            match (composite, identity && !mapped) {
                (true, true) => (stream, Kind::Numbered),
                (true, false) => return None,
                (false, _) => (stream, Kind::Mapped),
            }
        } else {
            let stream = stream(b"FontFile3")?;
            let subtype = stream
                .dict
                .get_deref(b"Subtype", doc)
                .ok()?
                .as_name()
                .ok()?;
            if subtype == b"OpenType" || composite && !identity {
                return None;
            }
            (stream, Kind::Cff { composite })
        };
        let mut names = HashMap::new();
        if let Ok(Object::Dictionary(encoding)) = font.get_deref(b"Encoding", doc)
            && let Ok(Object::Array(items)) = encoding.get_deref(b"Differences", doc)
        {
            let mut code = 0;
            for item in items {
                match item {
                    Object::Name(name) => {
                        names.insert(code, name.clone());
                        code += 1;
                    }
                    other => code = other.as_i64().unwrap_or(0) as u32,
                }
            }
        }
        Some(Self {
            stream: stream.clone(),
            kind,
            names,
        })
    }

    /// How much bigger `other` has to be written for `text` to look as tall
    /// as in this font, which shows `shown` by code. `None` if unknown.
    pub fn size_match(
        &self,
        shown: &HashMap<u32, String>,
        other: &LoadedFont,
        text: &str,
    ) -> Option<f32> {
        let program = self.stream.get_plain_content().ok()?;
        let own = Heights::read(&program, self)?;
        // Compared by letters of the text's own kind, if the file has any.
        let (arabic, digits, latin) = ("ال", "١٢٣٤٦٧٨٩", "xzvuneoacsHEATINLMDFKPRB0123456789");
        let kinds = if text.chars().any(direction::is_rtl_letter) {
            [arabic, digits, latin]
        } else if text.chars().any(|c| ('٠'..='٩').contains(&c)) {
            [digits, arabic, latin]
        } else {
            [latin, digits, arabic]
        };
        let other_ref = other.font_ref();
        let location = other.location();
        kinds.into_iter().find_map(|letters| {
            let mut ratios: Vec<f32> = shown
                .iter()
                .filter_map(|(&code, shown)| {
                    let shown = super::lines::plain_letters(shown);
                    let mut chars = shown.chars();
                    let c = chars.next().filter(|&c| letters.contains(c))?;
                    if chars.next().is_some() {
                        return None;
                    }
                    let glyph = other_ref.charmap().map(c)?;
                    let theirs = top(&other_ref, (&location).into(), glyph)?;
                    Some(own.of(code, c)? / theirs)
                })
                .collect();
            ratios.sort_by(f32::total_cmp);
            ratios.get(ratios.len() / 2).copied()
        })
    }
}

/// How high a glyph reaches, in font sizes.
fn top(font: &FontRef, location: LocationRef, glyph: GlyphId) -> Option<f32> {
    let bounds = font.glyph_metrics(Size::new(1.0), location).bounds(glyph)?;
    (bounds.y_max > 0.0).then_some(bounds.y_max)
}

enum Heights<'a> {
    TrueType(FontRef<'a>, &'a Program),
    Cff(CffFontRef<'a>, &'a Program),
}

impl<'a> Heights<'a> {
    fn read(bytes: &'a [u8], program: &'a Program) -> Option<Self> {
        Some(match program.kind {
            Kind::Cff { .. } => Self::Cff(CffFontRef::new(bytes, 0, None).ok()?, program),
            _ => Self::TrueType(FontRef::new(bytes).ok()?, program),
        })
    }

    /// How high the glyph of `code`, which shows `c`, reaches.
    fn of(&self, code: u32, c: char) -> Option<f32> {
        match self {
            Self::TrueType(font, program) => {
                let glyph = if program.kind == Kind::Numbered {
                    GlyphId::new(code)
                } else {
                    let map = font.charmap();
                    // (Symbol fonts keep their characters up there.)
                    map.map(c).or_else(|| map.map(0xF000 + code))?
                };
                top(font, LocationRef::default(), glyph)
            }
            Self::Cff(font, program) => {
                let glyph = match program.kind {
                    Kind::Cff { composite: true } if font.is_cid() => {
                        let mut glyphs = font.charset()?.iter();
                        glyphs.find(|(_, cid)| u32::from(cid.to_u16()) == code)?.0
                    }
                    Kind::Cff { composite: true } => GlyphId::new(code),
                    _ => match program.names.get(&code) {
                        Some(name) => {
                            let mut glyphs = font.charset()?.iter();
                            glyphs
                                .find(|(_, id)| font.string(*id) == Some(name.as_slice()))?
                                .0
                        }
                        None => font.encoding()?.map(code as u8)?,
                    },
                };
                let subfont = font.subfont(font.subfont_index(glyph)?, &[]).ok()?;
                let bounds = font.extents(&subfont, glyph, &[], Some(1.0)).ok()??;
                (bounds.y_max > 0.0).then_some(bounds.y_max)
            }
        }
    }
}
