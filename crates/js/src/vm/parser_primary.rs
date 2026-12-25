//! Primary-expression parsing (parens/arrows, arrays, objects) for the
//! native JS VM. Split from `parser_expr` for the per-file size cap.

use super::ast::{AssignOp, AssignTarget, Expr, FunctionAst, FunctionBody, Stmt};
use super::parser::Parser;
use super::parser_destructure::ParsedParams;
use super::parser_expr_helpers::{decode_identifier, parse_number, unescape_string};
use super::token::{TokenKind, VmError};

impl<'a> Parser<'a> {
    pub(super) fn parse_paren_or_arrow(&mut self) -> Result<Expr, VmError> {
        let saved = self.clone();
        if let Ok(parsed) = self.parse_param_list()
            && self.cur.kind == TokenKind::Arrow
            && !self.cur.line_before
        {
            self.advance()?;
            return Ok(Expr::Func(self.parse_arrow_body(parsed, false)?));
        }
        *self = saved;
        self.advance()?;
        let no_in = self.no_in;
        self.no_in = false;
        let expr = self.parse_comma_expr()?;
        self.no_in = no_in;
        self.expect(TokenKind::RParen)?;
        Ok(expr)
    }

    pub(super) fn parse_arrow_body(
        &mut self,
        parsed: ParsedParams,
        is_async: bool,
    ) -> Result<FunctionAst, VmError> {
        let ParsedParams { params, prologue } = parsed;
        let body = if self.cur.kind == TokenKind::LBrace {
            self.parse_func_body_with_prologue(prologue, is_async)?
        } else {
            let saved_async = self.in_async;
            self.in_async = is_async;
            let expr = self.parse_expr(1);
            self.in_async = saved_async;
            let mut stmts = prologue;
            stmts.push(Stmt::Return(Some(expr?)));
            FunctionBody::Eager(stmts)
        };
        Ok(FunctionAst {
            name: None,
            params,
            body,
            is_async,
            is_arrow: true,
            is_named_expression: false,
        })
    }

    pub(super) fn parse_array_literal(&mut self) -> Result<Expr, VmError> {
        self.advance()?;
        let mut items = Vec::new();
        while self.cur.kind != TokenKind::RBracket && self.cur.kind != TokenKind::Eof {
            // ES2020 §12.2.1: an elision is an array element with no
            // assignment expression; it contributes an undefined slot.
            if self.cur.kind == TokenKind::Comma {
                items.push(Expr::Undefined);
                self.advance()?;
                continue;
            }
            if self.cur.kind == TokenKind::Dot
                && self.source[self.cur.span.start as usize..].starts_with("...")
            {
                self.advance()?;
                self.advance()?;
                self.advance()?;
                let spread = Expr::Spread(Box::new(self.parse_expr(1)?));
                items.push(spread);
            } else {
                items.push(self.parse_expr(1)?);
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RBracket)?;
        Ok(Expr::Array(items))
    }

    /// Parses an `Expression` with comma sequences (ECMA-262 §12.16).
    pub(super) fn parse_comma_expr(&mut self) -> Result<Expr, VmError> {
        let first = self.parse_expr(0)?;
        let mut exprs = vec![first];
        while self.eat(TokenKind::Comma)? {
            exprs.push(self.parse_expr(0)?);
        }
        if exprs.len() == 1 {
            Ok(exprs.pop().expect("one expression"))
        } else {
            Ok(Expr::Sequence(exprs))
        }
    }

    pub(super) fn parse_object_literal(&mut self) -> Result<Expr, VmError> {
        self.advance()?;
        let mut entries = Vec::new();
        while self.cur.kind != TokenKind::RBrace && self.cur.kind != TokenKind::Eof {
            if self.cur.kind == TokenKind::Dot
                && self.source[self.cur.span.start as usize..].starts_with("...")
            {
                self.advance()?;
                self.advance()?;
                self.advance()?;
                let value = self.parse_expr(1)?;
                entries.push(("\u{0}spread".to_owned(), value));
                if !self.eat(TokenKind::Comma)? {
                    break;
                }
                continue;
            }
            // ES2017 §14.3.8: `async` method definitions. `async` is only a
            // modifier when a method name (or `*`) follows on the same line;
            // otherwise it is an ordinary property key.
            let mut is_async = false;
            if self.cur.kind == TokenKind::Ident && self.slice(self.cur.span) == "async" {
                let saved = self.clone();
                let async_tok = self.advance()?;
                let same_line = !self.source
                    [async_tok.span.end as usize..self.cur.span.start as usize]
                    .contains(['\n', '\r']);
                if same_line
                    && (self.cur.kind == TokenKind::Star || is_property_key_token(self.cur.kind))
                {
                    is_async = true;
                } else {
                    *self = saved;
                }
            }
            // ES2015 §14.3: generator method definitions (`*name() {}`).
            // Generator semantics are lowered to a synchronous function by
            // this VM subset; the leading `*` still has to be accepted.
            let is_generator = self.eat(TokenKind::Star)?;
            if self.cur.kind == TokenKind::LBracket {
                self.advance()?;
                let key = self.parse_expr(0)?;
                self.expect(TokenKind::RBracket)?;
                if (is_generator || is_async) && self.cur.kind != TokenKind::LParen {
                    return Err(VmError::Syntax {
                        message: if is_async {
                            "expected '(' after async method name".to_owned()
                        } else {
                            "expected '(' after generator method name".to_owned()
                        },
                        offset: self.cur.span.start,
                    });
                }
                let value = if self.cur.kind == TokenKind::LParen {
                    let ParsedParams { params, prologue } = self.parse_param_list()?;
                    let body = self.parse_func_body_with_prologue(prologue, is_async)?;
                    Expr::Func(FunctionAst {
                        name: None,
                        params,
                        body,
                        is_async,
                        is_arrow: false,
                        is_named_expression: false,
                    })
                } else {
                    self.expect(TokenKind::Colon)?;
                    self.parse_expr(1)?
                };
                entries.push((
                    "\u{0}computed".to_owned(),
                    Expr::ObjectComputed {
                        key: Box::new(key),
                        value: Box::new(value),
                    },
                ));
                if !self.eat(TokenKind::Comma)? {
                    break;
                }
                continue;
            }
            // ES2020 §12.2.1: accessor definitions `get x() {}` / `set x(v) {}`.
            if self.cur.kind == TokenKind::Ident {
                let word = self.slice(self.cur.span);
                if word == "get" || word == "set" {
                    let saved = self.clone();
                    self.advance()?;
                    if matches!(self.cur.kind, TokenKind::Ident | TokenKind::String) {
                        let key_tok = self.advance()?;
                        let key = decode_identifier(self.slice(key_tok.span));
                        if self.cur.kind == TokenKind::LParen {
                            let ParsedParams { params, prologue } = self.parse_param_list()?;
                            let params = if word == "get" { Vec::new() } else { params };
                            let body = self.parse_func_body_with_prologue(prologue, false)?;
                            let mut tagged = String::from("\u{0}");
                            tagged.push_str(word);
                            tagged.push(':');
                            tagged.push_str(&key);
                            entries.push((
                                tagged,
                                Expr::Func(FunctionAst {
                                    name: Some(key),
                                    params,
                                    body,
                                    is_async: false,
                                    is_arrow: false,
                                    is_named_expression: false,
                                }),
                            ));
                            if !self.eat(TokenKind::Comma)? {
                                break;
                            }
                            continue;
                        }
                    }
                    *self = saved;
                }
            }
            let (key, shorthand) = match self.cur.kind {
                TokenKind::Ident => {
                    let tok = self.advance()?;
                    let name = decode_identifier(self.slice(tok.span));
                    let is_short = self.cur.kind != TokenKind::Colon;
                    (name, is_short)
                }
                TokenKind::String => {
                    let tok = self.advance()?;
                    (unescape_string(self.slice(tok.span)), false)
                }
                TokenKind::Number => {
                    let tok = self.advance()?;
                    let raw = self.slice(tok.span);
                    let raw = raw.strip_suffix('n').unwrap_or(raw);
                    let value = parse_number(raw).ok_or_else(|| VmError::Syntax {
                        message: "invalid number".to_owned(),
                        offset: tok.span.start,
                    })?;
                    (format!("{value}"), false)
                }
                // ES2020 §12.2.1: keywords are valid property names.
                TokenKind::Var
                | TokenKind::Let
                | TokenKind::Const
                | TokenKind::Function
                | TokenKind::Return
                | TokenKind::If
                | TokenKind::Else
                | TokenKind::While
                | TokenKind::For
                | TokenKind::Do
                | TokenKind::Break
                | TokenKind::Continue
                | TokenKind::Try
                | TokenKind::Catch
                | TokenKind::Finally
                | TokenKind::Throw
                | TokenKind::New
                | TokenKind::This
                | TokenKind::TypeOf
                | TokenKind::Void
                | TokenKind::Delete
                | TokenKind::In
                | TokenKind::InstanceOf
                | TokenKind::True
                | TokenKind::False
                | TokenKind::Null
                | TokenKind::Switch
                | TokenKind::Case
                | TokenKind::Default
                | TokenKind::Class
                | TokenKind::Extends
                | TokenKind::Super => {
                    let tok = self.advance()?;
                    (decode_identifier(self.slice(tok.span)), false)
                }
                _ => {
                    return Err(VmError::Syntax {
                        message: "expected property key".to_owned(),
                        offset: self.cur.span.start,
                    });
                }
            };
            if (is_generator || is_async) && self.cur.kind != TokenKind::LParen {
                return Err(VmError::Syntax {
                    message: if is_async {
                        "expected '(' after async method name".to_owned()
                    } else {
                        "expected '(' after generator method name".to_owned()
                    },
                    offset: self.cur.span.start,
                });
            }
            let val = if self.cur.kind == TokenKind::LParen {
                // ES2015 §14.3: concise method definition. The parser already
                // has the key; parse the parameter list and function body here
                // instead of emitting a shorthand identifier.
                let ParsedParams { params, prologue } = self.parse_param_list()?;
                let body = self.parse_func_body_with_prologue(prologue, is_async)?;
                Expr::Func(FunctionAst {
                    name: Some(key.clone()),
                    params,
                    body,
                    is_async,
                    is_arrow: false,
                    is_named_expression: false,
                })
            } else if shorthand && self.cur.kind == TokenKind::Eq {
                // Assignment-pattern default (`{a = 1}`), valid only when the
                // object literal is later used as a destructuring target.
                self.advance()?;
                let default = self.parse_expr(1)?;
                Expr::Assign {
                    target: AssignTarget::Ident(key.clone()),
                    op: AssignOp::Assign,
                    value: Box::new(default),
                }
            } else if shorthand {
                Expr::Ident(key.clone())
            } else {
                self.expect(TokenKind::Colon)?;
                self.parse_expr(1)?
            };
            entries.push((key, val));
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RBrace)?;
        Ok(Expr::Object(entries))
    }
}

fn is_property_key_token(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident
            | TokenKind::String
            | TokenKind::Number
            | TokenKind::LBracket
            | TokenKind::Var
            | TokenKind::Let
            | TokenKind::Const
            | TokenKind::Function
            | TokenKind::Return
            | TokenKind::If
            | TokenKind::Else
            | TokenKind::While
            | TokenKind::For
            | TokenKind::Do
            | TokenKind::Break
            | TokenKind::Continue
            | TokenKind::Try
            | TokenKind::Catch
            | TokenKind::Finally
            | TokenKind::Throw
            | TokenKind::New
            | TokenKind::This
            | TokenKind::TypeOf
            | TokenKind::Void
            | TokenKind::Delete
            | TokenKind::In
            | TokenKind::InstanceOf
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::Switch
            | TokenKind::Case
            | TokenKind::Default
            | TokenKind::Class
            | TokenKind::Extends
            | TokenKind::Super
    )
}
