//! Statement lowering (control flow, loops, try/catch) for the register bytecode compiler.

use super::ast::{Expr, Stmt, SwitchCase};
use super::bytecode::Op;
use super::compiler::{Compiler, LoopCtx};
use super::fused::{WithDstLhs, fused_jump_if_false, integer_literal};
use super::token::VmError;

impl<'a> Compiler<'a> {
    pub(super) fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), VmError> {
        let saved = self.next_temp;
        match stmt {
            Stmt::Empty | Stmt::FuncDecl(_) => {}
            Stmt::ClassDecl {
                name,
                super_class,
                ctor,
                methods,
            } => self.compile_class(name, super_class.as_ref(), ctor.as_ref(), methods, None)?,
            Stmt::VarDecl { name, init } => {
                let tmp = self.alloc_temp();
                if let Some(expr) = init {
                    self.compile_expr_into(expr, tmp)?;
                } else {
                    self.chunk.emit(Op::LoadUndef(tmp));
                }
                self.def_ident(name, tmp);
            }
            Stmt::Block(stmts) => {
                // No hoisting here on purpose: braced-block function
                // declarations binding into the enclosing scope broke WPT
                // shadow-dom fixtures (the gap prelude's Blob stub uses
                // function expressions instead). Try/case bodies and
                // unbraced branches below do hoist.
                for s in stmts {
                    self.compile_stmt(s)?;
                }
            }
            Stmt::If {
                cond,
                then_branch,
                else_branch,
            } => self.compile_if(cond, then_branch, else_branch.as_deref())?,
            Stmt::While { cond, body } => self.compile_while(cond, body)?,
            Stmt::DoWhile { body, cond } => self.compile_do_while(body, cond)?,
            Stmt::Switch { disc, cases } => self.compile_switch(disc, cases)?,
            Stmt::For {
                init,
                cond,
                update,
                body,
            } => self.compile_for(init.as_deref(), cond.as_ref(), update.as_ref(), body)?,
            Stmt::ForIn {
                var_name,
                is_decl,
                object,
                body,
            } => self.compile_for_in(var_name, *is_decl, object, body)?,
            Stmt::ForOf {
                var_name,
                is_decl,
                iterable,
                body,
                is_await,
            } => self.compile_for_of(var_name, *is_decl, iterable, body, *is_await)?,
            Stmt::Return(expr) => {
                let reg = self.alloc_temp();
                if let Some(e) = expr {
                    self.compile_expr_into(e, reg)?;
                } else {
                    self.chunk.emit(Op::LoadUndef(reg));
                }
                self.chunk.emit(Op::Return(reg));
            }
            Stmt::Break => {
                let jmp = self.chunk.emit(Op::Jump(0));
                let loop_ctx = self.loops.last_mut().ok_or_else(|| VmError::Syntax {
                    message: "'break' outside loop".to_owned(),
                    offset: 0,
                })?;
                loop_ctx.break_jumps.push(jmp);
            }
            Stmt::Continue => {
                let jmp = self.chunk.emit(Op::Jump(0));
                let loop_ctx = self
                    .loops
                    .iter_mut()
                    .rev()
                    .find(|ctx| !ctx.is_switch)
                    .ok_or_else(|| VmError::Syntax {
                        message: "'continue' outside loop".to_owned(),
                        offset: 0,
                    })?;
                loop_ctx.continue_jumps.push(jmp);
            }
            Stmt::Throw(expr) => {
                let reg = self.alloc_temp();
                self.compile_expr_into(expr, reg)?;
                self.chunk.emit(Op::Throw(reg));
            }
            Stmt::Try {
                body,
                catch_param,
                catch_body,
                finally_body,
            } => self.compile_try(
                body,
                catch_param.as_deref(),
                catch_body.as_deref(),
                finally_body.as_deref(),
            )?,
            Stmt::Expr(expr) => {
                let tmp = self.alloc_temp();
                self.compile_expr_into(expr, tmp)?;
            }
        }
        self.next_temp = saved;
        Ok(())
    }

    fn compile_if(
        &mut self,
        cond: &Expr,
        then_branch: &Stmt,
        else_branch: Option<&Stmt>,
    ) -> Result<(), VmError> {
        let cond_reg = self.alloc_temp();
        self.compile_expr_into(cond, cond_reg)?;
        let jfalse = self.chunk.emit(Op::JumpIfFalse {
            cond: cond_reg,
            target: 0,
        });
        self.next_temp = cond_reg;
        // Unbraced function declaration as a branch body (Annex B sloppy
        // scripts): define it when the branch executes.
        if matches!(then_branch, Stmt::FuncDecl(_)) {
            self.hoist_functions(std::slice::from_ref(then_branch))?;
        }
        self.compile_stmt(then_branch)?;
        if let Some(else_stmt) = else_branch {
            let jend = self.chunk.emit(Op::Jump(0));
            let else_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jfalse, else_pc);
            if matches!(else_stmt, Stmt::FuncDecl(_)) {
                self.hoist_functions(std::slice::from_ref(else_stmt))?;
            }
            self.compile_stmt(else_stmt)?;
            let end_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jend, end_pc);
        } else {
            let end_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jfalse, end_pc);
        }
        Ok(())
    }

    /// Emits a loop condition ending in an integer literal as a single
    /// compare-and-jump op, returning its patchable PC when possible.
    fn compile_loop_condition(&mut self, cond: &Expr) -> Result<Option<u32>, VmError> {
        if let Expr::Binary { op, lhs, rhs } = cond
            && let Some(val) = integer_literal(rhs)
            && let Some(op) = fused_jump_if_false(*op, val)
        {
            let lhs_reg = self.alloc_temp();
            self.compile_expr_into(lhs, lhs_reg)?;
            let pc = self.chunk.emit(op.with_dst_lhs(0, lhs_reg));
            self.next_temp = lhs_reg;
            return Ok(Some(pc));
        }
        Ok(None)
    }

    fn compile_while(&mut self, cond: &Expr, body: &Stmt) -> Result<(), VmError> {
        let head_pc = self.chunk.code.len() as u32;
        let jexit = if let Some(pc) = self.compile_loop_condition(cond)? {
            pc
        } else {
            let cond_reg = self.alloc_temp();
            self.compile_expr_into(cond, cond_reg)?;
            let pc = self.chunk.emit(Op::JumpIfFalse {
                cond: cond_reg,
                target: 0,
            });
            self.next_temp = cond_reg;
            pc
        };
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
        let end_pc = self.chunk.code.len() as u32;
        self.chunk.patch_jump(jexit, end_pc);
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, end_pc);
        }
        Ok(())
    }

    fn compile_for(
        &mut self,
        init: Option<&Stmt>,
        cond: Option<&Expr>,
        update: Option<&Expr>,
        body: &Stmt,
    ) -> Result<(), VmError> {
        if let Some(init_stmt) = init {
            self.compile_stmt(init_stmt)?;
        }
        let head_pc = self.chunk.code.len() as u32;
        let mut jexit = None;
        if let Some(c) = cond {
            jexit = Some(if let Some(pc) = self.compile_loop_condition(c)? {
                pc
            } else {
                let cond_reg = self.alloc_temp();
                self.compile_expr_into(c, cond_reg)?;
                let pc = self.chunk.emit(Op::JumpIfFalse {
                    cond: cond_reg,
                    target: 0,
                });
                self.next_temp = cond_reg;
                pc
            });
        }
        self.loops.push(LoopCtx {
            break_jumps: Vec::new(),
            continue_jumps: Vec::new(),
            is_switch: false,
        });
        self.compile_stmt(body)?;
        let ctx = self.loops.pop().expect("pushed loop");
        let cont_pc = self.chunk.code.len() as u32;
        for cjmp in ctx.continue_jumps {
            self.chunk.patch_jump(cjmp, cont_pc);
        }
        if let Some(upd) = update {
            let tmp = self.alloc_temp();
            self.compile_expr_into(upd, tmp)?;
            self.next_temp = tmp;
        }
        self.chunk.emit(Op::Jump(head_pc));
        let end_pc = self.chunk.code.len() as u32;
        if let Some(je) = jexit {
            self.chunk.patch_jump(je, end_pc);
        }
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, end_pc);
        }
        Ok(())
    }

    fn compile_do_while(&mut self, body: &Stmt, cond: &Expr) -> Result<(), VmError> {
        let head_pc = self.chunk.code.len() as u32;
        self.loops.push(LoopCtx {
            break_jumps: Vec::new(),
            continue_jumps: Vec::new(),
            is_switch: false,
        });
        self.compile_stmt(body)?;
        let ctx = self.loops.pop().expect("pushed loop");
        let cond_pc = self.chunk.code.len() as u32;
        for cjmp in ctx.continue_jumps {
            self.chunk.patch_jump(cjmp, cond_pc);
        }
        let cond_reg = self.alloc_temp();
        self.compile_expr_into(cond, cond_reg)?;
        self.chunk.emit(Op::JumpIfTrue {
            cond: cond_reg,
            target: head_pc,
        });
        let end_pc = self.chunk.code.len() as u32;
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, end_pc);
        }
        Ok(())
    }

    fn compile_switch(&mut self, disc: &Expr, cases: &[SwitchCase]) -> Result<(), VmError> {
        let disc_reg = self.alloc_temp();
        self.compile_expr_into(disc, disc_reg)?;
        let mut test_jumps = Vec::new();
        let mut default_idx = None;
        for (i, case) in cases.iter().enumerate() {
            if let Some(test_expr) = &case.test {
                let rhs = self.alloc_temp();
                let cmp = self.alloc_temp();
                self.compile_expr_into(test_expr, rhs)?;
                self.chunk.emit(Op::StrictEq {
                    dst: cmp,
                    lhs: disc_reg,
                    rhs,
                });
                let jmp = self.chunk.emit(Op::JumpIfTrue {
                    cond: cmp,
                    target: 0,
                });
                self.next_temp = disc_reg + 1;
                test_jumps.push((i, jmp));
            } else {
                default_idx = Some(i);
            }
        }
        let default_jmp = self.chunk.emit(Op::Jump(0));
        self.next_temp = disc_reg;
        self.loops.push(LoopCtx {
            break_jumps: Vec::new(),
            continue_jumps: Vec::new(),
            is_switch: true,
        });
        let mut case_pcs = Vec::with_capacity(cases.len());
        for case in cases {
            case_pcs.push(self.chunk.code.len() as u32);
            self.hoist_functions(&case.body)?;
            for s in &case.body {
                self.compile_stmt(s)?;
            }
        }
        let ctx = self.loops.pop().expect("pushed switch");
        let end_pc = self.chunk.code.len() as u32;
        for (i, jmp) in test_jumps {
            self.chunk.patch_jump(jmp, case_pcs[i]);
        }
        self.chunk
            .patch_jump(default_jmp, default_idx.map_or(end_pc, |i| case_pcs[i]));
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, end_pc);
        }
        Ok(())
    }

    fn compile_for_in(
        &mut self,
        var_name: &str,
        is_decl: bool,
        object: &Expr,
        body: &Stmt,
    ) -> Result<(), VmError> {
        let obj_reg = self.alloc_temp();
        self.compile_expr_into(object, obj_reg)?;
        let list_reg = self.alloc_temp();
        self.chunk.emit(Op::Keys {
            dst: list_reg,
            obj: obj_reg,
        });
        self.compile_indexed_loop(var_name, is_decl, list_reg, body)
    }

    fn compile_indexed_loop(
        &mut self,
        var_name: &str,
        is_decl: bool,
        list_reg: u16,
        body: &Stmt,
    ) -> Result<(), VmError> {
        let idx_reg = self.alloc_temp();
        let len_reg = self.alloc_temp();
        let cond_reg = self.alloc_temp();
        let one_reg = self.alloc_temp();
        let val_reg = self.alloc_temp();
        self.chunk.emit(Op::LoadInt {
            dst: idx_reg,
            val: 0,
        });
        self.chunk.emit(Op::LoadInt {
            dst: one_reg,
            val: 1,
        });
        let len_key = self.heap.intern("length");
        let len_ic = self.chunk.alloc_ic();
        self.chunk.emit(Op::GetProp {
            dst: len_reg,
            obj: list_reg,
            key: len_key,
            ic: len_ic,
        });
        let head_pc = self.chunk.code.len() as u32;
        self.chunk.emit(Op::Lt {
            dst: cond_reg,
            lhs: idx_reg,
            rhs: len_reg,
        });
        let jexit = self.chunk.emit(Op::JumpIfFalse {
            cond: cond_reg,
            target: 0,
        });
        self.chunk.emit(Op::GetIndex {
            dst: val_reg,
            obj: list_reg,
            idx: idx_reg,
        });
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
        let step_pc = self.chunk.code.len() as u32;
        for cjmp in ctx.continue_jumps {
            self.chunk.patch_jump(cjmp, step_pc);
        }
        self.chunk.emit(Op::Add {
            dst: idx_reg,
            lhs: idx_reg,
            rhs: one_reg,
        });
        self.chunk.emit(Op::Jump(head_pc));
        let pop_pc = self.chunk.code.len() as u32;
        if per_iteration {
            self.chunk.emit(Op::PopEnv);
        }
        let end_pc = self.chunk.code.len() as u32;
        let exit_pc = if per_iteration { pop_pc } else { end_pc };
        self.chunk.patch_jump(jexit, exit_pc);
        for bjmp in ctx.break_jumps {
            self.chunk.patch_jump(bjmp, exit_pc);
        }
        Ok(())
    }

    fn compile_try(
        &mut self,
        body: &[Stmt],
        catch_param: Option<&str>,
        catch_body: Option<&[Stmt]>,
        finally_body: Option<&[Stmt]>,
    ) -> Result<(), VmError> {
        let catch_reg = self.alloc_temp();
        let push_pc = self.chunk.emit(Op::PushTry {
            catch_pc: 0,
            catch_reg,
        });
        self.hoist_functions(body)?;
        for s in body {
            self.compile_stmt(s)?;
        }
        self.chunk.emit(Op::PopTry);
        let skip_catch = self.chunk.emit(Op::Jump(0));

        let catch_pc = self.chunk.code.len() as u32;
        if let Op::PushTry { catch_pc: cp, .. } = &mut self.chunk.code[push_pc as usize] {
            *cp = catch_pc;
        }
        if let Some(cbody) = catch_body {
            if let Some(param) = catch_param {
                self.store_ident(param, catch_reg);
            }
            self.hoist_functions(cbody)?;
            for s in cbody {
                self.compile_stmt(s)?;
            }
        }
        let after_catch = self.chunk.code.len() as u32;
        self.chunk.patch_jump(skip_catch, after_catch);
        if let Some(fbody) = finally_body {
            self.hoist_functions(fbody)?;
            for s in fbody {
                self.compile_stmt(s)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "compiler_stmt_tests.rs"]
mod jump_fusion_tests;
