//! Pratt expression parser and literal decoders for Megi's native JS VM.

use super::ast::{Expr, Stmt, UnaryOp};
use super::parser::Parser;
use super::parser_expr_helpers::{
    build_infix, decode_identifier, expr_to_target, infix_bp, parse_number, token_to_assign_op,
    unescape_string_units,
};
use super::parser_pattern::validate_assign_pattern;
use super::token::{TokenKind, VmError};

impl<'a> Parser<'a> {
    pub(super) fn parse_expr(&mut self, min_bp: u8) -> Result<Expr, VmError> {
        let mut lhs = self.parse_prefix()?;
        loop {
            // ES2020 §12.3.5: a template literal may tag a regular call
            // result (optional chains are rejected earlier).
            if self.cur.kind == TokenKind::Template
                && !matches!(
                    lhs,
                    Expr::OptionalMember { .. }
                        | Expr::OptionalIndex { .. }
                        | Expr::OptionalCall { .. }
                )
            {
                let tok = self.advance()?;
                let template = self.parse_template_literal(tok.span)?;
                lhs = Expr::Call {
                    callee: Box::new(lhs),
                    args: vec![template],
                };
                continue;
            }
            if let Some(next_lhs) = self.try_postfix(&lhs)? {
                // ECMA-262 §12.3.1: an OptionalChain cannot be a template tag.
                if matches!(
                    next_lhs,
                    Expr::OptionalMember { .. }
                        | Expr::OptionalIndex { .. }
                        | Expr::OptionalCall { .. }
                ) && self.cur.kind == TokenKind::Template
                {
                    return Err(VmError::Syntax {
                        message: "optional chain cannot be tagged".to_owned(),
                        offset: self.cur.span.start,
                    });
                }
                lhs = next_lhs;
                continue;
            }
            if min_bp <= 2 && self.cur.kind == TokenKind::Question {
                self.advance()?;
                // ES2020 §12.13: the `then` branch is parsed with +In, the
                // `else` branch keeps the enclosing NoIn restriction.
                let saved_no_in = self.no_in;
                self.no_in = false;
                let then_expr = self.parse_expr(0)?;
                self.no_in = saved_no_in;
                self.expect(TokenKind::Colon)?;
                let else_expr = self.parse_expr(2)?;
                lhs = Expr::Conditional {
                    cond: Box::new(lhs),
                    then_expr: Box::new(then_expr),
                    else_expr: Box::new(else_expr),
                };
                continue;
            }
            if let Some(assign_op) = token_to_assign_op(self.cur.kind) {
                if 2 < min_bp {
                    break;
                }
                if matches!(lhs, Expr::Array(_) | Expr::Object(_)) {
                    if assign_op != super::ast::AssignOp::Assign {
                        return Err(VmError::Syntax {
                            message: "invalid assignment target".to_owned(),
                            offset: self.cur.span.start,
                        });
                    }
                    validate_assign_pattern(&lhs, self.cur.span.start)?;
                    self.advance()?;
                    let value = self.parse_expr(2)?;
                    lhs = Expr::DestructureAssign {
                        target: Box::new(lhs),
                        value: Box::new(value),
                    };
                    continue;
                }
                let target = expr_to_target(lhs, self.cur.span.start)?;
                self.advance()?;
                let value = self.parse_expr(2)?;
                lhs = Expr::Assign {
                    target,
                    op: assign_op,
                    value: Box::new(value),
                };
                continue;
            }
            if self.no_in && self.cur.kind == TokenKind::In {
                break;
            }
            let Some((l_bp, r_bp)) = infix_bp(self.cur.kind) else {
                break;
            };
            if l_bp < min_bp {
                break;
            }
            let op_tok = self.advance()?;
            let rhs = self.parse_expr(r_bp)?;
            lhs = build_infix(op_tok.kind, lhs, rhs);
        }
        Ok(lhs)
    }

    fn parse_prefix(&mut self) -> Result<Expr, VmError> {
        // ECMA-262 §12.9: `await` is an operator only inside async functions;
        // elsewhere it stays an ordinary identifier.
        if self.in_async
            && self.cur.kind == TokenKind::Ident
            && self.slice(self.cur.span) == "await"
        {
            self.advance()?;
            return Ok(Expr::Await(Box::new(self.parse_expr(22)?)));
        }
        match self.cur.kind {
            TokenKind::PlusPlus | TokenKind::MinusMinus => {
                let inc = self.cur.kind == TokenKind::PlusPlus;
                let off = self.cur.span.start;
                self.advance()?;
                // ECMA-262 §12.4: the operand of a prefix update is a
                // UnaryExpression, so relational operators bind outside it.
                let operand = self.parse_expr(16)?;
                Ok(Expr::Update {
                    target: expr_to_target(operand, off)?,
                    increment: inc,
                    prefix: true,
                })
            }
            TokenKind::Minus => self.unary(UnaryOp::Neg),
            TokenKind::Plus => self.unary(UnaryOp::Pos),
            TokenKind::Bang => self.unary(UnaryOp::Not),
            TokenKind::Tilde => self.unary(UnaryOp::BitNot),
            TokenKind::TypeOf => self.unary(UnaryOp::TypeOf),
            TokenKind::Void => self.unary(UnaryOp::Void),
            TokenKind::Delete => self.unary(UnaryOp::Delete),
            TokenKind::New => self.parse_new(),
            _ => self.parse_primary(),
        }
    }

    fn unary(&mut self, op: UnaryOp) -> Result<Expr, VmError> {
        self.advance()?;
        Ok(Expr::Unary {
            op,
            expr: Box::new(self.parse_expr(20)?),
        })
    }

    fn parse_new(&mut self) -> Result<Expr, VmError> {
        self.advance()?;
        // ES2015 §12.3.8.1: `new.target` is a MetaProperty, not a constructor call.
        if self.cur.kind == TokenKind::Dot {
            self.advance()?;
            let tok = self.expect(TokenKind::Ident)?;
            if self.slice(tok.span) != "target" {
                return Err(VmError::Syntax {
                    message: "expected 'target' after 'new.'".to_owned(),
                    offset: tok.span.start,
                });
            }
            return Ok(Expr::NewTarget);
        }
        let mut callee = self.parse_primary()?;
        loop {
            if self.cur.kind == TokenKind::Dot {
                self.advance()?;
                callee = Expr::Member {
                    object: Box::new(callee),
                    prop: self.parse_property_identifier()?,
                };
            } else if self.cur.kind == TokenKind::LBracket {
                self.advance()?;
                let idx = self.parse_comma_expr()?;
                self.expect(TokenKind::RBracket)?;
                callee = Expr::Index {
                    object: Box::new(callee),
                    index: Box::new(idx),
                };
            } else {
                break;
            }
        }
        let args = if self.eat(TokenKind::LParen)? {
            self.parse_call_arguments(false)?
        } else {
            Vec::new()
        };
        Ok(Expr::New {
            callee: Box::new(callee),
            args,
        })
    }

    /// Parses an argument list after `(`, including spread elements
    /// (`...expr`, ECMA-262 §13.3.6.1 ArgumentListEvaluation).
    pub(super) fn parse_call_arguments(
        &mut self,
        allow_spread: bool,
    ) -> Result<Vec<Expr>, VmError> {
        let mut args = Vec::new();
        while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
            if allow_spread
                && self.cur.kind == TokenKind::Dot
                && self.source[self.cur.span.start as usize..].starts_with("...")
            {
                self.advance()?;
                self.advance()?;
                self.advance()?;
                let spread = self.parse_expr(1)?;
                args.push(Expr::Spread(Box::new(spread)));
            } else {
                args.push(self.parse_expr(1)?);
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RParen)?;
        Ok(args)
    }

    fn try_postfix(&mut self, lhs: &Expr) -> Result<Option<Expr>, VmError> {
        let rest = &self.source[self.cur.span.start as usize..];
        // ES2020 §12.3.1: `?.3` is the ternary `? .3`, not an optional chain.
        let optional_punctuator =
            rest.starts_with("?.") && !rest.as_bytes().get(2).is_some_and(u8::is_ascii_digit);
        if self.cur.kind == TokenKind::Question && optional_punctuator {
            self.advance()?; // '?'
            self.advance()?; // '.'
            // ECMA-262 §13.3: `?.` must be followed by an identifier, a
            // bracketed index or an argument list -- never a template literal.
            if self.cur.kind == TokenKind::Template {
                return Err(VmError::Syntax {
                    message: "template literal after optional chain punctuator".to_owned(),
                    offset: self.cur.span.start,
                });
            }
            if self.cur.kind == TokenKind::LParen {
                self.advance()?;
                let mut args = Vec::new();
                while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
                    if self.cur.kind == TokenKind::Dot
                        && self.source[self.cur.span.start as usize..].starts_with("...")
                    {
                        self.advance()?;
                        self.advance()?;
                        self.advance()?;
                        let spread = self.parse_expr(1)?;
                        match spread {
                            Expr::Array(items) => args.extend(items),
                            other => args.push(Expr::Spread(Box::new(other))),
                        }
                    } else {
                        args.push(self.parse_expr(1)?);
                    }
                    if !self.eat(TokenKind::Comma)? {
                        break;
                    }
                }
                self.expect(TokenKind::RParen)?;
                return Ok(Some(Expr::OptionalCall {
                    callee: Box::new(lhs.clone()),
                    args,
                }));
            }
            if self.cur.kind == TokenKind::LBracket {
                self.advance()?;
                let index = self.parse_comma_expr()?;
                self.expect(TokenKind::RBracket)?;
                return Ok(Some(Expr::OptionalIndex {
                    object: Box::new(lhs.clone()),
                    index: Box::new(index),
                }));
            }
            let tok = self.advance()?;
            let prop = decode_identifier(self.slice(tok.span));
            return Ok(Some(Expr::OptionalMember {
                object: Box::new(lhs.clone()),
                prop,
            }));
        }
        match self.cur.kind {
            TokenKind::LParen => {
                self.advance()?;
                let args = self.parse_call_arguments(true)?;
                Ok(Some(Expr::Call {
                    callee: Box::new(lhs.clone()),
                    args,
                }))
            }
            TokenKind::Dot => {
                // ES2020 §12.3.1: IdentifierName after `.` includes keywords,
                // so `promise.catch(...)` is legal even though `catch` is one.
                self.advance()?; // consume '.'
                let name = self.parse_property_identifier()?;
                Ok(Some(Expr::Member {
                    object: Box::new(lhs.clone()),
                    prop: name,
                }))
            }
            TokenKind::LBracket => {
                self.advance()?;
                let idx = self.parse_comma_expr()?;
                self.expect(TokenKind::RBracket)?;
                Ok(Some(Expr::Index {
                    object: Box::new(lhs.clone()),
                    index: Box::new(idx),
                }))
            }
            TokenKind::PlusPlus | TokenKind::MinusMinus if !self.cur.line_before => {
                let inc = self.cur.kind == TokenKind::PlusPlus;
                let off = self.cur.span.start;
                self.advance()?;
                Ok(Some(Expr::Update {
                    target: expr_to_target(lhs.clone(), off)?,
                    increment: inc,
                    prefix: false,
                }))
            }
            _ => Ok(None),
        }
    }

    /// ECMA-262 §12.3.1: after `.` the grammar admits any IdentifierName,
    /// including reserved words such as `default`, `class` or `delete`.
    pub(super) fn parse_property_identifier(&mut self) -> Result<String, VmError> {
        let tok = self.advance()?;
        let name = decode_identifier(self.slice(tok.span));
        if name.is_empty()
            || !name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$' || c == '#')
        {
            return Err(VmError::Syntax {
                message: "expected property name".to_owned(),
                offset: tok.span.start,
            });
        }
        Ok(name)
    }

    pub(super) fn parse_primary(&mut self) -> Result<Expr, VmError> {
        match self.cur.kind {
            TokenKind::Null => {
                self.advance()?;
                Ok(Expr::Null)
            }
            TokenKind::True => {
                self.advance()?;
                Ok(Expr::Bool(true))
            }
            TokenKind::False => {
                self.advance()?;
                Ok(Expr::Bool(false))
            }
            TokenKind::This => {
                self.advance()?;
                Ok(Expr::This)
            }
            TokenKind::Number => {
                let tok = self.advance()?;
                let raw = self.slice(tok.span);
                let bigint = raw.strip_suffix('n');
                if let Some(digits) = bigint {
                    return Ok(Expr::Call {
                        callee: Box::new(Expr::Ident("BigInt".to_owned())),
                        args: vec![Expr::Str(digits.to_owned())],
                    });
                }
                let val = parse_number(raw).ok_or_else(|| VmError::Syntax {
                    message: "invalid number".to_owned(),
                    offset: tok.span.start,
                })?;
                Ok(Expr::Number(val))
            }
            TokenKind::String => {
                let tok = self.advance()?;
                Ok(Expr::StrUnits(unescape_string_units(self.slice(tok.span))))
            }
            TokenKind::RegExp => {
                let tok = self.advance()?;
                let raw = self.slice(tok.span);
                // `raw` is `/pattern/flags`; mirror the lexer's scan
                // (escapes and character classes) to split pattern from flags.
                let inner = raw.strip_prefix('/').unwrap_or(raw);
                let mut end = inner.len();
                let mut in_class = false;
                let mut escaped = false;
                for (idx, ch) in inner.char_indices() {
                    if escaped {
                        escaped = false;
                    } else {
                        match ch {
                            '\\' => escaped = true,
                            '[' => in_class = true,
                            ']' => in_class = false,
                            '/' if !in_class => {
                                end = idx;
                                break;
                            }
                            _ => {}
                        }
                    }
                }
                let pattern = &inner[..end];
                let flags = if end < inner.len() {
                    &inner[end + 1..]
                } else {
                    ""
                };
                Ok(Expr::Call {
                    callee: Box::new(Expr::Ident("RegExp".to_owned())),
                    args: vec![Expr::Str(pattern.to_owned()), Expr::Str(flags.to_owned())],
                })
            }
            TokenKind::Template => {
                let tok = self.advance()?;
                self.parse_template_literal(tok.span)
            }
            TokenKind::Super => self.parse_super_expr(),
            TokenKind::Ident if self.slice(self.cur.span) == "yield" => {
                self.advance()?;
                let value = if matches!(
                    self.cur.kind,
                    TokenKind::Semi | TokenKind::RBrace | TokenKind::Comma | TokenKind::Eof
                ) {
                    None
                } else {
                    Some(Box::new(self.parse_expr(1)?))
                };
                Ok(Expr::Yield(value))
            }
            TokenKind::Ident => {
                if let Some(function) = self.parse_async_arrow()? {
                    return Ok(Expr::Func(function));
                }
                if self.at_async_function()? {
                    return Ok(Expr::Func(self.parse_async_function(true)?));
                }
                let tok = self.advance()?;
                let name = decode_identifier(self.slice(tok.span));
                if name == "import" && self.cur.kind == TokenKind::LParen {
                    // Dynamic import() (ECMA-262 §15.2): desugar to the host
                    // helper with an empty base (resolved against the
                    // document URL at call time). Module sources are
                    // rewritten earlier with their own base URL.
                    self.advance()?;
                    let spec = self.parse_expr(0)?;
                    self.expect(TokenKind::RParen)?;
                    return Ok(Expr::Call {
                        callee: Box::new(Expr::Ident("__megiDynamicImport".to_owned())),
                        args: vec![spec, Expr::Str(String::new())],
                    });
                }
                if self.cur.kind == TokenKind::Arrow && !self.cur.line_before {
                    self.advance()?;
                    return Ok(Expr::Func(self.parse_arrow_body(
                        super::parser_destructure::ParsedParams {
                            params: vec![name],
                            prologue: Vec::new(),
                        },
                        false,
                    )?));
                }
                if name == "undefined" {
                    Ok(Expr::Undefined)
                } else {
                    Ok(Expr::Ident(name))
                }
            }
            TokenKind::Function => Ok(Expr::Func(self.parse_function(true)?)),
            TokenKind::Class => match self.parse_class()? {
                Stmt::ClassDecl {
                    name,
                    super_class,
                    ctor,
                    methods,
                } => Ok(Expr::Class {
                    name,
                    super_class: super_class.map(Box::new),
                    ctor,
                    methods,
                }),
                _ => unreachable!(),
            },
            TokenKind::LParen => self.parse_paren_or_arrow(),
            TokenKind::LBracket => self.parse_array_literal(),
            TokenKind::LBrace => self.parse_object_literal(),
            other => Err(VmError::Syntax {
                message: format!("unexpected token {other:?}"),
                offset: self.cur.span.start,
            }),
        }
    }
}
