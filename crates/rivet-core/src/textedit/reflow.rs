//! Setting a paragraph again with other words. Lines nothing happened to stay
//! as they are, and move up or down if there are fewer or more before them;
//! from the first changed line on, words are put on lines anew until a line
//! starts where one did before.

use std::collections::HashMap;
use std::ops::Range;

use super::LineAlign;
use super::edit::{LEAST_SHRINK, Laid, Plan, along};
use super::paragraphs::Shape;
use super::words::{self, Bit};

/// A line of the paragraph as it's set now.
pub(super) struct Row {
    pub bits: Range<usize>,
    /// The old line it is, unchanged.
    old: Option<usize>,
    /// How many lines down it is.
    number: usize,
    /// The paragraph ends here, or the user ended the line.
    ends: bool,
}

/// How many times the user ended the line after so many words.
pub(super) type Breaks = HashMap<usize, usize>;

/// `text` on one line, and where it had line breaks.
pub(super) fn one_line(text: &str) -> (String, Breaks) {
    let mut breaks = Breaks::new();
    let mut words: Vec<&str> = Vec::new();
    let mut out = String::new();
    for (i, line) in text.split('\n').enumerate() {
        if i > 0 && !words.is_empty() {
            *breaks.entry(words.len()).or_default() += 1;
        }
        words.extend(line.split_whitespace());
        let line = line.trim();
        if !out.is_empty() && !line.is_empty() {
            out.push(' ');
        }
        out.push_str(line);
    }
    (out, breaks)
}

impl Plan<'_> {
    pub(super) fn lay_out_paragraph(&self, shape: &Shape, breaks: &Breaks, shrink: bool) -> Laid {
        let mut scale = 1.0;
        let mut rows = self.rows(shape, breaks, scale);
        let mut fits = self.fits(shape, &rows, scale);
        while shrink && !fits && scale > LEAST_SHRINK {
            scale = (scale - 0.02).max(LEAST_SHRINK);
            rows = self.rows(shape, breaks, scale);
            fits = self.fits(shape, &rows, scale);
        }

        let pieces = &self.line.pieces;
        let walk = &self.page.walk;
        let mut laid = Laid {
            kept: HashMap::new(),
            new: HashMap::new(),
            order: Vec::new(),
            scale,
            fits,
            strays: Vec::new(),
            sent: self.sent(shape, &rows),
        };
        for row in &rows {
            let across = shape.across(row.number, scale);
            let seen = words::seen(&self.levels[row.bits.clone()]);
            let seen: Vec<usize> = seen.into_iter().map(|i| i + row.bits.start).collect();
            let (moved, start, width) = match row.old {
                Some(old) => {
                    let old = &shape.lines[old];
                    (vec![0.0; seen.len()], 0.0, old.to - old.from)
                }
                None => self.set(shape, row, &seen, scale),
            };
            let unmoved = row
                .old
                .is_some_and(|old| (shape.lines[old].across - across).abs() < 1e-3);
            if !unmoved {
                let from = row.old.map_or(start, |old| shape.lines[old].from);
                laid.strays
                    .extend(self.strays(across, from, from + scale * width));
            }
            for (&i, by) in seen.iter().zip(moved) {
                match &self.bits[i] {
                    Bit::Kept(p) => {
                        for &g in &pieces[*p].glyphs {
                            let now = along(&self.line.place, walk.glyphs[g].start);
                            let up = across - shape.homes[&g];
                            laid.kept.insert(g, (start + scale * (now + by), up));
                        }
                    }
                    _ => {
                        laid.new.insert(i, (start + scale * by, across));
                    }
                }
            }
            laid.order.extend(seen);
        }
        laid.strays.sort_unstable();
        laid.strays.dedup();
        laid
    }

    /// Where the bits of a row go: how far each moves, where the row starts,
    /// and how wide it is, the last two before and after which it's scaled.
    fn set(&self, shape: &Shape, row: &Row, seen: &[usize], scale: f32) -> (Vec<f32>, f32, f32) {
        let justify = self.line.align == LineAlign::Justify;
        let even = justify.then_some(shape.space);
        let (mut moved, mut width) = self.run(seen, shape.space, even, 0.0);
        let gaps = seen.iter().filter(|&&i| self.is_gap(i)).count() as f32;
        let full = shape.room(self.line.align, self.line.rtl, row.number) / scale;
        if justify && gaps > 0.0 && (!row.ends || width > full) {
            // (Squeezed a little when an old line's spaces were.)
            let extra = ((full - width) / gaps).max(-0.4 * shape.space);
            (moved, width) = self.run(seen, shape.space, even, extra);
        }
        let wide = scale * width;
        let (from, to) = shape.ends(row.number);
        let start = match self.line.align {
            LineAlign::Left => from,
            LineAlign::Right => to - wide,
            LineAlign::Center => (shape.left + shape.right - wide) / 2.0,
            LineAlign::Justify if self.line.rtl => to - wide,
            LineAlign::Justify => from,
        };
        (moved, start, width)
    }

    /// Puts the bits on lines, for text drawn at `scale`.
    fn rows(&self, shape: &Shape, breaks: &Breaks, scale: f32) -> Vec<Row> {
        let end = self.bits.len();
        let mut rows: Vec<Row> = Vec::new();
        let (mut at, mut number, mut words) = (0, 0, 0);
        while at < end {
            let old = self.old_line(shape, at).filter(|_| scale == 1.0);
            let same = old.filter(|&(line, to)| {
                let goes_on = to < end && self.follows(shape, line, to);
                let last = line + 1 == shape.lines.len();
                let broken = (1..self.words(at..to)).any(|n| breaks.contains_key(&(words + n)));
                (line == 0) == (number == 0) && !broken && if last { to == end } else { goes_on }
            });
            let to = match same {
                Some((_, to)) => {
                    words += self.words(at..to);
                    to
                }
                None => {
                    let room = shape.room(self.line.align, self.line.rtl, number) / scale
                        + 0.01 * self.line.place.size;
                    // What was on one line still fits on it, however tight.
                    let least = old.map_or(0, |(_, to)| to);
                    let mut to = self.word_end(at);
                    let mut width = self.width(shape, at..to);
                    words += self.words(at..to);
                    while to < end && !breaks.contains_key(&words) {
                        let next = self.word_end(self.gap_end(to));
                        width += self.width(shape, to..next);
                        if width > room && next > least {
                            break;
                        }
                        words += self.words(to..next);
                        to = next;
                    }
                    to
                }
            };
            let ended = breaks.get(&words).copied();
            rows.push(Row {
                bits: at..to,
                old: same.map(|(line, _)| line),
                number,
                ends: to == end || ended.is_some(),
            });
            number += ended.unwrap_or(1);
            at = self.gap_end(to);
        }
        rows
    }

    /// The old line that starts at bit `at` with all its words, and where it ends.
    fn old_line(&self, shape: &Shape, at: usize) -> Option<(usize, usize)> {
        let Bit::Kept(first) = self.bits[at] else {
            return None;
        };
        let line = shape.lines.iter().position(|l| l.pieces.start == first)?;
        let pieces = shape.lines[line].pieces.clone();
        let to = at + pieces.len();
        let bits = self.bits.get(at..to)?;
        let whole = bits
            .iter()
            .zip(pieces)
            .all(|(bit, piece)| *bit == Bit::Kept(piece));
        // (Nor is anything written right behind its last word.)
        (whole && (to == self.bits.len() || self.is_gap(to))).then_some((line, to))
    }

    /// Whether the line after old line `line` still starts as it did, at bit `to`.
    fn follows(&self, shape: &Shape, line: usize, to: usize) -> bool {
        let next = shape.lines.get(line + 1).map(|l| l.pieces.start);
        next.is_some_and(|next| self.bits.get(self.gap_end(to)) == Some(&Bit::Kept(next)))
    }

    fn word_end(&self, at: usize) -> usize {
        let word = (at..self.bits.len()).take_while(|&i| !self.is_gap(i));
        at + word.count()
    }

    fn gap_end(&self, at: usize) -> usize {
        let gap = (at..self.bits.len()).take_while(|&i| self.is_gap(i));
        at + gap.count()
    }

    /// How many words the bits are.
    fn words(&self, bits: Range<usize>) -> usize {
        let pieces = &self.line.pieces;
        let text: String = self.bits[bits].iter().map(|b| b.text(pieces)).collect();
        text.split_whitespace().count()
    }

    /// How wide the bits are next to each other, unscaled.
    fn width(&self, shape: &Shape, bits: Range<usize>) -> f32 {
        let even = (self.line.align == LineAlign::Justify).then_some(shape.space);
        let seen = words::seen(&self.levels[bits.clone()]);
        let seen: Vec<usize> = seen.into_iter().map(|i| i + bits.start).collect();
        self.run(&seen, shape.space, even, 0.0).1
    }

    /// Whether the rows stay in the column, and clear of what's below it.
    fn fits(&self, shape: &Shape, rows: &[Row], scale: f32) -> bool {
        let size = self.line.place.size;
        let align = self.line.align;
        let narrow = rows.iter().filter(|r| r.old.is_none()).all(|r| {
            // (Only a word by itself can be too wide.)
            self.gap_end(self.word_end(r.bits.start)) < r.bits.end
                || scale * self.width(shape, r.bits.clone())
                    <= shape.room(align, self.line.rtl, r.number) + 0.01 * size
                || self.old_line(shape, r.bits.start).is_some()
        });
        let (Some(row), Some(last)) = (rows.last(), shape.lines.last()) else {
            return true;
        };
        let depth = 0.25 * size;
        let was = last.across - depth;
        let bottom = shape.across(row.number, scale) - scale * depth;
        if bottom > was - 0.1 * size {
            return narrow;
        }
        let page = self.page;
        let place = &self.line.place;
        let text = page.lines.iter().enumerate().any(|(i, other)| {
            let o = &other.place;
            !shape.numbers.contains(&i)
                && o.same_way(place)
                && o.from < shape.right
                && o.to > shape.left
                && o.across < last.across
                && o.across + 0.75 * o.size > bottom
        });
        let upright = place.way.0 > 0.99;
        let ruled = upright
            && page.walk.levels.iter().any(|l| {
                let over = l.right.min(shape.right) - l.left.max(shape.left);
                l.y < was && l.y > bottom && over > 0.5 * (shape.right - shape.left)
            });
        let off = upright && bottom < page.foot;
        narrow && !text && !ruled && !off
    }
}

impl Shape {
    /// The baseline of line `number` when the text is drawn at `scale`.
    fn across(&self, number: usize, scale: f32) -> f32 {
        let first = self.lines[0].across;
        let last = self.lines.len() - 1;
        let down = first - self.lines[number.min(last)].across
            + self.step * number.saturating_sub(last) as f32;
        first - scale * down
    }

    /// Where line `number` starts and ends when it's full. The first may start
    /// further in than the others.
    fn ends(&self, number: usize) -> (f32, f32) {
        let like = &self.lines[number.min(1).min(self.lines.len() - 1)];
        (like.from, like.to)
    }

    /// How much room line `number` has.
    fn room(&self, align: LineAlign, rtl: bool, number: usize) -> f32 {
        let (from, to) = self.ends(number);
        match align {
            LineAlign::Left => self.right - from,
            LineAlign::Right => to - self.left,
            LineAlign::Center => self.right - self.left,
            LineAlign::Justify if rtl => to - self.left,
            LineAlign::Justify => self.right - from,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_line_breaks() {
        assert_eq!(one_line("one two"), ("one two".to_owned(), Breaks::new()));
        let (text, breaks) = one_line("\none  two \n three\n\nfour\n");
        assert_eq!(text, "one  two three four");
        assert_eq!(breaks, Breaks::from([(2, 1), (3, 2), (4, 1)]));
    }
}
