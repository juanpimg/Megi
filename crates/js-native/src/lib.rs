//! A dependency-free ECMAScript subset interpreter owned by Megi.
//!
//! Every type is owned, `Send + Sync`, and free of lifetimes and `Rc`, so the
//! state can cross the DevTools accept thread while Boa's `Rc<RefCell<Host>>`
//! cannot (docs/JAVASCRIPT-STRATEGY.md, ADR-001 successor).

#![forbid(unsafe_code)]

pub mod bytecode;
mod interpreter;
mod lexer;
mod parser;
mod regexp;
mod value;

pub use bytecode::{BytecodeProgram, Op, compile_number_program, run_number_program};
pub use interpreter::{Budget, Host, Interpreter, JsError};
pub use lexer::{Lexer, Token, TokenKind};
pub use parser::{BinaryOp, Expr, ParseError, Program, Stmt, UnaryOp, debug_expr, parse_program};
pub use value::Value;

/// Evaluate an ECMAScript subset source and return its completion value.
pub fn eval(source: &str) -> Result<Value, JsError> {
    Interpreter::new(Budget::default()).eval(source, "<native>")
}
