//! Destructuring declaration parsing (split from `parser` for the
//! per-file size cap): flat object/array patterns desugared to a
//! synthesized temporary plus per-binding declarations (section 13.3.3).

use super::ast::{BinOp, Expr, Stmt, UnaryOp};
use super::parser::Parser;
use super::token::{TokenKind, VmError};

impl Parser<'_> {
    /// Destructuring declaration (ECMA-262 §13.3.3), desugared to a
    /// synthesized temporary plus per-binding declarations. Reuses the
    /// parameter-pattern parser so defaults, nesting and rest elements are
    /// handled by the same rules as formal parameters.
    pub(super) fn parse_destructuring_decl(
        &mut self,
        decls: &mut Vec<Stmt>,
        is_lexical: bool,
    ) -> Result<(), VmError> {
        let pattern = self.parse_binding_pattern_inner(false)?;
        self.expect(TokenKind::Eq)?;
        let init = self.parse_expr(1)?;
        self.desugar_binding(pattern, init, decls, is_lexical)
    }

    /// Parses a formal parameter list, desugaring binding patterns into
    /// hidden parameter slots plus body prologue initialisers (ES2020 §14.1).
    pub(super) fn parse_param_list(&mut self) -> Result<ParsedParams, VmError> {
        self.expect(TokenKind::LParen)?;
        let mut params = Vec::new();
        let mut prologue = Vec::new();
        while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
            if self.cur.kind == TokenKind::Dot
                && self.source[self.cur.span.start as usize..].starts_with("...")
            {
                // ES2015 §14.1: BindingRestElement, always the last parameter.
                self.advance()?;
                self.advance()?;
                self.advance()?;
                let tok = self.expect(TokenKind::Ident)?;
                let name = self.slice(tok.span).to_owned();
                params.push(format!("\u{0}rest:{name}"));
                break;
            }
            if self.cur.kind == TokenKind::LBracket || self.cur.kind == TokenKind::LBrace {
                let pattern = self.parse_binding_pattern()?;
                let hidden = format!("__megi_destr_param_{}", self.destr_seq);
                self.destr_seq += 1;
                params.push(hidden.clone());
                self.desugar_binding(pattern, Expr::Ident(hidden), &mut prologue, true)?;
            } else {
                let tok = self.expect(TokenKind::Ident)?;
                let name = self.slice(tok.span).to_owned();
                if self.eat(TokenKind::Eq)? {
                    // ECMA-262 §14.1: default parameter initialiser. The value
                    // is parsed for syntax validation; the simple literal cases
                    // used here are materialised by the compiler prologue.
                    let raw_start = self.cur.span.start as usize;
                    self.parse_expr(1)?;
                    let raw = self.source[raw_start..self.cur.span.start as usize].trim();
                    params.push(format!("{name}\u{0}={raw}"));
                } else {
                    params.push(name);
                }
            }
            if !self.eat(TokenKind::Comma)? {
                break;
            }
        }
        self.expect(TokenKind::RParen)?;
        Ok(ParsedParams { params, prologue })
    }

    fn parse_binding_pattern(&mut self) -> Result<BindingPattern, VmError> {
        self.parse_binding_pattern_inner(true)
    }

    fn parse_binding_pattern_inner(
        &mut self,
        allow_default: bool,
    ) -> Result<BindingPattern, VmError> {
        let mut pattern = if self.eat(TokenKind::LBracket)? {
            let mut elements = Vec::new();
            let mut rest = None;
            while self.cur.kind != TokenKind::RBracket && self.cur.kind != TokenKind::Eof {
                if self.eat(TokenKind::Comma)? {
                    elements.push(None);
                    continue;
                }
                if self.cur.kind == TokenKind::Dot
                    && self.source[self.cur.span.start as usize..].starts_with("...")
                {
                    self.advance()?;
                    self.advance()?;
                    self.advance()?;
                    rest = Some(Box::new(self.parse_binding_pattern()?));
                    let _ = self.eat(TokenKind::Comma)?;
                    break;
                }
                elements.push(Some(self.parse_binding_pattern()?));
                if !self.eat(TokenKind::Comma)? {
                    break;
                }
            }
            self.expect(TokenKind::RBracket)?;
            BindingPattern::Array { elements, rest }
        } else if self.eat(TokenKind::LBrace)? {
            let mut properties = Vec::new();
            let mut rest = None;
            while self.cur.kind != TokenKind::RBrace && self.cur.kind != TokenKind::Eof {
                if self.cur.kind == TokenKind::Dot
                    && self.source[self.cur.span.start as usize..].starts_with("...")
                {
                    self.advance()?;
                    self.advance()?;
                    self.advance()?;
                    rest = Some(Box::new(self.parse_binding_pattern()?));
                    let _ = self.eat(TokenKind::Comma)?;
                    break;
                }
                let (key, shorthand) = match self.cur.kind {
                    TokenKind::Ident => {
                        let tok = self.advance()?;
                        let name = self.slice(tok.span).to_owned();
                        (PatternKey::Property(name.clone()), Some(name))
                    }
                    TokenKind::String => {
                        let tok = self.advance()?;
                        let raw = self.slice(tok.span);
                        (
                            PatternKey::Property(raw.trim_matches(['"', '\'']).to_owned()),
                            None,
                        )
                    }
                    TokenKind::Number => {
                        let tok = self.advance()?;
                        (PatternKey::Property(self.slice(tok.span).to_owned()), None)
                    }
                    TokenKind::LBracket => {
                        self.advance()?;
                        let expr = self.parse_expr(0)?;
                        self.expect(TokenKind::RBracket)?;
                        (PatternKey::Computed(expr), None)
                    }
                    kind => {
                        return Err(VmError::Syntax {
                            message: format!(
                                "expected property name in parameter pattern, got {kind:?}"
                            ),
                            offset: self.cur.span.start,
                        });
                    }
                };
                let pattern = if self.eat(TokenKind::Colon)? {
                    self.parse_binding_pattern()?
                } else {
                    let name = shorthand.ok_or_else(|| VmError::Syntax {
                        message: "expected ':' after string key in parameter pattern".to_owned(),
                        offset: self.cur.span.start,
                    })?;
                    let mut pat = BindingPattern::Ident(name);
                    if self.eat(TokenKind::Eq)? {
                        let default = self.parse_expr(1)?;
                        pat = BindingPattern::Default {
                            pattern: Box::new(pat),
                            default,
                        };
                    }
                    pat
                };
                properties.push((key, pattern));
                if !self.eat(TokenKind::Comma)? {
                    break;
                }
            }
            self.expect(TokenKind::RBrace)?;
            BindingPattern::Object { properties, rest }
        } else {
            let tok = self.expect(TokenKind::Ident)?;
            BindingPattern::Ident(self.slice(tok.span).to_owned())
        };
        if allow_default && self.eat(TokenKind::Eq)? {
            let default = self.parse_expr(1)?;
            pattern = BindingPattern::Default {
                pattern: Box::new(pattern),
                default,
            };
        }
        Ok(pattern)
    }

    fn desugar_binding(
        &mut self,
        pattern: BindingPattern,
        value: Expr,
        decls: &mut Vec<Stmt>,
        is_lexical: bool,
    ) -> Result<(), VmError> {
        match pattern {
            BindingPattern::Ident(name) => decls.push(Stmt::VarDecl {
                name,
                init: Some(value),
                is_lexical,
            }),
            BindingPattern::Default { pattern, default } => {
                let tmp = self.binding_temp();
                decls.push(Stmt::VarDecl {
                    name: tmp.clone(),
                    init: Some(value),
                    is_lexical,
                });
                let cond = Expr::Conditional {
                    cond: Box::new(Expr::Binary {
                        op: BinOp::StrictEq,
                        lhs: Box::new(Expr::Ident(tmp.clone())),
                        rhs: Box::new(Expr::Undefined),
                    }),
                    then_expr: Box::new(default),
                    else_expr: Box::new(Expr::Ident(tmp)),
                };
                self.desugar_binding(*pattern, cond, decls, is_lexical)?;
            }
            BindingPattern::Array { elements, rest } => {
                let rest_start = elements.len();
                let tmp = self.binding_temp();
                decls.push(Stmt::VarDecl {
                    name: tmp.clone(),
                    init: Some(value),
                    is_lexical,
                });
                let base = Expr::Ident(tmp.clone());
                for (index, element) in elements.into_iter().enumerate() {
                    if let Some(pattern) = element {
                        let access = Expr::Index {
                            object: Box::new(base.clone()),
                            index: Box::new(Expr::Number(index as f64)),
                        };
                        self.desugar_binding(pattern, access, decls, is_lexical)?;
                    }
                }
                if let Some(rest_pattern) = rest {
                    let rest = Expr::Call {
                        callee: Box::new(Expr::Member {
                            object: Box::new(base),
                            prop: "slice".to_owned(),
                        }),
                        args: vec![Expr::Number(rest_start as f64)],
                    };
                    self.desugar_binding(*rest_pattern, rest, decls, is_lexical)?;
                }
            }
            BindingPattern::Object { properties, rest } => {
                let tmp = self.binding_temp();
                decls.push(Stmt::VarDecl {
                    name: tmp.clone(),
                    init: Some(value),
                    is_lexical,
                });
                let base = Expr::Ident(tmp.clone());
                let mut named = Vec::with_capacity(properties.len());
                for (key, pattern) in properties {
                    let (access, key_ref) = match key {
                        PatternKey::Property(key) => (
                            Expr::Member {
                                object: Box::new(base.clone()),
                                prop: key.clone(),
                            },
                            PatternKey::Property(key),
                        ),
                        PatternKey::Computed(expr) => {
                            let key_tmp = self.binding_temp();
                            decls.push(Stmt::VarDecl {
                                name: key_tmp.clone(),
                                init: Some(expr),
                                is_lexical,
                            });
                            (
                                Expr::Index {
                                    object: Box::new(base.clone()),
                                    index: Box::new(Expr::Ident(key_tmp.clone())),
                                },
                                PatternKey::Computed(Expr::Ident(key_tmp)),
                            )
                        }
                    };
                    self.desugar_binding(pattern, access, decls, is_lexical)?;
                    named.push(key_ref);
                }
                if let Some(rest_pattern) = rest {
                    let copied =
                        Expr::Object(vec![("\u{0}spread".to_owned(), Expr::Ident(tmp.clone()))]);
                    let rest_tmp = self.binding_temp();
                    decls.push(Stmt::VarDecl {
                        name: rest_tmp.clone(),
                        init: Some(copied),
                        is_lexical,
                    });
                    for key in named {
                        let target = match key {
                            PatternKey::Property(key) => Expr::Member {
                                object: Box::new(Expr::Ident(rest_tmp.clone())),
                                prop: key,
                            },
                            PatternKey::Computed(expr) => Expr::Index {
                                object: Box::new(Expr::Ident(rest_tmp.clone())),
                                index: Box::new(expr),
                            },
                        };
                        decls.push(Stmt::Expr(Expr::Unary {
                            op: UnaryOp::Delete,
                            expr: Box::new(target),
                        }));
                    }
                    self.desugar_binding(*rest_pattern, Expr::Ident(rest_tmp), decls, is_lexical)?;
                }
            }
        }
        Ok(())
    }

    fn binding_temp(&mut self) -> String {
        let name = format!("__megi_destr_{}", self.destr_seq);
        self.destr_seq += 1;
        name
    }

    /// Parses the binding pattern of a `for (let [a] of xs)` header and
    /// desugars it to a hidden binding plus per-iteration body declarations.
    pub(super) fn parse_for_binding_pattern(&mut self) -> Result<(String, Vec<Stmt>), VmError> {
        let pattern = self.parse_binding_pattern()?;
        let temp = self.binding_temp();
        let mut decls = Vec::new();
        self.desugar_binding(pattern, Expr::Ident(temp.clone()), &mut decls, true)?;
        Ok((temp, decls))
    }
}

/// Formal parameters plus the binding-pattern initialisers that must run
/// when entering the function body.
pub(super) struct ParsedParams {
    pub(super) params: Vec<String>,
    pub(super) prologue: Vec<Stmt>,
}

enum BindingPattern {
    Ident(String),
    Default {
        pattern: Box<BindingPattern>,
        default: Expr,
    },
    Array {
        elements: Vec<Option<BindingPattern>>,
        rest: Option<Box<BindingPattern>>,
    },
    Object {
        properties: Vec<(PatternKey, BindingPattern)>,
        rest: Option<Box<BindingPattern>>,
    },
}

enum PatternKey {
    Property(String),
    Computed(Expr),
}
