//! Optional-call lowering that keeps the reference's base as `this`.
//!
//! Split out of `compiler_expr.rs`, which is over the AGENTS.md §4 cap.

use super::ast::Expr;
use super::bytecode::Op;
use super::compiler::Compiler;
use super::token::VmError;

impl<'a> Compiler<'a> {
    /// Compiles `callee?.(args)` (ES2020 §13.3.9). The callee and its `this`
    /// base are evaluated once: `obj.m?.()` binds `obj`, `super.m?.()` binds the
    /// current `this`, and a bare callee binds undefined.
    pub(super) fn compile_optional_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        dst: u16,
    ) -> Result<(), VmError> {
        let callee_reg = self.alloc_temp();
        let this_reg = self.alloc_temp();
        match callee {
            Expr::Member { object, prop } => {
                self.compile_expr_into(object, this_reg)?;
                let key = self.heap.intern(prop);
                let ic = self.chunk.alloc_ic();
                self.chunk.emit(Op::GetProp {
                    dst: callee_reg,
                    obj: this_reg,
                    key,
                    ic,
                });
            }
            Expr::Index { object, index } => {
                let idx_reg = self.alloc_temp();
                self.compile_expr_into(object, this_reg)?;
                self.compile_expr_into(index, idx_reg)?;
                self.chunk.emit(Op::GetIndex {
                    dst: callee_reg,
                    obj: this_reg,
                    idx: idx_reg,
                });
            }
            Expr::OptionalMember { object, prop } => {
                self.compile_expr_into(object, this_reg)?;
                let key = self.heap.intern(prop);
                let ic = self.chunk.alloc_ic();
                let guard = Some(self.chain_guard_reg());
                self.chunk.emit(Op::OptionalGetProp {
                    dst: callee_reg,
                    obj: this_reg,
                    key,
                    ic,
                    guard,
                });
            }
            Expr::OptionalIndex { object, index } => {
                self.compile_expr_into(object, this_reg)?;
                // ES2020 §13.3.2: a nullish base short-circuits before
                // the index expression is evaluated.
                let skip = self.chunk.emit(Op::JumpIfNullish {
                    cond: this_reg,
                    target: 0,
                });
                let idx_reg = self.alloc_temp();
                self.compile_expr_into(index, idx_reg)?;
                let guard = Some(self.chain_guard_reg());
                self.chunk.emit(Op::OptionalGetIndex {
                    dst: callee_reg,
                    obj: this_reg,
                    idx: idx_reg,
                    guard,
                });
                let done = self.chunk.emit(Op::Jump(0));
                let land = self.chunk.code.len() as u32;
                self.chunk.patch_jump(skip, land);
                self.chunk.emit(Op::LoadUndef(callee_reg));
                let after = self.chunk.code.len() as u32;
                self.chunk.patch_jump(done, after);
            }
            Expr::SuperMember { prop } => {
                self.chunk.emit(Op::LoadThis(this_reg));
                let key = self.heap.intern(prop);
                self.chunk.emit(Op::SuperGet {
                    dst: callee_reg,
                    key,
                });
            }
            _ => {
                self.chunk.emit(Op::LoadUndef(this_reg));
                self.compile_expr_into(callee, callee_reg)?;
            }
        }
        // ES2020 §13.3.6: arguments are not evaluated when the callee is nullish.
        let skip = self.chunk.emit(Op::JumpIfNullish {
            cond: callee_reg,
            target: 0,
        });
        let arg_start = self.alloc_consecutive(args.len() as u16);
        for (i, arg) in args.iter().enumerate() {
            self.compile_expr_into(arg, arg_start + i as u16)?;
        }
        let end = self.chunk.code.len() as u32;
        self.chunk.patch_jump(skip, end);
        let guard = Some(self.chain_guard_reg());
        self.chunk.emit(Op::OptionalCall {
            dst,
            callee: callee_reg,
            this_reg,
            arg_start,
            arg_count: args.len() as u8,
            guard,
        });
        Ok(())
    }
}
