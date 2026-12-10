//! Byte-oriented JavaScript lexer with O(n) brace-body skipping for lazy parsing.

use super::token::{Span, Token, TokenKind, VmError};

/// Zero-copy JavaScript lexer operating over UTF-8 source text.
#[derive(Clone)]
pub struct Lexer<'a> {
    src: &'a [u8],
    pos: usize,
    line_before: bool,
    /// Previous token kind, used to distinguish `/regex/` from division.
    prev: Option<TokenKind>,
}

impl<'a> Lexer<'a> {
    /// Creates a lexer starting at byte offset `0`.
    #[must_use]
    pub fn new(source: &'a str) -> Self {
        Self {
            src: source.as_bytes(),
            pos: 0,
            line_before: false,
            prev: None,
        }
    }

    /// Creates a lexer starting at a specific byte offset.
    #[must_use]
    pub fn at_offset(source: &'a str, offset: usize) -> Self {
        Self {
            src: source.as_bytes(),
            pos: offset.min(source.len()),
            line_before: true,
            prev: None,
        }
    }

    /// Current byte cursor.
    #[must_use]
    pub const fn pos(&self) -> usize {
        self.pos
    }

    /// Reads the next lexical token.
    pub fn next_token(&mut self) -> Result<Token, VmError> {
        self.line_before = false;
        self.skip_ws_and_comments()?;
        let start = self.pos as u32;
        let line_before = self.line_before;
        let Some(&b) = self.src.get(self.pos) else {
            return Ok(Token {
                kind: TokenKind::Eof,
                span: Span::new(start, start),
                line_before: true,
            });
        };

        let kind = if b == b'\'' || b == b'"' {
            self.scan_string(b)?;
            TokenKind::String
        } else if b == b'`' {
            self.scan_template_raw()?;
            TokenKind::Template
        } else if b == b'/'
            && !matches!(self.src.get(self.pos + 1), Some(b'/' | b'*'))
            && !self.prev.is_some_and(is_operand_end)
        {
            self.scan_regex_literal()?;
            TokenKind::RegExp
        } else if b.is_ascii_digit() || (b == b'.' && self.peek_is_digit(1)) {
            self.scan_number()?;
            TokenKind::Number
        } else if b == b'\\' && self.src.get(self.pos + 1) == Some(&b'u') {
            // ECMA-262 §11.1: an identifier may start with a Unicode escape.
            self.scan_ident()
        } else if is_ident_start(b) {
            self.scan_ident()
        } else {
            self.scan_punct(b)?
        };

        self.prev = Some(kind);
        Ok(Token {
            kind,
            span: Span::new(start, self.pos as u32),
            line_before,
        })
    }

    /// Skips a `{ ... }` block starting at `{` (or just after `{` when `pos` points to `{`).
    ///
    /// Returns the half-open `Span` covering `{` through matching `}`.
    pub fn skip_braced_body(&mut self) -> Result<Span, VmError> {
        self.skip_ws_and_comments()?;
        let start = self.pos as u32;
        if self.src.get(self.pos) != Some(&b'{') {
            return Err(VmError::Syntax {
                message: "expected '{' before function body".to_owned(),
                offset: start,
            });
        }
        self.pos += 1;
        let mut depth: u32 = 1;
        // Regex-vs-division heuristic (mirrors module_scan): a `/` opens a
        // regex literal when the previous significant token cannot end an
        // expression. Without this, quantifier braces inside regexes
        // (`/{2,3}/`, `/[.{}]/`) corrupt the depth count.
        let mut prev_byte: Option<u8> = None;
        let mut prev_word: Vec<u8> = Vec::new();

        while let Some(&b) = self.src.get(self.pos) {
            match b {
                b'{' => {
                    depth += 1;
                    self.pos += 1;
                    prev_byte = Some(b'{');
                    prev_word.clear();
                }
                b'}' => {
                    depth -= 1;
                    self.pos += 1;
                    if depth == 0 {
                        return Ok(Span::new(start, self.pos as u32));
                    }
                    prev_byte = Some(b'}');
                    prev_word.clear();
                }
                b'\'' | b'"' => {
                    self.scan_string(b)?;
                    prev_byte = Some(b'"');
                    prev_word.clear();
                }
                b'`' => {
                    self.scan_template_raw()?;
                    prev_byte = Some(b'`');
                    prev_word.clear();
                }
                b'/' if self.src.get(self.pos + 1) == Some(&b'/') => self.skip_line_comment(),
                b'/' if self.src.get(self.pos + 1) == Some(&b'*') => {
                    self.skip_block_comment()?;
                }
                b'/' if regex_allowed_here(prev_byte, &prev_word) => {
                    self.scan_regex_literal()?;
                    prev_byte = Some(b'/');
                    prev_word.clear();
                }
                b'/' => {
                    self.pos += 1;
                    prev_byte = Some(b'/');
                    prev_word.clear();
                }
                b'A'..=b'Z' | b'a'..=b'z' | b'_' | b'$' => {
                    prev_word.clear();
                    while let Some(&c) = self.src.get(self.pos) {
                        if c.is_ascii_alphanumeric() || c == b'_' || c == b'$' {
                            prev_word.push(c);
                            prev_byte = Some(c);
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                }
                b'0'..=b'9' => {
                    while let Some(&c) = self.src.get(self.pos) {
                        if c.is_ascii_alphanumeric() || c == b'.' || c == b'_' {
                            prev_byte = Some(c);
                            self.pos += 1;
                        } else {
                            break;
                        }
                    }
                    prev_word.clear();
                }
                b' ' | b'\t' | b'\n' | b'\r' | 0x0B | 0x0C => {
                    self.pos += 1;
                }
                _ => {
                    prev_byte = Some(b);
                    prev_word.clear();
                    self.pos += 1;
                }
            }
        }

        Err(VmError::Syntax {
            message: "unterminated '{' block".to_owned(),
            offset: start,
        })
    }

    fn peek_is_digit(&self, offset: usize) -> bool {
        self.src
            .get(self.pos + offset)
            .is_some_and(u8::is_ascii_digit)
    }

    fn skip_ws_and_comments(&mut self) -> Result<(), VmError> {
        while let Some(&b) = self.src.get(self.pos) {
            match b {
                b' ' | b'\t' | 0x0B | 0x0C => self.pos += 1,
                b'\n' | b'\r' => {
                    self.line_before = true;
                    self.pos += 1;
                }
                // ECMA-262 §11.2: NBSP and U+2028/U+2029 are whitespace.
                0xC2 if self.src.get(self.pos + 1) == Some(&0xA0) => self.pos += 2,
                0xE2 if self.src.get(self.pos + 1..self.pos + 3) == Some(&[0x80, 0xA8])
                    || self.src.get(self.pos + 1..self.pos + 3) == Some(&[0x80, 0xA9]) =>
                {
                    self.line_before = true;
                    self.pos += 3;
                }
                b'/' if self.src.get(self.pos + 1) == Some(&b'/') => self.skip_line_comment(),
                b'/' if self.src.get(self.pos + 1) == Some(&b'*') => self.skip_block_comment()?,
                _ => break,
            }
        }
        Ok(())
    }

    fn skip_line_comment(&mut self) {
        self.pos += 2;
        while let Some(&b) = self.src.get(self.pos) {
            if b == b'\n' || b == b'\r' {
                self.line_before = true;
                break;
            }
            self.pos += 1;
        }
    }

    fn skip_block_comment(&mut self) -> Result<(), VmError> {
        let start = self.pos as u32;
        self.pos += 2;
        while self.pos + 1 < self.src.len() {
            let b = self.src[self.pos];
            if b == b'\n' || b == b'\r' {
                self.line_before = true;
            }
            if b == b'*' && self.src[self.pos + 1] == b'/' {
                self.pos += 2;
                return Ok(());
            }
            self.pos += 1;
        }
        Err(VmError::Syntax {
            message: "unterminated block comment".to_owned(),
            offset: start,
        })
    }

    fn scan_string(&mut self, quote: u8) -> Result<(), VmError> {
        let start = self.pos as u32;
        self.pos += 1;
        while let Some(&b) = self.src.get(self.pos) {
            if b == quote {
                self.pos += 1;
                return Ok(());
            }
            if b == b'\\' {
                self.pos += 2;
                continue;
            }
            self.pos += 1;
        }
        Err(VmError::Syntax {
            message: "unterminated string literal".to_owned(),
            offset: start,
        })
    }

    fn scan_template_raw(&mut self) -> Result<(), VmError> {
        let start = self.pos as u32;
        self.pos += 1;
        while let Some(&b) = self.src.get(self.pos) {
            if b == b'`' {
                self.pos += 1;
                return Ok(());
            }
            if b == b'\\' {
                self.pos += 2;
                continue;
            }
            if b == b'$' && self.src.get(self.pos + 1) == Some(&b'{') {
                self.pos += 1;
                self.skip_braced_body()?;
                continue;
            }
            self.pos += 1;
        }
        Err(VmError::Syntax {
            message: "unterminated template literal".to_owned(),
            offset: start,
        })
    }

    fn scan_number(&mut self) -> Result<(), VmError> {
        if self.src[self.pos] == b'0' {
            match self.src.get(self.pos + 1).copied() {
                Some(b'x' | b'X') => {
                    return self.scan_radix(2, |c| c.is_ascii_hexdigit() || c == b'_');
                }
                Some(b'b' | b'B') => {
                    return self.scan_radix(2, |c| c == b'0' || c == b'1' || c == b'_');
                }
                Some(b'o' | b'O') => {
                    return self.scan_radix(2, |c| (b'0'..=b'7').contains(&c) || c == b'_');
                }
                _ => {}
            }
        }
        self.scan_digits();
        if self.src.get(self.pos) == Some(&b'.') {
            self.pos += 1;
            self.scan_digits();
        }
        if matches!(self.src.get(self.pos), Some(b'e' | b'E')) {
            self.pos += 1;
            if matches!(self.src.get(self.pos), Some(b'+' | b'-')) {
                self.pos += 1;
            }
            if !self.peek_is_digit(0) {
                return Err(VmError::Syntax {
                    message: "invalid numeric exponent".to_owned(),
                    offset: self.pos as u32,
                });
            }
            self.scan_digits();
        }
        // ECMA-262 §12.9: the `n` suffix makes a decimal literal a BigInt.
        if self.src.get(self.pos) == Some(&b'n') {
            self.pos += 1;
        }
        Ok(())
    }

    fn scan_radix(&mut self, prefix_len: usize, pred: impl Fn(u8) -> bool) -> Result<(), VmError> {
        let start = self.pos as u32;
        self.pos += prefix_len;
        let begin = self.pos;
        while self.src.get(self.pos).copied().is_some_and(&pred) {
            self.pos += 1;
        }
        if self.pos == begin {
            return Err(VmError::Syntax {
                message: "empty radix number literal".to_owned(),
                offset: start,
            });
        }
        // BigInt suffix on hexadecimal/binary/octal literals.
        if self.src.get(self.pos) == Some(&b'n') {
            self.pos += 1;
        }
        Ok(())
    }

    fn scan_digits(&mut self) {
        while let Some(&b) = self.src.get(self.pos) {
            if b.is_ascii_digit() || b == b'_' {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    /// Consumes a `\uHHHH` or `\u{HHHH...}` sequence at the cursor.
    fn skip_unicode_escape(&mut self) -> bool {
        if self.src.get(self.pos) != Some(&b'\\') || self.src.get(self.pos + 1) != Some(&b'u') {
            return false;
        }
        let mut cursor = self.pos + 2;
        if self.src.get(cursor) == Some(&b'{') {
            cursor += 1;
            while cursor < self.src.len() && self.src[cursor].is_ascii_hexdigit() {
                cursor += 1;
            }
            if self.src.get(cursor) != Some(&b'}') {
                return false;
            }
            cursor += 1;
        } else {
            for _ in 0..4 {
                if !self.src.get(cursor).is_some_and(u8::is_ascii_hexdigit) {
                    return false;
                }
                cursor += 1;
            }
        }
        self.pos = cursor;
        true
    }

    fn scan_ident(&mut self) -> TokenKind {
        let start = self.pos;
        if !self.skip_unicode_escape() {
            self.pos += 1;
        }
        while let Some(&b) = self.src.get(self.pos) {
            if b == b'\\' && self.skip_unicode_escape() {
                continue;
            }
            // Non-ASCII identifier bytes are allowed (§11.1), but Unicode
            // whitespace terminates an identifier even though its lead byte
            // is >= 0x80.
            let unicode_ws = (b == 0xC2 && self.src.get(self.pos + 1) == Some(&0xA0))
                || (b == 0xE2
                    && (self.src.get(self.pos + 1..self.pos + 3) == Some(&[0x80, 0xA8])
                        || self.src.get(self.pos + 1..self.pos + 3) == Some(&[0x80, 0xA9])));
            if !unicode_ws && is_ident_continue(b) {
                self.pos += 1;
            } else {
                break;
            }
        }
        let slice = std::str::from_utf8(&self.src[start..self.pos]).unwrap_or("");
        TokenKind::keyword(slice).unwrap_or(TokenKind::Ident)
    }

    /// Consumes a regex literal, including character classes and escapes.
    fn scan_regex_literal(&mut self) -> Result<(), VmError> {
        self.pos += 1; // opening '/'
        let mut in_class = false;
        let mut closed = false;
        while let Some(&byte) = self.src.get(self.pos) {
            self.pos += 1;
            match byte {
                b'\\' => {
                    self.pos = (self.pos + 1).min(self.src.len());
                }
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    closed = true;
                    break;
                }
                b'\n' | b'\r' => break,
                _ => {}
            }
        }
        if !closed {
            return Err(VmError::Syntax {
                message: "unterminated regular expression".to_owned(),
                offset: self.pos as u32,
            });
        }
        while self.src.get(self.pos).is_some_and(u8::is_ascii_alphabetic) {
            self.pos += 1;
        }
        Ok(())
    }

    fn scan_punct(&mut self, b: u8) -> Result<TokenKind, VmError> {
        let b1 = self.src.get(self.pos + 1).copied().unwrap_or(0);
        let b2 = self.src.get(self.pos + 2).copied().unwrap_or(0);
        let (kind, len) = match (b, b1, b2) {
            (b'=', b'=', b'=') => (TokenKind::EqEqEq, 3),
            (b'!', b'=', b'=') => (TokenKind::BangEqEq, 3),
            (b'>', b'>', b'>') => (TokenKind::Ushr, 3),
            (b'=', b'=', _) => (TokenKind::EqEq, 2),
            (b'=', b'>', _) => (TokenKind::Arrow, 2),
            (b'!', b'=', _) => (TokenKind::BangEq, 2),
            (b'<', b'=', _) => (TokenKind::Le, 2),
            (b'>', b'=', _) => (TokenKind::Ge, 2),
            (b'<', b'<', _) => (TokenKind::Shl, 2),
            (b'>', b'>', _) => (TokenKind::Shr, 2),
            (b'&', b'&', _) => (TokenKind::AmpAmp, 2),
            (b'|', b'|', _) => (TokenKind::PipePipe, 2),
            (b'?', b'?', _) => (TokenKind::QuestionQuestion, 2),
            (b'*', b'*', _) => (TokenKind::StarStar, 2),
            (b'+', b'+', _) => (TokenKind::PlusPlus, 2),
            (b'-', b'-', _) => (TokenKind::MinusMinus, 2),
            (b'+', b'=', _) => (TokenKind::PlusEq, 2),
            (b'-', b'=', _) => (TokenKind::MinusEq, 2),
            (b'*', b'=', _) => (TokenKind::StarEq, 2),
            (b'/', b'=', _) => (TokenKind::SlashEq, 2),
            (b'%', b'=', _) => (TokenKind::PercentEq, 2),
            (b'|', b'=', _) => (TokenKind::PipeEq, 2),
            (b'&', b'=', _) => (TokenKind::AmpEq, 2),
            (b'^', b'=', _) => (TokenKind::CaretEq, 2),
            (b'(', _, _) => (TokenKind::LParen, 1),
            (b')', _, _) => (TokenKind::RParen, 1),
            (b'{', _, _) => (TokenKind::LBrace, 1),
            (b'}', _, _) => (TokenKind::RBrace, 1),
            (b'[', _, _) => (TokenKind::LBracket, 1),
            (b']', _, _) => (TokenKind::RBracket, 1),
            (b';', _, _) => (TokenKind::Semi, 1),
            (b',', _, _) => (TokenKind::Comma, 1),
            (b'.', _, _) => (TokenKind::Dot, 1),
            (b':', _, _) => (TokenKind::Colon, 1),
            (b'?', _, _) => (TokenKind::Question, 1),
            (b'+', _, _) => (TokenKind::Plus, 1),
            (b'-', _, _) => (TokenKind::Minus, 1),
            (b'*', _, _) => (TokenKind::Star, 1),
            (b'/', _, _) => (TokenKind::Slash, 1),
            (b'%', _, _) => (TokenKind::Percent, 1),
            (b'=', _, _) => (TokenKind::Eq, 1),
            (b'!', _, _) => (TokenKind::Bang, 1),
            (b'<', _, _) => (TokenKind::Lt, 1),
            (b'>', _, _) => (TokenKind::Gt, 1),
            (b'&', _, _) => (TokenKind::Amp, 1),
            (b'|', _, _) => (TokenKind::Pipe, 1),
            (b'^', _, _) => (TokenKind::Caret, 1),
            (b'~', _, _) => (TokenKind::Tilde, 1),
            _ => {
                return Err(VmError::Syntax {
                    message: format!("unexpected byte 0x{b:02x}"),
                    offset: self.pos as u32,
                });
            }
        };
        self.pos += len;
        Ok(kind)
    }
}

fn is_operand_end(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident
            | TokenKind::Number
            | TokenKind::String
            | TokenKind::Template
            | TokenKind::RegExp
            | TokenKind::RParen
            | TokenKind::RBracket
            | TokenKind::RBrace
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::This
    )
}

/// Whether a `/` at this point of a skipped body opens a regex literal:
/// true unless the previous significant token clearly ends an expression.
fn regex_allowed_here(prev_byte: Option<u8>, prev_word: &[u8]) -> bool {
    match prev_byte {
        None => true,
        Some(b) if b.is_ascii_alphanumeric() || b == b'_' || b == b'$' => matches!(
            prev_word,
            b"return"
                | b"typeof"
                | b"instanceof"
                | b"in"
                | b"of"
                | b"new"
                | b"delete"
                | b"void"
                | b"yield"
                | b"await"
                | b"case"
                | b"throw"
                | b"do"
                | b"else"
        ),
        Some(b')' | b']' | b'"' | b'\'' | b'`') => false,
        Some(_) => true,
    }
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$' || b >= 0x80
}

fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$' || b >= 0x80
}
