//! Changing text that is already on a page, a line at a time.
//!
//! PDFium can't do this well: it doesn't shape text, and writing a page back
//! loses colours of things nobody touched. So the page's content is edited
//! here: the operators that draw the line stop drawing it (they still move
//! the pen, so whatever follows stays in place), the new text is written where
//! the first of them was, in its colour, and every other byte is kept.
//!
//! New text keeps the file's own font when that has all the letters. Fonts
//! are usually embedded with only the letters used, and without what joins
//! Arabic letters; then the same font installed on this computer is embedded,
//! or, when it's missing (or may not be embedded), a bundled one.

mod align;
mod content;
mod embed;
mod lines;
mod parts;
mod pdffont;
mod view;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use lopdf::{Document, Object, ObjectId};
use serde::Serialize;
use ts_rs::TS;

use crate::fonts::{self, LoadedFont, TextFont};
use crate::textlayout::{self, TextDirection, TextStyle};
use crate::{Error, ErrorCode, Result, direction};
use content::Op;
use lines::{Item, Line, Matrix, Place, Show, Walk};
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
    /// Text operators in fonts that can't be edited, by why.
    pub skipped: Vec<(&'static str, usize)>,
    /// Text operators that show nothing: what a scanner recognized.
    pub hidden: usize,
    pub pictures: usize,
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
    /// Another one: the original isn't installed (or may not be embedded).
    Substitute {
        family: String,
        embedding_forbidden: bool,
    },
}

/// Reads the text lines of page `index` (from 0).
pub fn text_lines(bytes: &[u8], index: u32) -> Result<PageLines> {
    let doc = load(bytes)?;
    let page = Page::read(&doc, index)?;
    let mut fonts: HashMap<(usize, &[u8]), LineFont> = HashMap::new();
    let mut font_of = |glyph: usize| {
        let (part, name, font) = page.font(glyph);
        let read = || LineFont {
            raw_name: font.raw_name.clone(),
            family: font.name.family.clone(),
            bold: font.name.bold,
            italic: font.name.italic,
            replacement: replacement(font).1,
        };
        fonts.entry((part, name)).or_insert_with(read).clone()
    };
    let lines = page
        .lines
        .iter()
        .map(|line| {
            let main = page.main_glyph(line);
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
    let mut skipped: Vec<_> = page.walk.skipped.iter().map(|(&w, &n)| (w, n)).collect();
    skipped.sort_unstable();
    Ok(PageLines {
        lines,
        skipped,
        hidden: page.walk.hidden,
        pictures: page.walk.pictures,
    })
}

/// Writes `text` instead of line `line` (as [`text_lines`] numbers them) of
/// page `index`. Returns the changed file and the font used. An empty `text`
/// removes the line. The old text is gone from the returned file, unless other
/// pages show it too (a header they share), which stay as they are.
pub fn replace_line(
    bytes: &[u8],
    index: u32,
    line: usize,
    text: &str,
) -> Result<(Vec<u8>, NewFont)> {
    let mut doc = load(bytes)?;
    let page = Page::read(&doc, index)?;
    let line = page
        .lines
        .get(line)
        .ok_or_else(|| Error::new(ErrorCode::Internal, "no such line"))?;
    let main = page.main_glyph(line);
    let (_, main_font, font) = page.font(main);

    // The new text goes where the line's main font is first used, so it gets
    // the colour and layer of that text.
    let size = page.walk.glyphs[main].size;
    let base = line
        .glyphs
        .iter()
        .copied()
        .filter(|&g| page.font(g).1 == main_font && page.walk.glyphs[g].size == size)
        .min_by_key(|&g| (page.walk.glyphs[g].show, g))
        .expect("the main glyph is one of the line's");
    let place = page.walk.glyphs[base].show;
    let new = page.write(font, line, base, text)?;

    // Rewrite the content from its end, so earlier positions stay right.
    let removed: HashSet<usize> = line.glyphs.iter().copied().collect();
    let mut shows: Vec<usize> = line
        .glyphs
        .iter()
        .map(|&g| page.walk.glyphs[g].show)
        .collect();
    shows.sort_unstable();
    shows.dedup();
    let mut changes: Vec<(std::ops::Range<usize>, String)> = Vec::new();
    for &show in &shows {
        // Operators may follow each other without a space ("0 0 Tm[<01>]TJ").
        let mut replacement = String::from("\n");
        if show == place {
            replacement.push_str(&new.content);
        }
        replacement.push_str(&page.without(show, &removed));
        changes.push((page.op(show).range.clone(), replacement));
    }
    // Marks that say what the old text reads as would hide the new text from
    // search and copying, and keep the old in the file.
    let spans: HashSet<usize> = line
        .glyphs
        .iter()
        .filter_map(|&g| page.walk.glyphs[g].span)
        .collect();
    for span in spans {
        let range = page.walk.parts[line.part].ops[span].range.clone();
        changes.push((range, "\n/Span BMC".to_owned()));
    }
    changes.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut content = page.walk.parts[line.part].content.clone();
    for (range, replacement) in changes {
        content.splice(range, replacement.into_bytes());
    }

    let mut fonts = Vec::new();
    for (name, font, used) in &new.fonts {
        fonts.push((name.clone(), embed::add(&mut doc, font, used)?));
    }
    parts::store(&mut doc, &page.walk.parts, line.part, content, fonts)?;
    // The content before the change would still hold the old text.
    doc.prune_objects();
    let mut out = Vec::new();
    doc.save_to(&mut out)
        .map_err(|e| Error::new(ErrorCode::Io, e.to_string()))?;
    Ok((out, new.used))
}

fn invalid(e: lopdf::Error) -> Error {
    Error::new(ErrorCode::InvalidPdf, e.to_string())
}

fn load(bytes: &[u8]) -> Result<Document> {
    let doc = Document::load_mem(bytes).map_err(invalid)?;
    if doc.is_encrypted() || doc.was_encrypted() {
        return Err(Error::new(
            ErrorCode::PasswordRequired,
            "text in protected files can't be edited yet",
        ));
    }
    Ok(doc)
}

/// A page taken apart for editing.
struct Page {
    walk: Walk,
    lines: Vec<Line>,
}

/// New text as content, and the fonts it needs in the page's resources.
struct NewText {
    content: String,
    fonts: Vec<(String, Arc<LoadedFont>, embed::Used)>,
    used: NewFont,
}

impl Page {
    fn read(doc: &Document, index: u32) -> Result<Self> {
        let id = *doc
            .get_pages()
            .get(&(index + 1))
            .ok_or_else(|| Error::new(ErrorCode::PageOutOfRange, format!("page {index}")))?;
        let walk = Walk::new(doc, id);
        let mut lines = lines::lines(&walk);
        align::align(&mut lines, &walk.edges, sides(doc, id));
        Ok(Self { walk, lines })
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

    /// A glyph in the font and size that draw most of a line's letters.
    fn main_glyph(&self, line: &Line) -> usize {
        let mut counts: HashMap<(&[u8], u32), (usize, usize)> = HashMap::new();
        for &g in &line.glyphs {
            let glyph = &self.walk.glyphs[g];
            let entry = counts
                .entry((self.font(g).1, (glyph.size * 100.0) as u32))
                .or_insert((0, g));
            entry.0 += glyph.text.trim().chars().count();
        }
        counts
            .values()
            .max_by_key(|(letters, glyph)| (*letters, std::cmp::Reverse(*glyph)))
            .expect("lines have glyphs")
            .1
    }

    /// A line's text in stretches that look the same.
    fn runs(&self, line: &Line, font_of: &mut dyn FnMut(usize) -> LineFont) -> Vec<TextRun> {
        let mut runs: Vec<TextRun> = Vec::new();
        let mut last: Option<usize> = None;
        let mut space = String::new();
        for piece in &line.pieces {
            let same = |a: usize, b: usize| {
                let (a, b) = (&self.walk.glyphs[a], &self.walk.glyphs[b]);
                let (x, y) = (
                    &self.walk.shows[a.show].state,
                    &self.walk.shows[b.show].state,
                );
                (a.size - b.size).abs() < 0.05 && x.font == y.font && x.fill == y.fill
            };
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
                    if run.script == piece.script && last.is_some_and(|l| same(l, g)) =>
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

    /// The operator of `show` without the glyphs in `removed`: the pen moves
    /// over them instead.
    fn without(&self, show: usize, removed: &HashSet<usize>) -> String {
        let op = self.op(show);
        let show = &self.walk.shows[show];
        let fonts = &self.walk.parts[show.part].fonts;
        let state = &show.state;
        let mut out = match op.name.as_slice() {
            b"'" => "T* ".to_owned(),
            b"\"" => format!(
                "{} Tw {} Tc T* ",
                num(state.word_space),
                num(state.char_space)
            ),
            _ => String::new(),
        };
        out.push('[');
        let mut skip = 0.0f64;
        let flush = |out: &mut String, skip: &mut f64| {
            if skip.abs() > 1e-4 {
                out.push_str(&format!("{} ", num(*skip as f32)));
            }
            *skip = 0.0;
        };
        for item in &show.items {
            match *item {
                Item::Move(n) => skip += f64::from(n),
                Item::Glyph(g) => {
                    let glyph = &self.walk.glyphs[g];
                    if removed.contains(&g) {
                        skip += f64::from(shift(glyph.advance, state.size, state.stretch));
                    } else {
                        flush(&mut out, &mut skip);
                        let bytes = fonts[&state.font].as_ref().map_or(1, |f| f.code_bytes);
                        out.push_str(&hex(glyph.code, bytes));
                    }
                }
            }
        }
        flush(&mut out, &mut skip);
        out.push_str("] TJ");
        out
    }

    /// `text` as content to go right before the operator that draws glyph
    /// `base`, leaving everything as that operator expects it.
    fn write(&self, font: &PageFont, line: &Line, base: usize, text: &str) -> Result<NewText> {
        let text: String = text
            .chars()
            .map(|c| if c.is_whitespace() { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect();
        let mut new = NewText {
            content: String::new(),
            fonts: Vec::new(),
            used: NewFont::Original,
        };
        if text.trim().is_empty() {
            return Ok(new);
        }
        let base = &self.walk.glyphs[base];
        let show = &self.walk.shows[base.show];
        let state = &show.state;
        let unfit = || {
            Error::new(
                ErrorCode::Internal,
                "the text's position can't be worked out",
            )
        };
        if state.size == 0.0 || state.stretch == 0.0 {
            return Err(unfit());
        }

        // The new text and how wide it is (text space).
        let mut body = String::new();
        let seen: HashSet<u32> = self
            .walk
            .glyphs
            .iter()
            .filter(|g| {
                let other = &self.walk.shows[g.show];
                other.part == show.part && other.state.font == state.font
            })
            .map(|g| g.code)
            .collect();
        let simple = text.chars().all(is_simple);
        let width = if let Some(codes) = simple.then(|| font.encode(&text, &seen)).flatten() {
            let mut width = 0.0;
            body.push('[');
            for code in codes {
                let Some(code) = code else {
                    // The font has no space: leave a gap of a usual one.
                    body.push_str(" -250 ");
                    width += 0.25 * state.size * state.stretch;
                    continue;
                };
                body.push_str(&hex(code, font.code_bytes));
                let mut step = font.width(code) / 1000.0 * state.size + state.char_space;
                if font.code_bytes == 1 && code == 32 {
                    step += state.word_space;
                }
                width += step * state.stretch;
            }
            body.push_str("] TJ\n");
            width
        } else {
            let (primary, used) = replacement(font);
            new.used = used;
            self.shape(&mut new, &mut body, show, primary, font, line, &text)?
        };

        // Where it goes: what the line's alignment keeps in place stays there.
        let on_page = lines::concat(base.tm, show.ctm);
        let unit = on_page[0].hypot(on_page[1]) * state.size.signum();
        let wide = (width * unit).abs();
        let Place { from, to, way, .. } = line.place;
        let start = match line.align {
            LineAlign::Left => from,
            LineAlign::Right => to - wide,
            LineAlign::Center => (from + to - wide) / 2.0,
            LineAlign::Justify if line.rtl => to - wide,
            LineAlign::Justify => from,
        };
        let now = base.start.0 * way.0 + base.start.1 * way.1;
        let on_page = lines::advance(on_page, (start - now) / unit);
        let tm = lines::concat(on_page, lines::invert(show.ctm).ok_or_else(unfit)?);

        // An operator that moves to the next line does so after this; the
        // state to come back to is the one before that.
        let moves_down = matches!(self.op(base.show).name.as_slice(), b"'" | b"\"");
        let (back, along) = if moves_down {
            let up = [1.0, 0.0, 0.0, 1.0, 0.0, state.leading];
            (lines::concat(up, show.line_tm), 0.0)
        } else {
            let [a, b, _, _, e, f] = show.line_tm;
            let (dx, dy) = (show.tm[4] - e, show.tm[5] - f);
            (show.line_tm, (dx * a + dy * b) / (a * a + b * b))
        };
        new.content = format!("{} Tm\n{body}{} Tm\n", matrix(tm), matrix(back));
        if along.abs() > 1e-4 {
            let n = shift(along, state.size, state.stretch);
            new.content.push_str(&format!("[{}] TJ\n", num(n)));
        }
        Ok(new)
    }

    /// Lays `text` out in `primary` (and fallbacks), writing it to `body`.
    /// Returns its width in text space.
    #[allow(clippy::too_many_arguments)]
    fn shape(
        &self,
        new: &mut NewText,
        body: &mut String,
        show: &Show,
        primary: Arc<LoadedFont>,
        font: &PageFont,
        line: &Line,
        text: &str,
    ) -> Result<f32> {
        // Laid out big and scaled: the size here may be 1, with the matrix doing the rest.
        const SIZE: f32 = 100.0;
        let state = &show.state;
        let has_letters = line.text.chars().any(char::is_alphabetic);
        let style = TextStyle {
            font: TextFont::default(),
            size: SIZE,
            bold: font.name.bold,
            align: Default::default(),
            valign: Default::default(),
            direction: match (has_letters, line.rtl) {
                (false, _) => TextDirection::Auto,
                (true, true) => TextDirection::Rtl,
                (true, false) => TextDirection::Ltr,
            },
            width: None,
            height: None,
        };
        let layout = textlayout::layout_in(text, &style, primary);
        // Glyph 0 is the empty box a font draws for a character it lacks.
        if let Some(g) = layout.glyphs.iter().find(|g| g.glyph == 0) {
            let missing = layout.text[g.cluster..].chars().next();
            return Err(Error::new(
                ErrorCode::Internal,
                format!("no font here has {missing:?}"),
            ));
        }
        let texts = layout.glyph_texts();
        let baseline = layout.glyphs.first().map_or(0.0, |g| g.y);
        let baseline = layout.glyphs.iter().fold(baseline, |b, g| {
            // Marks are moved off the baseline; the letters sit on it.
            if g.advance > 0.0 { g.y } else { b }
        });
        let scale = state.size / SIZE;

        let taken = &self.walk.parts[show.part].fonts;
        let mut free = (0..)
            .map(|i| format!("RivetE{i}"))
            .filter(|n| !taken.contains_key(n.as_bytes()));
        let mut slots: HashMap<usize, usize> = HashMap::new();

        body.push_str("0 Tc 0 Tw\n");
        let mut current = usize::MAX;
        let mut rise = state.rise;
        let mut pen = 0.0f32;
        for (g, text) in layout.glyphs.iter().zip(&texts) {
            let slot = *slots.entry(g.font).or_insert_with(|| {
                let name = free.next().expect("endless");
                new.fonts
                    .push((name, layout.fonts[g.font].clone(), embed::Used::default()));
                new.fonts.len() - 1
            });
            let (name, face, used) = &mut new.fonts[slot];
            if slot != current {
                body.push_str(&format!("/{name} {} Tf\n", num(state.size)));
                current = slot;
            }
            let raised = state.rise + (baseline - g.y) * scale;
            if (raised - rise).abs() > 1e-3 {
                body.push_str(&format!("{} Ts\n", num(raised)));
                rise = raised;
            }
            let x = g.x * scale;
            // `Tz` stretches moves and widths alike, so it's left out of both.
            let gap = shift(x - pen, state.size, 1.0);
            let code = hex(u32::from(used.code(g.glyph, text)), 2);
            if gap.abs() > 0.05 {
                body.push_str(&format!("[{} {code}] TJ\n", num(gap)));
            } else {
                body.push_str(&format!("{code} Tj\n"));
            }
            pen = x + embed::width(face, g.glyph) / 1000.0 * state.size;
        }
        // Back to the settings the following text expects.
        if rise != state.rise {
            body.push_str(&format!("{} Ts\n", num(state.rise)));
        }
        body.push_str(&format!(
            "{} {} Tf {} Tc {} Tw\n",
            name(&state.font),
            num(state.size),
            num(state.char_space),
            num(state.word_space),
        ));
        Ok(layout.width * scale * state.stretch)
    }
}

/// Text whose characters are drawn one by one, left to right: no joining,
/// reordering or marks to place.
fn is_simple(c: char) -> bool {
    !direction::is_rtl_letter(c)
        && ((c as u32) < 0x300
            || (0x370..0x530).contains(&(c as u32))
            || (0x2010..0x2C00).contains(&(c as u32)))
}

/// Where a page starts and ends from left to right, in points.
fn sides(doc: &Document, page: ObjectId) -> (f32, f32) {
    let find = |key: &[u8]| {
        let mut node = doc.get_dictionary(page).ok()?;
        for _ in 0..64 {
            if let Ok(Object::Array(ends)) = node.get_deref(key, doc) {
                let end = |i: usize| doc.dereference(ends.get(i)?).ok()?.1.as_float().ok();
                let (a, b) = (end(0)?, end(2)?);
                return Some((a.min(b), a.max(b)));
            }
            let parent = node.get(b"Parent").ok()?.as_reference().ok()?;
            node = doc.get_dictionary(parent).ok()?;
        }
        None
    };
    let paper = find(b"MediaBox").unwrap_or((0.0, 612.0));
    match find(b"CropBox") {
        Some((left, right)) => (left.max(paper.0), right.min(paper.1)),
        None => paper,
    }
}

/// The same font as `font`, installed on this computer.
fn installed(font: &PageFont) -> Option<(String, Arc<LoadedFont>)> {
    let name = &font.name;
    fonts::find_named(
        &name.postscript,
        name.family.as_deref(),
        name.bold,
        name.italic,
    )
}

/// The font to write in when the file's own can't be used.
fn replacement(font: &PageFont) -> (Arc<LoadedFont>, NewFont) {
    let mut embedding_forbidden = false;
    if let Some((family, loaded)) = installed(font) {
        if embed::may_embed(&loaded) {
            return (loaded, NewFont::Installed { family });
        }
        embedding_forbidden = true;
    }
    let family = if font.serif { "Amiri" } else { "Rubik" }.to_owned();
    let loaded = fonts::load(
        &TextFont {
            family: family.clone(),
            bundled: true,
        },
        font.name.bold,
    );
    (
        loaded,
        NewFont::Substitute {
            family,
            embedding_forbidden,
        },
    )
}

/// The `TJ` number that moves the pen by `x` (text space).
fn shift(x: f32, size: f32, stretch: f32) -> f32 {
    let unit = size * stretch;
    if unit == 0.0 { 0.0 } else { -x * 1000.0 / unit }
}

/// A number as content: short, and never in exponent form.
fn num(n: f32) -> String {
    let text = format!("{n:.5}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

fn matrix(m: Matrix) -> String {
    m.map(num).join(" ")
}

fn hex(code: u32, bytes: usize) -> String {
    let digits: String = pdffont::code_to_bytes(code, bytes)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    format!("<{digits}>")
}

/// A resource name as content.
fn name(raw: &[u8]) -> String {
    let mut out = String::from("/");
    for &b in raw {
        if b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.' | b'+') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("#{b:02X}"));
        }
    }
    out
}
