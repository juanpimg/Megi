//! `async function` parsing and the `await`-context flag.
//!
//! `async` and `await` are contextual keywords: the lexer emits `Ident` for
//! both. The parser decides from context (ECMA-262 §14.6 async functions,
//! §12.9 await expressions): `await` is an AwaitExpression only while parsing
//! the body of an async function, and `async function` is recognised by
//! one-token lookahead with no line terminator in between.

use super::ast::{FunctionAst, FunctionBody, Stmt};
use super::parser::Parser;
use super::parser_destructure::ParsedParams;
use super::token::{TokenKind, VmError};

impl<'a> Parser<'a> {
    /// True when the cursor is on `async` immediately followed by `function`.
    pub(super) fn at_async_function(&mut self) -> Result<bool, VmError> {
        if self.cur.kind != TokenKind::Ident || self.slice(self.cur.span) != "async" {
            return Ok(false);
        }
        let saved = self.clone();
        self.advance()?;
        let is_async = self.cur.kind == TokenKind::Function && !self.cur.line_before;
        *self = saved;
        Ok(is_async)
    }

    /// Parses an `async` arrow function (ECMA-262 §15.8.1): `async x => ...`
    /// or `async (x, y) => ...`, with no line terminator after `async` or
    /// before `=>`. Returns `None` without consuming tokens when the
    /// lookahead is not an arrow, leaving `async` as an ordinary identifier.
    pub(super) fn parse_async_arrow(&mut self) -> Result<Option<FunctionAst>, VmError> {
        if self.cur.kind != TokenKind::Ident || self.slice(self.cur.span) != "async" {
            return Ok(None);
        }
        let saved = self.clone();
        self.advance()?;
        if self.cur.line_before {
            *self = saved;
            return Ok(None);
        }
        let parsed = if self.cur.kind == TokenKind::LParen {
            match self.parse_param_list() {
                Ok(params) => params,
                Err(_) => {
                    *self = saved;
                    return Ok(None);
                }
            }
        } else if self.cur.kind == TokenKind::Ident {
            let tok = self.advance()?;
            ParsedParams {
                params: vec![self.slice(tok.span).to_owned()],
                prologue: Vec::new(),
            }
        } else {
            *self = saved;
            return Ok(None);
        };
        if self.cur.kind != TokenKind::Arrow || self.cur.line_before {
            *self = saved;
            return Ok(None);
        }
        self.advance()?;
        Ok(Some(self.parse_arrow_body(parsed, true)?))
    }

    /// Parses `async function ...`; the caller has confirmed the lookahead.
    pub(super) fn parse_async_function(
        &mut self,
        optional_name: bool,
    ) -> Result<FunctionAst, VmError> {
        self.expect(TokenKind::Ident)?; // the contextual `async`
        self.parse_function_inner(optional_name, true)
    }

    /// Shared `function` parser for classic and async functions.
    pub(super) fn parse_function_inner(
        &mut self,
        optional_name: bool,
        is_async: bool,
    ) -> Result<FunctionAst, VmError> {
        self.expect(TokenKind::Function)?;
        // Generators are lowered as synchronous functions here: their body
        // still throws/returns at call time, which is observable in Test262.
        self.eat(TokenKind::Star)?;
        let name = if self.cur.kind == TokenKind::Ident {
            let tok = self.advance()?;
            Some(self.slice(tok.span).to_owned())
        } else if optional_name {
            None
        } else {
            return Err(VmError::Syntax {
                message: "function declaration requires a name".to_owned(),
                offset: self.cur.span.start,
            });
        };
        let ParsedParams { params, prologue } = self.parse_param_list()?;
        let body = self.parse_func_body_with_prologue(prologue, is_async)?;
        let is_named_expression = optional_name && name.is_some();
        Ok(FunctionAst {
            name,
            params,
            body,
            is_async,
            is_arrow: false,
            is_named_expression,
        })
    }

    /// Parses a function body with the `await` context of its own function.
    ///
    /// Async bodies are always parsed eagerly: a lazily skipped body would be
    /// re-parsed later without the `async` marker and `await` would degrade to
    /// an identifier.
    pub(super) fn parse_func_body_ctx(&mut self, is_async: bool) -> Result<FunctionBody, VmError> {
        let saved_async = self.in_async;
        self.in_async = is_async;
        let result = if is_async && self.lazy {
            let saved_lazy = self.lazy;
            self.lazy = false;
            let body = self.parse_block_stmts().map(FunctionBody::Eager);
            self.lazy = saved_lazy;
            body
        } else {
            self.parse_func_body()
        };
        self.in_async = saved_async;
        result
    }

    /// Parses a function body after its parameter prologue, forcing an eager
    /// body when parameter destructuring synthesised prologue statements.
    pub(super) fn parse_func_body_with_prologue(
        &mut self,
        prologue: Vec<Stmt>,
        is_async: bool,
    ) -> Result<FunctionBody, VmError> {
        if prologue.is_empty() {
            return self.parse_func_body_ctx(is_async);
        }
        let saved_async = self.in_async;
        let saved_lazy = self.lazy;
        self.in_async = is_async;
        self.lazy = false;
        let mut stmts = self.parse_block_stmts()?;
        self.in_async = saved_async;
        self.lazy = saved_lazy;
        let mut body = prologue;
        body.append(&mut stmts);
        Ok(FunctionBody::Eager(body))
    }
}

#[cfg(test)]
mod tests {
    use crate::vm::ast::{Expr, FunctionBody, Stmt};
    use crate::vm::parser::parse_program;

    #[test]
    fn async_function_body_is_eager_and_parses_await() {
        // Lazy top-level parsing must not skip an async body: it would lose
        // the `async` context `await` needs when re-parsed later.
        let program = parse_program("async function f() { await 1; }", true).unwrap();
        let Stmt::FuncDecl(func) = &program.stmts[0] else {
            panic!("expected a function declaration");
        };
        assert!(func.is_async);
        let FunctionBody::Eager(stmts) = &func.body else {
            panic!("async body must be parsed eagerly");
        };
        assert!(matches!(stmts.as_slice(), [Stmt::Expr(Expr::Await(_))]));
    }

    #[test]
    fn await_stays_an_identifier_outside_async_functions() {
        let program = parse_program("function f() { return await; }", false).unwrap();
        let Stmt::FuncDecl(func) = &program.stmts[0] else {
            panic!("expected a function declaration");
        };
        assert!(!func.is_async);
    }
}
