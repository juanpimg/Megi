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
        // ECMA-262 §14.7.5.6 CreatePerIterationEnvironment: when the body
        // creates closures, each iteration binds a declared loop variable in
        // a fresh environment so closures capture their own iteration. At
        // top level (never env mode) the binding is written with DefLex
        // directly into the pushed environment.
        let per_iteration = is_decl
            && (self.uses_env
                || super::compiler_es6::stmts_have_nested_func(std::slice::from_ref(body)));
        if is_decl {
            if per_iteration {
                self.chunk.emit(Op::PushEnv);
                if self.uses_env {
                    self.def_ident(var_name, val_reg);
                } else {
                    let name_id = self.heap.intern(var_name);
                    self.chunk.emit(Op::DefLex {
                        name: name_id,
                        src: val_reg,
                    });
                }
            } else {
                self.def_ident(var_name, val_reg);
            }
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
        let pop_pc = self.chunk.code.len() as u32;
        if per_iteration {
            self.chunk.emit(Op::PopEnv);
        }
        let end_pc = self.chunk.code.len() as u32;
        self.chunk
            .patch_jump(jexit, if per_iteration { pop_pc } else { end_pc });
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, close_pc);
        }
        Ok(())
    }
}
