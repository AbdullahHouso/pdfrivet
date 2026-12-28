//! Reading a page's content as operators that remember where they are in it,
//! so one of them can be replaced and every other byte stays as it was.

use std::ops::Range;

/// An operand, as far as text needs it.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum Operand {
    Number(f32),
    Name(Vec<u8>),
    Text(Vec<u8>),
    Array(Vec<Operand>),
    /// A dictionary's keys and values, one after the other.
    Dict(Vec<Operand>),
    /// `true`, `null`… (never needed here).
    Other,
}

/// An operator with its operands.
#[derive(Debug, Clone)]
pub(super) struct Op {
    pub name: Vec<u8>,
    pub args: Vec<Operand>,
    /// Its bytes in the content, operands included.
    pub range: Range<usize>,
}

/// Equal operators do the same, wherever they are.
impl PartialEq for Op {
    fn eq(&self, other: &Self) -> bool {
        (&self.name, &self.args) == (&other.name, &other.args)
    }
}

impl Op {
    /// The operands as numbers, if there are at least `N` and all are.
    pub fn numbers<const N: usize>(&self) -> Option<[f32; N]> {
        let mut out = [0.0; N];
        for (i, slot) in out.iter_mut().enumerate() {
            match self.args.get(i)? {
                Operand::Number(n) => *slot = *n,
                _ => return None,
            }
        }
        Some(out)
    }
}

/// Reads every operator of `content`.
pub(super) fn parse(content: &[u8]) -> Vec<Op> {
    let mut reader = Reader {
        bytes: content,
        at: 0,
    };
    let mut ops = Vec::new();
    let mut args = Vec::new();
    let mut start = None;
    loop {
        reader.skip_space();
        let from = reader.at;
        let Some(token) = reader.token(0) else { break };
        let first = *start.get_or_insert(from);
        match token {
            Token::Operand(operand) => args.push(operand),
            Token::Stray => {}
            Token::Word(name) => {
                if name == b"BI" {
                    reader.skip_inline_image();
                }
                ops.push(Op {
                    name,
                    args: std::mem::take(&mut args),
                    range: first..reader.at,
                });
                start = None;
            }
        }
    }
    ops
}

enum Token {
    Operand(Operand),
    Word(Vec<u8>),
    /// A closing bracket that nothing opened.
    Stray,
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

fn is_space(b: u8) -> bool {
    matches!(b, 0 | 9 | 10 | 12 | 13 | 32)
}

fn is_regular(b: u8) -> bool {
    !is_space(b)
        && !matches!(
            b,
            b'(' | b')' | b'<' | b'>' | b'[' | b']' | b'{' | b'}' | b'/' | b'%'
        )
}

fn hex(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn skip_space(&mut self) {
        while let Some(b) = self.peek() {
            if b == b'%' {
                while self.peek().is_some_and(|b| b != b'\n' && b != b'\r') {
                    self.at += 1;
                }
            } else if is_space(b) {
                self.at += 1;
            } else {
                break;
            }
        }
    }

    /// The next token; `depth` guards against endlessly nested arrays.
    fn token(&mut self, depth: usize) -> Option<Token> {
        self.skip_space();
        let first = self.peek()?;
        Some(match first {
            b'(' => Token::Operand(Operand::Text(self.literal())),
            b'<' if self.bytes.get(self.at + 1) == Some(&b'<') => {
                self.at += 2;
                let mut items = Vec::new();
                loop {
                    self.skip_space();
                    if self.bytes[self.at..].starts_with(b">>") {
                        self.at += 2;
                        break;
                    }
                    if depth > 32 {
                        break;
                    }
                    match self.token(depth + 1) {
                        Some(Token::Operand(item)) => items.push(item),
                        Some(_) => {}
                        None => break,
                    }
                }
                Token::Operand(Operand::Dict(items))
            }
            b'<' => Token::Operand(Operand::Text(self.hex_string())),
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                loop {
                    self.skip_space();
                    if self.peek() == Some(b']') {
                        self.at += 1;
                        break;
                    }
                    if depth > 32 {
                        break;
                    }
                    match self.token(depth + 1) {
                        Some(Token::Operand(item)) => items.push(item),
                        Some(_) => {}
                        None => break,
                    }
                }
                Token::Operand(Operand::Array(items))
            }
            b'/' => {
                self.at += 1;
                Token::Operand(Operand::Name(self.name()))
            }
            b if is_regular(b) => {
                let from = self.at;
                while self.peek().is_some_and(is_regular) {
                    self.at += 1;
                }
                let word = &self.bytes[from..self.at];
                match number(word) {
                    Some(n) => Token::Operand(Operand::Number(n)),
                    None if matches!(word, b"true" | b"false" | b"null") => {
                        Token::Operand(Operand::Other)
                    }
                    None => Token::Word(word.to_vec()),
                }
            }
            _ => {
                self.at += 1;
                Token::Stray
            }
        })
    }

    fn name(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        while let Some(b) = self.peek().filter(|&b| is_regular(b)) {
            self.at += 1;
            let escaped = (b == b'#')
                .then(|| {
                    let high = hex(*self.bytes.get(self.at)?)?;
                    let low = hex(*self.bytes.get(self.at + 1)?)?;
                    Some(high * 16 + low)
                })
                .flatten();
            if let Some(b) = escaped {
                self.at += 2;
                out.push(b);
            } else {
                out.push(b);
            }
        }
        out
    }

    fn hex_string(&mut self) -> Vec<u8> {
        self.at += 1;
        let mut digits = Vec::new();
        while let Some(b) = self.peek() {
            self.at += 1;
            if b == b'>' {
                break;
            }
            digits.extend(hex(b));
        }
        digits
            .chunks(2)
            .map(|pair| pair[0] * 16 + pair.get(1).copied().unwrap_or(0))
            .collect()
    }

    fn literal(&mut self) -> Vec<u8> {
        self.at += 1;
        let mut out = Vec::new();
        let mut open = 1;
        while let Some(b) = self.peek() {
            self.at += 1;
            match b {
                b'(' => open += 1,
                b')' => {
                    open -= 1;
                    if open == 0 {
                        break;
                    }
                }
                b'\\' => {
                    let Some(escaped) = self.peek() else { break };
                    self.at += 1;
                    match escaped {
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        // A line break after a backslash isn't part of the string.
                        b'\r' => {
                            if self.peek() == Some(b'\n') {
                                self.at += 1;
                            }
                        }
                        b'\n' => {}
                        b'0'..=b'7' => {
                            let mut code = u32::from(escaped - b'0');
                            for _ in 0..2 {
                                let Some(d) = self.peek().filter(|b| (b'0'..=b'7').contains(b))
                                else {
                                    break;
                                };
                                code = code * 8 + u32::from(d - b'0');
                                self.at += 1;
                            }
                            out.push(code as u8);
                        }
                        other => out.push(other),
                    }
                    continue;
                }
                _ => {}
            }
            out.push(b);
        }
        out
    }

    /// Goes past an inline image's settings and data, up to after `EI`.
    fn skip_inline_image(&mut self) {
        loop {
            match self.token(0) {
                Some(Token::Word(word)) if word == b"ID" => break,
                Some(_) => {}
                None => return,
            }
        }
        // The data is binary: `EI` ends it only as a word of its own that is
        // followed by something that looks like content.
        while self.at < self.bytes.len() {
            let rest = &self.bytes[self.at..];
            if is_space(rest[0])
                && rest[1..].starts_with(b"EI")
                && rest.get(3).is_none_or(|&b| is_space(b))
                && rest
                    .iter()
                    .skip(3)
                    .take(16)
                    .all(|&b| is_space(b) || (32..127).contains(&b))
            {
                self.at += 3;
                return;
            }
            self.at += 1;
        }
    }
}

fn number(word: &[u8]) -> Option<f32> {
    if !word
        .iter()
        .all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let text = std::str::from_utf8(word).ok()?;
    // Some programs write "--5" or "5-3"; readers take what they can.
    text.parse()
        .ok()
        .or_else(|| text.trim_start_matches('-').parse::<f32>().ok().map(|n| -n))
        .or(Some(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_where_each_operator_is() {
        let content = b"q\n/F1 12 Tf % (note)\n[(a\\)b\\101) -20.5 <0A1>] TJ\nQ";
        let ops = parse(content);
        let names: Vec<_> = ops.iter().map(|o| o.name.as_slice()).collect();
        assert_eq!(names, [b"q".as_slice(), b"Tf", b"TJ", b"Q"]);
        assert_eq!(&content[ops[1].range.clone()], b"/F1 12 Tf");
        assert_eq!(
            ops[2].args,
            [Operand::Array(vec![
                Operand::Text(b"a)bA".to_vec()),
                Operand::Number(-20.5),
                Operand::Text(vec![0x0A, 0x10]),
            ])]
        );
    }

    #[test]
    fn steps_over_inline_images_and_dictionaries() {
        let content = b"/P <</MCID 0 /A [1 2]>> BDC BI /W 2 /H 1 ID \x01 EI\xff(\x02 EI\nEMC";
        let names: Vec<_> = parse(content).into_iter().map(|o| o.name).collect();
        assert_eq!(names, [b"BDC".to_vec(), b"BI".to_vec(), b"EMC".to_vec()]);
    }

    #[test]
    fn broken_content_ends_quietly() {
        for content in [
            b"(abc".as_slice(),
            b"[1 2",
            b"<<",
            b"<<<<<<",
            b"] > } Tj",
            b"BI /W",
        ] {
            parse(content);
        }
        parse(&[b'['; 10_000]);
    }
}
