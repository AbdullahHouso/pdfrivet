//! Changing text that is already on a page, a line or a paragraph at a time.
//!
//! PDFium can't do this well: it doesn't shape text, and writing a page back
//! loses colours of things nobody touched. So the page's content is edited
//! here (`edit.rs`): words that stay keep their glyphs and only move, words
//! that go are no longer drawn, new ones are written beside them in their
//! colour, and every other byte is kept.
//!
//! New words keep the file's own font when that has all the letters. Fonts
//! are usually embedded with only the letters used, and without what joins
//! Arabic letters; then the same font installed on this computer is embedded,
//! or, when it's missing (or may not be embedded), a bundled one.

mod align;
mod content;
mod edit;
mod embed;
mod excerpt;
mod heights;
mod lines;
mod paragraphs;
mod parts;
mod pdffont;
mod reflow;
mod sent;
mod view;
mod words;

use std::collections::HashMap;

use lopdf::{Document, Object, ObjectId};
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::fonts::TextFont;
use crate::{Error, ErrorCode, Result};
use content::Op;
use excerpt::Excerpt;
use lines::{FillColor, Line, Walk};
use pdffont::PageFont;

pub use align::LineAlign;
pub use lines::Script;
pub use view::{EditableLine, EditablePage, EditableRun};

/// A line of text on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// Its text in reading order. U+FFFD stands for letters the file draws
    /// without saying which they are.
    pub text: String,
    /// Where it starts and ends on its baseline, in PDF points.
    pub start: (f32, f32),
    pub end: (f32, f32),
    /// How far its letters reach above and below the baseline, in points.
    pub ascent: f32,
    pub descent: f32,
    /// Text size on the page, in points.
    pub size: f32,
    pub rtl: bool,
    pub align: LineAlign,
    /// The font most of it is written in.
    pub font: LineFont,
    /// Its text in stretches that look the same, in reading order.
    pub runs: Vec<TextRun>,
}

/// A stretch of a line in one font, size and colour.
#[derive(Debug, Clone, PartialEq)]
pub struct TextRun {
    pub text: String,
    pub font: LineFont,
    pub size: f32,
    pub script: Script,
    /// Where one of its glyphs is drawn, in PDF points.
    pub at: (f32, f32),
}

/// A font a line is written in.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct LineFont {
    /// Its name as the file has it.
    pub raw_name: String,
    /// Its family, if the name says it.
    pub family: Option<String>,
    pub bold: bool,
    pub italic: bool,
    /// What new text is written in when the file's font lacks a letter.
    pub replacement: NewFont,
}

/// A page's text lines, and what couldn't be read.
#[derive(Debug, Clone, PartialEq)]
pub struct PageLines {
    pub lines: Vec<TextLine>,
    pub paragraphs: Vec<TextParagraph>,
    /// Text operators in fonts that can't be edited, by why.
    pub skipped: Vec<(&'static str, usize)>,
    /// Text operators that show nothing: what a scanner recognized.
    pub hidden: usize,
    pub pictures: usize,
}

/// Lines (two or more) that are one text: words can move from one to the next.
#[derive(Debug, Clone, PartialEq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct TextParagraph {
    /// Their numbers on the page, from the first line to the last.
    pub lines: Vec<u32>,
    /// Their text, with a space between lines.
    pub text: String,
    pub align: LineAlign,
}

/// The font new text was written in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
#[ts(export)]
pub enum NewFont {
    /// The one in the file.
    Original,
    /// The same one, from this computer.
    Installed { family: String },
    /// The one asked for.
    Chosen { family: String },
    /// Another one: the original isn't installed (or may not be embedded).
    Substitute {
        family: String,
        embedding_forbidden: bool,
    },
}

/// Reads the text lines of page `index` (from 0).
pub fn text_lines(bytes: &[u8], index: u32) -> Result<PageLines> {
    let doc = load(bytes)?;
    let page = Page::read(&doc, page_id(&doc, index)?);
    let mut fonts: HashMap<(usize, &[u8]), LineFont> = HashMap::new();
    let mut font_of = |glyph: usize| {
        let (part, name, font) = page.font(glyph);
        let read = || LineFont {
            raw_name: font.raw_name.clone(),
            family: font.name.family.clone(),
            bold: font.name.bold,
            italic: font.name.italic,
            replacement: edit::replacement(font).1,
        };
        fonts.entry((part, name)).or_insert_with(read).clone()
    };
    let lines = page
        .lines
        .iter()
        .map(|line| {
            let main = page.main_glyph(&line.glyphs);
            let font = page.font(main).2;
            TextLine {
                text: line.text.clone(),
                start: line.place.point(line.place.from),
                end: line.place.point(line.place.to),
                ascent: font.ascent * line.place.size,
                descent: font.descent * line.place.size,
                size: line.place.size,
                rtl: line.rtl,
                align: line.align,
                font: font_of(main),
                runs: page.runs(line, &mut font_of),
            }
        })
        .collect();
    let paragraphs = page.paragraphs.iter().map(|numbers| {
        let (joined, _) = paragraphs::join(&page.lines, numbers);
        TextParagraph {
            lines: numbers.iter().map(|&n| n as u32).collect(),
            text: joined.text,
            align: joined.align,
        }
    });
    let paragraphs = paragraphs.collect();
    let mut skipped: Vec<_> = page.walk.skipped.iter().map(|(&w, &n)| (w, n)).collect();
    skipped.sort_unstable();
    Ok(PageLines {
        lines,
        paragraphs,
        skipped,
        hidden: page.walk.hidden,
        pictures: page.walk.pictures,
    })
}

/// New text for a line, or for the paragraph it's in.
#[derive(Debug, Clone, Default, PartialEq, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct LineChange {
    /// The line's number, from 0, and the text it has: if it's another by now,
    /// nothing is changed.
    pub line: u32,
    pub was: Option<String>,
    /// The text is that of the line's whole paragraph (`was` too): its words
    /// are put on lines again. It may have line breaks.
    pub paragraph: bool,
    /// Empty: the line goes.
    pub text: String,
    /// The font for the new words, instead of the one in the file.
    pub font: Option<TextFont>,
    /// Make the line smaller if it doesn't fit.
    pub shrink: bool,
}

/// What changing a line did, or would do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, rename_all = "camelCase")]
pub struct LineOutcome {
    /// What the new words are written in.
    pub font: NewFont,
    /// It doesn't run into what's beside it, or off the page.
    pub fits: bool,
}

/// Gives a line of page `index` new text; words that stay aren't touched.
/// Returns the changed file. The old text is gone from it, unless other pages
/// show it too (a header they share), which stay as they are.
pub fn replace_line(
    bytes: &[u8],
    index: u32,
    change: &LineChange,
) -> Result<(Vec<u8>, LineOutcome)> {
    let mut doc = load(bytes)?;
    let page = page_id(&doc, index)?;
    let outcome = edit::change(&mut doc, page, change)?;
    // The content before the change would still hold the old text.
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| Error::new(ErrorCode::Io, e.to_string()))?;
    Ok((out, outcome))
}

/// Like [`replace_line`], adding the change at the file's end instead of
/// writing it all again: as quick in a big file as in a small one, but the
/// old text stays in the file until it's cleaned up (see `prune.rs`).
fn append_change(bytes: &[u8], index: u32, change: &LineChange) -> Result<(Vec<u8>, LineOutcome)> {
    let Some(mut excerpt) = Excerpt::read(bytes, index) else {
        return replace_line(bytes, index, change);
    };
    let outcome = edit::change(&mut excerpt.doc, excerpt.page, change)?;
    Ok((excerpt.write(), outcome))
}

fn invalid(e: lopdf::Error) -> Error {
    Error::new(ErrorCode::InvalidPdf, e.to_string())
}

fn load(bytes: &[u8]) -> Result<Document> {
    let doc = Document::load_mem(bytes).map_err(invalid)?;
    if doc.is_encrypted() || doc.was_encrypted() {
        return Err(Error::new(
            ErrorCode::EditProtected,
            "text in protected files can't be edited yet",
        ));
    }
    Ok(doc)
}

fn page_id(doc: &Document, index: u32) -> Result<ObjectId> {
    let pages = doc.get_pages();
    let id = pages.get(&(index + 1)).copied();
    id.ok_or_else(|| Error::new(ErrorCode::PageOutOfRange, format!("page {index}")))
}

/// A page taken apart for editing.
struct Page {
    walk: Walk,
    lines: Vec<Line>,
    /// The lines of each paragraph that has several.
    paragraphs: Vec<Vec<usize>>,
    /// Where it starts and ends from left to right, in points.
    sides: (f32, f32),
    /// Its lower end.
    foot: f32,
}

impl Page {
    fn read(doc: &Document, id: ObjectId) -> Self {
        let walk = Walk::new(doc, id);
        let mut lines = lines::lines(&walk);
        let sides = ends(doc, id, 0).unwrap_or((0.0, 612.0));
        align::align(&mut lines, &walk.edges, sides);
        let mut page = Self {
            walk,
            lines,
            paragraphs: Vec::new(),
            sides,
            foot: ends(doc, id, 1).map_or(0.0, |e| e.0),
        };
        // Lines that look alike have some text in the same weight and colour.
        // (Not the same font: a line can be mostly in another language.)
        let looks: Vec<Vec<(bool, FillColor)>> = page
            .lines
            .iter()
            .map(|line| {
                let mut looks = Vec::new();
                for &g in &line.glyphs {
                    let glyph = &page.walk.glyphs[g];
                    let look = (
                        page.font(g).2.name.bold,
                        lines::fill_color(&page.walk.shows[glyph.show].state.fill),
                    );
                    if !glyph.blank && !looks.contains(&look) {
                        looks.push(look);
                    }
                }
                looks
            })
            .collect();
        let alike = |a: usize, b: usize| looks[a].iter().any(|look| looks[b].contains(look));
        let paragraphs = paragraphs::find(&page.lines, &page.walk.levels, &alike);
        page.paragraphs = paragraphs;
        page
    }

    fn op(&self, show: usize) -> &Op {
        let show = &self.walk.shows[show];
        &self.walk.parts[show.part].ops[show.op]
    }

    /// The font of a glyph: the part it's in, its name there, and itself.
    fn font(&self, glyph: usize) -> (usize, &[u8], &PageFont) {
        let show = &self.walk.shows[self.walk.glyphs[glyph].show];
        let name = show.state.font.as_slice();
        let font = self.walk.parts[show.part].fonts[name].as_ref();
        (show.part, name, font.expect("its glyphs were read"))
    }

    /// A glyph that looks like most of the letters `glyphs` draw.
    fn main_glyph(&self, glyphs: &[usize]) -> usize {
        // (A glyph, and how many letters look like it.)
        let mut looks: Vec<(usize, usize)> = Vec::new();
        for &g in glyphs {
            let letters = self.walk.glyphs[g].text.trim().chars().count();
            match looks.iter_mut().find(|(other, _)| self.alike(*other, g)) {
                Some((_, count)) => *count += letters,
                None => looks.push((g, letters)),
            }
        }
        let most = looks
            .iter()
            .max_by_key(|(glyph, letters)| (*letters, std::cmp::Reverse(*glyph)));
        most.expect("there are glyphs").0
    }

    /// Whether two glyphs have the same font, size and colour.
    fn alike(&self, a: usize, b: usize) -> bool {
        let (a, b) = (&self.walk.glyphs[a], &self.walk.glyphs[b]);
        let (x, y) = (
            &self.walk.shows[a.show].state,
            &self.walk.shows[b.show].state,
        );
        (a.size - b.size).abs() < 0.05 && x.font == y.font && x.fill == y.fill
    }

    /// A line's text in stretches that look the same.
    fn runs(&self, line: &Line, font_of: &mut dyn FnMut(usize) -> LineFont) -> Vec<TextRun> {
        let mut runs: Vec<TextRun> = Vec::new();
        let mut last: Option<usize> = None;
        let mut space = String::new();
        for piece in &line.pieces {
            // Spaces look the same in anything, but aren't raised or lowered.
            if piece.text.trim().is_empty() {
                match runs.last_mut() {
                    Some(run) if run.script == Script::Normal => run.text.push_str(&piece.text),
                    _ => space.push_str(&piece.text),
                }
                continue;
            }
            let glyph = piece.glyphs.first().copied();
            match (runs.last_mut(), glyph) {
                (Some(run), Some(g))
                    if run.script == piece.script && last.is_some_and(|l| self.alike(l, g)) =>
                {
                    run.text.push_str(&std::mem::take(&mut space));
                    run.text.push_str(&piece.text);
                }
                (_, Some(g)) => {
                    runs.push(TextRun {
                        text: std::mem::take(&mut space) + &piece.text,
                        font: font_of(g),
                        size: self.walk.glyphs[g].size,
                        script: piece.script,
                        at: self.walk.glyphs[g].start,
                    });
                    last = Some(g);
                }
                (_, None) => {}
            }
        }
        runs
    }
}

/// Where a page starts and ends from left to right (`axis` 0) or from its foot
/// to its top (1), in points, if it says.
fn ends(doc: &Document, page: ObjectId, axis: usize) -> Option<(f32, f32)> {
    let find = |key: &[u8]| {
        let mut node = doc.get_dictionary(page).ok()?;
        for _ in 0..64 {
            if let Ok(Object::Array(ends)) = node.get_deref(key, doc) {
                let end = |i: usize| doc.dereference(ends.get(i)?).ok()?.1.as_float().ok();
                let (a, b) = (end(axis)?, end(axis + 2)?);
                return Some((a.min(b), a.max(b)));
            }
            let parent = node.get(b"Parent").ok()?.as_reference().ok()?;
            node = doc.get_dictionary(parent).ok()?;
        }
        None
    };
    match (find(b"MediaBox"), find(b"CropBox")) {
        (Some(paper), Some(crop)) => Some((crop.0.max(paper.0), crop.1.min(paper.1))),
        (paper, crop) => paper.or(crop),
    }
}
