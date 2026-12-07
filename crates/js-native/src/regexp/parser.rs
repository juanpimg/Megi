//! Pattern parser for the ECMA-262 §22.2 subset (see [`super`]).

use super::*;

struct Parser {
    chars: Vec<char>,
    index: usize,
    groups: usize,
    /// Lookahead bodies, shared by the whole pattern.
    subprograms: Vec<Program>,
}

/// Appends `code` to `out`, shifting its internal branch targets by the
/// insertion offset.
///
/// Jump and Split targets are absolute indices into the final program, while
/// the parser builds each sub-expression in its own small vector; without this
/// relocation a group, alternation or quantifier body appended anywhere but at
/// offset 0 would branch into the wrong instruction.
pub(super) fn append_relocated(out: &mut Vec<Inst>, code: Vec<Inst>) {
    let offset = out.len();
    out.extend(code.into_iter().map(|inst| match inst {
        Inst::Split(first, second) => Inst::Split(first + offset, second + offset),
        Inst::Jump(target) => Inst::Jump(target + offset),
        other => other,
    }));
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.index).copied()
    }

    fn next(&mut self) -> Option<char> {
        let char = self.peek()?;
        self.index += 1;
        Some(char)
    }

    fn eat(&mut self, expected: char) -> bool {
        if self.peek() == Some(expected) {
            self.index += 1;
            true
        } else {
            false
        }
    }

    fn parse_alternation(&mut self) -> Vec<Inst> {
        let first = self.parse_concat();
        if !self.eat('|') {
            return first;
        }
        let mut code = Vec::new();
        let split_at = code.len();
        code.push(Inst::Split(0, 0));
        let first_at = code.len();
        append_relocated(&mut code, first);
        let jump_at = code.len();
        code.push(Inst::Jump(0));
        let second_at = code.len();
        append_relocated(&mut code, self.parse_alternation());
        let end = code.len();
        code[split_at] = Inst::Split(first_at, second_at);
        code[jump_at] = Inst::Jump(end);
        code
    }

    fn parse_concat(&mut self) -> Vec<Inst> {
        let mut code = Vec::new();
        while let Some(char) = self.peek() {
            if char == '|' || char == ')' {
                break;
            }
            let atom = self.parse_atom();
            append_relocated(&mut code, self.parse_quantifier(atom));
        }
        code
    }

    fn parse_atom(&mut self) -> Vec<Inst> {
        match self.next() {
            None => Vec::new(),
            Some('.') => vec![Inst::Any],
            Some('^') => vec![Inst::Start],
            Some('$') => vec![Inst::End],
            Some('(') => self.parse_group(),
            Some('[') => self.parse_class(),
            Some('\\') => self.parse_escape(),
            Some(char) => vec![Inst::Char(char)],
        }
    }

    fn parse_group(&mut self) -> Vec<Inst> {
        if self.eat('?') {
            match self.next() {
                Some(':') => {
                    let body = self.parse_alternation();
                    self.eat(')');
                    return body;
                }
                Some('=') | Some('!') => {
                    let positive = self.chars[self.index - 1] == '=';
                    let mut body = self.parse_alternation();
                    self.eat(')');
                    body.push(Inst::Match);
                    let index = self.subprograms.len();
                    self.subprograms.push(Program { code: body });
                    return vec![Inst::Lookahead(index, positive)];
                }
                _ => {}
            }
        }
        self.groups += 1;
        let group = self.groups;
        let body = self.parse_alternation();
        self.eat(')');
        let mut code = vec![Inst::Save(group * 2)];
        append_relocated(&mut code, body);
        code.push(Inst::Save(group * 2 + 1));
        code
    }

    fn parse_class(&mut self) -> Vec<Inst> {
        let negate = self.eat('^');
        let mut ranges: Vec<(char, char)> = Vec::new();
        let mut first = true;
        while let Some(char) = self.next() {
            if char == ']' && !first {
                break;
            }
            first = false;
            let start = if char == '\\' {
                match self.next() {
                    Some('d') => {
                        ranges.push(('0', '9'));
                        continue;
                    }
                    Some('w') => {
                        ranges.extend([('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')]);
                        continue;
                    }
                    Some('s') => {
                        ranges.extend(whitespace_ranges());
                        continue;
                    }
                    // ECMA-262 §22.2.1: inside a class, `\uHHHH` and `\xHH` carry
                    // their code point like any other escape.
                    Some('u') => char::from_u32(self.read_hex(4)).unwrap_or('\u{fffd}'),
                    Some('x') => char::from_u32(self.read_hex(2)).unwrap_or('\u{fffd}'),
                    Some(escaped) => unescape_class(escaped),
                    None => break,
                }
            } else {
                char
            };
            if self.peek() == Some('-')
                && self
                    .chars
                    .get(self.index + 1)
                    .is_some_and(|next| *next != ']')
            {
                self.index += 1;
                let end = self.next().unwrap_or(start);
                ranges.push((start, end));
            } else {
                ranges.push((start, start));
            }
        }
        vec![Inst::Class(ranges, negate)]
    }

    fn parse_escape(&mut self) -> Vec<Inst> {
        match self.next() {
            Some('d') => vec![Inst::Class(vec![('0', '9')], false)],
            Some('D') => vec![Inst::Class(vec![('0', '9')], true)],
            Some('w') => vec![Inst::Class(word_ranges(), false)],
            Some('W') => vec![Inst::Class(word_ranges(), true)],
            Some('s') => vec![Inst::Class(whitespace_ranges(), false)],
            Some('S') => vec![Inst::Class(whitespace_ranges(), true)],
            Some('b') => vec![Inst::WordBoundary(true)],
            Some('B') => vec![Inst::WordBoundary(false)],
            Some('n') => vec![Inst::Char('\n')],
            Some('t') => vec![Inst::Char('\t')],
            Some('r') => vec![Inst::Char('\r')],
            Some('f') => vec![Inst::Char('\u{c}')],
            Some('v') => vec![Inst::Char('\u{b}')],
            Some('0') => vec![Inst::Char('\0')],
            Some('x') => {
                let value = self.read_hex(2);
                vec![Inst::Char(char::from_u32(value).unwrap_or('\u{FFFD}'))]
            }
            Some('u') => {
                let value = self.read_hex(4);
                vec![Inst::Char(char::from_u32(value).unwrap_or('\u{FFFD}'))]
            }
            Some(other) => vec![Inst::Char(other)],
            None => vec![Inst::Char('\\')],
        }
    }

    fn read_hex(&mut self, digits: usize) -> u32 {
        let mut value = 0;
        for _ in 0..digits {
            let Some(char) = self.next() else {
                break;
            };
            value = value * 16 + char.to_digit(16).unwrap_or(0);
        }
        value
    }

    fn parse_quantifier(&mut self, atom: Vec<Inst>) -> Vec<Inst> {
        let (min, max) = match self.peek() {
            Some('*') => {
                self.index += 1;
                (0, None)
            }
            Some('+') => {
                self.index += 1;
                (1, None)
            }
            Some('?') => {
                self.index += 1;
                (0, Some(1))
            }
            Some('{') => {
                let saved = self.index;
                self.index += 1;
                let Some(min) = self.read_number() else {
                    self.index = saved;
                    return atom;
                };
                let max = if self.eat(',') {
                    self.read_number()
                } else {
                    Some(min)
                };
                if !self.eat('}') {
                    self.index = saved;
                    return atom;
                }
                (min, max)
            }
            _ => return atom,
        };
        let greedy = !self.eat('?');
        self.expand_quantifier(atom, min, max, greedy)
    }

    fn read_number(&mut self) -> Option<usize> {
        let start = self.index;
        while self.peek().is_some_and(|char| char.is_ascii_digit()) {
            self.index += 1;
        }
        if start == self.index {
            return None;
        }
        self.chars[start..self.index]
            .iter()
            .collect::<String>()
            .parse()
            .ok()
    }

    fn expand_quantifier(
        &mut self,
        atom: Vec<Inst>,
        min: usize,
        max: Option<usize>,
        greedy: bool,
    ) -> Vec<Inst> {
        let mut code = Vec::new();
        for _ in 0..min {
            append_relocated(&mut code, atom.clone());
        }
        match max {
            Some(max) => {
                for _ in min..max {
                    let split_at = code.len();
                    code.push(Inst::Split(0, 0));
                    let body_at = code.len();
                    append_relocated(&mut code, atom.clone());
                    let end = code.len();
                    code[split_at] = if greedy {
                        Inst::Split(body_at, end)
                    } else {
                        Inst::Split(end, body_at)
                    };
                }
            }
            None => {
                let loop_at = code.len();
                code.push(Inst::Split(0, 0));
                let body_at = code.len();
                append_relocated(&mut code, atom);
                code.push(Inst::Jump(loop_at));
                let end = code.len();
                code[loop_at] = if greedy {
                    Inst::Split(body_at, end)
                } else {
                    Inst::Split(end, body_at)
                };
            }
        }
        code
    }
}

fn word_ranges() -> Vec<(char, char)> {
    vec![('0', '9'), ('A', 'Z'), ('_', '_'), ('a', 'z')]
}

fn whitespace_ranges() -> Vec<(char, char)> {
    vec![
        ('\t', '\r'),
        (' ', ' '),
        ('\u{a0}', '\u{a0}'),
        ('\u{1680}', '\u{1680}'),
        ('\u{2000}', '\u{200a}'),
        ('\u{2028}', '\u{2029}'),
        ('\u{202f}', '\u{202f}'),
        ('\u{205f}', '\u{205f}'),
        ('\u{3000}', '\u{3000}'),
        ('\u{feff}', '\u{feff}'),
    ]
}

fn unescape_class(char: char) -> char {
    match char {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        'f' => '\u{c}',
        'v' => '\u{b}',
        '0' => '\0',
        other => other,
    }
}

/// Parses `pattern` into its instruction body, lookahead sub-programs and
/// capturing-group count.
pub(super) fn parse(pattern: &str) -> Option<(Vec<Inst>, Vec<Program>, usize)> {
    let mut parser = Parser {
        chars: pattern.chars().collect(),
        index: 0,
        groups: 0,
        subprograms: Vec::new(),
    };
    let body = parser.parse_alternation();
    if parser.index != parser.chars.len() {
        return None; // unbalanced `)`
    }
    Some((body, parser.subprograms, parser.groups))
}
