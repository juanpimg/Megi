//! Module and class declarations.

use super::*;

impl Parser {
    pub(super) fn class_declaration(&mut self) -> PResult<Stmt> {
        self.expect(TokenKind::Class, "class")?;
        let name = self.expect(TokenKind::Ident, "class name")?.text;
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
                key = format!("static {}", self.bump().text);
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
        Ok(Stmt::Class(name, superclass, items))
    }

    pub(super) fn import_declaration(&mut self) -> PResult<Stmt> {
        self.expect(TokenKind::Import, "import")?;
        let mut named = Vec::new();
        let mut namespace = None;
        let mut default_binding = None;
        if self.eat(TokenKind::Star) {
            self.expect_word("as")?;
            namespace = Some(self.expect(TokenKind::Ident, "namespace binding")?.text);
        } else if matches!(self.current.kind, TokenKind::Ident) {
            default_binding = Some(self.bump().text);
            if self.eat(TokenKind::Comma) {
                self.expect(TokenKind::LBrace, "{")?;
                while !self.at(TokenKind::RBrace) {
                    let exported =
                        if matches!(self.current.kind, TokenKind::Ident | TokenKind::String) {
                            self.bump().text
                        } else {
                            return Err(ParseError {
                                message: "expected import name".into(),
                                offset: self.current.offset,
                            });
                        };
                    let local = if self.eat_word("as") {
                        self.expect(TokenKind::Ident, "import alias")?.text
                    } else {
                        exported.clone()
                    };
                    named.push((exported, local));
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect(TokenKind::RBrace, "}")?;
            }
        } else {
            self.expect(TokenKind::LBrace, "{")?;
            while !self.at(TokenKind::RBrace) {
                let exported = if matches!(self.current.kind, TokenKind::Ident | TokenKind::String)
                {
                    self.bump().text
                } else {
                    return Err(ParseError {
                        message: "expected import name".into(),
                        offset: self.current.offset,
                    });
                };
                let local = if self.eat_word("as") {
                    self.expect(TokenKind::Ident, "import alias")?.text
                } else {
                    exported.clone()
                };
                named.push((exported, local));
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBrace, "}")?;
        }
        self.expect_word("from")?;
        let source = self.expect(TokenKind::String, "module specifier")?.text;
        let source = source.trim_matches('"').trim_matches('\'').to_owned();
        self.semicolon()?;
        if let Some(name) = default_binding {
            named.push(("default".into(), name));
        }
        Ok(Stmt::Import(named, namespace, source))
    }

    pub(super) fn export_declaration(&mut self) -> PResult<Stmt> {
        self.expect(TokenKind::Export, "export")?;
        if self.eat_word("default") {
            let value = self.expression(1)?;
            self.semicolon()?;
            return Ok(Stmt::ExportDefault(value));
        }
        if self.eat(TokenKind::LBrace) {
            let mut named = Vec::new();
            while !self.at(TokenKind::RBrace) {
                let local = self.expect(TokenKind::Ident, "export name")?.text;
                let exported = if self.eat_word("as") {
                    self.expect(TokenKind::Ident, "export alias")?.text
                } else {
                    local.clone()
                };
                named.push((local, exported));
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.expect(TokenKind::RBrace, "}")?;
            self.semicolon()?;
            return Ok(Stmt::ExportNamed(named));
        }
        let statement = match self.current.kind {
            TokenKind::Var | TokenKind::Let | TokenKind::Const => self.declaration()?,
            TokenKind::Function => self.function_declaration()?,
            _ => {
                return Err(ParseError {
                    message: "expected export declaration".into(),
                    offset: self.current.offset,
                });
            }
        };
        Ok(Stmt::ExportDecl(Box::new(statement)))
    }
}
