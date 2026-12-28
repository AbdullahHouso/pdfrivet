//! Drawing old glyphs in another place of the content. Readers take text in
//! the order it's drawn, and many files draw right-to-left lines from left to
//! right: there, a word that goes to another line of its paragraph has to be
//! drawn with that one, or copying and searching find it in the wrong place.

use super::edit::{Laid, Plan, along, back_to, hex, matrix, name, num, shift, unplaced};
use super::lines::{self, Fill, Piece, TextState};
use super::paragraphs::{Set, Shape};
use super::reflow::Row;
use super::words::{self, Bit};
use super::{Page, Result};

/// Glyphs drawn right before or after another one, instead of where they were.
pub(super) struct Sent {
    pub to: usize,
    pub after: bool,
    pub glyphs: Vec<usize>,
}

impl Plan<'_> {
    /// Which glyphs of a paragraph set in `rows` have to be drawn elsewhere.
    pub(super) fn sent(&self, shape: &Shape, rows: &[Row]) -> Vec<Sent> {
        let pieces = &self.line.pieces;
        let backwards = |set: &Set| !onwards(&pieces[set.pieces.clone()]);
        if !self.line.rtl || !shape.lines.iter().any(backwards) {
            return Vec::new();
        }
        let line_of = |piece: usize| shape.lines.iter().position(|l| l.pieces.contains(&piece));
        let mut out: Vec<Sent> = Vec::new();
        let mut send = |glyphs: Vec<usize>, to: usize, after: bool| {
            let able = |&g: &usize| can_send(self.page, g, to);
            let mut glyphs: Vec<usize> = glyphs.into_iter().filter(able).collect();
            // Those of each line in the order it draws them.
            for part in glyphs.chunk_by_mut(|a, b| shape.homes[a] == shape.homes[b]) {
                part.sort_unstable();
            }
            if !glyphs.is_empty() {
                out.push(Sent { to, after, glyphs });
            }
        };
        // The last line that went on in a row, and the last glyph it drew there.
        let mut last: Option<(usize, usize)> = None;
        for row in rows {
            // The row's old glyphs from left to right, with their lines.
            let glyphs: Vec<(usize, usize)> = words::seen(&self.levels[row.bits.clone()])
                .into_iter()
                .filter_map(|i| match self.bits[i + row.bits.start] {
                    Bit::Kept(p) => Some((p, line_of(p)?)),
                    _ => None,
                })
                .flat_map(|(p, line)| pieces[p].glyphs.iter().map(move |&g| (g, line)))
                .collect();
            // The line most of them are from draws the others too.
            let count = |line: usize| glyphs.iter().filter(|g| g.1 == line).count();
            let host = (0..shape.lines.len())
                .filter(|&l| last.is_none_or(|(before, _)| l > before) && count(l) > 0)
                .max_by_key(|&l| count(l));
            let Some(host) = host else {
                // The rest of a line that ends in this row: after what's before it.
                if let Some((_, to)) = last {
                    send(glyphs.iter().map(|g| g.0).collect(), to, true);
                }
                continue;
            };
            let own = || glyphs.iter().filter(|g| g.1 == host).map(|g| g.0);
            let (Some(least), Some(most)) = (own().min(), own().max()) else {
                continue;
            };
            let first = glyphs.iter().take_while(|g| g.1 != host).count();
            let others = |part: &[(usize, usize)]| -> Vec<usize> {
                part.iter().filter(|g| g.1 != host).map(|g| g.0).collect()
            };
            send(others(&glyphs[..first]), least, false);
            send(others(&glyphs[first..]), most, true);
            last = Some((host, most));
        }
        out
    }

    /// Glyphs from elsewhere as content to go into the operator that draws the
    /// glyph they're sent to, where the pen is at `pen`, in their own look and
    /// leaving everything as it was there.
    pub(super) fn write_sent(&self, sent: &Sent, laid: &Laid, pen: f64) -> Result<String> {
        let walk = &self.page.walk;
        let show = &walk.shows[walk.glyphs[sent.to].show];
        let back = lines::invert(show.ctm).ok_or_else(unplaced)?;
        let mut out = String::new();
        let mut state = show.state.clone();
        // Glyphs of one operator stay together, as marks and stretched letters
        // are told by that. (Its matrix, where it starts, and the pen in it.)
        let mut open: Option<(usize, f32, f32, f32)> = None;
        for &g in &sent.glyphs {
            let glyph = &walk.glyphs[g];
            let from = &walk.shows[glyph.show];
            let look = TextState {
                size: from.state.size * laid.scale,
                // No spacing is needed, each goes where it goes.
                char_space: 0.0,
                word_space: 0.0,
                ..from.state.clone()
            };
            let page = lines::concat(glyph.tm, from.ctm);
            let unit = page[0].hypot(page[1]) * from.state.size.signum();
            let (target, up) = laid.kept[&g];
            let font = self.page.font(g).2;
            let code = hex(glyph.code, font.code_bytes);
            let own = font.width(glyph.code) / 1000.0 * look.size * look.stretch;
            match &mut open {
                Some((show, on, start, pen)) if (*show, *on) == (glyph.show, up) => {
                    let x = (target - *start) / unit;
                    let n = shift(x - *pen, look.size, look.stretch);
                    if n.abs() > 0.01 {
                        out.push_str(&num(n));
                    }
                    *pen = x + own;
                }
                _ => {
                    if open.is_some() {
                        out.push_str("] TJ\n");
                    }
                    change_state(&mut out, &state, &look);
                    state = look;
                    let by = (target - along(&self.line.place, glyph.start)) / unit;
                    let tm = lines::concat(self.raised(lines::advance(page, by), up), back);
                    out.push_str(&format!("{} Tm [", matrix(tm)));
                    open = Some((glyph.show, up, target, own));
                }
            }
            out.push_str(&code);
        }
        if open.is_some() {
            out.push_str("] TJ\n");
        }
        change_state(&mut out, &state, &show.state);
        out.push_str(&back_to(show, pen));
        Ok(out)
    }
}

/// The operators that go from one state to another.
fn change_state(out: &mut String, from: &TextState, to: &TextState) {
    if from.fill != to.fill {
        out.push_str(&set_fill(&to.fill).unwrap_or_default());
    }
    if from.font != to.font || from.size != to.size {
        out.push_str(&format!("{} {} Tf\n", name(&to.font), num(to.size)));
    }
    for (was, now, op) in [
        (from.char_space, to.char_space, "Tc"),
        (from.word_space, to.word_space, "Tw"),
        (from.stretch * 100.0, to.stretch * 100.0, "Tz"),
        (from.rise, to.rise, "Ts"),
        (from.mode as f32, to.mode as f32, "Tr"),
    ] {
        if was != now {
            out.push_str(&format!("{} {op}\n", num(now)));
        }
    }
}

/// The operator that sets a plain colour.
fn set_fill(fill: &Fill) -> Option<String> {
    let [None, color] = fill else {
        return None;
    };
    let Some(op) = color else {
        return Some("0 g\n".to_owned());
    };
    let numbers = match op.name.as_slice() {
        b"g" => op.numbers::<1>()?.map(num).join(" "),
        b"rg" => op.numbers::<3>()?.map(num).join(" "),
        b"k" => op.numbers::<4>()?.map(num).join(" "),
        _ => return None,
    };
    let name = String::from_utf8_lossy(&op.name);
    Some(format!("{numbers} {name}\n"))
}

/// Whether a glyph can be drawn in another's place in the content.
fn can_send(page: &Page, glyph: usize, to: usize) -> bool {
    let fill = |g: usize| &page.walk.shows[page.walk.glyphs[g].show].state.fill;
    let (a, b) = (fill(glyph), fill(to));
    let colored = a == b || set_fill(a).is_some() && set_fill(b).is_some();
    colored && page.walk.glyphs[glyph].span.is_none()
}

/// Whether the file draws a line's pieces as they're read, first word first.
/// (Some draw right-to-left lines from left to right.)
pub(super) fn onwards(pieces: &[Piece]) -> bool {
    let mut glyphs = pieces.iter().flat_map(|p| p.glyphs.iter());
    let ends = glyphs.next().zip(glyphs.next_back());
    ends.is_none_or(|(first, last)| first < last)
}
