//! Module-path heuristic: does a module script need the native evaluation path?
//!
//! [`needs_native_module_path`] decides whether a `<script type="module">` must be evaluated
//! by the native Boa module path, which understands top-level `await` and native dynamic
//! `import(expr)`. The old test was a substring check, `text.contains("await") ||
//! text.contains("import(")`: a minified bundle that merely mentions `await` inside an async
//! function body (or a comment or string) went down the native path and failed there with
//! `TypeError: not a callable function` (#2242).
//!
//! One pass over the bytes lexes comments, strings, template text and regex literals away and
//! tracks nesting to know whether `await` is at module top level. This is a heuristic, not a
//! parser: a correctness fix for choosing the path, not a promise to close #2242. Limits:
//! regex-versus-division is guessed from the previous token; concise arrow bodies end at the
//! enclosing statement delimiter; Unicode whitespace and escaped keywords are not handled;
//! class bodies are plain blocks (member names and field initialisers are not modelled).

/// Returns `true` when `text` contains a top-level `await` or a dynamic `import(...)` call.
pub(crate) fn needs_native_module_path(text: &str) -> bool {
    Scanner::new(text.as_bytes()).run()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Ident,
    Value,
    TemplateStart,
    Punct(u8),
    Arrow,
    Eof,
}

#[derive(Clone, Copy)]
struct Token {
    kind: Kind,
    start: usize,
    end: usize,
}

/// What a `{` opens; only distinctions that affect `await` scoping are kept.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Brace {
    Plain,
    Object,
    Function,
    TemplateSub,
}

/// Nesting counts at which arrow scopes end.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Depths {
    paren: usize,
    bracket: usize,
    braces: usize,
}

#[rustfmt::skip]
const REGEX_KEYWORDS: &[&[u8]] = &[b"return", b"typeof", b"instanceof", b"in", b"of",
    b"new", b"delete", b"void", b"yield", b"await", b"case", b"throw", b"do", b"else"];

#[rustfmt::skip]
const OBJECT_KEYWORDS: &[&[u8]] = &[b"return", b"throw", b"yield", b"await", b"case", b"in",
    b"of", b"typeof", b"void", b"delete", b"instanceof", b"new", b"const", b"let", b"var"];

#[rustfmt::skip]
const MEMBER_PREFIXES: &[&[u8]] = &[b"get", b"set", b"async", b"static"];

#[rustfmt::skip]
const CONTROL_HEADS: &[&[u8]] = &[b"if", b"while", b"for", b"switch", b"catch", b"with", b"await"];

fn is_word(word: &[u8], list: &[&[u8]]) -> bool {
    list.contains(&word)
}

const fn is_ident_start(byte: u8) -> bool {
    byte.is_ascii_alphabetic() || byte == b'_' || byte == b'$' || byte >= 0x80
}

const fn is_ident_continue(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'$' || byte >= 0x80
}

const fn is_whitespace(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | 0x0b | 0x0c)
}

const fn object_punct(byte: u8) -> bool {
    matches!(
        byte,
        b'=' | b'('
            | b'['
            | b','
            | b':'
            | b'?'
            | b'+'
            | b'-'
            | b'*'
            | b'/'
            | b'%'
            | b'&'
            | b'|'
            | b'^'
            | b'!'
            | b'~'
            | b'<'
    )
}

#[derive(Default)]
struct Scanner<'a> {
    src: &'a [u8],
    pos: usize,
    braces: Vec<Brace>,
    parens: Vec<bool>,
    concise: Vec<Depths>,
    bracket: usize,
    function_depth: usize,
    arrow_pending: bool,
    last_closed_control: bool,
    prev: Option<Token>,
    before_prev: Option<Token>,
    last_closed: Option<Brace>,
}

impl<'a> Scanner<'a> {
    fn new(src: &'a [u8]) -> Self {
        Self {
            src,
            ..Self::default()
        }
    }

    fn run(mut self) -> bool {
        loop {
            let token = self.next_token();
            if token.kind == Kind::Eof {
                return false;
            }
            if self.process(token) {
                return true;
            }
        }
    }

    fn token(&self, kind: Kind, start: usize) -> Token {
        Token {
            kind,
            start,
            end: self.pos,
        }
    }

    fn word(&self, token: Token) -> &[u8] {
        self.src.get(token.start..token.end).unwrap_or_default()
    }

    fn set_prev(&mut self, token: Token) {
        self.before_prev = self.prev;
        self.prev = Some(token);
    }

    fn depths(&self) -> Depths {
        Depths {
            paren: self.parens.len(),
            bracket: self.bracket,
            braces: self.braces.len(),
        }
    }

    fn prev_is(&self, kind: Kind) -> bool {
        matches!(self.prev, Some(prev) if prev.kind == kind)
    }

    fn at_top_level(&self) -> bool {
        self.function_depth == 0 && self.concise.is_empty()
    }

    fn process(&mut self, token: Token) -> bool {
        if self.arrow_pending {
            self.arrow_pending = false;
            if token.kind == Kind::Punct(b'{') {
                self.push_brace(Brace::Function);
                self.set_prev(token);
                return false;
            }
            self.concise.push(self.depths());
        }
        let mut found = false;
        let mut prev_set = false;
        let mut scopes_ended = false;
        match token.kind {
            Kind::Ident => found = self.process_ident(token),
            Kind::Punct(b'{') => self.open_brace(),
            Kind::Punct(b'}') => {
                self.last_closed = self.braces.pop();
                match self.last_closed {
                    Some(Brace::Function) => {
                        self.function_depth = self.function_depth.saturating_sub(1);
                    }
                    Some(Brace::TemplateSub) => {
                        self.end_concise_scopes(token);
                        self.enter_template_text();
                        scopes_ended = true;
                        prev_set = true;
                    }
                    _ => {}
                }
            }
            Kind::Punct(b'(') => self.parens.push(self.is_control_header()),
            Kind::Punct(b')') => self.last_closed_control = self.parens.pop().unwrap_or(false),
            Kind::Punct(b'[') => self.bracket += 1,
            Kind::Punct(b']') => self.bracket = self.bracket.saturating_sub(1),
            Kind::Arrow => self.arrow_pending = true,
            Kind::TemplateStart => {
                self.enter_template_text();
                prev_set = true;
            }
            _ => {}
        }
        if found {
            return true;
        }
        if !scopes_ended {
            self.end_concise_scopes(token);
        }
        if !prev_set {
            self.set_prev(token);
        }
        false
    }

    fn process_ident(&mut self, token: Token) -> bool {
        match self.word(token) {
            b"await" => self.at_top_level() && !self.await_is_member_name(),
            b"import" => self.is_dynamic_import_call(),
            _ => false,
        }
    }

    fn push_brace(&mut self, brace: Brace) {
        if brace == Brace::Function {
            self.function_depth += 1;
        }
        self.braces.push(brace);
    }

    fn open_brace(&mut self) {
        let brace = if (self.prev_is(Kind::Punct(b')')) && !self.last_closed_control)
            || matches!(self.prev, Some(prev) if prev.kind == Kind::Ident && self.word(prev) == b"static")
        {
            Brace::Function
        } else if self.brace_is_object() {
            Brace::Object
        } else {
            Brace::Plain
        };
        self.push_brace(brace);
    }

    fn brace_is_object(&self) -> bool {
        let Some(prev) = self.prev else {
            return false;
        };
        match prev.kind {
            Kind::Punct(byte) => object_punct(byte),
            Kind::Ident => is_word(self.word(prev), OBJECT_KEYWORDS),
            _ => false,
        }
    }

    fn at_member_name_position(&self) -> bool {
        let Some(prev) = self.prev else {
            return false;
        };
        match self.braces.last() {
            Some(Brace::Object) => self.is_member_intro(prev, false),
            _ => false,
        }
    }

    fn is_member_intro(&self, prev: Token, _class_body: bool) -> bool {
        match prev.kind {
            Kind::Punct(b'{') | Kind::Punct(b',') => true,
            Kind::Ident => is_word(self.word(prev), MEMBER_PREFIXES),
            _ => false,
        }
    }

    fn peek(&self) -> Option<u8> {
        self.src.get(self.skip_trivia(self.pos)).copied()
    }

    fn await_is_member_name(&self) -> bool {
        if self.prev_is(Kind::Punct(b'.')) {
            return true;
        }
        matches!(self.peek(), Some(b':' | b'(')) && self.at_member_name_position()
    }

    fn is_dynamic_import_call(&self) -> bool {
        matches!(self.peek(), Some(b'('))
            && !self.prev_is(Kind::Punct(b'.'))
            && !self.at_member_name_position()
    }

    fn is_control_header(&self) -> bool {
        matches!(self.prev, Some(prev) if prev.kind == Kind::Ident && is_word(self.word(prev), CONTROL_HEADS))
    }

    fn end_concise_scopes(&mut self, token: Token) {
        while let Some(scope) = self.concise.last().copied() {
            let ends = match token.kind {
                Kind::Punct(b';') => self.braces.len() <= scope.braces,
                Kind::Punct(b',') => self.depths() == scope,
                Kind::Punct(b')') => self.parens.len() < scope.paren,
                Kind::Punct(b']') => self.bracket < scope.bracket,
                Kind::Punct(b'}') => self.braces.len() < scope.braces,
                _ => false,
            };
            if !ends {
                break;
            }
            self.concise.pop();
        }
    }

    fn next_token(&mut self) -> Token {
        self.pos = self.skip_trivia(self.pos);
        let start = self.pos;
        let Some(&byte) = self.src.get(start) else {
            return self.token(Kind::Eof, start);
        };
        if byte == b'\'' || byte == b'"' {
            self.skip_string(byte);
            self.token(Kind::Value, start)
        } else if byte == b'`' {
            self.pos += 1;
            self.token(Kind::TemplateStart, start)
        } else if byte == b'/' && self.regex_allowed() && self.scan_regex() {
            self.token(Kind::Value, start)
        } else if byte == b'/' {
            self.pos += 1;
            self.token(Kind::Punct(b'/'), start)
        } else if byte == b'=' && self.src.get(start + 1) == Some(&b'>') {
            self.pos += 2;
            self.token(Kind::Arrow, start)
        } else if byte.is_ascii_digit()
            || (byte == b'.' && self.src.get(start + 1).is_some_and(u8::is_ascii_digit))
        {
            self.scan_number();
            self.token(Kind::Value, start)
        } else if is_ident_start(byte) {
            self.scan_ident();
            self.token(Kind::Ident, start)
        } else {
            self.pos += 1;
            self.token(Kind::Punct(byte), start)
        }
    }

    fn scan_number(&mut self) {
        if self.src.get(self.pos) == Some(&b'.') {
            self.pos += 1;
        }
        while self
            .src
            .get(self.pos)
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_'))
        {
            self.pos += 1;
        }
    }

    fn scan_ident(&mut self) {
        self.pos += 1;
        while self
            .src
            .get(self.pos)
            .is_some_and(|byte| is_ident_continue(*byte))
        {
            self.pos += 1;
        }
    }

    fn regex_allowed(&self) -> bool {
        let Some(prev) = self.prev else {
            return true;
        };
        match prev.kind {
            Kind::Ident => is_word(self.word(prev), REGEX_KEYWORDS),
            Kind::Punct(byte) => match byte {
                b')' | b']' | b'.' => false,
                b'}' => self.last_closed == Some(Brace::Plain),
                b'+' => !matches!(self.before_prev, Some(prev) if prev.kind == Kind::Punct(b'+')),
                b'-' => !matches!(self.before_prev, Some(prev) if prev.kind == Kind::Punct(b'-')),
                _ => true,
            },
            Kind::Arrow => true,
            _ => false,
        }
    }

    fn scan_regex(&mut self) -> bool {
        let mut index = self.pos + 1;
        let mut in_class = false;
        while let Some(&byte) = self.src.get(index) {
            match byte {
                b'\\' => index += 1,
                b'[' => in_class = true,
                b']' => in_class = false,
                b'/' if !in_class => {
                    self.pos = index + 1;
                    while self
                        .src
                        .get(self.pos)
                        .is_some_and(|flag| is_ident_continue(*flag))
                    {
                        self.pos += 1;
                    }
                    return true;
                }
                b'\n' | b'\r' => return false,
                _ => {}
            }
            index += 1;
        }
        false
    }

    fn skip_string(&mut self, quote: u8) {
        self.pos += 1;
        while let Some(&byte) = self.src.get(self.pos) {
            match byte {
                b'\\' => self.pos = (self.pos + 2).min(self.src.len()),
                _ if byte == quote => {
                    self.pos += 1;
                    return;
                }
                b'\n' | b'\r' => return,
                _ => self.pos += 1,
            }
        }
    }

    fn enter_template_text(&mut self) {
        loop {
            let Some(&byte) = self.src.get(self.pos) else {
                self.set_prev(self.token(Kind::Eof, self.pos));
                return;
            };
            match byte {
                b'\\' => self.pos = (self.pos + 2).min(self.src.len()),
                b'`' => {
                    self.pos += 1;
                    self.set_prev(self.token(Kind::Value, self.pos));
                    return;
                }
                b'$' if self.src.get(self.pos + 1) == Some(&b'{') => {
                    self.pos += 2;
                    self.braces.push(Brace::TemplateSub);
                    self.set_prev(self.token(Kind::Punct(b'('), self.pos));
                    return;
                }
                _ => self.pos += 1,
            }
        }
    }

    fn skip_trivia(&self, mut index: usize) -> usize {
        loop {
            while self.src.get(index).is_some_and(|byte| is_whitespace(*byte)) {
                index += 1;
            }
            match (self.src.get(index), self.src.get(index + 1)) {
                (Some(b'/'), Some(b'/')) => {
                    index += 2;
                    while self.src.get(index).is_some_and(|byte| *byte != b'\n') {
                        index += 1;
                    }
                }
                (Some(b'/'), Some(b'*')) => {
                    index += 2;
                    while index < self.src.len()
                        && !(self.src.get(index) == Some(&b'*')
                            && self.src.get(index + 1) == Some(&b'/'))
                    {
                        index += 1;
                    }
                    index = (index + 2).min(self.src.len());
                }
                _ => return index,
            }
        }
    }
}

#[cfg(test)]
#[path = "module_path_tests.rs"]
mod module_path_tests;
