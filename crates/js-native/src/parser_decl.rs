//! Declaration parsing for the js-native Pratt parser (split from
//! `parser` for the per-file size cap).

use crate::lexer::TokenKind;

use super::{Expr, PResult, ParseError, Parser, Stmt};

impl Parser {
    pub(super) fn binding_declarators(
        &mut self,
        items: &mut Vec<(String, Option<Expr>)>,
    ) -> PResult<()> {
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

    pub(super) fn declaration(&mut self) -> PResult<Stmt> {
        let kind = self.bump().kind;
        let mut items = Vec::new();
        loop {
            let before = items.len();
            self.binding_declarators(&mut items)?;
            if kind == TokenKind::Const && items[before..].iter().any(|(_, init)| init.is_none()) {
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

    pub(super) fn function_declaration(&mut self) -> PResult<Stmt> {
        self.expect(TokenKind::Function, "function")?;
        let name = self.expect(TokenKind::Ident, "function name")?.text;
        let (params, body) = self.function_tail()?;
        Ok(Stmt::Function(name, params, body, false))
    }

    pub(super) fn function_tail(&mut self) -> PResult<(Vec<String>, Vec<Stmt>)> {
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
