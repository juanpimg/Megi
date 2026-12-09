//! Expression grammar (Pratt parser) and operator tables.

use super::*;

impl Parser {
    pub(super) fn expression(&mut self, min_precedence: u8) -> PResult<Expr> {
        let mut left = self.unary()?;
        loop {
            if self.at(TokenKind::Question) && min_precedence <= 2 {
                self.bump();
                let consequent = self.expression(1)?;
                self.expect(TokenKind::Colon, ":")?;
                let alternate = self.expression(2)?;
                left = Expr::Conditional(Box::new(left), Box::new(consequent), Box::new(alternate));
                continue;
            }
            let Some((op, precedence)) = binary_op(self.current.kind) else {
                break;
            };
            if precedence < min_precedence {
                break;
            }
            self.bump();
            let right = self.expression(precedence + 1)?;
            left = Expr::Binary(Box::new(left), op, Box::new(right));
        }
        if min_precedence <= 1
            && let Some(op) = match self.current.kind {
                TokenKind::Assign => Some(None),
                TokenKind::PlusAssign => Some(Some(BinaryOp::Add)),
                TokenKind::MinusAssign => Some(Some(BinaryOp::Sub)),
                _ => None,
            }
            && matches!(
                left,
                // An array literal is a destructuring assignment target.
                Expr::Ident(_) | Expr::Member(_, _) | Expr::Index(_, _) | Expr::Array(_)
            )
        {
            self.bump();
            let value = self.expression(1)?;
            let value = match op {
                Some(binary) => Expr::Binary(Box::new(left.clone()), binary, Box::new(value)),
                None => value,
            };
            left = Expr::Assign(Box::new(left), Box::new(value));
        }
        // Comma expression: lowest precedence, and only where the caller allows
        // it (statements, parenthesized expressions) - argument lists call with
        // min_precedence >= 1 so their commas stay separators.
        if min_precedence == 0 && self.eat(TokenKind::Comma) {
            let right = self.expression(0)?;
            left = match left {
                Expr::Sequence(mut items) => {
                    items.push(right);
                    Expr::Sequence(items)
                }
                other => Expr::Sequence(vec![other, right]),
            };
        }
        Ok(left)
    }

    pub(super) fn unary(&mut self) -> PResult<Expr> {
        let prefix_increment = if self.eat(TokenKind::PlusPlus) {
            Some(true)
        } else if self.eat(TokenKind::MinusMinus) {
            Some(false)
        } else {
            None
        };
        if let Some(increment) = prefix_increment {
            let target = self.unary()?;
            let one = Expr::Literal(crate::Value::Number(1.0));
            let op = if increment {
                BinaryOp::Add
            } else {
                BinaryOp::Sub
            };
            return Ok(Expr::Assign(
                Box::new(target.clone()),
                Box::new(Expr::Binary(Box::new(target), op, Box::new(one))),
            ));
        }
        let op = match self.current.kind {
            TokenKind::Minus => Some(UnaryOp::Neg),
            TokenKind::Bang => Some(UnaryOp::Not),
            TokenKind::Typeof => Some(UnaryOp::Typeof),
            TokenKind::Void => Some(UnaryOp::Void),
            TokenKind::Delete => Some(UnaryOp::Delete),
            _ => None,
        };
        if let Some(op) = op {
            self.bump();
            return Ok(Expr::Unary(op, Box::new(self.unary()?)));
        }
        let mut expr = self.postfix()?;
        loop {
            if self.eat(TokenKind::Dot) {
                if !is_property_name(self.current.kind) {
                    return Err(ParseError {
                        message: "expected property".into(),
                        offset: self.current.offset,
                    });
                }
                let name = self.bump().text;
                expr = Expr::Member(Box::new(expr), name);
            } else if self.eat(TokenKind::LBracket) {
                let index = self.expression(1)?;
                self.expect(TokenKind::RBracket, "]")?;
                expr = Expr::Index(Box::new(expr), Box::new(index));
            } else if self.eat(TokenKind::LParen) {
                let mut args = Vec::new();
                while !self.at(TokenKind::RParen) {
                    if self.eat(TokenKind::Spread) {
                        args.push(Expr::Spread(Box::new(self.expression(1)?)));
                    } else {
                        args.push(self.expression(1)?);
                    }
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RParen, ")")?;
                expr = Expr::Call(Box::new(expr), args);
            } else if self.at(TokenKind::PlusPlus) || self.at(TokenKind::MinusMinus) {
                let increment = self.bump().kind == TokenKind::PlusPlus;
                if !matches!(
                    expr,
                    Expr::Ident(_) | Expr::Member(_, _) | Expr::Index(_, _)
                ) {
                    return Err(ParseError {
                        message: "invalid increment target".into(),
                        offset: self.current.offset,
                    });
                }
                let one = Expr::Literal(crate::Value::Number(1.0));
                let op = if increment {
                    BinaryOp::Add
                } else {
                    BinaryOp::Sub
                };
                expr = Expr::Assign(
                    Box::new(expr.clone()),
                    Box::new(Expr::Binary(Box::new(expr), op, Box::new(one))),
                );
            } else {
                break;
            }
        }
        Ok(expr)
    }

    pub(super) fn postfix(&mut self) -> PResult<Expr> {
        let expr = self.primary()?;
        if self.at(TokenKind::PlusPlus) || self.at(TokenKind::MinusMinus) {
            let increment = self.bump().kind == TokenKind::PlusPlus;
            if !matches!(
                expr,
                Expr::Ident(_) | Expr::Member(_, _) | Expr::Index(_, _)
            ) {
                return Err(ParseError {
                    message: "invalid increment target".into(),
                    offset: self.current.offset,
                });
            }
            let one = Expr::Literal(crate::Value::Number(1.0));
            let op = if increment {
                BinaryOp::Add
            } else {
                BinaryOp::Sub
            };
            return Ok(Expr::Assign(
                Box::new(expr.clone()),
                Box::new(Expr::Binary(Box::new(expr), op, Box::new(one))),
            ));
        }
        Ok(expr)
    }

    pub(super) fn primary(&mut self) -> PResult<Expr> {
        let token = self.bump();
        match token.kind {
            TokenKind::Number => Ok(Expr::Literal(crate::Value::Number(
                crate::value::parse_number(&token.text),
            ))),
            TokenKind::String => Ok(Expr::Literal(crate::Value::String(token.text))),
            TokenKind::True => Ok(Expr::Literal(crate::Value::Bool(true))),
            TokenKind::False => Ok(Expr::Literal(crate::Value::Bool(false))),
            TokenKind::Null => Ok(Expr::Literal(crate::Value::Null)),
            TokenKind::Ident => {
                if self.at(TokenKind::Arrow) {
                    self.bump();
                    let body = self.arrow_body()?;
                    return Ok(Expr::Function(None, vec![token.text], body, false));
                }
                Ok(Expr::Ident(token.text))
            }
            TokenKind::This => Ok(Expr::This),
            TokenKind::Await => Ok(Expr::Await(Box::new(self.unary()?))),
            TokenKind::Regex => {
                let body = &token.text[1..token.text.rfind('/').unwrap_or(token.text.len() - 1)];
                let flags = token.text.rsplit('/').next().unwrap_or("").to_string();
                Ok(Expr::Regex(body.to_string(), flags))
            }
            TokenKind::Class => {
                if matches!(self.current.kind, TokenKind::Ident) && self.current.text != "extends" {
                    self.bump();
                }
                let superclass = if self.at(TokenKind::Ident) && self.current.text == "extends" {
                    self.bump();
                    Some(Box::new(self.expression(6)?))
                } else {
                    None
                };
                self.expect(TokenKind::LBrace, "{")?;
                let mut items = Vec::new();
                while !self.at(TokenKind::RBrace) && !self.at(TokenKind::Eof) {
                    let mut key = if self.at(TokenKind::LBracket) {
                        self.bump();
                        let computed = self.expression(1)?;
                        self.expect(TokenKind::RBracket, "]")?;
                        format!("[{}]", crate::debug_expr(&computed))
                    } else {
                        let mut name = self.bump().text;
                        while self.eat(TokenKind::Dot) {
                            name.push('.');
                            name.push_str(&self.bump().text);
                        }
                        name
                    };
                    if key == "static" && matches!(self.current.kind, TokenKind::Ident) {
                        key = self.bump().text;
                    }
                    if self.eat(TokenKind::Assign) || self.eat(TokenKind::Colon) {
                        let value = self.expression(1)?;
                        items.push((key, value));
                    } else {
                        let (params, body) = self.function_tail()?;
                        items.push((key, Expr::Function(None, params, body, false)));
                    }
                    self.eat(TokenKind::Semicolon);
                    self.eat(TokenKind::Comma);
                }
                self.expect(TokenKind::RBrace, "}")?;
                Ok(Expr::Class(superclass, items))
            }
            TokenKind::New => {
                if self.at(TokenKind::Dot)
                    && self.peek_kind() == TokenKind::Ident
                    && self.peek_text() == "target"
                {
                    self.bump();
                    self.bump();
                    return Ok(Expr::Ident("new.target".into()));
                }
                let callee = self.primary()?;
                let mut args = Vec::new();
                if self.eat(TokenKind::LParen) {
                    while !self.at(TokenKind::RParen) {
                        if self.eat(TokenKind::Spread) {
                            args.push(Expr::Spread(Box::new(self.expression(1)?)));
                        } else {
                            args.push(self.expression(1)?);
                        }
                        if !self.eat(TokenKind::Comma) {
                            break;
                        }
                    }
                    self.expect(TokenKind::RParen, ")")?;
                }
                Ok(Expr::New(Box::new(callee), args))
            }
            TokenKind::Function => {
                let name = if self.at(TokenKind::Ident) {
                    Some(self.bump().text)
                } else {
                    None
                };
                let (params, body) = self.function_tail()?;
                Ok(Expr::Function(name, params, body, false))
            }
            TokenKind::LBracket => {
                let mut items = Vec::new();
                while !self.at(TokenKind::RBracket) {
                    if self.eat(TokenKind::Spread) {
                        items.push(crate::Expr::Spread(Box::new(self.expression(1)?)));
                    } else {
                        items.push(self.expression(1)?);
                    }
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBracket, "]")?;
                Ok(Expr::Array(items))
            }
            TokenKind::LBrace => {
                let mut items = Vec::new();
                while !self.at(TokenKind::RBrace) {
                    let key = if self.at(TokenKind::LBracket) {
                        self.bump();
                        let computed = self.expression(1)?;
                        self.expect(TokenKind::RBracket, "]")?;
                        format!("[{}]", crate::debug_expr(&computed))
                    } else {
                        match self.current.kind {
                            kind if is_property_name(kind) => self.bump().text,
                            _ => {
                                return Err(ParseError {
                                    message: "expected property name".into(),
                                    offset: self.current.offset,
                                });
                            }
                        }
                    };
                    let (key, is_method) =
                        if matches!(self.current.kind, TokenKind::Ident | TokenKind::String)
                            && (key == "get" || key == "set")
                            && self.at(TokenKind::Ident)
                            && self.peek_kind() == TokenKind::LParen
                        {
                            let name = self.bump().text;
                            (name, true)
                        } else if self.at(TokenKind::LParen) {
                            (key, true)
                        } else {
                            self.expect(TokenKind::Colon, ":")?;
                            (key, false)
                        };
                    let value = if is_method {
                        let (params, body) = self.function_tail()?;
                        Expr::Function(None, params, body, false)
                    } else {
                        self.expression(1)?
                    };
                    items.push((key, value));
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "}")?;
                Ok(Expr::Object(items))
            }
            TokenKind::LParen => {
                // `()` is the empty parameter list: the `(` was already consumed.
                if self.at(TokenKind::RParen) && self.peek_kind() == TokenKind::Arrow {
                    self.bump();
                    self.bump();
                    let body = self.arrow_body()?;
                    return Ok(Expr::Function(None, Vec::new(), body, false));
                }
                // Look ahead over the parenthesized contents (nested parens are
                // skipped as a unit) to tell `(a, b) => ...` from `(expr)`.
                let mut scan = self.lexer.clone();
                let mut param_tokens = Vec::new();
                let mut depth = 0usize;
                // Start at the current token (the lexer is already past it).
                let mut kind = self.current.kind;
                loop {
                    match kind {
                        TokenKind::Eof => break,
                        TokenKind::LParen => depth += 1,
                        TokenKind::RParen if depth == 0 => break,
                        TokenKind::RParen => depth -= 1,
                        _ if depth == 0 => param_tokens.push(kind),
                        _ => {}
                    }
                    kind = scan.next_token().kind;
                }
                let is_arrow = param_tokens
                    .iter()
                    .all(|kind| *kind == TokenKind::Ident || *kind == TokenKind::Comma)
                    && scan.next_token().kind == TokenKind::Arrow;
                if is_arrow {
                    let mut params = Vec::new();
                    while !self.at(TokenKind::RParen) {
                        let text = self.bump().text;
                        if !text.is_empty() {
                            params.push(text);
                        }
                        self.eat(TokenKind::Comma);
                    }
                    self.bump();
                    self.bump();
                    let body = self.arrow_body()?;
                    return Ok(Expr::Function(None, params, body, false));
                }
                // Comma expressions are allowed inside parentheses.
                let expr = self.expression(0)?;
                self.expect(TokenKind::RParen, ")")?;
                Ok(expr)
            }
            _ => Err(ParseError {
                message: format!("unexpected token {:?}", token.kind),
                offset: token.offset,
            }),
        }
    }

    fn arrow_body(&mut self) -> PResult<Vec<crate::parser::Stmt>> {
        if self.at(TokenKind::LBrace) {
            match self.block()? {
                crate::parser::Stmt::Block(body) => Ok(body),
                _ => unreachable!(),
            }
        } else {
            Ok(vec![crate::parser::Stmt::Return(Some(self.expression(1)?))])
        }
    }
}

pub fn debug_expr(expr: &Expr) -> String {
    match expr {
        Expr::Ident(name) => name.clone(),
        Expr::Member(object, property) => format!("{}.{}", debug_expr(object), property),
        Expr::Index(object, property) => {
            format!("{}[{}]", debug_expr(object), debug_expr(property))
        }
        Expr::Literal(value) => value.to_js_string(),
        _ => "computed".to_owned(),
    }
}

fn is_property_name(kind: TokenKind) -> bool {
    matches!(
        kind,
        TokenKind::Ident
            | TokenKind::String
            | TokenKind::Number
            | TokenKind::Catch
            | TokenKind::Delete
            | TokenKind::New
            | TokenKind::In
            | TokenKind::Instanceof
            | TokenKind::This
            | TokenKind::Typeof
            | TokenKind::Void
            | TokenKind::True
            | TokenKind::False
            | TokenKind::Null
            | TokenKind::Throw
            | TokenKind::Try
            | TokenKind::Finally
            | TokenKind::Var
            | TokenKind::Let
            | TokenKind::Const
            | TokenKind::Function
            | TokenKind::Return
            | TokenKind::If
            | TokenKind::Else
            | TokenKind::While
            | TokenKind::For
            | TokenKind::Break
            | TokenKind::Continue
            | TokenKind::From
            | TokenKind::As
            | TokenKind::Import
            | TokenKind::Export
            | TokenKind::Default
            | TokenKind::Async
            | TokenKind::Await
    )
}

fn binary_op(kind: TokenKind) -> Option<(BinaryOp, u8)> {
    Some(match kind {
        TokenKind::OrOr => (BinaryOp::Or, 3),
        TokenKind::AndAnd => (BinaryOp::And, 4),
        TokenKind::Eq => (BinaryOp::Eq, 5),
        TokenKind::StrictEq => (BinaryOp::StrictEq, 5),
        TokenKind::NotEq => (BinaryOp::NotEq, 5),
        TokenKind::StrictNotEq => (BinaryOp::StrictNotEq, 5),
        TokenKind::Lt => (BinaryOp::Lt, 6),
        TokenKind::Le => (BinaryOp::Le, 6),
        TokenKind::Gt => (BinaryOp::Gt, 6),
        TokenKind::Ge => (BinaryOp::Ge, 6),
        TokenKind::In => (BinaryOp::In, 6),
        TokenKind::Instanceof => (BinaryOp::Instanceof, 6),
        TokenKind::Pipe => (BinaryOp::BitOr, 5),
        TokenKind::Caret => (BinaryOp::BitXor, 5),
        TokenKind::Amp => (BinaryOp::BitAnd, 5),
        TokenKind::Shl => (BinaryOp::Shl, 6),
        TokenKind::Shr => (BinaryOp::Shr, 6),
        TokenKind::Plus => (BinaryOp::Add, 7),
        TokenKind::Minus => (BinaryOp::Sub, 7),
        TokenKind::Star => (BinaryOp::Mul, 8),
        TokenKind::Slash => (BinaryOp::Div, 8),
        TokenKind::Percent => (BinaryOp::Rem, 8),
        _ => return None,
    })
}
