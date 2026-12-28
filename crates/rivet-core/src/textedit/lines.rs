//! Following a page's content the way a reader does, to know where every
//! glyph lands, and gathering the glyphs into lines of text.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use lopdf::{Document, ObjectId};
use serde::Serialize;
use ts_rs::TS;
use unicode_bidi::{BidiInfo, Level};
use unicode_normalization::UnicodeNormalization;

use super::align::LineAlign;
use super::content::{Op, Operand};
use super::parts::{self, Drawn, Part};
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

/// The settings that change where glyphs go and how they look.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct TextState {
    /// The font's name in the resources.
    pub font: Vec<u8>,
    pub size: f32,
    pub char_space: f32,
    pub word_space: f32,
    /// Horizontal scaling (1 = 100 %).
    pub stretch: f32,
    pub leading: f32,
    pub rise: f32,
    /// How glyphs are painted (`Tr`).
    pub mode: i32,
    /// The operators that set the fill colour, to tell colours apart.
    pub fill: Fill,
}

/// The last colour space (`cs`) and colour operators, if any.
pub(super) type Fill = [Option<Arc<Op>>; 2];

/// A fill colour, to tell whether two are the same however they're written:
/// black is where everything starts, and `0 g`, and `0 0 0 rg`.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum FillColor {
    Rgb([u8; 3]),
    Other(Fill),
}

pub(super) fn fill_color(fill: &Fill) -> FillColor {
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let [space, color] = fill;
    let Some(op) = color.as_ref().filter(|_| space.is_none()) else {
        return match space {
            None => FillColor::Rgb([0; 3]),
            Some(_) => FillColor::Other(fill.clone()),
        };
    };
    let rgb = match op.name.as_slice() {
        b"g" => op.numbers().map(|[g]| [g; 3]),
        b"rg" => op.numbers(),
        b"k" => op
            .numbers()
            .map(|[c, m, y, k]| [c, m, y].map(|v| (1.0 - v) * (1.0 - k))),
        _ => None,
    };
    rgb.map_or_else(
        || FillColor::Other(fill.clone()),
        |rgb| FillColor::Rgb(rgb.map(byte)),
    )
}

/// An operator that shows text, and where it starts from.
pub(super) struct Show {
    /// The part of the page it's in, and its index among the operators there.
    pub part: usize,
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
    /// It shows nothing: a space, or a tab.
    pub blank: bool,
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

/// An upright edge on the page: the side of a box, a table's rule.
#[derive(Debug, Clone, Copy)]
pub(super) struct Edge {
    pub x: f32,
    pub bottom: f32,
    pub top: f32,
}

/// A level edge on the page: the top or bottom of a box or picture, a rule.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rule {
    pub y: f32,
    pub left: f32,
    pub right: f32,
}

/// More edges than this belong to a drawing, not to tables and boxes.
const MAX_EDGES: usize = 20_000;
/// How deep groups may be nested, and how many a page may draw.
const MAX_DEPTH: usize = 8;
const MAX_PARTS: usize = 500;

#[derive(Default)]
pub(super) struct Walk {
    pub parts: Vec<Part>,
    pub shows: Vec<Show>,
    pub glyphs: Vec<Glyph>,
    pub edges: Vec<Edge>,
    pub levels: Vec<Rule>,
    /// Text drawn in fonts that can't be read, by why.
    pub skipped: HashMap<&'static str, usize>,
    /// Operators that show invisible text (what a scanner recognized).
    pub hidden: usize,
    /// Pictures drawn.
    pub pictures: usize,
}

impl Walk {
    /// Follows a page's content, and that of the groups it draws.
    pub fn new(doc: &Document, page: ObjectId) -> Self {
        let mut out = Self {
            parts: vec![Part::page(doc, page)],
            ..Self::default()
        };
        let state = TextState {
            font: Vec::new(),
            size: 0.0,
            char_space: 0.0,
            word_space: 0.0,
            stretch: 1.0,
            leading: 0.0,
            rise: 0.0,
            mode: 0,
            fill: [None, None],
        };
        out.follow(doc, 0, IDENTITY, state, 0);
        out
    }

    fn follow(
        &mut self,
        doc: &Document,
        part: usize,
        mut ctm: Matrix,
        mut state: TextState,
        depth: usize,
    ) {
        // Taken out while it's followed, as groups are added to the parts.
        let ops = std::mem::take(&mut self.parts[part].ops);
        let mut saved: Vec<(Matrix, TextState)> = Vec::new();
        let mut tm = IDENTITY;
        let mut line_tm = IDENTITY;
        let mut path: Vec<PathPoint> = Vec::new();
        // Levels of the path so far. They count when it's painted; many
        // programs cut every line of text out with a box that isn't.
        let mut levels: Vec<Rule> = Vec::new();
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
                b"cs" => state.fill = [Some(Arc::new(op.clone())), None],
                b"sc" | b"scn" => state.fill[1] = Some(Arc::new(op.clone())),
                b"g" | b"rg" | b"k" => state.fill = [None, Some(Arc::new(op.clone()))],
                b"re" => {
                    if let Some([x, y, w, h]) = op.numbers() {
                        let corners = [(x, y), (x, y + h), (x + w, y + h), (x + w, y)];
                        levels.extend(self.sides(&corners.map(|p| apply(ctm, p))));
                    }
                }
                b"m" => {
                    levels.extend(self.shape(std::mem::take(&mut path)));
                    path.extend(op.numbers().map(|[x, y]| (apply(ctm, (x, y)), false)));
                }
                b"h" => {
                    if let Some(&(first, _)) = path.first() {
                        path.push((first, true));
                    }
                }
                b"l" => path.extend(op.numbers().map(|[x, y]| (apply(ctm, (x, y)), true))),
                // A curve counts by where it ends: rounded corners.
                b"c" => {
                    let end = op.numbers().map(|[_, _, _, _, x, y]| (x, y));
                    path.extend(end.map(|p| (apply(ctm, p), false)));
                }
                b"v" | b"y" => {
                    let end = op.numbers().map(|[_, _, x, y]| (x, y));
                    path.extend(end.map(|p| (apply(ctm, p), false)));
                }
                b"f" | b"F" | b"f*" | b"B" | b"B*" | b"b" | b"b*" | b"S" | b"s" | b"n" => {
                    levels.extend(self.shape(std::mem::take(&mut path)));
                    if op.name != b"n" && self.levels.len() < MAX_EDGES {
                        self.levels.append(&mut levels);
                    }
                    levels.clear();
                }
                b"Do" => match parts::drawn(doc, &self.parts, part, op) {
                    Drawn::Group { id, matrix }
                        if depth < MAX_DEPTH && self.parts.len() < MAX_PARTS =>
                    {
                        let group = Part::group(doc, &self.parts, id, (part, index));
                        self.parts.push(group);
                        let inner = self.parts.len() - 1;
                        self.follow(doc, inner, concat(matrix, ctm), state.clone(), depth + 1);
                    }
                    _ => {
                        self.pictures += 1;
                        let corners = [(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0)];
                        self.levels
                            .extend(level_ends(&corners.map(|p| apply(ctm, p))));
                    }
                },
                b"BMC" => marked.push(None),
                b"BDC" => {
                    marked.push(actual_text(op).map(|text| (index, text.trim().is_empty(), text)))
                }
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
                b"Tr" => state.mode = one.map_or(state.mode, |n| n as i32),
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
                    let font = match self.parts[part].fonts.get(&state.font) {
                        Some(Ok(font)) => font,
                        Some(Err(why)) => {
                            *self.skipped.entry(why).or_default() += 1;
                            continue;
                        }
                        None => {
                            *self.skipped.entry("missing font").or_default() += 1;
                            continue;
                        }
                    };
                    let (shows, glyphs) = (self.shows.len(), self.glyphs.len());
                    let mut this = Show {
                        part,
                        op: index,
                        state: state.clone(),
                        ctm,
                        tm,
                        line_tm,
                        items: Vec::new(),
                    };
                    tm = show(&mut this, op, font, shows, &mut self.glyphs);
                    if matches!(state.mode, 3 | 7) {
                        // Invisible: it only moves the pen.
                        self.glyphs.truncate(glyphs);
                        self.hidden += 1;
                        continue;
                    }
                    self.shows.push(this);
                    // The first glyph under the mark reads as all of its text.
                    if let Some((span, blank, text)) = marked.iter_mut().flatten().next() {
                        for glyph in &mut self.glyphs[glyphs..] {
                            glyph.span = Some(*span);
                            glyph.blank |= *blank;
                            glyph.text = std::mem::take(text);
                        }
                    }
                }
                _ => {}
            }
        }
        self.parts[part].ops = ops;
    }

    /// Notes the sides of a path that is a box, perhaps with round corners, or
    /// an upright line. (Drawings have sides too, but they say nothing.)
    /// Returns its levels.
    fn shape(&mut self, path: Vec<PathPoint>) -> Vec<Rule> {
        let points: Vec<(f32, f32)> = path.iter().map(|p| p.0).collect();
        let mut level = 0.0f32;
        for pair in path.windows(2) {
            let [(a, _), (b, straight)] = pair else {
                continue;
            };
            let (dx, dy) = ((a.0 - b.0).abs(), (a.1 - b.1).abs());
            if !straight {
                continue;
            }
            if dx.min(dy) > 0.5 {
                return Vec::new();
            }
            level = level.max(dx);
        }
        let xs = || points.iter().map(|p| p.0);
        let wide = xs().fold(f32::MIN, f32::max) - xs().fold(f32::MAX, f32::min);
        if level < 0.5 * wide {
            return Vec::new();
        }
        self.sides(&points)
    }

    /// Notes the left and right sides of a box with these corners (the same
    /// one twice for an upright line). Returns its levels.
    fn sides(&mut self, corners: &[(f32, f32)]) -> Vec<Rule> {
        let ((left, right), (bottom, top)) = (ends(corners, |p| p.0), ends(corners, |p| p.1));
        if corners.len() > 1 && top - bottom > 1.0 && self.edges.len() < MAX_EDGES {
            self.edges
                .extend([left, right].map(|x| Edge { x, bottom, top }));
        }
        level_ends(corners)
    }
}

/// The least and most of what `of` says about the points.
fn ends(points: &[(f32, f32)], of: fn(&(f32, f32)) -> f32) -> (f32, f32) {
    points
        .iter()
        .map(of)
        .fold((f32::MAX, f32::MIN), |e, v| (e.0.min(v), e.1.max(v)))
}

/// The bottom and top of a box with these corners.
fn level_ends(corners: &[(f32, f32)]) -> Vec<Rule> {
    let ((left, right), (bottom, top)) = (ends(corners, |p| p.0), ends(corners, |p| p.1));
    if corners.len() < 2 || right - left <= 1.0 {
        return Vec::new();
    }
    [bottom, top].map(|y| Rule { y, left, right }).to_vec()
}

/// A point of a path on the page, and whether a straight line leads to it.
type PathPoint = ((f32, f32), bool);

pub(super) fn apply(m: Matrix, (x, y): (f32, f32)) -> (f32, f32) {
    (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5])
}

/// A `BDC` operator's index, whether its content reads as nothing but space,
/// and the text it reads as.
type ActualText = (usize, bool, String);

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

/// Reads what `op` draws into `this` (which will be show number `number`) and
/// `glyphs`. Returns the text matrix after it.
fn show(
    this: &mut Show,
    op: &Op,
    font: &PageFont,
    number: usize,
    glyphs: &mut Vec<Glyph>,
) -> Matrix {
    let state = &this.state;
    let mut tm = this.tm;
    let one;
    let parts = match op.args.last() {
        Some(Operand::Array(parts)) => parts.as_slice(),
        Some(text @ Operand::Text(_)) => {
            one = [text.clone()];
            &one
        }
        _ => return tm,
    };
    for part in parts {
        match part {
            Operand::Number(n) => {
                this.items.push(Item::Move(*n));
                tm = advance(tm, -n / 1000.0 * state.size * state.stretch);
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
                    let page = concat(tm, this.ctm);
                    this.items.push(Item::Glyph(glyphs.len()));
                    glyphs.push(Glyph {
                        show: number,
                        code,
                        text: plain_letters(font.text(code)),
                        span: None,
                        blank: font.text(code).trim().is_empty(),
                        advance: full * state.stretch,
                        tm,
                        start: apply(page, (0.0, state.rise)),
                        end: apply(page, (own * state.stretch, state.rise)),
                        size: state.size.abs() * page[2].hypot(page[3]),
                    });
                    tm = advance(tm, full * state.stretch);
                }
            }
            _ => {}
        }
    }
    tm
}

/// Letters stored in their joined shapes, and ligatures, as plain letters.
/// (Not everything that has a plainer form: "²" isn't "2".)
pub(super) fn plain_letters(text: &str) -> String {
    let joined = |c: char| matches!(c, '\u{FB00}'..='\u{FB4F}' | '\u{FB50}'..='\u{FDFF}' | '\u{FE70}'..='\u{FEFE}');
    if !text.chars().any(joined) {
        return text.nfc().collect();
    }
    let mut out = String::new();
    for c in text.chars() {
        if joined(c) {
            out.extend(c.nfkc());
        } else {
            out.push(c);
        }
    }
    out.nfc().collect()
}

/// Small text raised above the line, or lowered below it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Script {
    #[default]
    Normal,
    Raised,
    Lowered,
}

/// Some characters of a line, and the glyphs that draw them.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Piece {
    pub text: String,
    /// None for a space the file only leaves room for.
    pub glyphs: Vec<usize>,
    pub script: Script,
    /// Where it starts and ends along the line. Spaces reach from one word to
    /// the next.
    pub from: f32,
    pub to: f32,
    /// Its place among the pieces, seen from left to right.
    pub seat: usize,
}

/// Glyphs next to each other on one baseline (and small ones beside them).
pub(super) struct Line {
    pub part: usize,
    /// From left to right along the line.
    pub glyphs: Vec<usize>,
    /// Its text, in reading order.
    pub pieces: Vec<Piece>,
    pub text: String,
    pub rtl: bool,
    pub place: Place,
    pub align: LineAlign,
}

/// Where a line is, measured along the way it runs.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Place {
    /// The way it runs on the page (a unit vector).
    pub way: (f32, f32),
    /// Its baseline's distance from the page's corner, across that way.
    pub across: f32,
    /// Where its ink starts and ends.
    pub from: f32,
    pub to: f32,
    /// Most of its text's size.
    pub size: f32,
}

impl Place {
    /// The page's point `along` the baseline.
    pub fn point(&self, along: f32) -> (f32, f32) {
        let (dx, dy) = self.way;
        (along * dx - self.across * dy, along * dy + self.across * dx)
    }

    pub fn same_way(&self, other: &Self) -> bool {
        (self.way.0 - other.way.0).abs() < 0.01 && (self.way.1 - other.way.1).abs() < 0.01
    }
}

/// A gap this wide (in font sizes) separates columns or table cells.
const COLUMN_GAP: f32 = 1.5;
/// So does a narrower one, with a rule in it. (Less can be a space between
/// words of which one is highlighted.)
const RULED_GAP: f32 = 0.5;
/// A gap this wide (in font sizes) is a space the file doesn't spell out.
const WORD_GAP: f32 = 0.2;
/// Raised and lowered text is at most this big, next to its line's.
const SCRIPT_SIZE: f32 = 0.8;

/// A glyph on its line: where it starts and ends along it, and its index.
type Placed = (f32, f32, usize);

/// Glyphs on one baseline.
struct Row {
    part: usize,
    place: Place,
    glyphs: Vec<Placed>,
    /// The baselines its glyphs are on, all nearly the same.
    baselines: Vec<f32>,
}

impl Row {
    /// Works out what depends on its glyphs, now that it has them all.
    fn settle(mut self, walk: &Walk) -> Option<Self> {
        // Leave spaces at the ends out.
        let blank = |g: &Placed| walk.glyphs[g.2].blank;
        if self
            .glyphs
            .iter()
            .all(|g| walk.glyphs[g.2].text.trim().is_empty())
        {
            return None;
        }
        let from = self.glyphs.iter().position(|g| !blank(g))?;
        let to = self.glyphs.iter().rposition(|g| !blank(g))? + 1;
        self.glyphs = self.glyphs[from..to].to_vec();
        self.place.from = self.glyphs[0].0;
        self.place.to = self.glyphs.iter().fold(f32::MIN, |m, g| m.max(g.1));
        let mut sizes: HashMap<u32, usize> = HashMap::new();
        for g in &self.glyphs {
            let size = walk.glyphs[g.2].size;
            *sizes.entry((size * 100.0).round() as u32).or_default() += 1;
        }
        let most = sizes.iter().max_by_key(|&(size, n)| (*n, *size))?;
        self.place.size = *most.0 as f32 / 100.0;
        // (What it was split from may have been a little higher or lower.)
        let main = self.glyphs.iter().map(|g| g.2);
        let main = main.filter(|&g| (walk.glyphs[g].size - self.place.size).abs() < 0.01);
        let start = walk.glyphs[main.min()?].start;
        self.place.across = start.1 * self.place.way.0 - start.0 * self.place.way.1;
        Some(self)
    }
}

pub(super) fn lines(walk: &Walk) -> Vec<Line> {
    let mut rows: Vec<Row> = Vec::new();
    for (i, g) in walk.glyphs.iter().enumerate() {
        let show = &walk.shows[g.show];
        let page = concat(g.tm, show.ctm);
        let length = page[0].hypot(page[1]);
        if length == 0.0 || g.size == 0.0 || !length.is_finite() {
            continue;
        }
        let sign = show.state.size.signum();
        let way = (page[0] / length * sign, page[1] / length * sign);
        let along = |p: (f32, f32)| p.0 * way.0 + p.1 * way.1;
        let place = Place {
            way,
            across: g.start.1 * way.0 - g.start.0 * way.1,
            from: 0.0,
            to: 0.0,
            size: g.size,
        };
        let glyph = (along(g.start), along(g.end), i);
        // New text usually continues the latest row. One with text on exactly
        // this baseline goes first: columns' lines can be almost level.
        let beside = |r: &Row| r.part == show.part && r.place.same_way(&place);
        let level = |r: &Row| {
            let on = |b: &f32| (b - place.across).abs() < 0.01 * g.size;
            r.baselines.iter().any(on)
        };
        let near =
            |r: &Row| (r.place.across - place.across).abs() < 0.25 * r.place.size.min(g.size);
        let latest = |fits: &dyn Fn(&Row) -> bool| rows.iter().rposition(|r| beside(r) && fits(r));
        let found = latest(&level).or_else(|| latest(&near));
        match found {
            Some(row) => {
                let row = &mut rows[row];
                row.glyphs.push(glyph);
                if !level(row) {
                    row.baselines.push(place.across);
                }
            }
            None => rows.push(Row {
                part: show.part,
                place,
                glyphs: vec![glyph],
                baselines: vec![place.across],
            }),
        }
    }

    // Columns and table cells apart.
    let mut split = Vec::new();
    for mut row in rows {
        row.glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let Row { part, place, .. } = row;
        let mut current: Vec<Placed> = Vec::new();
        let mut right = f32::MIN;
        let mut before = 0.0f32;
        let mut cut = |glyphs| {
            let row = Row {
                part,
                place,
                glyphs,
                baselines: Vec::new(),
            };
            split.extend(row.settle(walk));
        };
        // Cells can be close together, with a rule between them.
        let middle = place.across + 0.3 * place.size;
        let rules: Vec<f32> = walk
            .edges
            .iter()
            .filter(|e| place.way.0 > 0.99 && e.bottom < middle && e.top > middle)
            .map(|e| e.x)
            .collect();
        for glyph in row.glyphs {
            // (Spaces at the end of a cell's text may reach past the rule.)
            if walk.glyphs[glyph.2].blank {
                current.push(glyph);
                continue;
            }
            // (A row can have text of several sizes.)
            let size = walk.glyphs[glyph.2].size;
            let gap = (glyph.0 - right) / size.max(before);
            let ruled = || rules.iter().any(|&x| x >= right && x <= glyph.0);
            if right > f32::MIN && (gap > COLUMN_GAP || gap > RULED_GAP && ruled()) {
                cut(std::mem::take(&mut current));
                right = f32::MIN;
            }
            right = right.max(glyph.1);
            before = size;
            current.push(glyph);
        }
        cut(current);
    }

    let mut out: Vec<Line> = join_scripts(split, walk)
        .into_iter()
        .map(|row| line(walk, &row))
        .collect();
    // In the order the content draws them.
    out.sort_by_key(|l: &Line| l.glyphs.iter().min().copied());
    out
}

/// Whether text of `size`, `up` from a line's baseline, is raised or lowered
/// text of a line of size `line`.
fn script(size: f32, up: f32, line: f32) -> Option<Script> {
    if size > SCRIPT_SIZE * line {
        return None;
    }
    match up / line {
        0.1..0.8 => Some(Script::Raised),
        -0.5..-0.05 => Some(Script::Lowered),
        _ => None,
    }
}

/// Puts small raised and lowered text into the line it stands beside.
fn join_scripts(rows: Vec<Row>, walk: &Walk) -> Vec<Row> {
    // Longer than this it's a line of its own.
    const LONGEST: usize = 6;
    let host = |small: &Row| {
        let s = &small.place;
        if small.glyphs.len() > LONGEST {
            return None;
        }
        let distance = |row: &Row| {
            let h = &row.place;
            script(s.size, s.across - h.across, h.size)?;
            if row.part != small.part || !h.same_way(s) {
                return None;
            }
            // Right beside a letter, and over none.
            row.glyphs
                .iter()
                .filter(|g| !walk.glyphs[g.2].text.trim().is_empty())
                .map(|g| (g.0 - s.to).max(s.from - g.1))
                .min_by(f32::total_cmp)
                .filter(|gap| (-0.15 * h.size..0.25 * h.size).contains(gap))
        };
        rows.iter()
            .enumerate()
            .filter_map(|(i, row)| Some((i, distance(row)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|found| found.0)
    };
    let hosts: Vec<Option<usize>> = rows.iter().map(host).collect();
    let mut joined: Vec<Vec<Placed>> = rows.iter().map(|_| Vec::new()).collect();
    for (row, host) in rows.iter().zip(&hosts) {
        // (Raised text of raised text stays by itself.)
        if let Some(host) = *host
            && hosts[host].is_none()
        {
            joined[host].extend(&row.glyphs);
        }
    }
    rows.into_iter()
        .zip(joined)
        .zip(&hosts)
        .filter(|(_, host)| host.is_none_or(|h| hosts[h].is_some()))
        .map(|((mut row, more), _)| {
            if !more.is_empty() {
                row.glyphs.extend(more);
                row.glyphs.sort_by(|a, b| a.0.total_cmp(&b.0));
                row.place.from = row.glyphs[0].0;
                row.place.to = row.glyphs.iter().fold(f32::MIN, |m, g| m.max(g.1));
            }
            row
        })
        .collect()
}

/// A digit or sign as its own raised or lowered character, when it has one.
fn as_script(c: char, script: Script) -> char {
    const PLAIN: &str = "0123456789+-−=()";
    const RAISED: &str = "⁰¹²³⁴⁵⁶⁷⁸⁹⁺⁻⁻⁼⁽⁾";
    const LOWERED: &str = "₀₁₂₃₄₅₆₇₈₉₊₋₋₌₍₎";
    let to = match script {
        Script::Normal => return c,
        Script::Raised => RAISED,
        Script::Lowered => LOWERED,
    };
    let at = PLAIN.chars().position(|p| p == c);
    at.and_then(|at| to.chars().nth(at)).unwrap_or(c)
}

fn line(walk: &Walk, row: &Row) -> Line {
    let glyphs = &row.glyphs;
    let away = row.place.across;
    let script_of = |i: usize| {
        let g = &walk.glyphs[i];
        let across = g.start.1 * row.place.way.0 - g.start.0 * row.place.way.1;
        script(g.size, across - away, row.place.size).unwrap_or_default()
    };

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
    let mut marks: HashMap<usize, Vec<usize>> = HashMap::new();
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
            marks.entry(letter).or_default().push(mark);
            attached.insert(mark);
        }
    }

    let mut pieces: Vec<Piece> = Vec::new();
    let mut right = glyphs[0].0;
    let mut last: Option<Placed> = None;
    for g in glyphs.iter().filter(|g| !attached.contains(&g.2)) {
        let glyph = &walk.glyphs[g.2];
        // Some programs draw text twice, a hair apart, to make it bold.
        if let (Some(before), Some(piece)) = (last, pieces.last_mut()) {
            let other = &walk.glyphs[before.2];
            if other.show != glyph.show
                && other.text == glyph.text
                && (g.0 - before.0).abs() < (0.1 * glyph.size).min(0.4 * (g.1 - g.0))
            {
                piece.glyphs.push(g.2);
                piece.glyphs.extend(marks.remove(&g.2).unwrap_or_default());
                continue;
            }
        }
        last = Some(*g);
        let spaced =
            pieces.last().is_none_or(|p| p.text.ends_with(' ')) || glyph.text.starts_with(' ');
        if g.0 - right > WORD_GAP * glyph.size && !spaced {
            pieces.push(Piece {
                text: " ".to_owned(),
                glyphs: Vec::new(),
                script: Script::Normal,
                from: right,
                to: g.0,
                seat: 0,
            });
        }
        let script = script_of(g.2);
        let mut piece = Piece {
            text: glyph.text.chars().map(|c| as_script(c, script)).collect(),
            glyphs: vec![g.2],
            script,
            from: g.0,
            to: g.1,
            seat: 0,
        };
        for mark in marks.remove(&g.2).unwrap_or_default() {
            piece.text.push_str(&walk.glyphs[mark].text);
            piece.glyphs.push(mark);
        }
        pieces.push(piece);
        right = right.max(g.1);
    }
    seat(&mut pieces);
    let shown: String = pieces.iter().map(|p| p.text.as_str()).collect();
    let rtl = direction::is_rtl_text(&shown);
    let mut pieces = reading_order(pieces, rtl);
    // A mark can be both drawn and part of what its letter reads as.
    let mut last = None;
    for piece in &mut pieces {
        piece.text.retain(|c| {
            let repeated = last == Some(c) && textlayout::is_mark(c);
            last = Some(c);
            !repeated
        });
    }
    Line {
        part: row.part,
        glyphs: glyphs.iter().map(|g| g.2).collect(),
        text: pieces.iter().map(|p| p.text.as_str()).collect(),
        pieces,
        rtl,
        place: row.place,
        align: LineAlign::default(),
    }
}

/// Numbers the pieces as they're seen from left to right, and stretches spaces
/// over the whole gap between the words beside them.
fn seat(pieces: &mut [Piece]) {
    let blank = |p: &Piece| !p.text.is_empty() && p.text.trim().is_empty();
    let mut right = f32::MIN;
    let mut at = 0;
    while at < pieces.len() {
        let gap = pieces[at..].iter().take_while(|p| blank(p)).count();
        if gap == 0 {
            right = right.max(pieces[at].to);
            pieces[at].seat = at;
            at += 1;
            continue;
        }
        let next = pieces.get(at + gap).map(|p| p.from);
        let to = next.unwrap_or(pieces[at + gap - 1].to).max(right);
        let from = if at == 0 { pieces[0].from } else { right };
        for i in 0..gap {
            let end = |i: usize| from + (to - from) * i as f32 / gap as f32;
            let piece = &mut pieces[at + i];
            (piece.from, piece.to, piece.seat) = (end(i), end(i + 1), at + i);
        }
        at += gap;
    }
}

/// Text pieces seen from left to right, put in reading order. (The bidi
/// algorithm turns reading order into what's seen; applied to what's seen, it
/// gives reading order back, except in rare nested cases.)
fn reading_order(pieces: Vec<Piece>, rtl: bool) -> Vec<Piece> {
    let shown: String = pieces.iter().map(|p| p.text.as_str()).collect();
    if !direction::has_rtl_letter(&shown) {
        return pieces;
    }
    let base = if rtl { Level::rtl() } else { Level::ltr() };
    let bidi = BidiInfo::new(&shown, Some(base));
    let mut at = 0;
    let mut level = base;
    let levels: Vec<Level> = pieces
        .iter()
        .map(|p| {
            // (A glyph without text goes with the one before it.)
            if !p.text.is_empty() {
                level = bidi.levels[at];
            }
            at += p.text.len();
            level
        })
        .collect();
    let mut waiting: Vec<Option<Piece>> = pieces.into_iter().map(Some).collect();
    let mut ordered: Vec<(Piece, bool)> = BidiInfo::reorder_visual(&levels)
        .into_iter()
        .filter_map(|i| Some((waiting[i].take()?, levels[i].is_rtl())))
        .collect();
    // Brackets are mirrored in right-to-left text. Some files name them by
    // how they look, others by what they mean: take what makes them pair up.
    let turned = |(piece, rtl): &(Piece, bool)| -> String {
        let turn = |c| if *rtl { mirror(c) } else { c };
        piece.text.chars().map(turn).collect()
    };
    let plain: String = ordered.iter().map(|(p, _)| p.text.as_str()).collect();
    let mirrored: String = ordered.iter().map(turned).collect();
    if unpaired(&mirrored) < unpaired(&plain) {
        for each in &mut ordered {
            each.0.text = turned(each);
        }
    }
    ordered.into_iter().map(|(piece, _)| piece).collect()
}

const BRACKETS: [(char, char); 4] = [('(', ')'), ('[', ']'), ('{', '}'), ('«', '»')];

pub(super) fn mirror(c: char) -> char {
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

    fn read(pieces: impl Iterator<Item = String>, rtl: bool) -> String {
        let piece = |text| Piece {
            text,
            glyphs: Vec::new(),
            script: Script::Normal,
            from: 0.0,
            to: 0.0,
            seat: 0,
        };
        let ordered = reading_order(pieces.map(piece).collect(), rtl);
        ordered.iter().map(|p| p.text.as_str()).collect()
    }

    fn order(shown: &str, rtl: bool) -> String {
        read(shown.chars().map(String::from), rtl)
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
        assert_eq!(read(pieces.into_iter(), true), "سلام");
    }

    #[test]
    fn opens_joined_shapes_only() {
        assert_eq!(plain_letters("\u{FEFB}"), "لا");
        assert_eq!(plain_letters("\u{FB01}x"), "fix");
        assert_eq!(plain_letters("m²½"), "m²½");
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
