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

mod content;
mod embed;
mod lines;
mod pdffont;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use lopdf::{Dictionary, Document, ObjectId, Stream};

use crate::fonts::{self, LoadedFont, TextFont};
use crate::textlayout::{self, TextDirection, TextStyle};
use crate::{Error, ErrorCode, Result, direction};
use content::Op;
use lines::{Item, Line, Matrix, Walk};
use pdffont::PageFont;

/// A line of text on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct TextLine {
    /// Its text in reading order. U+FFFD stands for letters the file draws
    /// without saying which they are.
    pub text: String,
    /// Where it starts and ends on its baseline, in PDF points.
    pub start: (f32, f32),
    pub end: (f32, f32),
    /// Text size on the page, in points.
    pub size: f32,
    pub rtl: bool,
    pub font: LineFont,
}

/// The font most of a line is written in.
#[derive(Debug, Clone, PartialEq)]
pub struct LineFont {
    /// Its name as the file has it.
    pub raw_name: String,
    /// Its family, if the name says it.
    pub family: Option<String>,
    pub bold: bool,
    pub italic: bool,
    pub embedded: bool,
    pub subset: bool,
    /// The same font installed on this computer, by its own name.
    pub installed: Option<String>,
}

/// A page's text lines, and what couldn't be read.
#[derive(Debug, Clone, PartialEq)]
pub struct PageLines {
    pub lines: Vec<TextLine>,
    /// Text operators in fonts that can't be edited, by why.
    pub skipped: Vec<(&'static str, usize)>,
    /// Drawn objects (pictures, or groups that may hold more text).
    pub objects: usize,
}

/// The font new text was written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NewFont {
    /// The one in the file.
    Original,
    /// The same one, from this computer.
    Installed(String),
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
    let lines = page
        .lines
        .iter()
        .map(|line| {
            let (font, glyph) = page.main_font(line);
            let ends = |i: Option<&usize>| &page.walk.glyphs[*i.expect("lines have glyphs")];
            TextLine {
                text: line.text.clone(),
                start: ends(line.glyphs.first()).start,
                end: ends(line.glyphs.last()).end,
                size: page.walk.glyphs[glyph].size,
                rtl: line.rtl,
                font: LineFont {
                    raw_name: font.raw_name.clone(),
                    family: font.name.family.clone(),
                    bold: font.name.bold,
                    italic: font.name.italic,
                    embedded: font.embedded,
                    subset: font.subset,
                    installed: installed(font).map(|(family, _)| family),
                },
            }
        })
        .collect();
    let mut skipped: Vec<_> = page.walk.skipped.iter().map(|(&w, &n)| (w, n)).collect();
    skipped.sort_unstable();
    Ok(PageLines {
        lines,
        skipped,
        objects: page.walk.forms,
    })
}

/// Writes `text` instead of line `line` (as [`text_lines`] numbers them) of
/// page `index`. Returns the changed file and the font used. An empty `text`
/// removes the line. The old text is gone from the returned file.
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
    let (font, main) = page.main_font(line);

    // The new text goes where the line's main font is first used, so it gets
    // the colour and layer of that text.
    let main_font = &page.walk.shows[page.walk.glyphs[main].show].state.font;
    let place = line
        .glyphs
        .iter()
        .map(|&g| page.walk.glyphs[g].show)
        .filter(|&s| page.walk.shows[s].state.font == *main_font)
        .min()
        .expect("the main font is one of the line's");
    let new = page.write(&doc, font, line, place, text)?;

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
        changes.push((page.ops[span].range.clone(), "\n/Span BMC".to_owned()));
    }
    changes.sort_unstable_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut content = page.content.clone();
    for (range, replacement) in changes {
        content.splice(range, replacement.into_bytes());
    }

    let page_id = page.id;
    for (name, font, used) in &new.fonts {
        let id = embed::add(&mut doc, font, used)?;
        crate::hiddentext::add_to_resources(&mut doc, page_id, name, id).ok_or_else(|| {
            Error::new(ErrorCode::InvalidPdf, "the page's fonts can't be changed")
        })?;
    }
    let mut stream = Stream::new(Dictionary::new(), content);
    let _ = stream.compress(); // Left as it is when it doesn't get smaller.
    let stream = doc.add_object(stream);
    doc.get_dictionary_mut(page_id)
        .map_err(invalid)?
        .set("Contents", stream);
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
    id: ObjectId,
    content: Vec<u8>,
    ops: Vec<Op>,
    fonts: HashMap<Vec<u8>, std::result::Result<PageFont, &'static str>>,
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
        let content = doc.get_page_content(id);
        let ops = content::parse(&content);
        let fonts = doc
            .get_page_fonts(id)
            .map_err(invalid)?
            .into_iter()
            .map(|(name, dict)| (name, PageFont::read(doc, dict)))
            .collect();
        let walk = lines::walk(&ops, &fonts);
        let lines = lines::lines(&walk);
        Ok(Self {
            id,
            content,
            ops,
            fonts,
            walk,
            lines,
        })
    }

    fn op(&self, show: usize) -> &Op {
        &self.ops[self.walk.shows[show].op]
    }

    /// The font that draws most of a line's letters, and a glyph in it.
    fn main_font(&self, line: &Line) -> (&PageFont, usize) {
        let mut counts: HashMap<(&[u8], u32), (usize, usize)> = HashMap::new();
        for &g in &line.glyphs {
            let glyph = &self.walk.glyphs[g];
            let font = &self.walk.shows[glyph.show].state.font;
            let letters = glyph.text.trim().chars().count();
            let entry = counts
                .entry((font, (glyph.size * 100.0) as u32))
                .or_insert((0, g));
            entry.0 += letters;
        }
        let (&(name, _), &(_, glyph)) = counts
            .iter()
            .max_by_key(|(_, (letters, glyph))| (*letters, std::cmp::Reverse(*glyph)))
            .expect("lines have glyphs");
        let font = self.fonts[name].as_ref().expect("its glyphs were read");
        (font, glyph)
    }

    /// The operator of `show` without the glyphs in `removed`: the pen moves
    /// over them instead.
    fn without(&self, show: usize, removed: &HashSet<usize>) -> String {
        let op = self.op(show);
        let show = &self.walk.shows[show];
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
                        let bytes = self.fonts[&state.font].as_ref().map_or(1, |f| f.code_bytes);
                        out.push_str(&hex(glyph.code, bytes));
                    }
                }
            }
        }
        flush(&mut out, &mut skip);
        out.push_str("] TJ");
        out
    }

    /// `text` as content to go right before the operator of `place`,
    /// leaving everything as that operator expects it.
    fn write(
        &self,
        doc: &Document,
        font: &PageFont,
        line: &Line,
        place: usize,
        text: &str,
    ) -> Result<NewText> {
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
        let show = &self.walk.shows[place];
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
            .filter(|g| self.walk.shows[g.show].state.font == state.font)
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
            self.shape(doc, &mut new, &mut body, state, primary, font, line, &text)?
        };

        // Where it goes: the same start (the right end of right-to-left text).
        let anchor = if line.rtl {
            &self.walk.glyphs[*line.glyphs.last().expect("lines have glyphs")]
        } else {
            &self.walk.glyphs[line.glyphs[0]]
        };
        let anchor_show = &self.walk.shows[anchor.show];
        let from = if line.rtl {
            let own = anchor.advance - anchor_show.state.char_space * anchor_show.state.stretch;
            own - width
        } else {
            0.0
        };
        let on_page = lines::concat(lines::advance(anchor.tm, from), anchor_show.ctm);
        let tm = lines::concat(on_page, lines::invert(show.ctm).ok_or_else(unfit)?);

        // An operator that moves to the next line does so after this; the
        // state to come back to is the one before that.
        let moves_down = matches!(self.op(place).name.as_slice(), b"'" | b"\"");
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
        doc: &Document,
        new: &mut NewText,
        body: &mut String,
        state: &lines::TextState,
        primary: Arc<LoadedFont>,
        font: &PageFont,
        line: &Line,
        text: &str,
    ) -> Result<f32> {
        // Laid out big and scaled: the size here may be 1, with the matrix doing the rest.
        const SIZE: f32 = 100.0;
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

        let taken: HashSet<Vec<u8>> = doc
            .get_page_fonts(self.id)
            .map(|f| f.into_keys().collect())
            .unwrap_or_default();
        let mut free = (0..)
            .map(|i| format!("RivetE{i}"))
            .filter(|n| !taken.contains(n.as_bytes()));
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
            return (loaded, NewFont::Installed(family));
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
