//! `async function` parsing and the `await`-context flag.
//!
//! `async` and `await` are contextual keywords: the lexer emits `Ident` for
//! both. The parser decides from context (ECMA-262 §14.6 async functions,
//! §12.9 await expressions): `await` is an AwaitExpression only while parsing
//! the body of an async function, and `async function` is recognised by
//! one-token lookahead with no line terminator in between.

use super::ast::{FunctionAst, FunctionBody};
use super::parser::Parser;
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
        let params = self.parse_param_list()?;
        let body = self.parse_func_body_ctx(is_async)?;
        Ok(FunctionAst {
            name,
            params,
            body,
            is_async,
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

    /// Parses a non-async nested function/method/arrow body, clearing the
    /// enclosing `await` context (ECMA-262 §14.6: `[+Await]` does not flow into
    /// ordinary functions).
    pub(super) fn parse_func_body_nested(&mut self) -> Result<FunctionBody, VmError> {
        let saved_async = self.in_async;
        self.in_async = false;
        let result = self.parse_func_body();
        self.in_async = saved_async;
        result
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
