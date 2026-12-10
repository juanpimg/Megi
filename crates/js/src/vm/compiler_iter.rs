//! `for...of` lowering over the iterator protocol (ECMA-262 §14.7.5.6).
//!
//! Split out of `compiler_stmt.rs` to respect the AGENTS.md §4 size cap.

use super::ast::{Expr, Stmt};
use super::bytecode::Op;
use super::compiler::{Compiler, LoopCtx};
use super::token::VmError;

impl<'a> Compiler<'a> {
    pub(super) fn compile_for_of(
        &mut self,
        var_name: &str,
        is_decl: bool,
        iterable: &Expr,
        body: &Stmt,
        is_await: bool,
    ) -> Result<(), VmError> {
        let src_reg = self.alloc_temp();
        self.compile_expr_into(iterable, src_reg)?;
        let iter_reg = self.alloc_temp();
        self.chunk.emit(Op::GetIterator {
            dst: iter_reg,
            src: src_reg,
        });
        let val_reg = self.alloc_temp();
        let done_reg = self.alloc_temp();
        let head_pc = self.chunk.code.len() as u32;
        self.chunk.emit(Op::IteratorNext {
            value: val_reg,
            done: done_reg,
            iter: iter_reg,
        });
        let jexit = self.chunk.emit(Op::JumpIfTrue {
            cond: done_reg,
            target: 0,
        });
        if is_await && let Some(promise) = self.async_promise {
            self.chunk.emit(Op::Await {
                src: val_reg,
                dst: val_reg,
                promise,
            });
        }
        if is_decl {
            self.def_ident(var_name, val_reg);
        } else {
            self.store_ident(var_name, val_reg);
        }
        self.loops.push(LoopCtx {
            break_jumps: Vec::new(),
            continue_jumps: Vec::new(),
            is_switch: false,
        });
        self.compile_stmt(body)?;
        let ctx = self.loops.pop().expect("pushed loop");
        for cjmp in ctx.continue_jumps {
            self.chunk.patch_jump(cjmp, head_pc);
        }
        self.chunk.emit(Op::Jump(head_pc));
        // `break` leaves the loop early, so the iterator must be closed
        // (`IteratorClose`, ECMA-262 §7.4.6). Normal completion is already
        // done and jumps straight past this stub.
        let close_pc = self.chunk.code.len() as u32;
        self.chunk.emit(Op::IteratorClose { iter: iter_reg });
        let end_pc = self.chunk.code.len() as u32;
        self.chunk.patch_jump(jexit, end_pc);
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, close_pc);
        }
        Ok(())
    }
}
