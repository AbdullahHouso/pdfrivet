//! Following a page's content the way a reader does, to know where every
//! glyph lands, and gathering the glyphs into lines of text.

use std::collections::{HashMap, HashSet};

use unicode_bidi::{BidiInfo, Level};
use unicode_normalization::UnicodeNormalization;

use super::content::{Op, Operand};
use super::pdffont::PageFont;
use crate::{direction, textlayout};

/// A PDF matrix `[a b c d e f]`.
pub(super) type Matrix = [f32; 6];

pub(super) const IDENTITY: Matrix = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];

/// `first`, then `second`.
pub(super) fn concat(first: Matrix, second: Matrix) -> Matrix {
    let [a, b, c, d, e, f] = first;
    let [g, h, i, j, k, l] = second;
    [
        a * g + b * i,
        a * h + b * j,
        c * g + d * i,
        c * h + d * j,
        e * g + f * i + k,
        e * h + f * j + l,
    ]
}

pub(super) fn invert(m: Matrix) -> Option<Matrix> {
    let [a, b, c, d, e, f] = m.map(f64::from);
    let det = a * d - b * c;
    if det.abs() < 1e-12 {
        return None;
    }
    Some(
        [
            d / det,
            -b / det,
            -c / det,
            a / det,
            (c * f - d * e) / det,
            (b * e - a * f) / det,
        ]
        .map(|v| v as f32),
    )
}

/// `m`, moved `x` along its own first axis.
pub(super) fn advance(m: Matrix, x: f32) -> Matrix {
    concat([1.0, 0.0, 0.0, 1.0, x, 0.0], m)
}

/// The text settings that change where glyphs go.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TextState {
    /// The font's name in the page's resources.
    pub font: Vec<u8>,
    pub size: f32,
    pub char_space: f32,
    pub word_space: f32,
    /// Horizontal scaling (1 = 100 %).
    pub stretch: f32,
    pub leading: f32,
    pub rise: f32,
}

/// An operator that shows text, and where it starts from.
pub(super) struct Show {
    /// Its index among the content's operators.
    pub op: usize,
    pub state: TextState,
    pub ctm: Matrix,
    /// The text matrix and the line matrix as it starts to draw.
    pub tm: Matrix,
    pub line_tm: Matrix,
    pub items: Vec<Item>,
}

/// What a [`Show`] does, in order.
#[derive(Debug, Clone, Copy)]
pub(super) enum Item {
    /// Draws a glyph (its index in [`Walk::glyphs`]).
    Glyph(usize),
    /// Moves the pen by a `TJ` number.
    Move(f32),
}

pub(super) struct Glyph {
    pub show: usize,
    pub code: u32,
    pub text: String,
    /// The operator that says what it reads as (`/ActualText`), if one does.
    pub span: Option<usize>,
    /// How far it moves the pen, in text space (spacing included).
    pub advance: f32,
    /// Text space at its origin, and that on the page.
    pub tm: Matrix,
    /// Its origin and where its own width ends, on the page.
    pub start: (f32, f32),
    pub end: (f32, f32),
    /// Its size on the page, in points.
    pub size: f32,
}

#[derive(Default)]
pub(super) struct Walk {
    pub shows: Vec<Show>,
    pub glyphs: Vec<Glyph>,
    /// Text drawn in fonts that can't be read, by why.
    pub skipped: HashMap<&'static str, usize>,
    /// The content draws other content (`Do`), which may hold text too.
    pub forms: usize,
}

/// Follows the text of a page's content.
pub(super) fn walk(ops: &[Op], fonts: &HashMap<Vec<u8>, Result<PageFont, &'static str>>) -> Walk {
    let mut out = Walk::default();
    let mut ctm = IDENTITY;
    let mut state = TextState {
        font: Vec::new(),
        size: 0.0,
        char_space: 0.0,
        word_space: 0.0,
        stretch: 1.0,
        leading: 0.0,
        rise: 0.0,
    };
    let mut saved: Vec<(Matrix, TextState)> = Vec::new();
    let mut tm = IDENTITY;
    let mut line_tm = IDENTITY;
    // Open marked content, and whether each says what its text reads as.
    let mut marked: Vec<Option<ActualText>> = Vec::new();

    for (index, op) in ops.iter().enumerate() {
        let one = op.numbers::<1>().map(|n| n[0]);
        let mut next_line = |x: f32, y: f32| {
            line_tm = concat([1.0, 0.0, 0.0, 1.0, x, y], line_tm);
            line_tm
        };
        match op.name.as_slice() {
            b"q" => saved.push((ctm, state.clone())),
            b"Q" => {
                if let Some(s) = saved.pop() {
                    (ctm, state) = s;
                }
            }
            b"cm" => {
                if let Some(m) = op.numbers() {
                    ctm = concat(m, ctm);
                }
            }
            b"Do" => out.forms += 1,
            b"BMC" => marked.push(None),
            b"BDC" => marked.push(actual_text(op).map(|text| (index, text))),
            b"EMC" => {
                marked.pop();
            }
            b"BT" => {
                tm = IDENTITY;
                line_tm = IDENTITY;
            }
            b"Tf" => {
                if let [Operand::Name(name), Operand::Number(size), ..] = op.args.as_slice() {
                    state.font = name.clone();
                    state.size = *size;
                }
            }
            b"Tc" => state.char_space = one.unwrap_or(state.char_space),
            b"Tw" => state.word_space = one.unwrap_or(state.word_space),
            b"Tz" => state.stretch = one.map_or(state.stretch, |n| n / 100.0),
            b"TL" => state.leading = one.unwrap_or(state.leading),
            b"Ts" => state.rise = one.unwrap_or(state.rise),
            b"Td" | b"TD" => {
                if let Some([x, y]) = op.numbers() {
                    if op.name == b"TD" {
                        state.leading = -y;
                    }
                    tm = next_line(x, y);
                }
            }
            b"T*" => tm = next_line(0.0, -state.leading),
            b"Tm" => {
                if let Some(m) = op.numbers() {
                    tm = m;
                    line_tm = m;
                }
            }
            b"Tj" | b"TJ" | b"'" | b"\"" => {
                if op.name == b"\""
                    && let Some([word, char]) = op.numbers()
                {
                    state.word_space = word;
                    state.char_space = char;
                }
                if matches!(op.name.as_slice(), b"'" | b"\"") {
                    tm = next_line(0.0, -state.leading);
                }
                let font = match fonts.get(&state.font) {
                    Some(Ok(font)) => font,
                    Some(Err(why)) => {
                        *out.skipped.entry(why).or_default() += 1;
                        continue;
                    }
                    None => {
                        *out.skipped.entry("missing font").or_default() += 1;
                        continue;
                    }
                };
                let from = out.glyphs.len();
                show(&mut out, index, op, font, &state, ctm, &mut tm, line_tm);
                // The first glyph under the mark reads as all of its text.
                if let Some((span, text)) = marked.iter_mut().flatten().next() {
                    for glyph in &mut out.glyphs[from..] {
                        glyph.span = Some(*span);
                        glyph.text = std::mem::take(text);
                    }
                }
            }
            _ => {}
        }
    }
    out
}

/// A `BDC` operator's index and the text its content reads as.
type ActualText = (usize, String);

fn actual_text(op: &Op) -> Option<String> {
    let Some(Operand::Dict(entries)) = op.args.get(1) else {
        return None;
    };
    entries
        .as_chunks::<2>()
        .0
        .iter()
        .find_map(|pair| match pair {
            [Operand::Name(key), Operand::Text(text)] if key == b"ActualText" => {
                Some(crate::prune::decode_text(text))
            }
            _ => None,
        })
}

#[allow(clippy::too_many_arguments)] // The interpreter's whole text state.
fn show(
    out: &mut Walk,
    index: usize,
    op: &Op,
    font: &PageFont,
    state: &TextState,
    ctm: Matrix,
    tm: &mut Matrix,
    line_tm: Matrix,
) {
    let mut this = Show {
        op: index,
        state: state.clone(),
        ctm,
        tm: *tm,
        line_tm,
        items: Vec::new(),
    };
    let one;
    let parts = match op.args.last() {
        Some(Operand::Array(parts)) => parts.as_slice(),
        Some(text @ Operand::Text(_)) => {
            one = [text.clone()];
            &one
        }
        _ => return,
    };
    for part in parts {
        match part {
            Operand::Number(n) => {
                this.items.push(Item::Move(*n));
                *tm = advance(*tm, -n / 1000.0 * state.size * state.stretch);
            }
            Operand::Text(bytes) => {
                for code in bytes.chunks(font.code_bytes) {
                    let single = code.len() == 1;
                    let code = code.iter().fold(0, |c, &b| c * 256 + u32::from(b));
                    let own = font.width(code) / 1000.0 * state.size;
                    let mut full = own + state.char_space;
                    if single && font.code_bytes == 1 && code == 32 {
                        full += state.word_space;
                    }
                    let page = concat(*tm, ctm);
                    let at = |x: f32| {
                        (
                            page[0] * x + page[2] * state.rise + page[4],
                            page[1] * x + page[3] * state.rise + page[5],
                        )
                    };
                    this.items.push(Item::Glyph(out.glyphs.len()));
                    out.glyphs.push(Glyph {
                        show: out.shows.len(),
                        code,
                        // Letters stored in their joined shapes are the same letters.
                        text: font.text(code).nfkc().collect(),
                        span: None,
                        advance: full * state.stretch,
                        tm: *tm,
                        start: at(0.0),
                        end: at(own * state.stretch),
                        size: state.size.abs() * page[2].hypot(page[3]),
                    });
                    *tm = advance(*tm, full * state.stretch);
                }
            }
            _ => {}
        }
    }
    out.shows.push(this);
}

/// Glyphs next to each other on one baseline.
pub(super) struct Line {
    /// From left to right along the line.
    pub glyphs: Vec<usize>,
    pub text: String,
    pub rtl: bool,
}

/// A gap this wide (in font sizes) separates columns or table cells.
const COLUMN_GAP: f32 = 1.5;
/// A gap this wide (in font sizes) is a space the file doesn't spell out.
const WORD_GAP: f32 = 0.2;

pub(super) fn lines(walk: &Walk) -> Vec<Line> {
    // One row per baseline: its direction, how far it is from the page's
    // corner across that direction, its text size, and its glyphs by position.
    struct Row {
        angle: (f32, f32),
        across: f32,
        size: f32,
        glyphs: Vec<(f32, f32, usize)>,
    }
    let mut rows: Vec<Row> = Vec::new();
    for (i, g) in walk.glyphs.iter().enumerate() {
        let show = &walk.shows[g.show];
        let page = concat(g.tm, show.ctm);
        let length = page[0].hypot(page[1]);
        if length == 0.0 || g.size == 0.0 {
            continue;
        }
        let sign = show.state.size.signum();
        let (dx, dy) = (page[0] / length * sign, page[1] / length * sign);
        let along = |p: (f32, f32)| p.0 * dx + p.1 * dy;
        let across = g.start.1 * dx - g.start.0 * dy;
        let (from, to) = (along(g.start), along(g.end));
        // New text usually continues the latest row.
        let found = rows.iter_mut().rev().find(|r| {
            (r.angle.0 - dx).abs() < 0.01
                && (r.angle.1 - dy).abs() < 0.01
                && (r.across - across).abs() < 0.25 * r.size.min(g.size)
        });
        match found {
            Some(row) => row.glyphs.push((from, to, i)),
            None => rows.push(Row {
                angle: (dx, dy),
                across,
                size: g.size,
                glyphs: vec![(from, to, i)],
            }),
        }
    }

    let mut out = Vec::new();
    for mut row in rows {
        row.glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut current: Vec<(f32, f32, usize)> = Vec::new();
        let mut right = f32::MIN;
        for glyph in row.glyphs {
            if !current.is_empty() && glyph.0 - right > COLUMN_GAP * row.size {
                out.extend(line(walk, &std::mem::take(&mut current)));
                right = f32::MIN;
            }
            right = right.max(glyph.1);
            current.push(glyph);
        }
        out.extend(line(walk, &current));
    }
    // In the order the content draws them.
    out.sort_by_key(|l: &Line| l.glyphs.iter().min().copied());
    out
}

fn line(walk: &Walk, glyphs: &[(f32, f32, usize)]) -> Option<Line> {
    // Leave spaces at the ends out.
    let blank = |g: &(f32, f32, usize)| walk.glyphs[g.2].text.trim().is_empty();
    let from = glyphs.iter().position(|g| !blank(g))?;
    let to = glyphs.iter().rposition(|g| !blank(g))? + 1;
    let glyphs = &glyphs[from..to];

    // A mark (a vowel sign, a shadda) belongs right after its letter, wherever
    // it's drawn: the letter drawn before it, or after it when right-to-left
    // text is drawn from left to right.
    let is_mark = |i: usize| {
        let text = &walk.glyphs[i].text;
        !text.is_empty() && text.chars().all(textlayout::is_mark)
    };
    let mut in_file: Vec<usize> = glyphs.iter().map(|g| g.2).collect();
    in_file.sort_unstable();
    let place: HashMap<usize, f32> = glyphs.iter().map(|g| (g.2, g.0)).collect();
    let mut marks: HashMap<usize, String> = HashMap::new();
    let mut attached: HashSet<usize> = HashSet::new();
    for (at, &mark) in in_file.iter().enumerate().filter(|(_, m)| is_mark(**m)) {
        let before = in_file[..at].iter().rev().find(|i| !is_mark(**i));
        let after = in_file[at..].iter().find(|i| !is_mark(**i));
        let rtl_mark = walk.glyphs[mark].text.chars().any(direction::is_rtl_char);
        let forwards = match (before, after) {
            (Some(b), Some(a)) => place[b] < place[a],
            (None, _) => true,
            (_, None) => false,
        };
        let letter = if rtl_mark && forwards { after } else { before };
        if let Some(&letter) = letter {
            marks
                .entry(letter)
                .or_default()
                .push_str(&walk.glyphs[mark].text);
            attached.insert(mark);
        }
    }

    let mut pieces: Vec<String> = Vec::new();
    let mut right = glyphs[0].0;
    for g in glyphs.iter().filter(|g| !attached.contains(&g.2)) {
        let glyph = &walk.glyphs[g.2];
        let spaced = pieces.last().is_none_or(|p| p.ends_with(' ')) || glyph.text.starts_with(' ');
        if g.0 - right > WORD_GAP * glyph.size && !spaced {
            pieces.push(" ".to_owned());
        }
        let marks = marks.get(&g.2).map_or("", String::as_str);
        pieces.push(format!("{}{marks}", glyph.text));
        right = right.max(g.1);
    }
    let shown: String = pieces.concat();
    let rtl = direction::is_rtl_text(&shown);
    let mut text = reading_order(&pieces, rtl);
    // A mark can be both drawn and part of what its letter reads as.
    let mut last = None;
    text.retain(|c| {
        let repeated = last == Some(c) && textlayout::is_mark(c);
        last = Some(c);
        !repeated
    });
    Some(Line {
        glyphs: glyphs.iter().map(|g| g.2).collect(),
        text,
        rtl,
    })
}

/// Text pieces seen from left to right, put in reading order. (The bidi
/// algorithm turns reading order into what's seen; applied to what's seen, it
/// gives reading order back, except in rare nested cases.)
fn reading_order(pieces: &[String], rtl: bool) -> String {
    let pieces: Vec<&String> = pieces.iter().filter(|p| !p.is_empty()).collect();
    let shown: String = pieces.iter().map(|p| p.as_str()).collect();
    if !direction::has_rtl_letter(&shown) {
        return shown;
    }
    let base = if rtl { Level::rtl() } else { Level::ltr() };
    let bidi = BidiInfo::new(&shown, Some(base));
    let mut at = 0;
    let levels: Vec<Level> = pieces
        .iter()
        .map(|p| {
            let level = bidi.levels[at];
            at += p.len();
            level
        })
        .collect();
    let ordered: Vec<(&str, bool)> = BidiInfo::reorder_visual(&levels)
        .into_iter()
        .map(|i| (pieces[i].as_str(), levels[i].is_rtl()))
        .collect();
    // Brackets are mirrored in right-to-left text. Some files name them by
    // how they look, others by what they mean: take what makes them pair up.
    let plain: String = ordered.iter().map(|p| p.0).collect();
    let mirrored: String = ordered
        .iter()
        .flat_map(|&(text, rtl)| text.chars().map(move |c| if rtl { mirror(c) } else { c }))
        .collect();
    if unpaired(&mirrored) < unpaired(&plain) {
        mirrored
    } else {
        plain
    }
}

const BRACKETS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('«', '»')];

fn mirror(c: char) -> char {
    for (open, close) in BRACKETS {
        if c == open {
            return close;
        }
        if c == close {
            return open;
        }
    }
    c
}

/// How many brackets have no partner.
fn unpaired(text: &str) -> usize {
    BRACKETS
        .iter()
        .map(|&(open, close)| {
            let (mut waiting, mut lost) = (0, 0);
            for c in text.chars() {
                if c == open {
                    waiting += 1;
                } else if c == close {
                    if waiting > 0 { waiting -= 1 } else { lost += 1 }
                }
            }
            waiting + lost
        })
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn order(shown: &str, rtl: bool) -> String {
        let pieces: Vec<String> = shown.chars().map(String::from).collect();
        reading_order(&pieces, rtl)
    }

    #[test]
    fn puts_what_is_seen_in_reading_order() {
        assert_eq!(order("plain text 12", false), "plain text 12");
        // "ملف PDF 12", seen from left to right.
        assert_eq!(order("12 PDF فلم", true), "ملف PDF 12");
        assert_eq!(order("say ابحرم now", false), "say مرحبا now");
    }

    #[test]
    fn pairs_brackets_however_the_file_names_them() {
        // "(س + ص) = ع" as seen, named by looks and by meaning.
        assert_eq!(order("ع = (ص + س)", true), "(س + ص) = ع");
        assert_eq!(order("ع = )ص + س(", true), "(س + ص) = ع");
    }

    #[test]
    fn keeps_the_letters_of_a_ligature_together() {
        let pieces = ["م", "لا", "س"].map(String::from);
        assert_eq!(reading_order(&pieces, true), "سلام");
    }

    #[test]
    fn inverts_matrices() {
        let m = [2.0, 1.0, -1.0, 3.0, 10.0, 20.0];
        for (got, want) in concat(m, invert(m).unwrap()).iter().zip(IDENTITY) {
            assert!((got - want).abs() < 1e-5);
        }
        assert!(invert([0.0; 6]).is_none());
    }
}
