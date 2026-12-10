//! Async function and `await` bytecode lowering (ES2017 §14.6/§25.7).
//!
//! An async function is an ordinary function frame that owns a pending promise
//! register. The prologue creates the promise and installs a `try` handler so a
//! throw rejects it; every `return` is rewritten to fulfil it and return the
//! promise. `await` suspends the frame at runtime (see `exec_async`), so the
//! compiler only emits the opcode plus the destination register.

use super::ast::{Expr, Stmt};
use super::bytecode::{Chunk, Op};
use super::compiler::Compiler;
use super::token::VmError;

impl<'a> Compiler<'a> {
    /// Compiles an async function body after its locals are set up.
    pub(super) fn compile_async_body(&mut self, stmts: &[Stmt]) -> Result<(), VmError> {
        let promise = self.async_promise.expect("async prologue");
        self.chunk.emit(Op::CreateAsyncPromise { dst: promise });
        let catch_reg = self.alloc_temp();
        let push_pc = self.chunk.emit(Op::PushTry {
            catch_pc: 0,
            catch_reg,
        });
        let body_start = self.chunk.code.len() as u32;
        self.hoist_functions(stmts)?;
        for stmt in stmts {
            self.compile_stmt(stmt)?;
        }
        let body_end = self.chunk.code.len() as u32;
        self.chunk.emit(Op::PopTry);
        let undef = self.alloc_temp();
        self.chunk.emit(Op::LoadUndef(undef));
        self.chunk.emit(Op::ResolvePromise {
            promise,
            value: undef,
        });
        self.chunk.emit(Op::Return(promise));
        let catch_pc = self.chunk.code.len() as u32;
        if let Op::PushTry { catch_pc: cp, .. } = &mut self.chunk.code[push_pc as usize] {
            *cp = catch_pc;
        }
        self.chunk.emit(Op::RejectPromise {
            promise,
            value: catch_reg,
        });
        self.chunk.emit(Op::Return(promise));
        rewrite_async_returns(&mut self.chunk, body_start, body_end, promise);
        Ok(())
    }

    /// Lowers `await expr`: the value is materialised, then the frame suspends
    /// until it settles and the awaited value lands in `dst`.
    ///
    /// The operand is not part of any enclosing optional chain (ES2020 §13.3),
    /// so it is compiled with the chain guard detached and with a temp floor
    /// above the guard register: its temporaries must not clobber the "chain
    /// aborted" flag that a later spine op (`GuardedCall`, `JumpIfTrue`) reads
    /// once the frame resumes.
    pub(super) fn compile_await(&mut self, inner: &Expr, dst: u16) -> Result<(), VmError> {
        let Some(promise) = self.async_promise else {
            return Err(VmError::Syntax {
                message: "'await' is only valid inside an async function".to_owned(),
                offset: 0,
            });
        };
        let saved_guard = self.chain_guard.take();
        let saved_temp = self.next_temp;
        if let Some(guard) = saved_guard {
            self.next_temp = self.next_temp.max(guard + 1);
        }
        let src = self.alloc_temp();
        let result = self.compile_expr_into(inner, src);
        self.next_temp = saved_temp;
        self.chain_guard = saved_guard;
        result?;
        self.chunk.emit(Op::Await { src, dst, promise });
        Ok(())
    }

    /// Guard emitted after an optional-chain base: skips the rest of the
    /// expression when the chain already short-circuited (ES2020 §13.3).
    /// Only the chain's own member spine consults the shared guard.
    pub(super) fn begin_chain_guard_skip(&mut self, base: &Expr) -> Option<u32> {
        if !expr_in_optional_chain(base) {
            return None;
        }
        let guard = self.chain_guard?;
        Some(self.chunk.emit(Op::JumpIfTrue {
            cond: guard,
            target: 0,
        }))
    }

    /// Closes a [`Self::begin_chain_guard_skip`] region, materialising the
    /// short-circuit result as `undefined` in `dst`.
    pub(super) fn end_chain_guard_skip(&mut self, skip: Option<u32>, dst: u16) {
        let Some(skip) = skip else { return };
        let jend = self.chunk.emit(Op::Jump(0));
        let abort_pc = self.chunk.code.len() as u32;
        self.chunk.patch_jump(skip, abort_pc);
        self.chunk.emit(Op::LoadUndef(dst));
        let end_pc = self.chunk.code.len() as u32;
        self.chunk.patch_jump(jend, end_pc);
    }
}

/// True when `expr` is the member spine of an optional chain, i.e. it ends in
/// `?.` access or call: only then does the shared chain guard describe it.
fn expr_in_optional_chain(expr: &Expr) -> bool {
    match expr {
        Expr::OptionalMember { .. } | Expr::OptionalIndex { .. } | Expr::OptionalCall { .. } => {
            true
        }
        Expr::Member { object, .. } | Expr::Index { object, .. } => expr_in_optional_chain(object),
        Expr::Call { callee, .. } => expr_in_optional_chain(callee),
        _ => false,
    }
}

/// Rewrites `Return(r)` inside `[start, end)` into `ResolvePromise(promise, r);
/// Return(promise)`, remapping every jump target (including `PushTry` catch
/// targets) to the expanded instruction stream.
fn rewrite_async_returns(chunk: &mut Chunk, start: u32, end: u32, promise: u16) {
    let old = std::mem::take(&mut chunk.code);
    let mut new_code = Vec::with_capacity(old.len() + 8);
    let mut map = vec![0u32; old.len() + 1];
    for (pc, op) in old.iter().enumerate() {
        map[pc] = new_code.len() as u32;
        if let Op::Return(value) = *op
            && pc as u32 >= start
            && (pc as u32) < end
        {
            new_code.push(Op::ResolvePromise { promise, value });
            new_code.push(Op::Return(promise));
        } else {
            new_code.push(*op);
        }
    }
    map[old.len()] = new_code.len() as u32;
    for op in &mut new_code {
        let target = match op {
            Op::Jump(target)
            | Op::JumpIfFalse { target, .. }
            | Op::JumpIfTrue { target, .. }
            | Op::JumpIfNullish { target, .. }
            | Op::JumpIfFalseImm { target, .. }
            | Op::PushTry {
                catch_pc: target, ..
            } => target,
            _ => continue,
        };
        *target = map[*target as usize];
    }
    chunk.code = new_code;
}
