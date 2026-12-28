//! Writing a line's new text. Words that stay keep their glyphs, in the
//! operators that draw them now, moved to their new place; words that go only
//! move the pen; new ones are written before an operator beside them, so they
//! get its colour and layer.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::sync::Arc;

use lopdf::{Document, ObjectId};
use skrifa::MetadataProvider;
use unicode_bidi::Level;

use super::lines::{self, Item, Line, Matrix, Piece, Place, Script, Show, mirror};
use super::paragraphs::{self, Shape};
use super::pdffont::{self, PageFont, UNREADABLE};
use super::reflow::{self, Breaks};
use super::sent::{self, Sent};
use super::words::{self, Bit};
use super::{LineAlign, LineChange, LineOutcome, NewFont, Page, embed, parts};
use crate::fonts::{self, LoadedFont, TextFont};
use crate::textlayout::{self, TextDirection, TextStyle};
use crate::{Error, ErrorCode, Result, direction};

/// Text is never shrunk below this share of its size.
pub(super) const LEAST_SHRINK: f32 = 0.5;
/// A usual space, in font sizes.
const SPACE: f32 = 0.25;

/// Changes a line of `page` in `doc`.
pub(super) fn change(
    doc: &mut Document,
    page: ObjectId,
    change: &LineChange,
) -> Result<LineOutcome> {
    let page = Page::read(doc, page);
    let number = change.line as usize;
    let gone = || Error::new(ErrorCode::Internal, "no such line");
    let joined = if change.paragraph {
        let paragraph = page.paragraphs.iter().find(|p| p.contains(&number));
        Some(paragraphs::join(&page.lines, paragraph.ok_or_else(gone)?))
    } else {
        None
    };
    let line = match &joined {
        Some((line, _)) => line,
        None => page.lines.get(number).ok_or_else(gone)?,
    };
    if change.was.as_ref().is_some_and(|was| *was != line.text) {
        return Err(gone());
    }
    let clean = |text: &str| -> String {
        text.chars()
            .map(|c| if c.is_whitespace() { ' ' } else { c })
            .filter(|c| !c.is_control())
            .collect()
    };
    let (plan, laid) = match &joined {
        Some((_, shape)) => {
            let lines: Vec<String> = change.text.split('\n').map(clean).collect();
            let (text, breaks): (String, Breaks) = reflow::one_line(&lines.join("\n"));
            let plan = Plan::new(&page, line, &text, change.font.as_ref(), Some(shape))?;
            let laid = plan.lay_out_paragraph(shape, &breaks, change.shrink);
            (plan, laid)
        }
        None => {
            let text = clean(&change.text);
            let plan = Plan::new(&page, line, text.trim(), change.font.as_ref(), None)?;
            let laid = plan.lay_out(change.shrink);
            (plan, laid)
        }
    };

    // Rewrite the content from its end, so earlier positions stay right.
    let mut changes: Vec<(Range<usize>, String)> = Vec::new();
    let drawn = line.glyphs.iter().chain(&laid.strays);
    let mut shows: Vec<usize> = drawn.map(|&g| page.walk.glyphs[g].show).collect();
    shows.sort_unstable();
    shows.dedup();
    let mut fonts = NewFonts::new(&page, line);
    for show in shows {
        if let Some(redrawn) = plan.redraw(show, &laid, &mut fonts)? {
            // Operators may follow each other without a space ("0 0 Tm[<01>]TJ").
            changes.push((page.op(show).range.clone(), format!("\n{redrawn}")));
        }
    }
    // Marks that say what the old text reads as would hide the new text from
    // search and copying, and keep the old in the file.
    for span in plan.stale_spans(&laid) {
        let range = page.walk.parts[line.part].ops[span].range.clone();
        changes.push((range, "\n/Span BMC".to_owned()));
    }
    changes.sort_by_key(|(range, _)| std::cmp::Reverse(range.start));
    let mut content = page.walk.parts[line.part].content.clone();
    for (range, replacement) in changes {
        content.splice(range, replacement.into_bytes());
    }

    let mut added = Vec::new();
    for (name, font, used) in &fonts.list {
        added.push((name.clone(), embed::add(doc, font, used)?));
    }
    parts::store(doc, &page.walk.parts, line.part, content, added);
    Ok(LineOutcome {
        font: plan.font_used(),
        fits: laid.fits,
    })
}

/// What a line becomes: its bits in reading order, and the new ones in hunks.
pub(super) struct Plan<'a> {
    pub page: &'a Page,
    /// The line, or a paragraph's lines as one.
    pub line: &'a Line,
    shape: Option<&'a Shape>,
    pub bits: Vec<Bit>,
    /// Which way each bit runs.
    pub levels: Vec<Level>,
    hunks: Vec<Hunk>,
    /// Which hunk each new bit is in, and which of its texts it is.
    texts: HashMap<usize, (usize, usize)>,
}

/// New text without old in it, written in one font.
struct Hunk {
    /// The glyph whose look it takes, and before which it's drawn, or after.
    /// (Readers take text in the order it's drawn.)
    base: usize,
    after: bool,
    face: Face,
    /// Page points to a font size (`base`'s times the face's own factor).
    em: f32,
    texts: Vec<Letters>,
}

enum Face {
    /// The file's own font.
    Original,
    /// Another, and how much bigger it's written to look the same size.
    Other(NewFont, f32),
}

/// Text ready to be drawn, measured in font sizes from its left end.
#[derive(Default)]
struct Letters {
    draws: Vec<Draw>,
    width: f32,
}

struct Draw {
    /// What draws it: a code of the file's font, or a glyph of another with
    /// what it stands for.
    ink: Ink,
    x: f32,
    /// How far it's raised.
    up: f32,
    /// How far it moves the pen by itself.
    advance: f32,
}

enum Ink {
    Code(u32),
    Glyph(Arc<LoadedFont>, u32, String),
}

/// Where everything goes.
pub(super) struct Laid {
    /// How far along the line each old glyph that stays is drawn (its origin),
    /// and how far it moves up from its baseline.
    pub kept: HashMap<usize, (f32, f32)>,
    /// How far along the line each new bit starts, and the baseline it's on.
    pub new: HashMap<usize, (f32, f32)>,
    /// The order the bits are seen in, from left to right, line by line.
    pub order: Vec<usize>,
    /// How much smaller everything is drawn (1: as it is).
    pub scale: f32,
    pub fits: bool,
    /// Spaces of no line (at the ends of this one, or between columns) that
    /// it now reaches over. They'd cut its words, so they go.
    pub strays: Vec<usize>,
    /// Old glyphs drawn elsewhere in the content.
    pub sent: Vec<Sent>,
}

impl<'a> Plan<'a> {
    fn new(
        page: &'a Page,
        line: &'a Line,
        text: &str,
        chosen: Option<&TextFont>,
        shape: Option<&'a Shape>,
    ) -> Result<Self> {
        let pieces = &line.pieces;
        // (A paragraph's lines all are, or they wouldn't be one.)
        let mut bits = if shape.is_some() || words::in_order(pieces, line.rtl) {
            words::plan(pieces, text)
        } else {
            words::plan(&[], text)
        };
        // Nothing was drawn between a paragraph's lines. Words from two of them
        // need a real space when they come next to each other.
        if let Some(shape) = shape {
            for bit in &mut bits {
                if let Bit::Kept(p) = bit
                    && shape.lines.iter().any(|l| l.pieces.end == *p)
                {
                    *bit = Bit::Gap(" ".to_owned(), Some(shape.space));
                }
            }
        }
        let keeps = |bits: &[Bit]| bits.iter().any(|b| matches!(b, Bit::Kept(_)));
        // Text that has nothing of the old has its own direction.
        let rtl = if keeps(&bits) || !text.chars().any(char::is_alphabetic) {
            line.rtl
        } else {
            direction::is_rtl_text(text)
        };
        let directed = words::directions(std::mem::take(&mut bits), pieces, rtl);

        let mut hunks: Vec<Hunk> = Vec::new();
        let mut texts = HashMap::new();
        let mut at = 0;
        while at < directed.len() {
            if matches!(directed[at].0, Bit::Kept(_)) {
                at += 1;
                continue;
            }
            let new = directed[at..]
                .iter()
                .take_while(|(b, _)| !matches!(b, Bit::Kept(_)));
            let end = at + new.count();
            let piece = |bit: Option<&(Bit, _)>| match bit {
                Some((Bit::Kept(i), _)) => Some(*i),
                _ => None,
            };
            let before = at.checked_sub(1).and_then(|b| piece(directed.get(b)));
            let after = piece(directed.get(end));
            let (base, after) = base(page, line, before, after);
            let written: Vec<(&str, bool)> = directed[at..end]
                .iter()
                .map(|(bit, level)| (bit.text(pieces), level.is_rtl()))
                .collect();
            for i in at..end {
                texts.insert(i, (hunks.len(), i - at));
            }
            hunks.push(Hunk::new(page, (base, after), &written, chosen)?);
            at = end;
        }
        let (bits, levels) = directed.into_iter().unzip();
        Ok(Self {
            page,
            line,
            shape,
            bits,
            levels,
            hunks,
            texts,
        })
    }

    /// The most telling of the fonts new text is written in.
    fn font_used(&self) -> NewFont {
        let fonts = self.hunks.iter().filter_map(|h| match &h.face {
            Face::Original => None,
            Face::Other(font, _) => Some(font),
        });
        fonts
            .max_by_key(|f| matches!(f, NewFont::Substitute { .. }))
            .cloned()
            .unwrap_or(NewFont::Original)
    }

    pub fn is_gap(&self, bit: usize) -> bool {
        self.bits[bit].is_gap(&self.line.pieces)
    }

    /// Puts the bits `seen` next to each other, from 0: how far each moves,
    /// and how wide they are. Old pieces that were next to each other move
    /// together. A space is `usual` wide, old ones as wide as they are or all
    /// `even`, and `extra` more.
    pub fn run(
        &self,
        seen: &[usize],
        usual: f32,
        even: Option<f32>,
        extra: f32,
    ) -> (Vec<f32>, f32) {
        let pieces = &self.line.pieces;
        let mut moved = Vec::with_capacity(seen.len());
        let mut pen = 0.0f32;
        let mut last: Option<(usize, f32)> = None;
        for &i in seen {
            let even = even.filter(|_| self.is_gap(i));
            let spaces = |text: &str, one: f32| one * text.chars().count() as f32;
            match (&self.bits[i], even) {
                (Bit::Kept(p), None) => {
                    let piece = &pieces[*p];
                    let by = match last {
                        Some((seat, by)) if piece.seat == seat + 1 => by,
                        _ => pen - piece.from,
                    };
                    moved.push(by);
                    pen = pen.max(piece.to + by);
                    last = Some((piece.seat, by));
                }
                (Bit::Kept(p), Some(even)) => {
                    moved.push(pen - pieces[*p].from);
                    pen += spaces(&pieces[*p].text, even);
                    last = None;
                }
                (new, _) => {
                    moved.push(pen);
                    pen += match (new, even) {
                        (Bit::Gap(text, _), Some(even)) => spaces(text, even),
                        (Bit::Gap(_, Some(width)), None) => *width,
                        (Bit::Gap(text, None), None) => spaces(text, usual),
                        _ => {
                            let (hunk, text) = self.texts[&i];
                            let hunk = &self.hunks[hunk];
                            hunk.texts[text].width * hunk.em
                        }
                    };
                    last = None;
                }
            }
            if self.is_gap(i) {
                pen += extra;
                last = last.map(|(seat, by)| (seat, by + extra));
            }
        }
        (moved, pen)
    }

    fn lay_out(&self, shrink: bool) -> Laid {
        let pieces = &self.line.pieces;
        let place = &self.line.place;
        let usual = usual_gap(pieces, place.size);
        let order = words::seen(&self.levels);
        let (mut moved, mut width) = self.run(&order, usual, None, 0.0);

        // A stretched line is stretched again, unless too little is left of it.
        let full = place.to - place.from;
        let mut stretched = false;
        let gaps = (0..self.bits.len()).filter(|&i| self.is_gap(i)).count() as f32;
        if self.line.align == LineAlign::Justify && gaps > 0.0 {
            let extra = (full - width) / gaps;
            let least = (0.6 * SPACE * place.size).min(usual) - usual;
            let most = (0.75 * place.size).max(2.0 * usual) - usual;
            if extra <= most {
                (moved, width) = self.run(&order, usual, None, extra.max(least));
                stretched = extra >= least;
            }
        }

        let (left, right) = room(self.page, self.line);
        let limit = match self.line.align {
            LineAlign::Left => right - place.from,
            LineAlign::Right => place.to - left,
            LineAlign::Center => {
                let middle = (place.from + place.to) / 2.0;
                2.0 * (middle - left).min(right - middle)
            }
            LineAlign::Justify => full,
        };
        // What was there fits, however tight.
        let limit = limit.max(full) + 0.01 * place.size;
        let fits = width <= limit;
        let scale = if shrink && !fits {
            (limit / width).max(LEAST_SHRINK)
        } else {
            1.0
        };

        // What the line's alignment keeps in place stays there.
        let wide = width * scale;
        let start = match self.line.align {
            LineAlign::Left => place.from,
            LineAlign::Right => place.to - wide,
            LineAlign::Center => (place.from + place.to - wide) / 2.0,
            LineAlign::Justify if self.line.rtl && !stretched => place.to - wide,
            LineAlign::Justify => place.from,
        };
        let mut laid = Laid {
            kept: HashMap::new(),
            new: HashMap::new(),
            order: Vec::new(),
            sent: Vec::new(),
            scale,
            strays: self.strays(place.across, start, start + wide),
            fits: fits || shrink && scale > LEAST_SHRINK,
        };
        for (&i, by) in order.iter().zip(moved) {
            match &self.bits[i] {
                Bit::Kept(p) => {
                    for &g in &pieces[*p].glyphs {
                        let now = along(place, self.page.walk.glyphs[g].start);
                        laid.kept.insert(g, (start + scale * (now + by), 0.0));
                    }
                }
                _ => {
                    laid.new.insert(i, (start + scale * by, place.across));
                }
            }
        }
        laid.order = order;
        laid
    }

    /// Spaces of no line where text on the baseline `across` now goes.
    pub fn strays(&self, on: f32, from: f32, to: f32) -> Vec<usize> {
        let (place, walk) = (&self.line.place, &self.page.walk);
        let lines = self.page.lines.iter();
        let in_lines: HashSet<usize> = lines.flat_map(|l| l.glyphs.iter().copied()).collect();
        let near = |&g: &usize| {
            let glyph = &walk.glyphs[g];
            let across = glyph.start.1 * place.way.0 - glyph.start.0 * place.way.1;
            glyph.blank
                && walk.shows[glyph.show].part == self.line.part
                && (across - on).abs() < 0.5 * place.size
                && along(place, glyph.end) > from - place.size
                && along(place, glyph.start) < to + place.size
                && !in_lines.contains(&g)
        };
        (0..walk.glyphs.len()).filter(near).collect()
    }

    /// The baseline of the line glyph `g` was on.
    fn home(&self, g: usize) -> f32 {
        let home = self.shape.and_then(|s| s.homes.get(&g));
        home.copied().unwrap_or(self.line.place.across)
    }

    /// Hunk `number` as content to go into the operator that draws its base
    /// glyph, where the pen is at `pen` (text space), leaving everything as it
    /// was there.
    fn write(
        &self,
        number: usize,
        hunk: &Hunk,
        laid: &Laid,
        fonts: &mut NewFonts,
        pen: f64,
    ) -> Result<String> {
        let base = &self.page.walk.glyphs[hunk.base];
        let show = &self.page.walk.shows[base.show];
        let state = &show.state;
        if state.size == 0.0 || state.stretch == 0.0 {
            return Err(unplaced());
        }
        let factor = match &hunk.face {
            Face::Original => 1.0,
            Face::Other(_, factor) => *factor,
        };
        let size = state.size * factor * laid.scale;
        let em = hunk.em * laid.scale;
        let on_page = lines::concat(base.tm, show.ctm);
        let unit = on_page[0].hypot(on_page[1]) * state.size.signum();
        let now = along(&self.line.place, base.start);
        let home = self.home(hunk.base);
        let back = lines::invert(show.ctm).ok_or_else(unplaced)?;

        let mut out = String::new();
        if state.char_space != 0.0 {
            out.push_str("0 Tc ");
        }
        if state.word_space != 0.0 {
            out.push_str("0 Tw ");
        }
        // The font and rise set now.
        let mut set: Option<(String, f32)> = None;
        let mut rise = state.rise;
        // Where it starts, on which baseline, and the pen in it.
        let mut stretch: Option<(f32, f32, f32)> = None;
        let mut open = false;
        for &i in &laid.order {
            let text = match self.texts.get(&i) {
                Some(&(of, text)) if of == number && laid.new.contains_key(&i) => text,
                _ => {
                    stretch = None;
                    continue;
                }
            };
            let (from, across) = laid.new[&i];
            let (origin, mut pen) = match stretch {
                Some((origin, on, pen)) if on == across => (origin, pen),
                _ => {
                    if std::mem::take(&mut open) {
                        out.push_str("] TJ\n");
                    }
                    let tm = lines::advance(on_page, (from - now) / unit);
                    let tm = self.raised(tm, across - home);
                    out.push_str(&format!("{} Tm\n", matrix(lines::concat(tm, back))));
                    (from, 0.0)
                }
            };
            for draw in &hunk.texts[text].draws {
                let (font, code) = match &draw.ink {
                    Ink::Code(code) => {
                        let (_, raw, font) = self.page.font(hunk.base);
                        (name(raw), hex(*code, font.code_bytes))
                    }
                    Ink::Glyph(font, glyph, text) => fonts.code(font, *glyph, text),
                };
                let raised = laid.scale * state.rise + draw.up * size;
                let wanted = (font, size);
                let now_set = set.clone().unwrap_or((name(&state.font), state.size));
                if now_set != wanted || (raised - rise).abs() > 1e-3 {
                    if std::mem::take(&mut open) {
                        out.push_str("] TJ\n");
                    }
                    if now_set != wanted {
                        out.push_str(&format!("{} {} Tf\n", wanted.0, num(size)));
                        set = Some(wanted);
                    }
                    if (raised - rise).abs() > 1e-3 {
                        out.push_str(&format!("{} Ts\n", num(raised)));
                        rise = raised;
                    }
                }
                if !std::mem::replace(&mut open, true) {
                    out.push('[');
                }
                let x = (from - origin) / em + draw.x;
                // (`Tz` stretches moves and widths alike.)
                let gap = (pen - x) * 1000.0;
                if gap.abs() > 0.05 {
                    out.push_str(&num(gap));
                    pen = x;
                }
                out.push_str(&code);
                pen += draw.advance;
            }
            stretch = Some((origin, across, pen));
        }
        if open {
            out.push_str("] TJ\n");
        }

        // Back to the settings the following text expects.
        if set.is_some() {
            out.push_str(&format!("{} {} Tf\n", name(&state.font), num(state.size)));
        }
        for (now, was, op) in [
            (rise, state.rise, "Ts"),
            (0.0, state.char_space, "Tc"),
            (0.0, state.word_space, "Tw"),
        ] {
            if now != was {
                out.push_str(&format!("{} {op}\n", num(was)));
            }
        }
        out.push_str(&back_to(show, pen));
        Ok(out)
    }

    /// `tm` (on the page), `up` further from the line's baseline.
    pub fn raised(&self, mut tm: Matrix, up: f32) -> Matrix {
        let (x, y) = self.line.place.way;
        tm[4] -= y * up;
        tm[5] += x * up;
        tm
    }

    /// The hunks that are written, numbered: not a space where a line ends.
    fn written(&self, laid: &Laid) -> Vec<(usize, &Hunk)> {
        let bits = laid.new.keys().filter_map(|bit| self.texts.get(bit));
        let written: HashSet<usize> = bits.map(|(hunk, _)| *hunk).collect();
        let hunks = self.hunks.iter().enumerate();
        hunks.filter(|(i, _)| written.contains(i)).collect()
    }

    /// The operator of `show` with the line's glyphs where they go now, or
    /// gone, and the new text that belongs there; `None` when nothing about it changes.
    fn redraw(&self, show: usize, laid: &Laid, fonts: &mut NewFonts) -> Result<Option<String>> {
        let walk = &self.page.walk;
        let ours = self.line.glyphs.iter().chain(&laid.strays);
        let ours: HashSet<usize> = ours.copied().collect();
        let op = self.page.op(show);
        let Show {
            state, items, part, ..
        } = &walk.shows[show];
        let place = &self.line.place;
        let moved = |g: usize| {
            let (target, up) = laid.kept.get(&g)?;
            Some((target - along(place, walk.glyphs[g].start), *up))
        };
        let still = |(by, up): (f32, f32)| by.abs() < 1e-3 && up.abs() < 1e-3;
        let same =
            |g: usize| !ours.contains(&g) || laid.scale == 1.0 && moved(g).is_some_and(still);
        let glyph = |item: &Item| match item {
            Item::Glyph(g) => Some(*g),
            Item::Move(_) => None,
        };
        let here = |g: usize| walk.glyphs[g].show == show;
        let hunks = self.written(laid);
        let sent: HashSet<usize> = laid.sent.iter().flat_map(|s| &s.glyphs).copied().collect();
        if items
            .iter()
            .filter_map(glyph)
            .all(|g| same(g) && !sent.contains(&g))
            && !hunks.iter().any(|(_, h)| here(h.base))
            && !laid.sent.iter().any(|s| here(s.to))
        {
            return Ok(None);
        }

        let mut out = match op.name.as_slice() {
            b"'" => "T* ".to_owned(),
            b"\"" => format!(
                "{} Tw {} Tc T* ",
                num(state.word_space),
                num(state.char_space)
            ),
            _ => String::new(),
        };
        let bytes = walk.parts[*part].fonts[&state.font]
            .as_ref()
            .map_or(1, |f| f.code_bytes);
        let spacing = |g: usize| {
            let word = if bytes == 1 && walk.glyphs[g].code == 32 {
                state.word_space
            } else {
                0.0
            };
            f64::from((state.char_space + word) * state.stretch)
        };
        let set_scale = |out: &mut String, now: &mut f32, wanted: f32| {
            if *now != wanted {
                let size = num(state.size * wanted);
                out.push_str(&format!("] TJ {} {size} Tf [", name(&state.font)));
                *now = wanted;
            }
        };
        let mut scale = 1.0f32;
        // Where the pen would be, and where it is (text space).
        let (mut was, mut pen) = (0.0f64, 0.0f64);
        // How far above its own line it draws: words can go to other lines.
        let mut raised = 0.0f32;
        let mut left_line = false;
        out.push('[');
        for item in items {
            let g = match *item {
                Item::Move(n) => {
                    was -= f64::from(n * state.size * state.stretch) / 1000.0;
                    continue;
                }
                Item::Glyph(g) => g,
            };
            let mut insert =
                |out: &mut String, scale: &mut f32, raised: &mut f32, pen: f64, after: bool| {
                    for &(i, hunk) in &hunks {
                        if (hunk.base, hunk.after) == (g, after) {
                            set_scale(out, scale, 1.0);
                            let new = self.write(i, hunk, laid, fonts, pen)?;
                            out.push_str(&format!("] TJ\n{new}["));
                            *raised = 0.0;
                        }
                    }
                    for sent in laid.sent.iter().filter(|s| (s.to, s.after) == (g, after)) {
                        set_scale(out, scale, 1.0);
                        let moved = self.write_sent(sent, laid, pen)?;
                        out.push_str(&format!("] TJ\n{moved}["));
                        *raised = 0.0;
                    }
                    Ok::<_, Error>(())
                };
            insert(&mut out, &mut scale, &mut raised, pen, false)?;
            let glyph = &walk.glyphs[g];
            let advance = f64::from(glyph.advance);
            let page = lines::concat(glyph.tm, walk.shows[show].ctm);
            let unit = page[0].hypot(page[1]) * state.size.signum();
            let (wanted, by) = if sent.contains(&g) {
                (scale, None)
            } else if ours.contains(&g) {
                (laid.scale, moved(g))
            } else {
                (1.0, Some((0.0, 0.0)))
            };
            if let Some((by, up)) = by {
                set_scale(&mut out, &mut scale, wanted);
                // (Text squeezed to nothing has no unit, but doesn't move.)
                let step = if by == 0.0 { 0.0 } else { by / unit };
                let x = was + f64::from(step);
                let n = shift((x - pen) as f32, state.size * scale, state.stretch);
                if (up - raised).abs() > 1e-3 {
                    let tm = self.raised(lines::advance(page, step), up);
                    let back = lines::invert(walk.shows[show].ctm).ok_or_else(unplaced)?;
                    let tm = matrix(lines::concat(tm, back));
                    out.push_str(&format!("] TJ\n{tm} Tm\n["));
                    (pen, raised, left_line) = (x, up, true);
                } else if n.abs() > 0.01 {
                    out.push_str(&num(n));
                    pen = x;
                }
                out.push_str(&hex(glyph.code, bytes));
                pen += (advance - spacing(g)) * f64::from(scale) + spacing(g);
            }
            was += advance;
            insert(&mut out, &mut scale, &mut raised, pen, true)?;
        }
        set_scale(&mut out, &mut scale, 1.0);
        // (Text after it is placed from its line's start, which `Tm` moves.)
        if left_line {
            out.push_str("] TJ\n");
            out.push_str(&back_to(&walk.shows[show], was));
            return Ok(Some(out.replace("[] TJ", "")));
        }
        let n = shift((was - pen) as f32, state.size, state.stretch);
        if n.abs() > 0.01 {
            out.push_str(&num(n));
        }
        out.push_str("] TJ");
        Ok(Some(out.replace("[] TJ", "")))
    }

    /// The marks saying what text reads as whose text goes, or that new text
    /// is written under.
    fn stale_spans(&self, laid: &Laid) -> HashSet<usize> {
        let gone = self
            .line
            .glyphs
            .iter()
            .filter(|g| !laid.kept.contains_key(g));
        gone.copied()
            .chain(self.written(laid).iter().map(|(_, h)| h.base))
            .chain(laid.sent.iter().map(|s| s.to))
            .filter_map(|g| self.page.walk.glyphs[g].span)
            .collect()
    }
}

pub(super) fn unplaced() -> Error {
    Error::new(
        ErrorCode::Internal,
        "the text's position can't be worked out",
    )
}

/// Puts the pen back on `show`'s own line, `pen` (text space) from its start.
pub(super) fn back_to(show: &Show, pen: f64) -> String {
    let state = &show.state;
    let [a, b, _, _, e, f] = show.line_tm;
    let (dx, dy) = (show.tm[4] - e, show.tm[5] - f);
    let along = (dx * a + dy * b) / (a * a + b * b) + pen as f32;
    let mut out = format!("{} Tm\n", matrix(show.line_tm));
    if along.abs() > 1e-4 {
        let n = shift(along, state.size, state.stretch);
        out.push_str(&format!("[{}] TJ\n", num(n)));
    }
    out
}

/// The glyph whose look new text between the old pieces `before` and `after`
/// takes, and whether it's drawn after that glyph or before it.
fn base(page: &Page, line: &Line, before: Option<usize>, after: Option<usize>) -> (usize, bool) {
    let plain = |pieces: &[Piece]| -> Vec<usize> {
        let letters = |p: &&Piece| p.script == Script::Normal && !p.text.trim().is_empty();
        let pieces = pieces.iter().filter(letters);
        pieces.flat_map(|p| p.glyphs.iter().copied()).collect()
    };
    let from = before.map_or(0, |b| b + 1);
    let to = after.unwrap_or(line.pieces.len()).max(from);
    // Like most of what it replaces, in its place.
    let gone = plain(&line.pieces[from..to]);
    if !gone.is_empty() {
        let main = page.main_glyph(&gone);
        let first = gone.iter().copied().filter(|&g| page.alike(g, main)).min();
        return (first.unwrap_or(main), false);
    }

    // Or like the word before it (after it, for the first).
    let earlier = plain(&line.pieces[..from]);
    let later = plain(&line.pieces[to..]);
    let Some(&look) = earlier.last().or(later.first()) else {
        return (page.main_glyph(&line.glyphs), false);
    };
    // Outside the whole word, whichever end of it is drawn first.
    let word = |pieces: &mut dyn Iterator<Item = &Piece>| {
        let mut ends: Option<(usize, usize)> = None;
        for piece in pieces {
            if !piece.text.is_empty() && piece.text.trim().is_empty() {
                if ends.is_some() {
                    break;
                }
                continue;
            }
            for &g in &piece.glyphs {
                let (first, last) = ends.unwrap_or((g, g));
                ends = Some((first.min(g), last.max(g)));
            }
        }
        ends
    };
    let previous = word(&mut line.pieces[..from].iter().rev());
    let next = word(&mut line.pieces[to..].iter());
    let onwards = match (previous, next) {
        (Some(previous), Some(next)) => previous.0 < next.0,
        _ => sent::onwards(&line.pieces),
    };
    let edge = |(first, last): (usize, usize), after| (if after { last } else { first }, after);
    let places = [
        previous.map(|ends| edge(ends, onwards)),
        next.map(|ends| edge(ends, !onwards)),
    ];
    places
        .into_iter()
        .flatten()
        .find(|(g, _)| page.alike(*g, look))
        .unwrap_or((look, earlier.is_empty() != onwards))
}

impl Hunk {
    /// `texts` (and whether each is right-to-left) as `base` looks.
    fn new(
        page: &Page,
        (base, after): (usize, bool),
        texts: &[(&str, bool)],
        chosen: Option<&TextFont>,
    ) -> Result<Self> {
        let (part, raw_name, font) = page.font(base);
        let glyph = &page.walk.glyphs[base];
        let state = &page.walk.shows[glyph.show].state;
        let on_page = lines::concat(glyph.tm, page.walk.shows[glyph.show].ctm);
        let em = (on_page[0].hypot(on_page[1]) * state.size * state.stretch).abs();
        let all: String = texts.iter().map(|t| t.0).collect();
        if all.contains(UNREADABLE) {
            return Err(Error::new(
                ErrorCode::UnreadableLetter,
                "a changed word has a letter the file doesn't name",
            ));
        }

        let seen: HashSet<u32> = page
            .walk
            .glyphs
            .iter()
            .filter(|g| {
                let other = &page.walk.shows[g.show];
                other.part == part && other.state.font == raw_name
            })
            .map(|g| g.code)
            .collect();
        let own = |(text, rtl): &(&str, bool)| {
            let turned: String = text
                .chars()
                .map(|c| if *rtl { mirror(c) } else { c })
                .collect();
            let mut out = Letters::default();
            for code in font.encode(&turned, &seen)? {
                let Some(code) = code else {
                    out.width += SPACE; // The font has no space: leave a gap.
                    continue;
                };
                let advance = font.width(code) / 1000.0;
                out.draws.push(Draw {
                    ink: Ink::Code(code),
                    x: out.width,
                    up: 0.0,
                    advance,
                });
                let mut step = state.char_space;
                if font.code_bytes == 1 && code == 32 {
                    step += state.word_space;
                }
                out.width += advance + step / state.size;
            }
            Some(out)
        };
        if chosen.is_none()
            && all.chars().all(is_simple)
            && let Some(texts) = texts.iter().map(own).collect()
        {
            return Ok(Self {
                base,
                after,
                face: Face::Original,
                em,
                texts,
            });
        }

        let (loaded, used) = match chosen {
            Some(chosen) => {
                let loaded = fonts::load(chosen, font.name.bold);
                if !embed::may_embed(&loaded) {
                    return Err(Error::new(ErrorCode::FontNotEmbeddable, &*chosen.family));
                }
                let family = chosen.family.clone();
                (loaded, NewFont::Chosen { family })
            }
            None => replacement(font),
        };
        let factor = match used {
            NewFont::Installed { .. } => 1.0,
            _ => font.size_match(&loaded, &all),
        };
        let texts = texts
            .iter()
            .map(|(text, rtl)| shape(text, *rtl, loaded.clone(), font.name.bold))
            .collect::<Result<_>>()?;
        Ok(Self {
            base,
            after,
            face: Face::Other(used, factor),
            em: em * factor,
            texts,
        })
    }
}

/// Lays `text` out in `primary` (and fallbacks).
fn shape(text: &str, rtl: bool, primary: Arc<LoadedFont>, bold: bool) -> Result<Letters> {
    const SIZE: f32 = 100.0;
    let style = TextStyle {
        font: TextFont::default(),
        size: SIZE,
        bold,
        align: Default::default(),
        valign: Default::default(),
        direction: if rtl {
            TextDirection::Rtl
        } else {
            TextDirection::Ltr
        },
        width: None,
        height: None,
    };
    // Layout leaves spaces at the end out; as glyphs they keep words apart for
    // every reader. (How wide the gap is, the line says.)
    if text.trim().is_empty() {
        let space = primary.font_ref().charmap().map(' ');
        let draws =
            space.map(|glyph| (0..text.len()).map(move |i| (glyph.to_u32(), i as f32 * SPACE)));
        let draws = draws.into_iter().flatten().map(|(glyph, x)| Draw {
            advance: embed::width(&primary, glyph) / 1000.0,
            ink: Ink::Glyph(primary.clone(), glyph, " ".to_owned()),
            x,
            up: 0.0,
        });
        return Ok(Letters {
            draws: draws.collect(),
            width: text.len() as f32 * SPACE,
        });
    }
    let layout = textlayout::layout_in(text, &style, primary);
    // Glyph 0 is the empty box a font draws for a character it lacks.
    if let Some(g) = layout.glyphs.iter().find(|g| g.glyph == 0) {
        let missing = layout.text[g.cluster..].chars().next();
        return Err(Error::new(
            ErrorCode::NoFontForLetter,
            format!("no font here has {missing:?}"),
        ));
    }
    // Marks are moved off the baseline; the letters sit on it.
    let on_line = layout.glyphs.iter().rfind(|g| g.advance > 0.0);
    let baseline = on_line.or(layout.glyphs.first()).map_or(0.0, |g| g.y);
    let draws = layout
        .glyphs
        .iter()
        .zip(layout.glyph_texts())
        .map(|(g, text)| {
            let font = layout.fonts[g.font].clone();
            Draw {
                advance: embed::width(&font, g.glyph) / 1000.0,
                ink: Ink::Glyph(font, g.glyph, text.to_owned()),
                x: g.x / SIZE,
                up: (baseline - g.y) / SIZE,
            }
        })
        .collect();
    Ok(Letters {
        draws,
        width: layout.width / SIZE,
    })
}

/// The fonts new text adds to the page: their names there, and what's used.
struct NewFonts {
    list: Vec<(String, Arc<LoadedFont>, embed::Used)>,
    taken: HashSet<Vec<u8>>,
}

impl NewFonts {
    fn new(page: &Page, line: &Line) -> Self {
        Self {
            list: Vec::new(),
            taken: page.walk.parts[line.part].fonts.keys().cloned().collect(),
        }
    }

    /// The name and code that draw `glyph` of `font`, standing for `text`.
    fn code(&mut self, font: &Arc<LoadedFont>, glyph: u32, text: &str) -> (String, String) {
        let at = self.list.iter().position(|(_, f, _)| Arc::ptr_eq(f, font));
        let at = at.unwrap_or_else(|| {
            let free = (0..)
                .map(|i| format!("RivetE{i}"))
                .find(|n| !self.taken.contains(n.as_bytes()))
                .expect("endless");
            self.taken.insert(free.clone().into_bytes());
            self.list.push((free, font.clone(), embed::Used::default()));
            self.list.len() - 1
        });
        let (name, _, used) = &mut self.list[at];
        (
            format!("/{name}"),
            hex(u32::from(used.code(glyph, text)), 2),
        )
    }
}

/// How far along a line a point of the page is.
pub(super) fn along(place: &Place, (x, y): (f32, f32)) -> f32 {
    x * place.way.0 + y * place.way.1
}

/// How wide a space is on this line, in points.
pub(super) fn usual_gap(pieces: &[Piece], size: f32) -> f32 {
    let mut gaps: Vec<f32> = pieces
        .iter()
        .filter(|p| p.text == " ")
        .map(|p| p.to - p.from)
        .filter(|gap| (0.12 * size..1.2 * size).contains(gap))
        .collect();
    gaps.sort_by(f32::total_cmp);
    gaps.get(gaps.len() / 2).copied().unwrap_or(SPACE * size)
}

/// How far the line could reach to the left and right: to the text and rules
/// beside it, or near the page's sides.
fn room(page: &Page, line: &Line) -> (f32, f32) {
    let place = &line.place;
    if place.way.0 < 0.99 {
        return (f32::MIN, f32::MAX);
    }
    const MARGIN: f32 = 18.0;
    let mut left = page.sides.0 + MARGIN;
    let mut right = page.sides.1 - MARGIN;
    let mut wall = |from: f32, to: f32| {
        // (Letters can lean over what's right beside them.)
        let near = 0.1 * place.size;
        if from >= place.to - near {
            right = right.min(from);
        }
        if to <= place.from + near {
            left = left.max(to);
        }
    };
    for other in &page.lines {
        let o = &other.place;
        let reach = 0.7 * (place.size + o.size) / 2.0;
        if o.same_way(place) && o != place && (o.across - place.across).abs() < reach {
            let space = SPACE * place.size;
            wall(o.from - space, o.to + space);
        }
    }
    let near = 0.15 * place.size;
    let middle = place.across + 0.3 * place.size;
    for edge in &page.walk.edges {
        if edge.bottom < middle && edge.top > middle {
            wall(edge.x - near, edge.x + near);
        }
    }
    (left, right)
}

/// Text whose characters are drawn one by one, left to right: no joining,
/// reordering or marks to place.
fn is_simple(c: char) -> bool {
    !direction::is_rtl_letter(c)
        && ((c as u32) < 0x300
            || (0x370..0x530).contains(&(c as u32))
            || (0x2010..0x2C00).contains(&(c as u32)))
}

/// The same font as `font`: installed on this computer, or one of ours.
fn installed(font: &PageFont) -> Option<(String, Arc<LoadedFont>)> {
    let name = &font.name;
    if let Some(family) = name.family.as_deref().and_then(fonts::bundled_family) {
        let font = TextFont {
            family: family.to_owned(),
            bundled: true,
        };
        return Some((family.to_owned(), fonts::load(&font, name.bold)));
    }
    fonts::find_named(
        &name.postscript,
        name.family.as_deref(),
        name.bold,
        name.italic,
    )
}

/// The font to write in when the file's own can't be used.
pub(super) fn replacement(font: &PageFont) -> (Arc<LoadedFont>, NewFont) {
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
pub(super) fn shift(x: f32, size: f32, stretch: f32) -> f32 {
    let unit = size * stretch;
    if unit == 0.0 { 0.0 } else { -x * 1000.0 / unit }
}

/// A number as content: short, and never in exponent form.
pub(super) fn num(n: f32) -> String {
    let text = format!("{n:.5}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

pub(super) fn matrix(m: Matrix) -> String {
    m.map(num).join(" ")
}

pub(super) fn hex(code: u32, bytes: usize) -> String {
    let digits: String = pdffont::code_to_bytes(code, bytes)
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect();
    format!("<{digits}>")
}

/// A resource name as content.
pub(super) fn name(raw: &[u8]) -> String {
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
