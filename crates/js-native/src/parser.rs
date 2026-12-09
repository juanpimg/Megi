//! Pratt parser for the ECMAScript subset used by Megi's own engine.

use crate::lexer::{Lexer, Token, TokenKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BinaryOp {
    Add,
    Sub,
    Mul,
    Div,
    Rem,
    Eq,
    StrictEq,
    NotEq,
    StrictNotEq,
    Lt,
    Le,
    Gt,
    Ge,
    And,
    Or,
    BitOr,
    BitXor,
    BitAnd,
    In,
    Instanceof,
    Shl,
    Shr,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UnaryOp {
    Neg,
    Not,
    Typeof,
    Void,
    Delete,
}

#[derive(Clone, Debug)]
pub enum Expr {
    Literal(crate::Value),
    Ident(String),
    Binary(Box<Expr>, BinaryOp, Box<Expr>),
    Unary(UnaryOp, Box<Expr>),
    Assign(Box<Expr>, Box<Expr>),
    This,
    Await(Box<Expr>),
    New(Box<Expr>, Vec<Expr>),
    Regex(String, String),
    Call(Box<Expr>, Vec<Expr>),
    Member(Box<Expr>, String),
    Index(Box<Expr>, Box<Expr>),
    Function(Option<String>, Vec<String>, Vec<Stmt>, bool),
    Array(Vec<Expr>),
    Spread(Box<Expr>),
    Object(Vec<(String, Expr)>),
    Class(Option<Box<Expr>>, Vec<(String, Expr)>),
    Conditional(Box<Expr>, Box<Expr>, Box<Expr>),
    /// Comma expression (`a, b`): evaluates every item, yields the last.
    Sequence(Vec<Expr>),
}

#[derive(Clone, Debug)]
pub enum Stmt {
    Empty,
    Expr(Expr),
    Block(Vec<Stmt>),
    Var(Vec<(String, Option<Expr>)>),
    Let(Vec<(String, Option<Expr>)>),
    Const(Vec<(String, Expr)>),
    Function(String, Vec<String>, Vec<Stmt>, bool),
    If(Expr, Box<Stmt>, Option<Box<Stmt>>),
    While(Expr, Box<Stmt>),
    For(Option<Box<Stmt>>, Option<Expr>, Option<Expr>, Box<Stmt>),
    ForIn(String, Expr, Box<Stmt>),
    ForOf(String, Expr, Box<Stmt>),
    Return(Option<Expr>),
    Break,
    Continue,
    Throw(Expr),
    Try(Vec<Stmt>, Option<(String, Vec<Stmt>)>, Option<Vec<Stmt>>),
    Import(Vec<(String, String)>, Option<String>, String),
    ExportNamed(Vec<(String, String)>),
    ExportDecl(Box<Stmt>),
    ExportDefault(Expr),
    Class(String, Option<Box<Expr>>, Vec<(String, Expr)>),
}

#[derive(Clone, Debug)]
pub struct Program {
    pub body: Vec<Stmt>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError {
    pub message: String,
    pub offset: usize,
}

type PResult<T> = Result<T, ParseError>;

pub fn parse_program(source: &str) -> PResult<Program> {
    Parser::new(source).program()
}

struct Parser {
    lexer: Lexer,
    source: String,
    previous_end: usize,
    current: Token,
}

impl Parser {
    fn new(source: &str) -> Self {
        let mut lexer = Lexer::new(source);
        let current = lexer.next_token();
        Self {
            lexer,
            source: source.to_owned(),
            previous_end: 0,
            current,
        }
    }

    fn bump(&mut self) -> Token {
        let old = self.current.clone();
        self.previous_end = (old.offset + old.text.len()).min(self.source.len());
        self.current = self.lexer.next_token();
        old
    }

    fn at(&self, kind: TokenKind) -> bool {
        self.current.kind == kind
    }

    fn peek_kind(&self) -> TokenKind {
        self.lexer.clone().next_token().kind
    }
    fn peek_text(&self) -> String {
        self.lexer.clone().next_token().text
    }

    fn eat(&mut self, kind: TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    fn eat_word(&mut self, word: &str) -> bool {
        if self.at(TokenKind::Ident) && self.current.text == word {
            self.bump();
            true
        } else {
            false
        }
    }

    fn expect_word(&mut self, word: &str) -> PResult<()> {
        if self.at(TokenKind::Ident) && self.current.text == word {
            self.bump();
            Ok(())
        } else {
            Err(ParseError {
                message: format!("expected {word}"),
                offset: self.current.offset,
            })
        }
    }

    fn expect(&mut self, kind: TokenKind, what: &str) -> PResult<Token> {
        if self.at(kind) {
            Ok(self.bump())
        } else {
            Err(ParseError {
                message: format!("expected {what}"),
                offset: self.current.offset,
            })
        }
    }

    fn program(mut self) -> PResult<Program> {
        let mut body = Vec::new();
        while !self.at(TokenKind::Eof) {
            body.push(self.statement()?);
        }
        Ok(Program { body })
    }

    fn semicolon(&mut self) -> PResult<()> {
        let gap_start = self.previous_end.min(self.source.len());
        let asi = self.source.as_bytes()[gap_start..self.current.offset].contains(&b'\n');
        if self.eat(TokenKind::Semicolon)
            || self.at(TokenKind::RBrace)
            || self.at(TokenKind::Eof)
            || asi
        {
            Ok(())
        } else {
            Err(ParseError {
                message: "expected ;".into(),
                offset: self.current.offset,
            })
        }
    }

    fn statement(&mut self) -> PResult<Stmt> {
        match self.current.kind {
            TokenKind::Semicolon => {
                self.bump();
                Ok(Stmt::Empty)
            }
            TokenKind::LBrace => self.block(),
            TokenKind::Var | TokenKind::Let | TokenKind::Const => self.declaration(),
            TokenKind::Ident
                if self.current.text == "async" && self.peek_kind() == TokenKind::Function =>
            {
                self.bump();
                self.bump();
                let name = self.expect(TokenKind::Ident, "function name")?.text;
                let (params, body) = self.function_tail()?;
                Ok(Stmt::Function(name, params, body, true))
            }
            TokenKind::Function => self.function_declaration(),
            TokenKind::Class => self.class_declaration(),
            TokenKind::Import => self.import_declaration(),
            TokenKind::Export => self.export_declaration(),
            TokenKind::Return => {
                self.bump();
                let value = if self.at(TokenKind::Semicolon)
                    || self.at(TokenKind::RBrace)
                    || self.at(TokenKind::Eof)
                {
                    None
                } else {
                    // `return a, b` is legal: the value is a comma expression.
                    Some(self.expression(0)?)
                };
                self.semicolon()?;
                Ok(Stmt::Return(value))
            }
            TokenKind::If => {
                self.bump();
                self.expect(TokenKind::LParen, "(")?;
                let test = self.expression(1)?;
                self.expect(TokenKind::RParen, ")")?;
                let consequent = Box::new(self.statement()?);
                let alternate = if self.eat(TokenKind::Else) {
                    Some(Box::new(self.statement()?))
                } else {
                    None
                };
                Ok(Stmt::If(test, consequent, alternate))
            }
            TokenKind::While => {
                self.bump();
                self.expect(TokenKind::LParen, "(")?;
                let test = self.expression(1)?;
                self.expect(TokenKind::RParen, ")")?;
                Ok(Stmt::While(test, Box::new(self.statement()?)))
            }
            TokenKind::For => {
                self.bump();
                self.expect(TokenKind::LParen, "(")?;
                let mut for_in_name = None;
                let mut for_of_name = None;
                let init = if self.eat(TokenKind::Semicolon) {
                    None
                } else if matches!(
                    self.current.kind,
                    TokenKind::Var | TokenKind::Let | TokenKind::Const
                ) {
                    let keyword = self.bump().kind;
                    // `for (var [a, b] = x; ...)`: a pattern is only an init,
                    // never a for-in/of binding.
                    if self.at(TokenKind::LBracket) {
                        let mut items = Vec::new();
                        loop {
                            self.binding_declarators(&mut items)?;
                            if !self.eat(TokenKind::Comma) {
                                break;
                            }
                        }
                        let stmt = if keyword == TokenKind::Let {
                            Stmt::Let(items)
                        } else {
                            Stmt::Var(items)
                        };
                        self.semicolon()?;
                        Some(Box::new(stmt))
                    } else {
                        let name = self.expect(TokenKind::Ident, "loop binding")?.text;
                        if self.eat(TokenKind::In) {
                            for_in_name = Some(name);
                            None
                        } else if self.at(TokenKind::Ident) && self.current.text == "of" {
                            self.bump();
                            for_of_name = Some(name);
                            None
                        } else {
                            // `for (var i = 0, n = 1; ...)`: a full declarator list,
                            // keeping each initializer (`let` included).
                            let mut items = Vec::new();
                            let mut binding = name;
                            loop {
                                let value = if self.eat(TokenKind::Assign) {
                                    Some(self.expression(1)?)
                                } else {
                                    None
                                };
                                items.push((binding, value));
                                if !self.eat(TokenKind::Comma) {
                                    break;
                                }
                                binding = self.expect(TokenKind::Ident, "loop binding")?.text;
                            }
                            let stmt = if keyword == TokenKind::Let {
                                Stmt::Let(items)
                            } else {
                                Stmt::Var(items)
                            };
                            self.semicolon()?;
                            Some(Box::new(stmt))
                        }
                    }
                } else {
                    // `for (x in y)` / `for (x of y)` without a declaration.
                    // `in` is a binary operator, so it must be recognized before
                    // the init expression swallows it.
                    if self.at(TokenKind::Ident)
                        && (self.peek_kind() == TokenKind::In
                            || (self.peek_kind() == TokenKind::Ident
                                && self.peek_text() == "of"))
                    {
                        let name = self.bump().text;
                        if self.bump().kind == TokenKind::In {
                            for_in_name = Some(name);
                        } else {
                            for_of_name = Some(name);
                        }
                        None
                    } else {
                        // A statement expression may be a comma sequence.
                        let stmt = Stmt::Expr(self.expression(0)?);
                        self.semicolon()?;
                        Some(Box::new(stmt))
                    }
                };
                if let Some(name) = for_in_name {
                    let iterable = self.expression(1)?;
                    self.expect(TokenKind::RParen, ")")?;
                    return Ok(Stmt::ForIn(name, iterable, Box::new(self.statement()?)));
                }
                if let Some(name) = for_of_name {
                    let iterable = self.expression(1)?;
                    self.expect(TokenKind::RParen, ")")?;
                    return Ok(Stmt::ForOf(name, iterable, Box::new(self.statement()?)));
                }
                let test = if self.at(TokenKind::Semicolon) {
                    None
                } else {
                    Some(self.expression(1)?)
                };
                self.expect(TokenKind::Semicolon, ";")?;
                let update = if self.at(TokenKind::RParen) {
                    None
                } else {
                    Some(self.expression(1)?)
                };
                self.expect(TokenKind::RParen, ")")?;
                Ok(Stmt::For(init, test, update, Box::new(self.statement()?)))
            }
            TokenKind::Throw => {
                self.bump();
                // `throw a, b` takes a full Expression (comma included).
                let value = self.expression(0)?;
                self.semicolon()?;
                Ok(Stmt::Throw(value))
            }
            TokenKind::Try => {
                self.bump();
                let Stmt::Block(try_body) = self.block()? else {
                    unreachable!()
                };
                let catch = if self.eat(TokenKind::Catch) {
                    self.expect(TokenKind::LParen, "(")?;
                    let name = self.expect(TokenKind::Ident, "catch binding")?.text;
                    self.expect(TokenKind::RParen, ")")?;
                    let Stmt::Block(body) = self.block()? else {
                        unreachable!()
                    };
                    Some((name, body))
                } else {
                    None
                };
                let finally = if self.eat(TokenKind::Finally) {
                    let Stmt::Block(body) = self.block()? else {
                        unreachable!()
                    };
                    Some(body)
                } else {
                    None
                };
                if catch.is_none() && finally.is_none() {
                    return Err(ParseError {
                        message: "try requires catch or finally".into(),
                        offset: self.current.offset,
                    });
                }
                Ok(Stmt::Try(try_body, catch, finally))
            }
            TokenKind::Break => {
                self.bump();
                self.semicolon()?;
                Ok(Stmt::Break)
            }
            TokenKind::Continue => {
                self.bump();
                self.semicolon()?;
                Ok(Stmt::Continue)
            }
            _ => {
                // A statement expression may be a comma sequence.
                let expression = self.expression(0)?;
                self.semicolon()?;
                Ok(Stmt::Expr(expression))
            }
        }
    }

    fn block(&mut self) -> PResult<Stmt> {
        self.expect(TokenKind::LBrace, "{")?;
        let mut body = Vec::new();
        while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
            body.push(self.statement()?);
        }
        self.expect(TokenKind::RBrace, "}")?;
        Ok(Stmt::Block(body))
    }

    /// Parses one declarator binding into `items`.
    ///
    /// Array patterns are desugared into plain declarators:
    /// `var [a, b] = value` becomes
    /// `var $__megi_destructure$<offset> = value, a = $...[0], b = $...[1]`.
    /// The temporary is unique per pattern and never escapes the statement.
    /// Object patterns and defaults are not supported yet.
    fn binding_declarators(&mut self, items: &mut Vec<(String, Option<Expr>)>) -> PResult<()> {
        if !self.at(TokenKind::LBracket) {
            let name = self.expect(TokenKind::Ident, "identifier")?.text;
            let init = if self.eat(TokenKind::Assign) {
                Some(self.expression(1)?)
            } else {
                None
            };
            items.push((name, init));
            return Ok(());
        }
        let start = self.bump().offset; // `[`
        let mut elements = Vec::new();
        while !self.at(TokenKind::RBracket) && !self.at(TokenKind::Eof) {
            if self.eat(TokenKind::Comma) {
                elements.push(None); // hole
                continue;
            }
            elements.push(Some(self.expect(TokenKind::Ident, "binding element")?.text));
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RBracket, "]")?;
        self.expect(TokenKind::Assign, "=")?;
        let init = self.expression(1)?;
        let temporary = format!("$__megi_destructure${start}");
        items.push((temporary.clone(), Some(init)));
        for (index, name) in elements.into_iter().enumerate() {
            let Some(name) = name else {
                continue;
            };
            let target = Expr::Index(
                Box::new(Expr::Ident(temporary.clone())),
                Box::new(Expr::Literal(crate::Value::Number(index as f64))),
            );
            items.push((name, Some(target)));
        }
        Ok(())
    }

    fn declaration(&mut self) -> PResult<Stmt> {
        let kind = self.bump().kind;
        let mut items = Vec::new();
        loop {
            let before = items.len();
            self.binding_declarators(&mut items)?;
            if kind == TokenKind::Const
                && items[before..].iter().any(|(_, init)| init.is_none())
            {
                return Err(ParseError {
                    message: "const requires an initializer".into(),
                    offset: self.current.offset,
                });
            }
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.semicolon()?;
        Ok(match kind {
            TokenKind::Var => Stmt::Var(items),
            TokenKind::Let => Stmt::Let(items),
            _ => Stmt::Const(
                items
                    .into_iter()
                    .map(|(n, v)| (n, v.unwrap_or(Expr::Literal(crate::Value::Undefined))))
                    .collect(),
            ),
        })
    }

    fn function_declaration(&mut self) -> PResult<Stmt> {
        self.expect(TokenKind::Function, "function")?;
        let name = self.expect(TokenKind::Ident, "function name")?.text;
        let (params, body) = self.function_tail()?;
        Ok(Stmt::Function(name, params, body, false))
    }

    fn function_tail(&mut self) -> PResult<(Vec<String>, Vec<Stmt>)> {
        self.expect(TokenKind::LParen, "(")?;
        let mut params = Vec::new();
        while !self.at(TokenKind::RParen) {
            params.push(self.expect(TokenKind::Ident, "parameter")?.text);
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.expect(TokenKind::RParen, ")")?;
        let Stmt::Block(body) = self.block()? else {
            unreachable!()
        };
        Ok((params, body))
    }
}

mod expr;
mod module;
pub use expr::debug_expr;
