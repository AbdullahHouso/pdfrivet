//! Finding which lines make a paragraph, which PDFs don't say. When in doubt
//! lines stay apart: two joined by mistake would run into each other when one
//! is changed, while a line by itself can still be edited.

use std::collections::HashMap;
use std::ops::Range;

use super::align::LineAlign;
use super::lines::{Line, Piece, Place, Rule, Script};
use super::words;

/// How a paragraph is set, to set it again with other words.
pub(super) struct Shape {
    /// Its lines' numbers on the page.
    pub numbers: Vec<usize>,
    pub lines: Vec<Set>,
    /// The column it fills, from left to right.
    pub left: f32,
    pub right: f32,
    /// How far apart its lines are.
    pub step: f32,
    /// How wide a space is before lines are stretched, in points.
    pub space: f32,
    /// The baseline each glyph's line is on.
    pub homes: HashMap<usize, f32>,
}

/// One of a paragraph's lines, as it is in the file.
pub(super) struct Set {
    pub across: f32,
    pub from: f32,
    pub to: f32,
    /// Which of the paragraph's pieces it has.
    pub pieces: Range<usize>,
}

/// The paragraphs of two lines or more, each from its first line to its last.
/// `alike` says whether two lines look the same (weight, colour).
pub(super) fn find(
    lines: &[Line],
    levels: &[Rule],
    alike: &dyn Fn(usize, usize) -> bool,
) -> Vec<Vec<usize>> {
    let below: Vec<Option<usize>> = (0..lines.len()).map(|i| nearest(lines, i, 1.0)).collect();
    let mut next: Vec<Option<usize>> = vec![None; lines.len()];
    let mut follows = vec![false; lines.len()];
    for (a, b) in below.into_iter().enumerate() {
        if let Some(b) = b
            && nearest(lines, b, -1.0) == Some(a)
            && may_follow(&lines[a], &lines[b], levels)
            && alike(a, b)
        {
            next[a] = Some(b);
            follows[b] = true;
        }
    }

    let mut out = Vec::new();
    for first in (0..lines.len()).filter(|&i| !follows[i]) {
        let chain: Vec<usize> = std::iter::successors(Some(first), |&i| next[i]).collect();
        for block in evenly_spaced(lines, &chain) {
            out.extend(paragraphs(lines, block).into_iter().filter(|p| p.len() > 1));
        }
    }
    out
}

/// How far `b` is below `a`.
fn down(a: &Line, b: &Line) -> f32 {
    a.place.across - b.place.across
}

/// The line right below (`way` 1) or above (-1) line `i`, if it's just one.
fn nearest(lines: &[Line], i: usize, way: f32) -> Option<usize> {
    let line = &lines[i];
    let place = &line.place;
    let mut found: Option<(f32, usize)> = None;
    let mut second = f32::MAX;
    for (j, other) in lines.iter().enumerate() {
        let o = &other.place;
        let away = way * down(line, other);
        let over = o.from < place.to && o.to > place.from;
        if j == i || !over || away < 0.3 * place.size || !o.same_way(place) {
            continue;
        }
        match found {
            Some((least, _)) if away >= least => second = second.min(away),
            _ => {
                second = found.map_or(second, |f| f.0);
                found = Some((away, j));
            }
        }
    }
    found
        .filter(|(away, _)| second - away > 0.3 * place.size)
        .map(|f| f.1)
}

fn may_follow(a: &Line, b: &Line, levels: &[Rule]) -> bool {
    let size = a.place.size;
    a.part == b.part
        && a.rtl == b.rtl
        && (size - b.place.size).abs() < 0.03 * size
        && down(a, b) < 2.4 * size
        // (One word filling its line is a cell or a list's entry.)
        && a.text.split_whitespace().nth(1).is_some()
        && has_letters(&b.text)
        && !starts_item(&b.text)
        && !has_label(b)
        && !is_heading(&b.text)
        && !ruled_apart(&a.place, &b.place, levels)
        && [a, b].iter().all(|l| words::in_order(&l.pieces, l.rtl))
}

/// Whether a rule, or a box's top or bottom, is between two lines. (An
/// underline is closer to its text.)
fn ruled_apart(a: &Place, b: &Place, levels: &[Rule]) -> bool {
    let (from, to) = (a.from.max(b.from) + a.size, a.to.min(b.to) - a.size);
    a.way.0 > 0.99
        && levels.iter().any(|l| {
            l.y < a.across - 0.3 * a.size
                && l.y > b.across + 0.6 * b.size
                && l.left <= from.min(to)
                && l.right >= to.max(from)
        })
}

/// Whether a line starts like an entry of a list ("•", "1.", "(b)", "أ-") or
/// the next step of an equation ("=").
fn starts_item(text: &str) -> bool {
    let mut words = text.split_whitespace();
    let (Some(word), Some(_)) = (words.next(), words.next()) else {
        return false;
    };
    const BULLETS: &str = "=•●○▪■□◦‣⁃–—-*✓✔➢➤\u{F0B7}\u{F0A7}\u{F0D8}";
    if word.chars().all(|c| BULLETS.contains(c)) {
        return true;
    }
    let inner = word.trim_start_matches(['(', '[']);
    let number = inner.trim_end_matches(['.', ')', ']', '-', ':', '–', '(', '[']);
    let letters = number.chars().count();
    number.len() < inner.len()
        && (letters == 1 || letters <= 3 && number.chars().all(char::is_numeric))
}

/// Whether a line is more than marks and signs. (A vowel sign drawn away from
/// its letter can look like a line.)
fn has_letters(text: &str) -> bool {
    text.chars()
        .any(|c| c.is_alphanumeric() && !crate::textlayout::is_mark(c))
}

/// Whether a line starts with a letter or number set apart from the rest: "b   Two".
fn has_label(line: &Line) -> bool {
    let word = line.pieces.iter().take_while(|p| !is_space(p)).count();
    let gap = line.pieces[word..].iter().take_while(|p| is_space(p));
    word == 1 && gap.map(|p| p.to - p.from).sum::<f32>() > 0.8 * line.place.size
}

/// Whether a line announces what's below it: "Answer:".
fn is_heading(text: &str) -> bool {
    text.trim_end().ends_with(':') && text.split_whitespace().nth(2).is_none()
}

/// Cuts a run of lines where they're further apart than beside it: the space
/// between paragraphs. (Lines that don't start level, like a list right under
/// a paragraph, say nothing about it.)
fn evenly_spaced<'a>(lines: &[Line], chain: &'a [usize]) -> Vec<&'a [usize]> {
    let steps: Vec<f32> = chain
        .windows(2)
        .map(|w| down(&lines[w[0]], &lines[w[1]]))
        .collect();
    let level = |i: usize| {
        let (a, b) = (&lines[chain[i]], &lines[chain[i + 1]]);
        starts_level(a, b, side(a, b), true)
    };
    let mut out = Vec::new();
    let mut from = 0;
    for (i, step) in steps.iter().enumerate() {
        let least = 0.1 * lines[chain[i]].place.size;
        let more = |j: usize| steps.get(j).is_some_and(|o| step - o > least && level(j));
        if i.checked_sub(1).is_some_and(more) || more(i + 1) {
            out.push(&chain[from..=i]);
            from = i + 1;
        }
    }
    out.push(&chain[from..]);
    out
}

/// Cuts evenly spaced lines into paragraphs: after a line that had room for
/// the next one's first word, and before one that starts further in.
fn paragraphs(lines: &[Line], block: &[usize]) -> Vec<Vec<usize>> {
    let (left, right) = column(block.iter().map(|&i| &lines[i].place));
    let mut out: Vec<Vec<usize>> = Vec::new();
    for &i in block {
        let continues = out.last().is_some_and(|current| {
            let before = &lines[current[current.len() - 1]];
            let line = &lines[i];
            let side = side(before, line);
            let room = match side {
                Side::Left => right - before.place.to,
                Side::Right => before.place.from - left,
                Side::Middle => right - left - (before.place.to - before.place.from),
            };
            room < first_word(line) + 0.25 * line.place.size
                && starts_level(before, line, side, current.len() == 1)
        });
        match out.last_mut() {
            Some(current) if continues => current.push(i),
            _ => out.push(vec![i]),
        }
    }
    out
}

fn column<'a>(places: impl Iterator<Item = &'a Place>) -> (f32, f32) {
    places.fold((f32::MAX, f32::MIN), |c, p| {
        (c.0.min(p.from), c.1.max(p.to))
    })
}

/// The side lines are lined up on.
#[derive(Clone, Copy, PartialEq)]
enum Side {
    Left,
    Middle,
    Right,
}

fn side(a: &Line, b: &Line) -> Side {
    match (a.align, b.align) {
        (LineAlign::Center, LineAlign::Center) => Side::Middle,
        (LineAlign::Right, LineAlign::Right) => Side::Right,
        (LineAlign::Left, LineAlign::Left) => Side::Left,
        _ if a.rtl => Side::Right,
        _ => Side::Left,
    }
}

/// Whether `b` starts where `a` does. A paragraph's first line may start
/// further in, or further out when it's an entry of a list.
fn starts_level(a: &Line, b: &Line, side: Side, a_is_first: bool) -> bool {
    let further_in = match side {
        Side::Left => b.place.from - a.place.from,
        Side::Right => a.place.to - b.place.to,
        Side::Middle => return true,
    };
    let size = a.place.size;
    further_in.abs() < 0.3 * size
        || a_is_first && further_in < 0.0 && further_in > -6.0 * size
        || a_is_first && further_in > 0.0 && further_in < 4.0 * size && starts_item(&a.text)
}

fn first_word(line: &Line) -> f32 {
    let word = line.pieces.iter().take_while(|p| !is_space(p));
    word.map(|p| p.to - p.from).sum()
}

fn is_space(piece: &Piece) -> bool {
    !piece.text.is_empty() && piece.text.trim().is_empty()
}

/// A paragraph's lines as one long line, with a space between them, and how
/// they're set.
pub(super) fn join(lines: &[Line], numbers: &[usize]) -> (Line, Shape) {
    let all: Vec<&Line> = numbers.iter().map(|&i| &lines[i]).collect();
    let first = all[0];
    let last = all[all.len() - 1];
    let align = align(&all);
    let size = first.place.size;
    let spaces = all.iter().map(|l| super::edit::usual_gap(&l.pieces, size));
    let space = if align == LineAlign::Justify {
        // Stretched lines have wide spaces; the least stretched is closest.
        spaces.fold(f32::MAX, f32::min).max(0.18 * size)
    } else {
        super::edit::usual_gap(&first.pieces, size)
    };

    let mut pieces: Vec<Piece> = Vec::new();
    let mut sets = Vec::new();
    let mut homes = HashMap::new();
    // Pieces in seats next to each other move together; those of two lines don't.
    let mut seat = 0;
    for line in &all {
        if !pieces.is_empty() {
            pieces.push(Piece {
                text: " ".to_owned(),
                glyphs: Vec::new(),
                script: Script::Normal,
                from: 0.0,
                to: space,
                seat: seat + 1,
            });
            seat += 3;
        }
        let from = pieces.len();
        pieces.extend(line.pieces.iter().map(|p| Piece {
            seat: seat + p.seat,
            ..p.clone()
        }));
        seat += line.pieces.len();
        homes.extend(line.glyphs.iter().map(|&g| (g, line.place.across)));
        sets.push(Set {
            across: line.place.across,
            from: line.place.from,
            to: line.place.to,
            pieces: from..pieces.len(),
        });
    }
    let (left, right) = column(all.iter().map(|l| &l.place));
    let joined = Line {
        part: first.part,
        glyphs: all.iter().flat_map(|l| l.glyphs.iter().copied()).collect(),
        text: pieces.iter().map(|p| p.text.as_str()).collect(),
        pieces,
        rtl: first.rtl,
        place: Place {
            from: left,
            to: right,
            ..first.place
        },
        align,
    };
    let shape = Shape {
        numbers: numbers.to_vec(),
        lines: sets,
        left,
        right,
        step: down(first, last) / (all.len() - 1).max(1) as f32,
        space,
        homes,
    };
    (joined, shape)
}

/// How a paragraph is aligned: like most of its lines, but the last, which
/// often ends early.
fn align(lines: &[&Line]) -> LineAlign {
    let body = &lines[..lines.len().max(2) - 1];
    if body.iter().any(|l| l.align == LineAlign::Justify) {
        return LineAlign::Justify;
    }
    let count = |a: LineAlign| lines.iter().filter(|l| l.align == a).count();
    let own = if lines[0].rtl {
        LineAlign::Right
    } else {
        LineAlign::Left
    };
    // (On a tie the last one wins.)
    [LineAlign::Left, LineAlign::Right, LineAlign::Center, own]
        .into_iter()
        .max_by_key(|&a| count(a))
        .unwrap_or(own)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Lines of size 10 with letters 5 wide: (left end, baseline, text).
    fn lines(all: &[(f32, f32, &str)]) -> Vec<Line> {
        let line = |&(from, across, text): &(f32, f32, &str)| {
            let piece = |(seat, c): (usize, char)| Piece {
                text: c.to_string(),
                glyphs: Vec::new(),
                script: Script::Normal,
                from: from + 5.0 * seat as f32,
                to: from + 5.0 * (seat + 1) as f32,
                seat,
            };
            Line {
                part: 0,
                glyphs: Vec::new(),
                pieces: text.chars().enumerate().map(piece).collect(),
                text: text.to_owned(),
                rtl: false,
                place: Place {
                    way: (1.0, 0.0),
                    across,
                    from,
                    to: from + 5.0 * text.chars().count() as f32,
                    size: 10.0,
                },
                align: LineAlign::Left,
            }
        };
        all.iter().map(line).collect()
    }

    fn found(all: &[(f32, f32, &str)], levels: &[Rule]) -> Vec<Vec<usize>> {
        find(&lines(all), levels, &|_, _| true)
    }

    #[test]
    fn joins_lines_that_wrap() {
        let text = [
            (50.0, 100.0, "The quick brown fox"),
            (50.0, 86.0, "jumps over the lazy"),
            (50.0, 72.0, "dog."),
        ];
        assert_eq!(found(&text, &[]), [[0, 1, 2]]);
        // Not across a rule; an underline is none.
        let level = |y| Rule {
            y,
            left: 40.0,
            right: 200.0,
        };
        assert_eq!(found(&text, &[level(98.5)]), [[0, 1, 2]]);
        assert_eq!(found(&text, &[level(94.5)]), [[1, 2]]);
        // A list close under a paragraph.
        let list = [
            (50.0, 114.0, "The quick brown foxes"),
            (50.0, 100.0, "jump."),
            (70.0, 90.0, "The lazy dogs bark"),
            (70.0, 76.0, "and sleep."),
        ];
        assert_eq!(found(&list, &[]), [vec![0, 1], vec![2, 3]]);
        // The end of a line that had room, more space, or a line further in
        // ends a paragraph.
        let ends = [
            (50.0, 100.0, "The quick brown fox"),
            (50.0, 86.0, "jumps."),
            (50.0, 72.0, "The lazy dog barks."),
            (50.0, 58.0, "And sleeps."),
        ];
        assert_eq!(found(&ends, &[]), [[0, 1], [2, 3]]);
        let spaced = [
            (50.0, 100.0, "The quick brown fox"),
            (50.0, 80.0, "Then the lazy dogs."),
            (50.0, 66.0, "And more."),
        ];
        assert_eq!(found(&spaced, &[]), [[1, 2]]);
        let indented = [
            (65.0, 100.0, "The quick brown"),
            (50.0, 86.0, "jumps over the lazy"),
            (65.0, 72.0, "Then the dogs"),
            (50.0, 58.0, "sleep."),
        ];
        assert_eq!(found(&indented, &[]), [[0, 1], [2, 3]]);
    }

    #[test]
    fn keeps_lists_and_cells_apart() {
        let list = [
            (50.0, 100.0, "1. The quick brown"),
            (50.0, 86.0, "2. The lazy dogs a"),
            (50.0, 72.0, "3. Another"),
        ];
        assert!(found(&list, &[]).is_empty());
        let dates = [
            (50.0, 100.0, "2025/08/24"),
            (50.0, 86.0, "2025/09/23"),
            (50.0, 72.0, "2025/11/20"),
        ];
        assert!(found(&dates, &[]).is_empty());
        let answer = [
            (50.0, 100.0, "Find what x + 2 is"),
            (50.0, 86.0, "The answer:"),
            (50.0, 72.0, "= x + 1 + 1"),
        ];
        assert!(found(&answer, &[]).is_empty());
        // Two lines side by side below one: which would go on?
        let split = [
            (50.0, 100.0, "The quick brown fox"),
            (50.0, 86.0, "one two"),
            (110.0, 86.0, "six ten"),
        ];
        assert!(found(&split, &[]).is_empty());
        assert!(starts_item("• one") && starts_item("(b) two") && starts_item("أ- ثلاثة"));
        assert!(has_letters("نص") && !has_letters("\u{64B}") && !has_letters("—"));
        assert!(!starts_item("The one") && !starts_item("2025.") && !starts_item("a word"));
    }

    #[test]
    fn makes_one_line_of_them() {
        let all = lines(&[
            (50.0, 100.0, "The quick brown fox"),
            (50.0, 86.0, "jumps over"),
        ]);
        let (line, shape) = join(&all, &[0, 1]);
        assert_eq!(line.text, "The quick brown fox jumps over");
        assert_eq!((shape.left, shape.right, shape.step), (50.0, 145.0, 14.0));
        assert_eq!(shape.lines[1].pieces, 20..30);
    }
}
