//! Finding which words of a line change when it's given new text, so the
//! others keep their glyphs, colours and fonts.
//!
//! Whole words, not letters: Arabic letters change shape with their
//! neighbours, and half a word in another font looks wrong.

use std::collections::HashSet;
use std::ops::Range;

use unicode_bidi::{BidiInfo, Level};
use unicode_normalization::UnicodeNormalization;

use super::lines::Piece;

/// A bit of the line's new text, in reading order.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Bit {
    /// One of the old line's pieces (its index), as it is.
    Kept(usize),
    /// A word to write.
    New(String),
    /// Spaces to write, and how wide they are if they take an old gap's place.
    Gap(String, Option<f32>),
}

impl Bit {
    pub fn text<'a>(&'a self, pieces: &'a [Piece]) -> &'a str {
        match self {
            Bit::Kept(i) => &pieces[*i].text,
            Bit::New(text) | Bit::Gap(text, _) => text,
        }
    }

    pub fn is_gap(&self, pieces: &[Piece]) -> bool {
        match self {
            Bit::Kept(i) => is_gap(&pieces[*i].text),
            Bit::New(_) => false,
            Bit::Gap(..) => true,
        }
    }
}

/// (A glyph that reads as nothing isn't a space.)
fn is_gap(text: &str) -> bool {
    !text.is_empty() && text.trim().is_empty()
}

/// The new text with `keep`: which words stay as they are. Its spaces at the
/// ends are left out.
pub(super) fn plan(pieces: &[Piece], new: &str) -> Vec<Bit> {
    // The old line as words and the gaps between them, by turns.
    let mut tokens: Vec<(Range<usize>, bool)> = Vec::new();
    for (i, piece) in pieces.iter().enumerate() {
        let gap = is_gap(&piece.text);
        match tokens.last_mut() {
            Some((range, was)) if *was == gap || piece.text.is_empty() => range.end = i + 1,
            _ => tokens.push((i..i + 1, gap)),
        }
    }
    let text_of = |token: usize| -> String {
        let (range, _) = &tokens[token];
        let texts = pieces[range.clone()].iter().map(|p| p.text.as_str());
        texts.collect::<String>().nfc().collect()
    };
    // (Glyphs that read as several words at once stay or go together.)
    let old: Vec<(String, usize)> = (0..tokens.len())
        .filter(|&t| !tokens[t].1)
        .flat_map(|t| {
            let text = text_of(t);
            let words = text.split_whitespace().map(|w| (w.to_owned(), t));
            words.collect::<Vec<_>>()
        })
        .collect();

    // The new words, and how many spaces are before each.
    let mut words: Vec<(String, usize)> = Vec::new();
    let mut spaces = 0;
    for part in new.trim().split_inclusive(char::is_whitespace) {
        let word = part.trim_end();
        if !word.is_empty() {
            words.push((word.nfc().collect(), std::mem::take(&mut spaces)));
        }
        spaces += usize::from(word.len() < part.len());
    }

    let same = matches(&old, &words);
    // The old token each new word is all or part of.
    let mut kept: Vec<Option<usize>> = vec![None; words.len()];
    let mut at = 0;
    while at < old.len() {
        let token = old[at].1;
        let count = old[at..].iter().take_while(|w| w.1 == token).count();
        if let Some(first) = same[at]
            && (0..count).all(|i| same[at + i] == Some(first + i))
        {
            kept[first..first + count].fill(Some(token));
        }
        at += count;
    }

    let mut bits = Vec::new();
    let keep = |bits: &mut Vec<Bit>, token: usize| {
        bits.extend(tokens[token].0.clone().map(Bit::Kept));
    };
    let mut used: HashSet<usize> = HashSet::new();
    for (i, (word, spaces)) in words.iter().enumerate() {
        let before = i.checked_sub(1).and_then(|p| kept[p]);
        if before.is_some() && before == kept[i] {
            continue;
        }
        if i > 0 {
            // The gap beside a word that stays, if it's as many spaces. Next to
            // new words it's drawn with them: PDFium takes text in the order
            // it's drawn, and passes over spaces drawn by themselves.
            let beside = [
                before.map(|t| t + 1),
                kept[i].and_then(|t| t.checked_sub(1)),
            ];
            let old_gap = beside.into_iter().flatten().find(|&t| {
                tokens.get(t).is_some_and(|t| t.1)
                    && text_of(t).chars().count() == *spaces
                    && !used.contains(&t)
            });
            used.extend(old_gap);
            match old_gap {
                Some(gap) if before.is_some() && kept[i].is_some() => {
                    keep(&mut bits, gap);
                }
                _ => {
                    let old = old_gap.map(|gap| &pieces[tokens[gap].0.clone()]);
                    let width = old.map(|gap| gap.iter().map(|p| p.to - p.from).sum());
                    bits.push(Bit::Gap(" ".repeat(*spaces), width));
                }
            }
        }
        match kept[i] {
            Some(token) => keep(&mut bits, token),
            None => bits.push(Bit::New(word.clone())),
        }
    }
    bits
}

/// The longest run of words both have in order: for each old word, the new
/// one it is.
fn matches(old: &[(String, usize)], new: &[(String, usize)]) -> Vec<Option<usize>> {
    let mut longest = vec![vec![0u32; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for j in (0..new.len()).rev() {
            longest[i][j] = if old[i].0 == new[j].0 {
                longest[i + 1][j + 1] + 1
            } else {
                longest[i + 1][j].max(longest[i][j + 1])
            };
        }
    }
    let mut out = vec![None; old.len()];
    let (mut i, mut j) = (0, 0);
    while i < old.len() && j < new.len() {
        if old[i].0 == new[j].0 {
            out[i] = Some(j);
            (i, j) = (i + 1, j + 1);
        } else if longest[i + 1][j] >= longest[i][j + 1] {
            i += 1;
        } else {
            j += 1;
        }
    }
    out
}

/// Cuts new words where their direction changes ("رقم12"), and gives every
/// bit its bidi level.
pub(super) fn directions(bits: Vec<Bit>, pieces: &[Piece], rtl: bool) -> Vec<(Bit, Level)> {
    let shown: String = bits.iter().map(|b| b.text(pieces)).collect();
    let base = if rtl { Level::rtl() } else { Level::ltr() };
    let bidi = BidiInfo::new(&shown, Some(base));
    let mut out = Vec::new();
    let mut at = 0;
    let mut level = base;
    for bit in bits {
        let length = bit.text(pieces).len();
        let levels = &bidi.levels[at..at + length];
        at += length;
        match bit {
            Bit::New(text) => {
                let mut from = 0;
                for end in 1..=length {
                    if end == length || levels[end] != levels[from] {
                        level = levels[from];
                        out.push((Bit::New(text[from..end].to_owned()), level));
                        from = end;
                    }
                }
            }
            bit => {
                // (A glyph without text goes with the one before it.)
                level = levels.first().copied().unwrap_or(level);
                out.push((bit, level));
            }
        }
    }
    out
}

/// The order bits with these levels are seen in, from left to right.
pub(super) fn seen(levels: &[Level]) -> Vec<usize> {
    BidiInfo::reorder_visual(levels)
}

/// Whether the pieces, put in order again, land where they are now. (Not so
/// for some nested directions; such a line is written anew as a whole.)
pub(super) fn in_order(pieces: &[Piece], rtl: bool) -> bool {
    let bits = (0..pieces.len()).map(Bit::Kept).collect();
    let (_, levels): (Vec<_>, Vec<_>) = directions(bits, pieces, rtl).into_iter().unzip();
    seen(&levels)
        .iter()
        .enumerate()
        .all(|(seat, &i)| pieces[i].seat == seat)
}

#[cfg(test)]
mod tests {
    use super::super::lines::Script;
    use super::*;

    fn pieces(texts: &[&str]) -> Vec<Piece> {
        texts
            .iter()
            .enumerate()
            .map(|(seat, text)| Piece {
                text: (*text).to_owned(),
                glyphs: Vec::new(),
                script: Script::Normal,
                from: 0.0,
                to: 0.0,
                seat,
            })
            .collect()
    }

    /// The plan, with new text in brackets.
    fn shown(old: &[&str], new: &str) -> String {
        let old = pieces(old);
        plan(&old, new)
            .iter()
            .map(|bit| match bit {
                Bit::Kept(i) => old[*i].text.clone(),
                Bit::New(text) | Bit::Gap(text, _) => format!("[{text}]"),
            })
            .collect()
    }

    #[test]
    fn keeps_the_words_that_stay() {
        let old = ["o", "n", "e", " ", "t", "w", "o", " ", "s", "i", "x"];
        assert_eq!(shown(&old, "one two six"), "one two six");
        assert_eq!(shown(&old, "one too six"), "one[ ][too][ ]six");
        assert_eq!(shown(&old, " one six"), "one six");
        assert_eq!(shown(&old, "one two to six"), "one two[ ][to][ ]six");
        assert_eq!(shown(&old, "onetwo six"), "[onetwo][ ]six");
        assert_eq!(shown(&old, "one  two six"), "one[  ]two six");
        assert_eq!(shown(&old, "six"), "six");
        assert_eq!(shown(&old, ""), "");
        assert_eq!(shown(&old, "a one two six b"), "[a][ ]one two six[ ][b]");
    }

    #[test]
    fn keeps_glyphs_that_read_as_several_words_together() {
        let old = ["one two", "", " ", "six"];
        assert_eq!(shown(&old, "one two nine"), "one two[ ][nine]");
        assert_eq!(shown(&old, "one six"), "[one][ ]six");
    }

    #[test]
    fn cuts_words_where_the_direction_changes() {
        let bits = plan(&[], "رقم12 abc");
        let cut = directions(bits, &[], true);
        let texts: Vec<_> = cut.iter().map(|(b, _)| b.text(&[])).collect();
        assert_eq!(texts, ["رقم", "12", " ", "abc"]);
        let levels: Vec<_> = cut.iter().map(|(_, level)| *level).collect();
        assert_eq!(seen(&levels), [3, 2, 1, 0]);
    }
}
