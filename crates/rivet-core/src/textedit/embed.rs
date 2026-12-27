//! Putting a font into a PDF, with only the glyphs new text needs, so the
//! text is real text: searchable, and the same on every computer.

use std::collections::HashMap;

use lopdf::{Dictionary, Document, Object, ObjectId, Stream, dictionary};
use skrifa::instance::Size;
use skrifa::raw::TableProvider;
use skrifa::{GlyphId, MetadataProvider, Tag};
use subsetter::GlyphRemapper;

use crate::fonts::LoadedFont;
use crate::{Error, ErrorCode, Result};

/// The glyphs new text takes from one font. Each glyph and what it stands
/// for get a code of their own, so the same shape can stand for different
/// characters (a mark drawn by the letter it sits on, for one).
#[derive(Default)]
pub(super) struct Used {
    codes: HashMap<(u32, String), u16>,
    /// (glyph, characters) by code, from code 1.
    glyphs: Vec<(u32, String)>,
}

impl Used {
    /// The code that draws `glyph` standing for `text`.
    pub fn code(&mut self, glyph: u32, text: &str) -> u16 {
        *self
            .codes
            .entry((glyph, text.to_owned()))
            .or_insert_with(|| {
                self.glyphs.push((glyph, text.to_owned()));
                self.glyphs.len() as u16
            })
    }
}

/// A glyph's width in thousandths of the font size, as written in the file.
pub(super) fn width(font: &LoadedFont, glyph: u32) -> f32 {
    let face = font.font_ref();
    let location = font.location();
    face.glyph_metrics(Size::unscaled(), &location)
        .advance_width(GlyphId::new(glyph))
        .unwrap_or(0.0)
        * 1000.0
        / font.units_per_em()
}

/// Whether the font's maker allows putting it in documents (`OS/2.fsType`).
pub(super) fn may_embed(font: &LoadedFont) -> bool {
    let Ok(os2) = font.font_ref().os2() else {
        return true;
    };
    let rights = os2.fs_type();
    // 2: not at all (unless a laxer right is given too); 0x100: only whole;
    // 0x200: only bitmaps.
    rights & 0xF != 2 && rights & 0x300 == 0
}

/// Adds the font to `doc`, with the glyphs in `used`.
pub(super) fn add(doc: &mut Document, font: &LoadedFont, used: &Used) -> Result<ObjectId> {
    let failed = |e: String| Error::new(ErrorCode::Internal, format!("embedding a font: {e}"));
    let face = font.font_ref();
    let mut remapper = GlyphRemapper::new();
    let new_ids: Vec<u16> = used
        .glyphs
        .iter()
        .map(|(g, _)| remapper.remap(*g as u16))
        .collect();
    let axes: Vec<_> = font
        .weight()
        .map(|w| (subsetter::Tag::new(b"wght"), w))
        .into_iter()
        .collect();
    let program = subsetter::subset_with_variations(font.bytes(), font.index(), &axes, &remapper)
        .map_err(|e| failed(e.to_string()))?;
    // OpenType fonts with PostScript outlines go in as their bare `CFF ` table.
    // Its glyphs can't be renumbered, so codes are mapped in an embedded CMap.
    let cff = skrifa::FontRef::new(&program).ok().and_then(|f| {
        f.table_data(Tag::new(b"CFF "))
            .map(|t| t.as_bytes().to_vec())
    });

    let postscript = face
        .localized_strings(skrifa::string::StringId::POSTSCRIPT_NAME)
        .english_or_first()
        .map(|s| s.to_string())
        .unwrap_or_else(|| "Font".to_owned());
    let name = format!("{}+{postscript}", tag(&program));
    let metrics = face.metrics(Size::unscaled(), &font.location());
    let scale = 1000.0 / font.units_per_em();
    let bounds = metrics.bounds.unwrap_or_default();
    let mut descriptor = dictionary! {
        "Type" => "FontDescriptor",
        "FontName" => Object::Name(name.clone().into_bytes()),
        "Flags" => 4, // Symbolic: the codes are the glyphs' own.
        "FontBBox" => [bounds.x_min, bounds.y_min, bounds.x_max, bounds.y_max]
            .map(|v| Object::from((v * scale).round())).to_vec(),
        "ItalicAngle" => metrics.italic_angle,
        "Ascent" => (metrics.ascent * scale).round(),
        "Descent" => (metrics.descent * scale).round(),
        "CapHeight" => (metrics.cap_height.unwrap_or(metrics.ascent) * scale).round(),
        "StemV" => 80,
    };
    let is_cff = cff.is_some();
    match cff {
        Some(table) => {
            let id = add_stream(doc, dictionary! { "Subtype" => "CIDFontType0C" }, table);
            descriptor.set("FontFile3", id);
        }
        None => {
            let length = program.len() as i64;
            let id = add_stream(doc, dictionary! { "Length1" => length }, program);
            descriptor.set("FontFile2", id);
        }
    }
    let descriptor = doc.add_object(descriptor);

    // Widths by CID. For TrueType the CIDs are our codes, turned into glyphs
    // by `CIDToGIDMap`; for CFF they are the glyphs.
    let mut widths: Vec<(u16, f32)> = used
        .glyphs
        .iter()
        .zip(&new_ids)
        .enumerate()
        .map(|(i, ((glyph, _), &id))| {
            let cid = if is_cff { id } else { i as u16 + 1 };
            (cid, width(font, *glyph))
        })
        .collect();
    widths.sort_by_key(|w| w.0);
    widths.dedup_by_key(|w| w.0);
    let mut w: Vec<Object> = Vec::new();
    for (cid, width) in widths {
        w.push(i64::from(cid).into());
        w.push(Object::Array(vec![width.into()]));
    }
    let mut inner = dictionary! {
        "Type" => "Font",
        "Subtype" => if is_cff { "CIDFontType0" } else { "CIDFontType2" },
        "BaseFont" => Object::Name(name.clone().into_bytes()),
        "CIDSystemInfo" => dictionary! {
            "Registry" => Object::string_literal("Adobe"),
            "Ordering" => Object::string_literal("Identity"),
            "Supplement" => 0,
        },
        "FontDescriptor" => descriptor,
        "DW" => 0,
        "W" => w,
    };
    let encoding: Object = if is_cff {
        let pairs = new_ids.iter().enumerate();
        let lines = pairs
            .map(|(i, id)| format!("<{:04X}> {id}", i + 1))
            .collect();
        let cmap = cmap("cidchar", lines);
        let info = dictionary! {
            "Type" => "CMap",
            "CMapName" => "PDFRivet-Codes",
            "CIDSystemInfo" => dictionary! {
                "Registry" => Object::string_literal("Adobe"),
                "Ordering" => Object::string_literal("Identity"),
                "Supplement" => 0,
            },
        };
        add_stream(doc, info, cmap).into()
    } else {
        let map = std::iter::once(0)
            .chain(new_ids.iter().copied())
            .flat_map(u16::to_be_bytes)
            .collect();
        let id = add_stream(doc, Dictionary::new(), map);
        inner.set("CIDToGIDMap", id);
        "Identity-H".into()
    };
    let inner = doc.add_object(inner);

    let lines = used
        .glyphs
        .iter()
        .enumerate()
        .filter(|(_, (_, text))| !text.is_empty())
        .map(|(i, (_, text))| {
            let utf16: String = text.encode_utf16().map(|u| format!("{u:04X}")).collect();
            format!("<{:04X}> <{utf16}>", i + 1)
        })
        .collect();
    let to_unicode = add_stream(doc, Dictionary::new(), cmap("bfchar", lines));
    Ok(doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type0",
        "BaseFont" => Object::Name(name.into_bytes()),
        "Encoding" => encoding,
        "DescendantFonts" => vec![inner.into()],
        "ToUnicode" => to_unicode,
    }))
}

fn add_stream(doc: &mut Document, dict: Dictionary, bytes: Vec<u8>) -> ObjectId {
    let mut stream = Stream::new(dict, bytes);
    let _ = stream.compress(); // Left as it is when it doesn't get smaller.
    doc.add_object(stream)
}

/// A CMap from two-byte codes: `lines` of `cidchar` or `bfchar`.
fn cmap(kind: &str, lines: Vec<String>) -> Vec<u8> {
    let mut out = format!(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n\
         /CIDSystemInfo << /Registry (Adobe) /Ordering ({}) /Supplement 0 >> def\n\
         /CMapName /{} def\n/CMapType {} def\n\
         1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
        if kind == "bfchar" { "UCS" } else { "Identity" },
        if kind == "bfchar" {
            "Adobe-Identity-UCS"
        } else {
            "PDFRivet-Codes"
        },
        if kind == "bfchar" { 2 } else { 1 },
    );
    for chunk in lines.chunks(100) {
        out.push_str(&format!("{} begin{kind}\n", chunk.len()));
        for line in chunk {
            out.push_str(line);
            out.push('\n');
        }
        out.push_str(&format!("end{kind}\n"));
    }
    out.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    out.into_bytes()
}

/// The six letters that mark a subset, from its bytes (the same every time).
fn tag(program: &[u8]) -> String {
    let mut hash = program.iter().fold(0xcbf2_9ce4_8422_2325_u64, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    });
    (0..6)
        .map(|_| {
            let letter = char::from(b'A' + (hash % 26) as u8);
            hash /= 26;
            letter
        })
        .collect()
}
