//! Primary-expression parsing (parens/arrows, arrays, objects) for the
//! native JS VM. Split from `parser_expr` for the per-file size cap.

use super::ast::{Expr, FunctionAst, FunctionBody, Stmt};
use super::parser::Parser;
use super::parser_expr_helpers::{decode_identifier, unescape_string};
use super::token::{TokenKind, VmError};

impl<'a> Parser<'a> {
    pub(super) fn parse_paren_or_arrow(&mut self) -> Result<Expr, VmError> {
        let saved = self.clone();
        if let Ok(params) = self.parse_param_list()
            && self.cur.kind == TokenKind::Arrow
            && !self.cur.line_before
        {
            self.advance()?;
            return Ok(Expr::Func(self.parse_arrow_body(params)?));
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

    pub(super) fn parse_arrow_body(&mut self, params: Vec<String>) -> Result<FunctionAst, VmError> {
        let body = if self.cur.kind == TokenKind::LBrace {
            self.parse_func_body_nested()?
        } else {
            let saved_async = self.in_async;
            self.in_async = false;
            let expr = self.parse_expr(1);
            self.in_async = saved_async;
            FunctionBody::Eager(vec![Stmt::Return(Some(expr?))])
        };
        Ok(FunctionAst {
            name: None,
            params,
            body,
            is_async: false,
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

    /// Parses a comma sequence inside a computed member index (§12.3.1).
    pub(super) fn parse_comma_expr(&mut self) -> Result<Expr, VmError> {
        let mut expr = self.parse_expr(0)?;
        while self.eat(TokenKind::Comma)? {
            expr = self.parse_expr(0)?;
        }
        Ok(expr)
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
            if self.cur.kind == TokenKind::LBracket {
                self.advance()?;
                let key = self.parse_expr(0)?;
                self.expect(TokenKind::RBracket)?;
                let value = if self.cur.kind == TokenKind::LParen {
                    let params = self.parse_param_list()?;
                    let body = self.parse_func_body()?;
                    Expr::Func(FunctionAst {
                        name: None,
                        params,
                        body,
                        is_async: false,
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
                            let params = self.parse_param_list()?;
                            let params = if word == "get" { Vec::new() } else { params };
                            let body = self.parse_func_body_nested()?;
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
            let val = if shorthand && self.cur.kind == TokenKind::LParen {
                // ES2015 §14.3: concise method definition. The parser already
                // has the key; parse the parameter list and function body here
                // instead of emitting a shorthand identifier.
                let params = self.parse_param_list()?;
                let body = self.parse_func_body_nested()?;
                Expr::Func(FunctionAst {
                    name: Some(key.clone()),
                    params,
                    body,
                    is_async: false,
                })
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
