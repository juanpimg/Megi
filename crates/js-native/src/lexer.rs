//! Dependency-free ECMAScript lexer (ECMA-262 §11, §12).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TokenKind {
    Number,
    String,
    Ident,
    Var,
    Let,
    Const,
    Function,
    Return,
    If,
    Else,
    While,
    For,
    Break,
    Continue,
    Throw,
    Try,
    Catch,
    Finally,
    This,
    Async,
    Await,
    Regex,
    True,
    False,
    Null,
    Typeof,
    Void,
    New,
    Class,
    Delete,
    In,
    Instanceof,
    Import,
    Export,
    From,
    As,
    Default,
    Pipe,
    Caret,
    Amp,
    Shl,
    Shr,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Eq,
    StrictEq,
    NotEq,
    StrictNotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    Assign,
    Arrow,
    Semicolon,
    Comma,
    Dot,
    Spread,
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    PlusPlus,
    MinusMinus,
    PlusAssign,
    MinusAssign,
    Colon,
    Question,
    Eof,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Token {
    pub kind: TokenKind,
    pub text: String,
    pub offset: usize,
}

#[derive(Clone)]
pub struct Lexer {
    source: Vec<u8>,
    pos: usize,
    /// Expression-start context distinguishes a regex literal from division
    /// without borrowing parser state into the lexer (ECMA-262 §11.8.5).
    previous: TokenKind,
}

impl Lexer {
    pub fn new(source: &str) -> Self {
        Self {
            source: source.as_bytes().to_vec(),
            pos: 0,
            previous: TokenKind::Eof,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.source.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<u8> {
        self.source.get(self.pos + offset).copied()
    }

    fn skip_trivia(&mut self) {
        loop {
            match (self.peek(), self.peek_at(1)) {
                (Some(b' ' | b'\t' | b'\r' | b'\n'), _) => self.pos += 1,
                (Some(b'/'), Some(b'/')) => {
                    self.pos += 2;
                    while self.pos < self.source.len()
                        && !matches!(self.peek(), Some(b'\n' | b'\r'))
                    {
                        self.pos += 1;
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    self.pos += 2;
                    while self.pos + 1 < self.source.len()
                        && !matches!((self.peek(), self.peek_at(1)), (Some(b'*'), Some(b'/')))
                    {
                        self.pos += 1;
                    }
                    self.pos = (self.pos + 2).min(self.source.len());
                }
                _ => break,
            }
        }
    }

    fn simple(kind: TokenKind, text: &str, offset: usize) -> Token {
        Token {
            kind,
            text: text.to_owned(),
            offset,
        }
    }

    fn token(&mut self, kind: TokenKind, start: usize, len: usize) -> Token {
        self.pos = start + len;
        let text: String = self.source[start..self.pos]
            .iter()
            .map(|b| *b as char)
            .collect();
        Self::simple(kind, &text, start)
    }

    pub fn next_token(&mut self) -> Token {
        let token = self.next_token_inner();
        self.previous = token.kind;
        token
    }

    fn next_token_inner(&mut self) -> Token {
        self.skip_trivia();
        let start = self.pos;
        let Some(byte) = self.peek() else {
            return Self::simple(TokenKind::Eof, "", start);
        };
        if byte == b'/'
            && !matches!(
                self.previous,
                TokenKind::Number
                    | TokenKind::String
                    | TokenKind::Ident
                    | TokenKind::True
                    | TokenKind::False
                    | TokenKind::Null
                    | TokenKind::This
                    | TokenKind::RParen
                    | TokenKind::RBracket
                    | TokenKind::RBrace
                    | TokenKind::PlusPlus
                    | TokenKind::MinusMinus
            )
        {
            self.pos += 1;
            let mut in_class = false;
            while let Some(current) = self.peek() {
                self.pos += 1;
                if current == b'\\' {
                    self.pos = (self.pos + 1).min(self.source.len());
                    continue;
                }
                if current == b'[' {
                    in_class = true;
                }
                if current == b']' {
                    in_class = false;
                }
                if current == b'/' && !in_class {
                    break;
                }
                if current == b'\n' || current == b'\r' {
                    break;
                }
            }
            while self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
                self.pos += 1;
            }
            let text = std::str::from_utf8(&self.source[start..self.pos]).unwrap_or("");
            return Self::simple(TokenKind::Regex, text, start);
        }
        if byte.is_ascii_digit()
            || (byte == b'.' && self.peek_at(1).is_some_and(|b| b.is_ascii_digit()))
        {
            if byte == b'0' && matches!(self.peek_at(1), Some(b'x') | Some(b'X')) {
                self.pos += 2;
                while self.peek().is_some_and(|b| b.is_ascii_hexdigit()) {
                    self.pos += 1;
                }
                let text = std::str::from_utf8(&self.source[start..self.pos]).unwrap_or("0");
                return Self::simple(TokenKind::Number, text, start);
            }
            while let Some(next) = self.peek() {
                if next.is_ascii_digit() || next == b'.' || next == b'e' || next == b'E' {
                    self.pos += 1;
                    // `+`/`-` are exponents only immediately after `e`/`E`.
                    if matches!(next, b'e' | b'E')
                        && self.peek().is_some_and(|sign| matches!(sign, b'+' | b'-'))
                    {
                        self.pos += 1;
                    }
                    continue;
                }
                break;
            }
            let text = std::str::from_utf8(&self.source[start..self.pos]).unwrap_or("0");
            return Self::simple(TokenKind::Number, text, start);
        }
        if byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$' {
            while self
                .peek()
                .is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'$')
            {
                self.pos += 1;
            }
            let text = std::str::from_utf8(&self.source[start..self.pos]).unwrap_or("");
            let kind = match text {
                "var" => TokenKind::Var,
                "let" => TokenKind::Let,
                "const" => TokenKind::Const,
                "function" => TokenKind::Function,
                "return" => TokenKind::Return,
                "if" => TokenKind::If,
                "else" => TokenKind::Else,
                "while" => TokenKind::While,
                "for" => TokenKind::For,
                "break" => TokenKind::Break,
                "continue" => TokenKind::Continue,
                "throw" => TokenKind::Throw,
                "try" => TokenKind::Try,
                "catch" => TokenKind::Catch,
                "finally" => TokenKind::Finally,
                "this" => TokenKind::This,
                "await" => TokenKind::Await,
                "true" => TokenKind::True,
                "false" => TokenKind::False,
                "null" => TokenKind::Null,
                "typeof" => TokenKind::Typeof,
                "void" => TokenKind::Void,
                "new" => TokenKind::New,
                "class" => TokenKind::Class,
                "delete" => TokenKind::Delete,
                "in" => TokenKind::In,
                "import" => TokenKind::Import,
                "export" => TokenKind::Export,
                "instanceof" => TokenKind::Instanceof,
                _ => TokenKind::Ident,
            };
            return Self::simple(kind, text, start);
        }
        if byte == b'\'' || byte == b'"' {
            let quote = byte;
            self.pos += 1;
            // Collect raw UTF-8 bytes and decode once: `current as char` would
            // reinterpret each byte of a multi-byte codepoint as Latin-1.
            let mut raw = Vec::new();
            while let Some(current) = self.peek() {
                self.pos += 1;
                if current == quote {
                    break;
                }
                if current == b'\\' {
                    self.read_escape(&mut raw);
                } else {
                    raw.push(current);
                }
            }
            let text = String::from_utf8_lossy(&raw).into_owned();
            return Token {
                kind: TokenKind::String,
                text,
                offset: start,
            };
        }
        match (byte, self.peek_at(1)) {
            (b'=', Some(b'=')) => {
                if self.peek_at(2) == Some(b'=') {
                    self.pos += 3;
                    Self::simple(TokenKind::StrictEq, "===", start)
                } else {
                    self.token(TokenKind::Eq, start, 2)
                }
            }
            (b'!', Some(b'=')) => {
                if self.peek_at(2) == Some(b'=') {
                    self.pos += 3;
                    Self::simple(TokenKind::StrictNotEq, "!==", start)
                } else {
                    self.token(TokenKind::NotEq, start, 2)
                }
            }
            (b'<', Some(b'=')) => self.token(TokenKind::Le, start, 2),
            (b'<', Some(b'<')) => self.token(TokenKind::Shl, start, 2),
            (b'>', Some(b'>')) => self.token(TokenKind::Shr, start, 2),
            (b'>', Some(b'=')) => self.token(TokenKind::Ge, start, 2),
            (b'&', Some(b'&')) => self.token(TokenKind::AndAnd, start, 2),
            (b'&', _) => self.token(TokenKind::Amp, start, 1),
            (b'|', Some(b'|')) => self.token(TokenKind::OrOr, start, 2),
            (b'|', _) => self.token(TokenKind::Pipe, start, 1),
            (b'^', _) => self.token(TokenKind::Caret, start, 1),
            (b'+', Some(b'+')) => self.token(TokenKind::PlusPlus, start, 2),
            (b'-', Some(b'-')) => self.token(TokenKind::MinusMinus, start, 2),
            (b'+', Some(b'=')) => self.token(TokenKind::PlusAssign, start, 2),
            (b'-', Some(b'=')) => self.token(TokenKind::MinusAssign, start, 2),
            (b'=', Some(b'>')) => self.token(TokenKind::Arrow, start, 2),
            (b'=', _) => self.token(TokenKind::Assign, start, 1),
            (b'+', _) => self.token(TokenKind::Plus, start, 1),
            (b'-', _) => self.token(TokenKind::Minus, start, 1),
            (b'*', _) => self.token(TokenKind::Star, start, 1),
            (b'/', _) => self.token(TokenKind::Slash, start, 1),
            (b'%', _) => self.token(TokenKind::Percent, start, 1),
            (b'<', _) => self.token(TokenKind::Lt, start, 1),
            (b'>', _) => self.token(TokenKind::Gt, start, 1),
            (b'!', _) => self.token(TokenKind::Bang, start, 1),
            (b';', _) => self.token(TokenKind::Semicolon, start, 1),
            (b',', _) => self.token(TokenKind::Comma, start, 1),
            (b'.', Some(b'.')) if self.source.get(self.pos + 2) == Some(&b'.') => {
                self.token(TokenKind::Spread, start, 3)
            }
            (b'.', _) => self.token(TokenKind::Dot, start, 1),
            (b'(', _) => self.token(TokenKind::LParen, start, 1),
            (b')', _) => self.token(TokenKind::RParen, start, 1),
            (b'{', _) => self.token(TokenKind::LBrace, start, 1),
            (b'}', _) => self.token(TokenKind::RBrace, start, 1),
            (b'[', _) => self.token(TokenKind::LBracket, start, 1),
            (b']', _) => self.token(TokenKind::RBracket, start, 1),
            (b':', _) => self.token(TokenKind::Colon, start, 1),
            (b'?', _) => self.token(TokenKind::Question, start, 1),
            (_, _) => self.token(TokenKind::Ident, start, 1),
        }
    }
}

impl Lexer {
    /// Reads one escape sequence inside a string literal (ECMA-262 §12.9.4).
    fn read_escape(&mut self, raw: &mut Vec<u8>) {
        let Some(escaped) = self.peek() else {
            return;
        };
        match escaped {
            b'n' => {
                raw.push(b'\n');
                self.pos += 1;
            }
            b't' => {
                raw.push(b'\t');
                self.pos += 1;
            }
            b'r' => {
                raw.push(b'\r');
                self.pos += 1;
            }
            b'b' => {
                raw.push(8);
                self.pos += 1;
            }
            b'f' => {
                raw.push(12);
                self.pos += 1;
            }
            b'v' => {
                raw.push(11);
                self.pos += 1;
            }
            b'0' if !self.peek_at(1).is_some_and(|byte| byte.is_ascii_digit()) => {
                raw.push(0);
                self.pos += 1;
            }
            b'x' => match (
                self.peek_at(1).and_then(hex_value),
                self.peek_at(2).and_then(hex_value),
            ) {
                (Some(high), Some(low)) => {
                    raw.push((high << 4 | low) as u8);
                    self.pos += 3;
                }
                _ => {
                    raw.push(b'x');
                    self.pos += 1;
                }
            },
            b'u' => self.read_unicode_escape(raw),
            b'\r' => {
                self.pos += 1;
                if self.peek() == Some(b'\n') {
                    self.pos += 1;
                }
            }
            b'\n' => self.pos += 1,
            other => {
                raw.push(other);
                self.pos += 1;
            }
        }
    }

    /// `\uXXXX`, surrogate pairs and `\u{...}` (ECMA-262 §12.9.4).
    fn read_unicode_escape(&mut self, raw: &mut Vec<u8>) {
        if self.peek_at(1) == Some(b'{') {
            let mut code = 0u32;
            let mut offset = 2;
            let mut digits = 0;
            while let Some(value) = self.peek_at(offset).and_then(hex_value) {
                code = code.saturating_mul(16).saturating_add(value);
                digits += 1;
                offset += 1;
            }
            if digits > 0 && self.peek_at(offset) == Some(b'}') {
                push_code_point(raw, code);
                self.pos += offset + 1;
            } else {
                raw.push(b'u');
                self.pos += 1;
            }
            return;
        }
        let (Some(d1), Some(d2), Some(d3), Some(d4)) = (
            self.peek_at(1).and_then(hex_value),
            self.peek_at(2).and_then(hex_value),
            self.peek_at(3).and_then(hex_value),
            self.peek_at(4).and_then(hex_value),
        ) else {
            raw.push(b'u');
            self.pos += 1;
            return;
        };
        let mut code = (d1 << 12) | (d2 << 8) | (d3 << 4) | d4;
        self.pos += 5;
        if (0xD800..0xDC00).contains(&code)
            && self.peek() == Some(b'\\')
            && self.peek_at(1) == Some(b'u')
        {
            let (Some(t1), Some(t2), Some(t3), Some(t4)) = (
                self.peek_at(2).and_then(hex_value),
                self.peek_at(3).and_then(hex_value),
                self.peek_at(4).and_then(hex_value),
                self.peek_at(5).and_then(hex_value),
            ) else {
                push_code_point(raw, code);
                return;
            };
            let low = (t1 << 12) | (t2 << 8) | (t3 << 4) | t4;
            if (0xDC00..0xE000).contains(&low) {
                code = 0x10000 + ((code - 0xD800) << 10) + (low - 0xDC00);
                self.pos += 6;
            }
        }
        push_code_point(raw, code);
    }
}

/// Hex digit value of an ASCII byte.
fn hex_value(byte: u8) -> Option<u32> {
    (byte as char).to_digit(16)
}

/// Appends a code point as UTF-8; lone surrogates become U+FFFD.
fn push_code_point(raw: &mut Vec<u8>, code: u32) {
    let character = char::from_u32(code).unwrap_or('\u{FFFD}');
    let mut buffer = [0u8; 4];
    raw.extend_from_slice(character.encode_utf8(&mut buffer).as_bytes());
}
