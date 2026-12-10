//! Pratt expression parser and literal decoders for Megi's native JS VM.

use super::ast::{
    AssignOp, AssignTarget, BinOp, Expr, FunctionAst, FunctionBody, LogicalOp, Stmt, UnaryOp,
};
use super::parser::Parser;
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
                let operand = self.parse_expr(15)?;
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
                let tok = self.expect(TokenKind::Ident)?;
                callee = Expr::Member {
                    object: Box::new(callee),
                    prop: decode_identifier(self.slice(tok.span)),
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
        let mut args = Vec::new();
        if self.eat(TokenKind::LParen)? {
            while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
                args.push(self.parse_expr(1)?);
                if !self.eat(TokenKind::Comma)? {
                    break;
                }
            }
            self.expect(TokenKind::RParen)?;
        }
        Ok(Expr::New {
            callee: Box::new(callee),
            args,
        })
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
                let mut args = Vec::new();
                while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
                    args.push(self.parse_expr(1)?);
                    if !self.eat(TokenKind::Comma)? {
                        break;
                    }
                }
                self.expect(TokenKind::RParen)?;
                Ok(Some(Expr::Call {
                    callee: Box::new(lhs.clone()),
                    args,
                }))
            }
            TokenKind::Dot => {
                // ES2020 §12.3.1: IdentifierName after `.` includes keywords,
                // so `promise.catch(...)` is legal even though `catch` is one.
                self.advance()?; // consume '.'
                let tok = self.advance()?;
                let name = decode_identifier(self.slice(tok.span));
                if name.is_empty()
                    || !name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '$')
                {
                    return Err(VmError::Syntax {
                        message: "expected property name".to_owned(),
                        offset: tok.span.start,
                    });
                }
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
                Ok(Expr::Str(unescape_string(self.slice(tok.span))))
            }
            TokenKind::RegExp => {
                let tok = self.advance()?;
                let raw = self.slice(tok.span);
                let pattern = raw.trim_start_matches('/').split('/').next().unwrap_or("");
                Ok(Expr::Call {
                    callee: Box::new(Expr::Ident("RegExp".to_owned())),
                    args: vec![Expr::Str(pattern.to_owned())],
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
                    return Ok(Expr::Func(self.parse_arrow_body(vec![name])?));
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

    fn parse_paren_or_arrow(&mut self) -> Result<Expr, VmError> {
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

    fn parse_arrow_body(&mut self, params: Vec<String>) -> Result<FunctionAst, VmError> {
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

    fn parse_array_literal(&mut self) -> Result<Expr, VmError> {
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
    fn parse_comma_expr(&mut self) -> Result<Expr, VmError> {
        let mut expr = self.parse_expr(0)?;
        while self.eat(TokenKind::Comma)? {
            expr = self.parse_expr(0)?;
        }
        Ok(expr)
    }

    fn parse_object_literal(&mut self) -> Result<Expr, VmError> {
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
                TokenKind::True | TokenKind::False | TokenKind::Null => {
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

fn expr_to_target(expr: Expr, offset: u32) -> Result<AssignTarget, VmError> {
    match expr {
        Expr::Ident(name) => Ok(AssignTarget::Ident(name)),
        Expr::Member { object, prop } => Ok(AssignTarget::Member { object, prop }),
        Expr::Index { object, index } => Ok(AssignTarget::Index { object, index }),
        _ => Err(VmError::Syntax {
            message: "invalid assignment target".to_owned(),
            offset,
        }),
    }
}

fn token_to_assign_op(kind: TokenKind) -> Option<AssignOp> {
    match kind {
        TokenKind::Eq => Some(AssignOp::Assign),
        TokenKind::PlusEq => Some(AssignOp::AddAssign),
        TokenKind::MinusEq => Some(AssignOp::SubAssign),
        TokenKind::StarEq => Some(AssignOp::MulAssign),
        TokenKind::SlashEq => Some(AssignOp::DivAssign),
        TokenKind::PercentEq => Some(AssignOp::ModAssign),
        TokenKind::PipeEq => Some(AssignOp::BitOrAssign),
        TokenKind::AmpEq => Some(AssignOp::BitAndAssign),
        TokenKind::CaretEq => Some(AssignOp::BitXorAssign),
        _ => None,
    }
}

fn infix_bp(kind: TokenKind) -> Option<(u8, u8)> {
    Some(match kind {
        TokenKind::PipePipe | TokenKind::QuestionQuestion => (3, 4),
        TokenKind::AmpAmp => (5, 6),
        TokenKind::Pipe => (7, 8),
        TokenKind::Caret => (9, 10),
        TokenKind::Amp => (11, 12),
        TokenKind::EqEq | TokenKind::BangEq | TokenKind::EqEqEq | TokenKind::BangEqEq => (13, 14),
        TokenKind::Lt
        | TokenKind::Le
        | TokenKind::Gt
        | TokenKind::Ge
        | TokenKind::In
        | TokenKind::InstanceOf => (15, 16),
        TokenKind::Shl | TokenKind::Shr | TokenKind::Ushr => (17, 18),
        TokenKind::Plus | TokenKind::Minus => (19, 20),
        TokenKind::Star | TokenKind::Slash | TokenKind::Percent => (21, 22),
        TokenKind::StarStar => (24, 23),
        _ => return None,
    })
}

fn build_infix(kind: TokenKind, lhs: Expr, rhs: Expr) -> Expr {
    if let Some(op) = match kind {
        TokenKind::AmpAmp => Some(LogicalOp::And),
        TokenKind::PipePipe => Some(LogicalOp::Or),
        TokenKind::QuestionQuestion => Some(LogicalOp::Nullish),
        _ => None,
    } {
        return Expr::Logical {
            op,
            lhs: Box::new(lhs),
            rhs: Box::new(rhs),
        };
    }
    let op = match kind {
        TokenKind::Plus => BinOp::Add,
        TokenKind::Minus => BinOp::Sub,
        TokenKind::Star => BinOp::Mul,
        TokenKind::Slash => BinOp::Div,
        TokenKind::Percent => BinOp::Mod,
        TokenKind::StarStar => BinOp::Pow,
        TokenKind::Amp => BinOp::BitAnd,
        TokenKind::Pipe => BinOp::BitOr,
        TokenKind::Caret => BinOp::BitXor,
        TokenKind::Shl => BinOp::Shl,
        TokenKind::Shr => BinOp::Shr,
        TokenKind::Ushr => BinOp::Ushr,
        TokenKind::EqEq => BinOp::Eq,
        TokenKind::EqEqEq => BinOp::StrictEq,
        TokenKind::BangEq => BinOp::Ne,
        TokenKind::BangEqEq => BinOp::StrictNe,
        TokenKind::Lt => BinOp::Lt,
        TokenKind::Le => BinOp::Le,
        TokenKind::Gt => BinOp::Gt,
        TokenKind::Ge => BinOp::Ge,
        TokenKind::In => BinOp::In,
        TokenKind::InstanceOf => BinOp::InstanceOf,
        _ => unreachable!("guarded by infix_bp"),
    };
    Expr::Binary {
        op,
        lhs: Box::new(lhs),
        rhs: Box::new(rhs),
    }
}

fn unescape_string(raw: &str) -> String {
    let inner = raw.get(1..raw.len().saturating_sub(1)).unwrap_or(raw);
    let mut out = String::with_capacity(inner.len());
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('0') => out.push('\0'),
            Some('\\') => out.push('\\'),
            Some('\'') => out.push('\''),
            Some('"') => out.push('"'),
            Some('x') => {
                if let (Some(a), Some(b)) = (chars.next(), chars.next())
                    && let Ok(v) = u8::from_str_radix(&format!("{a}{b}"), 16)
                {
                    out.push(v as char);
                }
            }
            // ECMA-262 §11.8.4: `\uHHHH` is one code point, including control
            // characters such as the tab/vertical-tab used by Test262.
            Some('u') => {
                let mut hex = String::with_capacity(4);
                for _ in 0..4 {
                    if let Some(digit) = chars.next() {
                        hex.push(digit);
                    }
                }
                if let Ok(value) = u32::from_str_radix(&hex, 16)
                    && let Some(character) = char::from_u32(value)
                {
                    out.push(character);
                }
            }
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}

/// Decodes `\uHHHH` / `\u{HHHH...}` escapes in an IdentifierName (§11.1).
fn decode_identifier(raw: &str) -> String {
    let bytes = raw.as_bytes();
    let mut out = String::with_capacity(raw.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'\\' && bytes.get(index + 1) == Some(&b'u') {
            let mut cursor = index + 2;
            let digits = if bytes.get(cursor) == Some(&b'{') {
                cursor += 1;
                let begin = cursor;
                while cursor < bytes.len() && bytes[cursor].is_ascii_hexdigit() {
                    cursor += 1;
                }
                let digits = &raw[begin..cursor];
                if bytes.get(cursor) == Some(&b'}') {
                    cursor += 1;
                }
                digits
            } else {
                let begin = cursor;
                cursor = (cursor + 4).min(bytes.len());
                &raw[begin..cursor]
            };
            if let Ok(value) = u32::from_str_radix(digits, 16)
                && let Some(ch) = char::from_u32(value)
            {
                out.push(ch);
            }
            index = cursor;
        } else {
            let ch = raw[index..].chars().next().expect("non-empty identifier");
            out.push(ch);
            index += ch.len_utf8();
        }
    }
    out
}

fn parse_number(raw: &str) -> Option<f64> {
    let cleaned: String = raw.chars().filter(|&c| c != '_').collect();
    if let Some(hex) = cleaned
        .strip_prefix("0x")
        .or_else(|| cleaned.strip_prefix("0X"))
    {
        return u128::from_str_radix(hex, 16).ok().map(|v| v as f64);
    }
    if let Some(bin) = cleaned
        .strip_prefix("0b")
        .or_else(|| cleaned.strip_prefix("0B"))
    {
        return u128::from_str_radix(bin, 2).ok().map(|v| v as f64);
    }
    if let Some(oct) = cleaned
        .strip_prefix("0o")
        .or_else(|| cleaned.strip_prefix("0O"))
    {
        return u128::from_str_radix(oct, 8).ok().map(|v| v as f64);
    }
    cleaned.parse::<f64>().ok()
}
