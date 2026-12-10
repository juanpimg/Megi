//! Recursive-descent statement parser with lazy function-body skipping.

use super::ast::{FunctionAst, FunctionBody, Program, Stmt, SwitchCase};
use super::lexer::Lexer;
use super::token::{Span, Token, TokenKind, VmError};

/// Parses a full top-level JavaScript program. When `lazy` is `true`, function
/// bodies remain unparsed `Span`s until first invocation.
pub fn parse_program(source: &str, lazy: bool) -> Result<Program, VmError> {
    let mut parser = Parser::new(source, 0, lazy)?;
    let mut stmts = Vec::new();
    while parser.cur.kind != TokenKind::Eof {
        stmts.push(parser.parse_stmt()?);
    }
    Ok(Program { stmts })
}

/// Parses the body inside `{ ... }` (inclusive `Span` returned by lazy parsing).
pub fn parse_function_body(
    source: &str,
    body_span: Span,
    lazy: bool,
) -> Result<Vec<Stmt>, VmError> {
    let mut parser = Parser::new(source, body_span.start as usize, lazy)?;
    parser.expect(TokenKind::LBrace)?;
    let mut stmts = Vec::new();
    while parser.cur.kind != TokenKind::RBrace && parser.cur.kind != TokenKind::Eof {
        stmts.push(parser.parse_stmt()?);
    }
    parser.expect(TokenKind::RBrace)?;
    Ok(stmts)
}

#[derive(Clone)]
pub(super) struct Parser<'a> {
    pub(super) source: &'a str,
    pub(super) lexer: Lexer<'a>,
    pub(super) cur: Token,
    pub(super) lazy: bool,
    /// ECMA-262 §13.7.1: `in` is not allowed unparenthesised in a for header.
    pub(super) no_in: bool,
    /// Inside an async function body, where `await` is an operator (§12.9).
    pub(super) in_async: bool,
}

impl<'a> Parser<'a> {
    fn new(source: &'a str, offset: usize, lazy: bool) -> Result<Self, VmError> {
        let mut lexer = Lexer::at_offset(source, offset);
        let cur = lexer.next_token()?;
        Ok(Self {
            source,
            lexer,
            cur,
            lazy,
            no_in: false,
            in_async: false,
        })
    }

    pub(super) fn slice(&self, span: Span) -> &'a str {
        self.source
            .get(span.start as usize..span.end as usize)
            .unwrap_or("")
    }

    pub(super) fn advance(&mut self) -> Result<Token, VmError> {
        let prev = self.cur;
        self.cur = self.lexer.next_token()?;
        Ok(prev)
    }

    pub(super) fn eat(&mut self, kind: TokenKind) -> Result<bool, VmError> {
        if self.cur.kind == kind {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub(super) fn expect(&mut self, kind: TokenKind) -> Result<Token, VmError> {
        if self.cur.kind == kind {
            self.advance()
        } else {
            Err(VmError::Syntax {
                message: format!("expected {kind:?}, got {:?}", self.cur.kind),
                offset: self.cur.span.start,
            })
        }
    }

    pub(super) fn eat_semi(&mut self) -> Result<(), VmError> {
        if self.cur.kind == TokenKind::Semi {
            self.advance()?;
            Ok(())
        } else if self.cur.line_before
            || matches!(self.cur.kind, TokenKind::RBrace | TokenKind::Eof)
        {
            Ok(())
        } else {
            Err(VmError::Syntax {
                message: format!("expected ';' before {:?}", self.cur.kind),
                offset: self.cur.span.start,
            })
        }
    }

    pub(super) fn parse_stmt(&mut self) -> Result<Stmt, VmError> {
        if self.at_async_function()? {
            return Ok(Stmt::FuncDecl(self.parse_async_function(false)?));
        }
        match self.cur.kind {
            TokenKind::Semi => {
                self.advance()?;
                Ok(Stmt::Empty)
            }
            TokenKind::LBrace => Ok(Stmt::Block(self.parse_block_stmts()?)),
            TokenKind::Var | TokenKind::Let | TokenKind::Const => {
                let s = self.parse_var_decl()?;
                self.eat_semi()?;
                Ok(s)
            }
            TokenKind::Function => Ok(Stmt::FuncDecl(self.parse_function(false)?)),
            TokenKind::Class => self.parse_class(),
            TokenKind::If => self.parse_if(),
            TokenKind::While => self.parse_while(),
            TokenKind::Do => self.parse_do_while(),
            TokenKind::Switch => self.parse_switch(),
            TokenKind::For => self.parse_for(),
            TokenKind::Return => self.parse_return(),
            TokenKind::Break => {
                self.advance()?;
                self.eat_semi()?;
                Ok(Stmt::Break)
            }
            TokenKind::Continue => {
                self.advance()?;
                self.eat_semi()?;
                Ok(Stmt::Continue)
            }
            TokenKind::Throw => {
                self.advance()?;
                let expr = self.parse_expr(0)?;
                self.eat_semi()?;
                Ok(Stmt::Throw(expr))
            }
            TokenKind::Try => self.parse_try(),
            _ => {
                let expr = self.parse_expr(0)?;
                self.eat_semi()?;
                Ok(Stmt::Expr(expr))
            }
        }
    }

    pub(super) fn parse_block_stmts(&mut self) -> Result<Vec<Stmt>, VmError> {
        self.expect(TokenKind::LBrace)?;
        let mut stmts = Vec::new();
        while self.cur.kind != TokenKind::RBrace && self.cur.kind != TokenKind::Eof {
            stmts.push(self.parse_stmt()?);
        }
        self.expect(TokenKind::RBrace)?;
        Ok(stmts)
    }

    fn parse_var_decl(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        let mut decls = Vec::new();
        loop {
            let name_tok = self.expect(TokenKind::Ident)?;
            let name = self.slice(name_tok.span).to_owned();
            let init = if self.eat(TokenKind::Eq)? {
                Some(self.parse_expr(1)?)
            } else {
                None
            };
            decls.push(Stmt::VarDecl { name, init });
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        if decls.len() == 1 {
            Ok(decls.pop().expect("len == 1"))
        } else {
            Ok(Stmt::Block(decls))
        }
    }

    pub(super) fn parse_function(&mut self, optional_name: bool) -> Result<FunctionAst, VmError> {
        self.parse_function_inner(optional_name, false)
    }

    pub(super) fn parse_param_list(&mut self) -> Result<Vec<String>, VmError> {
        self.expect(TokenKind::LParen)?;
        let mut params = Vec::new();
        while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
            let tok = self.expect(TokenKind::Ident)?;
            let name = self.slice(tok.span).to_owned();
            if self.eat(TokenKind::Eq)? {
                // ECMA-262 §14.1: default parameter initialiser. The value is
                // parsed for syntax validation; the simple literal cases used
                // here are materialised by the compiler prologue.
                let raw_start = self.cur.span.start as usize;
                self.parse_expr(1)?;
                let raw = self.source[raw_start..self.cur.span.start as usize].trim();
                params.push(format!("{name}\u{0}={raw}"));
            } else {
                params.push(name);
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RParen)?;
        Ok(params)
    }

    pub(super) fn parse_func_body(&mut self) -> Result<FunctionBody, VmError> {
        if self.lazy {
            if self.cur.kind != TokenKind::LBrace {
                return Err(VmError::Syntax {
                    message: "expected '{' before function body".to_owned(),
                    offset: self.cur.span.start,
                });
            }
            let mut body_lexer = Lexer::at_offset(self.source, self.cur.span.start as usize);
            let span = body_lexer.skip_braced_body()?;
            self.lexer = body_lexer;
            self.cur = self.lexer.next_token()?;
            Ok(FunctionBody::Lazy(span))
        } else {
            Ok(FunctionBody::Eager(self.parse_block_stmts()?))
        }
    }

    fn parse_if(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        self.expect(TokenKind::LParen)?;
        let cond = self.parse_expr(0)?;
        self.expect(TokenKind::RParen)?;
        let then_branch = Box::new(self.parse_stmt()?);
        let else_branch = if self.eat(TokenKind::Else)? {
            Some(Box::new(self.parse_stmt()?))
        } else {
            None
        };
        Ok(Stmt::If {
            cond,
            then_branch,
            else_branch,
        })
    }

    fn parse_while(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        self.expect(TokenKind::LParen)?;
        let cond = self.parse_expr(0)?;
        self.expect(TokenKind::RParen)?;
        let body = Box::new(self.parse_stmt()?);
        Ok(Stmt::While { cond, body })
    }

    fn parse_do_while(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        let body = Box::new(self.parse_stmt()?);
        self.expect(TokenKind::While)?;
        self.expect(TokenKind::LParen)?;
        let cond = self.parse_expr(0)?;
        self.expect(TokenKind::RParen)?;
        if self.cur.kind == TokenKind::Semi {
            self.advance()?;
        }
        Ok(Stmt::DoWhile { body, cond })
    }

    fn parse_switch(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        self.expect(TokenKind::LParen)?;
        let disc = self.parse_expr(0)?;
        self.expect(TokenKind::RParen)?;
        self.expect(TokenKind::LBrace)?;
        let mut cases = Vec::new();
        while self.cur.kind != TokenKind::RBrace && self.cur.kind != TokenKind::Eof {
            let test = if self.eat(TokenKind::Case)? {
                let expr = self.parse_expr(0)?;
                self.expect(TokenKind::Colon)?;
                Some(expr)
            } else {
                self.expect(TokenKind::Default)?;
                self.expect(TokenKind::Colon)?;
                None
            };
            let mut body = Vec::new();
            while !matches!(
                self.cur.kind,
                TokenKind::Case | TokenKind::Default | TokenKind::RBrace | TokenKind::Eof
            ) {
                body.push(self.parse_stmt()?);
            }
            cases.push(SwitchCase { test, body });
        }
        self.expect(TokenKind::RBrace)?;
        Ok(Stmt::Switch { disc, cases })
    }

    fn parse_for(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        let next_non_space = self.source[self.cur.span.end as usize..]
            .bytes()
            .find(|byte| !byte.is_ascii_whitespace());
        let is_await = self.cur.kind == TokenKind::Ident
            && self.slice(self.cur.span) == "await"
            && next_non_space == Some(b'(');
        if is_await {
            self.advance()?;
        }
        self.expect(TokenKind::LParen)?;
        if let Some(stmt) = self.try_parse_for_in_of(is_await)? {
            return Ok(stmt);
        }
        self.no_in = true;
        let init = if self.eat(TokenKind::Semi)? {
            None
        } else if matches!(
            self.cur.kind,
            TokenKind::Var | TokenKind::Let | TokenKind::Const
        ) {
            let decl = self.parse_var_decl()?;
            self.expect(TokenKind::Semi)?;
            Some(Box::new(decl))
        } else {
            let expr = self.parse_expr(0)?;
            if self.cur.kind == TokenKind::In {
                return Err(VmError::Syntax {
                    message: "unparenthesised 'in' in for header".to_owned(),
                    offset: self.cur.span.start,
                });
            }
            self.expect(TokenKind::Semi)?;
            Some(Box::new(Stmt::Expr(expr)))
        };
        let cond = if self.eat(TokenKind::Semi)? {
            None
        } else {
            let expr = self.parse_expr(0)?;
            if self.cur.kind == TokenKind::In {
                return Err(VmError::Syntax {
                    message: "unparenthesised 'in' in for header".to_owned(),
                    offset: self.cur.span.start,
                });
            }
            self.expect(TokenKind::Semi)?;
            Some(expr)
        };
        let update = if self.cur.kind == TokenKind::RParen {
            None
        } else {
            let expr = self.parse_expr(0)?;
            if self.cur.kind == TokenKind::In {
                return Err(VmError::Syntax {
                    message: "unparenthesised 'in' in for header".to_owned(),
                    offset: self.cur.span.start,
                });
            }
            Some(expr)
        };
        self.no_in = false;
        self.expect(TokenKind::RParen)?;
        let body = Box::new(self.parse_stmt()?);
        Ok(Stmt::For {
            init,
            cond,
            update,
            body,
        })
    }

    fn parse_return(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        if self.cur.line_before
            || matches!(
                self.cur.kind,
                TokenKind::Semi | TokenKind::RBrace | TokenKind::Eof
            )
        {
            self.eat(TokenKind::Semi)?;
            return Ok(Stmt::Return(None));
        }
        let expr = self.parse_expr(0)?;
        self.eat_semi()?;
        Ok(Stmt::Return(Some(expr)))
    }

    fn parse_try(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        let body = self.parse_block_stmts()?;
        let (catch_param, catch_body) = if self.eat(TokenKind::Catch)? {
            let param = if self.eat(TokenKind::LParen)? {
                let tok = self.expect(TokenKind::Ident)?;
                self.expect(TokenKind::RParen)?;
                Some(self.slice(tok.span).to_owned())
            } else {
                None
            };
            (param, Some(self.parse_block_stmts()?))
        } else {
            (None, None)
        };
        let finally_body = if self.eat(TokenKind::Finally)? {
            Some(self.parse_block_stmts()?)
        } else {
            None
        };
        Ok(Stmt::Try {
            body,
            catch_param,
            catch_body,
            finally_body,
        })
    }

    fn try_parse_for_in_of(&mut self, is_await: bool) -> Result<Option<Stmt>, VmError> {
        let saved = self.clone();
        let is_decl = matches!(
            self.cur.kind,
            TokenKind::Var | TokenKind::Let | TokenKind::Const
        );
        if is_decl {
            self.advance()?;
        }
        if self.cur.kind != TokenKind::Ident {
            *self = saved;
            return Ok(None);
        }
        let var_tok = self.advance()?;
        let var_name = self.slice(var_tok.span).to_owned();
        if self.eat(TokenKind::In)? {
            let object = self.parse_expr(0)?;
            self.expect(TokenKind::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Some(Stmt::ForIn {
                var_name,
                is_decl,
                object,
                body,
            }));
        }
        if self.cur.kind == TokenKind::Ident && self.slice(self.cur.span) == "of" {
            self.advance()?;
            let iterable = self.parse_expr(0)?;
            self.expect(TokenKind::RParen)?;
            let body = Box::new(self.parse_stmt()?);
            return Ok(Some(Stmt::ForOf {
                var_name,
                is_decl,
                iterable,
                body,
                is_await,
            }));
        }
        *self = saved;
        Ok(None)
    }
}
