//! ES6 class (`class`/`extends`/`super`) and template literal parsing helpers.

use super::ast::{BinOp, ClassMethod, Expr, FunctionAst, Stmt};
use super::lexer::Lexer;
use super::parser::{Parser, parse_program};
use super::token::{Span, TokenKind, VmError};

impl<'a> Parser<'a> {
    pub(super) fn parse_class(&mut self) -> Result<Stmt, VmError> {
        self.advance()?;
        let class_start = self.cur.span.start as usize;
        // ES2020 §14.6: a class expression may omit its binding identifier.
        let name = if self.cur.kind == TokenKind::Ident {
            let tok = self.advance()?;
            self.slice(tok.span).to_owned()
        } else {
            String::new()
        };
        let super_class = if self.eat(TokenKind::Extends)? {
            Some(self.parse_class_heritage()?)
        } else {
            None
        };
        self.expect(TokenKind::LBrace)?;
        let mut ctor = None;
        let mut methods = Vec::new();
        while self.cur.kind != TokenKind::RBrace && self.cur.kind != TokenKind::Eof {
            while self.cur.kind == TokenKind::Semi {
                self.advance()?;
            }
            if self.cur.kind == TokenKind::RBrace {
                break;
            }
            let is_static =
                if self.cur.kind == TokenKind::Ident && self.slice(self.cur.span) == "static" {
                    self.advance()?;
                    true
                } else {
                    false
                };
            if is_static && self.cur.kind == TokenKind::LBrace {
                // Static initialization block: parse for syntax, execution at
                // definition time is not modelled yet.
                let _ = self.parse_block_stmts()?;
                continue;
            }
            // Member modifiers: `async`, `get`/`set` accessors, `*` generators.
            // Each is only a modifier when a member name follows it — a method
            // literally named `async()`, `get()` or `set()` stays a method.
            let mut is_async = false;
            let mut kind = super::ast::ClassMethodKind::Method;
            if self.cur.kind == TokenKind::Ident && self.slice(self.cur.span) == "async" {
                self.advance()?;
                if self.cur.kind == TokenKind::LParen {
                    let params = self.parse_param_list()?;
                    let body = self.parse_func_body_ctx(is_async)?;
                    methods.push(ClassMethod {
                        name: "async".to_owned(),
                        func: FunctionAst {
                            name: Some("async".to_owned()),
                            params,
                            body,
                            is_async: false,
                        },
                        is_static,
                        kind,
                    });
                    continue;
                }
                is_async = true;
            }
            if self.cur.kind == TokenKind::Ident
                && matches!(self.slice(self.cur.span), "get" | "set")
            {
                let prefix = self.slice(self.cur.span).to_owned();
                self.advance()?;
                if matches!(
                    self.cur.kind,
                    TokenKind::Ident | TokenKind::LBracket | TokenKind::String
                ) {
                    kind = if prefix == "get" {
                        super::ast::ClassMethodKind::Getter
                    } else {
                        super::ast::ClassMethodKind::Setter
                    };
                } else {
                    // Method literally named get/set: synthesize its body here.
                    let params = self.parse_param_list()?;
                    let body = self.parse_func_body_ctx(is_async)?;
                    methods.push(ClassMethod {
                        name: prefix.clone(),
                        func: FunctionAst {
                            name: Some(prefix),
                            params,
                            body,
                            is_async,
                        },
                        is_static,
                        kind: super::ast::ClassMethodKind::Method,
                    });
                    continue;
                }
            }
            if self.cur.kind == TokenKind::Star {
                // Generator method: parsed (yield lowers to a stub builtin);
                // iteration semantics are out of scope for the VM subset.
                self.advance()?;
            }
            let method_name = if self.cur.kind == TokenKind::LBracket {
                // Computed name: keep the source spelling as the key. Exact
                // evaluation against a runtime key is done by object literals;
                // class computed members are accepted syntactically here.
                let start = self.cur.span.start as usize;
                self.advance()?;
                let _ = self.parse_expr(0)?;
                let end = self.cur.span.start as usize;
                self.expect(TokenKind::RBracket)?;
                self.source[start + 1..end].trim().to_owned()
            } else {
                let method_tok = self.advance()?;
                self.slice(method_tok.span).to_owned()
            };
            if method_name.is_empty() {
                return Err(VmError::Syntax {
                    message: "expected method name in class body".to_owned(),
                    offset: self.cur.span.start,
                });
            }
            if self.cur.kind != TokenKind::LParen {
                // Class field (`name;` or `name = expr;`): parse the
                // initializer for syntax. Field initialization semantics
                // (instance fields after super(), static fields on the
                // constructor) are not modelled yet.
                if self.eat(TokenKind::Eq)? {
                    let _ = self.parse_expr(0)?;
                }
                let _ = self.eat(TokenKind::Semi);
                continue;
            }
            let params = self.parse_param_list()?;
            let body = self.parse_func_body_ctx(is_async)?;
            let func = FunctionAst {
                name: Some(method_name.clone()),
                params,
                body,
                is_async,
            };
            if !is_static
                && method_name == "constructor"
                && kind == super::ast::ClassMethodKind::Method
            {
                ctor = Some(func);
            } else {
                methods.push(ClassMethod {
                    name: method_name,
                    func,
                    is_static,
                    kind,
                });
            }
        }
        self.expect(TokenKind::RBrace)?;
        if super_class.is_none() {
            let body = &self.source[class_start..self.cur.span.start as usize];
            if body.contains("super(") {
                return Err(VmError::Syntax {
                    message: "super() requires a derived class".to_owned(),
                    offset: class_start as u32,
                });
            }
        }
        Ok(Stmt::ClassDecl {
            name,
            super_class,
            ctor,
            methods,
        })
    }

    fn parse_class_heritage(&mut self) -> Result<Expr, VmError> {
        let mut expr = self.parse_primary()?;
        while matches!(self.cur.kind, TokenKind::Dot | TokenKind::LBracket) {
            if self.eat(TokenKind::Dot)? {
                let tok = self.expect(TokenKind::Ident)?;
                expr = Expr::Member {
                    object: Box::new(expr),
                    prop: self.slice(tok.span).to_owned(),
                };
            } else {
                self.advance()?;
                let idx = self.parse_expr(0)?;
                self.expect(TokenKind::RBracket)?;
                expr = Expr::Index {
                    object: Box::new(expr),
                    index: Box::new(idx),
                };
            }
        }
        Ok(expr)
    }

    pub(super) fn parse_super_expr(&mut self) -> Result<Expr, VmError> {
        let tok = self.advance()?;
        if self.eat(TokenKind::LParen)? {
            let mut args = Vec::new();
            while self.cur.kind != TokenKind::RParen && self.cur.kind != TokenKind::Eof {
                args.push(self.parse_expr(1)?);
                if !self.eat(TokenKind::Comma)? {
                    break;
                }
            }
            self.expect(TokenKind::RParen)?;
            return Ok(Expr::SuperCall { args });
        }
        if self.eat(TokenKind::Dot)? {
            let prop_tok = self.expect(TokenKind::Ident)?;
            return Ok(Expr::SuperMember {
                prop: self.slice(prop_tok.span).to_owned(),
            });
        }
        if self.eat(TokenKind::LBracket)? {
            let index = self.parse_expr(0)?;
            self.expect(TokenKind::RBracket)?;
            return Ok(Expr::Index {
                object: Box::new(Expr::This),
                index: Box::new(index),
            });
        }
        Err(VmError::Syntax {
            message: "expected '(' or '.' after 'super'".to_owned(),
            offset: tok.span.end,
        })
    }

    pub(super) fn parse_template_literal(&mut self, span: Span) -> Result<Expr, VmError> {
        let inner_start = span.start as usize + 1;
        let inner_end = span.end as usize - 1;
        let raw = self.source.get(inner_start..inner_end).unwrap_or("");
        let bytes = raw.as_bytes();
        let mut parts: Vec<Expr> = Vec::new();
        let mut chunk_start = 0;
        let mut i = 0;

        while i < bytes.len() {
            if bytes[i] == b'\\' {
                i = (i + 2).min(bytes.len());
                continue;
            }
            if bytes[i] == b'$' && bytes.get(i + 1) == Some(&b'{') {
                if i > chunk_start {
                    parts.push(Expr::Str(decode_template_chunk(&raw[chunk_start..i])));
                }
                let brace_offset = inner_start + i + 1;
                let mut brace_lexer = Lexer::at_offset(self.source, brace_offset);
                let brace_span = brace_lexer.skip_braced_body()?;
                let expr_src = self
                    .source
                    .get(brace_span.start as usize + 1..brace_span.end as usize - 1)
                    .unwrap_or("");
                let mut sub = parse_program(expr_src, self.lazy)?;
                let expr = match sub.stmts.pop() {
                    Some(Stmt::Expr(e)) if sub.stmts.is_empty() => e,
                    _ => {
                        return Err(VmError::Syntax {
                            message: "invalid expression inside template interpolation".to_owned(),
                            offset: brace_span.start,
                        });
                    }
                };
                parts.push(expr);
                i = (brace_span.end as usize).saturating_sub(inner_start);
                chunk_start = i;
                continue;
            }
            i += 1;
        }

        if chunk_start < raw.len() || parts.is_empty() {
            parts.push(Expr::Str(decode_template_chunk(&raw[chunk_start..])));
        }
        if !matches!(parts.first(), Some(Expr::Str(_))) {
            parts.insert(0, Expr::Str(String::new()));
        }
        let mut acc = parts.remove(0);
        for part in parts {
            acc = Expr::Binary {
                op: BinOp::Add,
                lhs: Box::new(acc),
                rhs: Box::new(part),
            };
        }
        Ok(acc)
    }
}

fn decode_template_chunk(chunk: &str) -> String {
    let mut out = String::with_capacity(chunk.len());
    let mut chars = chunk.chars();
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
            Some('`') => out.push('`'),
            Some('$') => out.push('$'),
            Some(other) => out.push(other),
            None => break,
        }
    }
    out
}
