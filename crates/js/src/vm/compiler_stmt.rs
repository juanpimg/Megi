//! Statement lowering (control flow, loops, try/catch) for the register bytecode compiler.

use super::ast::{Expr, Stmt};
use super::bytecode::Op;
use super::compiler::{Compiler, LoopCtx};
use super::fused::{WithDstLhs, fused_jump_if_false, integer_literal};
use super::token::VmError;

impl<'a> Compiler<'a> {
    pub(super) fn compile_stmt(&mut self, stmt: &Stmt) -> Result<(), VmError> {
        let saved = self.next_temp;
        match stmt {
            Stmt::Empty | Stmt::FuncDecl(_) => {}
            Stmt::VarDecl { name, init } => {
                let tmp = self.alloc_temp();
                if let Some(expr) = init {
                    self.compile_expr_into(expr, tmp)?;
                } else {
                    self.chunk.emit(Op::LoadUndef(tmp));
                }
                self.store_ident(name, tmp);
            }
            Stmt::Block(stmts) => {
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
            Stmt::For {
                init,
                cond,
                update,
                body,
            } => self.compile_for(init.as_deref(), cond.as_ref(), update.as_ref(), body)?,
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
                let loop_ctx = self.loops.last_mut().ok_or_else(|| VmError::Syntax {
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
        self.compile_stmt(then_branch)?;
        if let Some(else_stmt) = else_branch {
            let jend = self.chunk.emit(Op::Jump(0));
            let else_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jfalse, else_pc);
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
            for s in cbody {
                self.compile_stmt(s)?;
            }
        }
        let after_catch = self.chunk.code.len() as u32;
        self.chunk.patch_jump(skip_catch, after_catch);
        if let Some(fbody) = finally_body {
            for s in fbody {
                self.compile_stmt(s)?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod jump_fusion_tests {
    use super::*;
    use crate::vm::compiler::compile_program;
    use crate::vm::heap::Heap;
    use crate::vm::parser::parse_program;

    #[test]
    fn while_condition_with_integer_literal_emits_fused_jump() {
        let program = parse_program("var x = 0; while (x < 8) { x = x + 1; }", false).unwrap();
        let mut heap = Heap::new();
        let (chunk_id, _) = compile_program(&mut heap, 0, &program).unwrap();
        let code = &heap.chunk(chunk_id).unwrap().code;
        assert!(
            code.iter()
                .any(|op| matches!(op, Op::JumpIfFalseImm { val: 8, .. })),
            "expected a fused compare-and-jump: {code:?}"
        );
    }
}
