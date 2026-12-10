//! Assignment, call and conditional lowering for the bytecode compiler.
//! Split from `compiler_expr` for the per-file size cap.

use super::ast::{AssignOp, AssignTarget, BinOp, Expr, LogicalOp};
use super::bytecode::Op;
use super::compiler::Compiler;
use super::fused::{WithDstLhs, integer_literal, local_assign_op, local_local_op};
use super::token::VmError;

impl<'a> Compiler<'a> {
    pub(super) fn compile_logical(
        &mut self,
        op: LogicalOp,
        lhs: &Expr,
        rhs: &Expr,
        dst: u16,
    ) -> Result<(), VmError> {
        self.compile_strict_ref(lhs, dst)?;
        let jskip = match op {
            LogicalOp::And => self.chunk.emit(Op::JumpIfFalse {
                cond: dst,
                target: 0,
            }),
            LogicalOp::Or => self.chunk.emit(Op::JumpIfTrue {
                cond: dst,
                target: 0,
            }),
            LogicalOp::Nullish => self.chunk.emit(Op::JumpIfNullish {
                cond: dst,
                target: 0,
            }),
        };
        if matches!(op, LogicalOp::Nullish) {
            let jmp_rhs = self.chunk.emit(Op::Jump(0));
            let rhs_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jskip, rhs_pc);
            self.compile_strict_ref(rhs, dst)?;
            let end_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jmp_rhs, end_pc);
        } else {
            self.compile_strict_ref(rhs, dst)?;
            let end_pc = self.chunk.code.len() as u32;
            self.chunk.patch_jump(jskip, end_pc);
        }
        Ok(())
    }

    pub(super) fn compile_conditional(
        &mut self,
        cond: &Expr,
        then_expr: &Expr,
        else_expr: &Expr,
        dst: u16,
    ) -> Result<(), VmError> {
        let creg = self.alloc_temp();
        self.compile_strict_ref(cond, creg)?;
        let jfalse = self.chunk.emit(Op::JumpIfFalse {
            cond: creg,
            target: 0,
        });
        self.compile_strict_ref(then_expr, dst)?;
        let jend = self.chunk.emit(Op::Jump(0));
        let else_pc = self.chunk.code.len() as u32;
        self.chunk.patch_jump(jfalse, else_pc);
        self.compile_strict_ref(else_expr, dst)?;
        let end_pc = self.chunk.code.len() as u32;
        self.chunk.patch_jump(jend, end_pc);
        Ok(())
    }

    pub(super) fn compile_assign(
        &mut self,
        target: &AssignTarget,
        op: AssignOp,
        value: &Expr,
        dst: u16,
    ) -> Result<(), VmError> {
        // `t = t + i`: both operands are locals, so no Move/StoreLocal is needed.
        if op == AssignOp::Assign
            && let AssignTarget::Ident(name) = target
            && let Expr::Binary { op: bin, lhs, rhs } = value
            && let Expr::Ident(lhs_name) = lhs.as_ref()
            && lhs_name == name
            && let Expr::Ident(rhs_name) = rhs.as_ref()
            && let Some(slot) = self.local_slot(name)
            && let Some(rhs_slot) = self.local_slot(rhs_name)
            && let Some(placeholder) = local_local_op(*bin)
        {
            self.chunk
                .emit(placeholder.with_local_local(slot, dst, slot, rhs_slot));
            return Ok(());
        }
        // `i = i + 1` is the hot loop-increment shape; treat it as `i += 1`.
        if op == AssignOp::Assign
            && let AssignTarget::Ident(name) = target
            && let Expr::Binary { op: bin, lhs, rhs } = value
            && let Expr::Ident(lhs_name) = lhs.as_ref()
            && lhs_name == name
            && let Some(val) = integer_literal(rhs)
            && let Some(slot) = self.local_slot(name)
            && let Some(assign_op) = match bin {
                BinOp::Add => Some(AssignOp::AddAssign),
                BinOp::Sub => Some(AssignOp::SubAssign),
                BinOp::Mul => Some(AssignOp::MulAssign),
                _ => None,
            }
            && let Some(placeholder) = local_assign_op(assign_op, val)
        {
            self.chunk.emit(placeholder.with_slot_dst(slot, dst));
            return Ok(());
        }
        if op == AssignOp::Assign {
            self.compile_expr_into(value, dst)?;
            self.write_target(target, dst)?;
            return Ok(());
        }
        if let AssignTarget::Ident(name) = target
            && let Some(val) = integer_literal(value)
            && let Some(slot) = self.local_slot(name)
            && let Some(placeholder) = local_assign_op(op, val)
        {
            self.chunk.emit(placeholder.with_slot_dst(slot, dst));
            return Ok(());
        }
        let cur = self.alloc_temp();
        let rhs = self.alloc_temp();
        self.read_target(target, cur)?;
        self.compile_expr_into(value, rhs)?;
        let compound = match op {
            AssignOp::AddAssign => Op::Add { dst, lhs: cur, rhs },
            AssignOp::SubAssign => Op::Sub { dst, lhs: cur, rhs },
            AssignOp::MulAssign => Op::Mul { dst, lhs: cur, rhs },
            AssignOp::DivAssign => Op::Div { dst, lhs: cur, rhs },
            AssignOp::ModAssign => Op::Mod { dst, lhs: cur, rhs },
            AssignOp::BitOrAssign => Op::BitOr { dst, lhs: cur, rhs },
            AssignOp::BitAndAssign => Op::BitAnd { dst, lhs: cur, rhs },
            AssignOp::BitXorAssign => Op::BitXor { dst, lhs: cur, rhs },
            AssignOp::Assign => unreachable!(),
        };
        self.chunk.emit(compound);
        self.write_target(target, dst)
    }

    pub(super) fn compile_update(
        &mut self,
        target: &AssignTarget,
        increment: bool,
        prefix: bool,
        dst: u16,
    ) -> Result<(), VmError> {
        let cur = self.alloc_temp();
        let next = self.alloc_temp();
        self.read_target(target, cur)?;
        let op = if increment {
            Op::AddImm {
                dst: next,
                lhs: cur,
                val: 1,
            }
        } else {
            Op::SubImm {
                dst: next,
                lhs: cur,
                val: 1,
            }
        };
        self.chunk.emit(op);
        self.write_target(target, next)?;
        self.chunk.emit(Op::Move {
            dst,
            src: if prefix { next } else { cur },
        });
        Ok(())
    }

    pub(super) fn read_target(&mut self, target: &AssignTarget, dst: u16) -> Result<(), VmError> {
        match target {
            AssignTarget::Ident(name) => self.load_ident_into(name, dst),
            AssignTarget::Member { object, prop } => {
                let obj = self.alloc_temp();
                self.compile_expr_into(object, obj)?;
                let key = self.heap.intern(prop);
                let ic = self.chunk.alloc_ic();
                self.chunk.emit(Op::GetProp { dst, obj, key, ic });
            }
            AssignTarget::Index { object, index } => {
                let obj = self.alloc_temp();
                let idx = self.alloc_temp();
                self.compile_expr_into(object, obj)?;
                self.compile_expr_into(index, idx)?;
                self.chunk.emit(Op::GetIndex { dst, obj, idx });
            }
        }
        Ok(())
    }

    pub(super) fn write_target(&mut self, target: &AssignTarget, src: u16) -> Result<(), VmError> {
        match target {
            AssignTarget::Ident(name) => self.store_ident(name, src),
            AssignTarget::Member { object, prop } => {
                let obj = self.alloc_temp();
                self.compile_expr_into(object, obj)?;
                let key = self.heap.intern(prop);
                let ic = self.chunk.alloc_ic();
                self.chunk.emit(Op::SetProp {
                    obj,
                    key,
                    val: src,
                    ic,
                });
            }
            AssignTarget::Index { object, index } => {
                let obj = self.alloc_temp();
                let idx = self.alloc_temp();
                self.compile_expr_into(object, obj)?;
                self.compile_expr_into(index, idx)?;
                self.chunk.emit(Op::SetIndex { obj, idx, val: src });
            }
        }
        Ok(())
    }

    pub(super) fn compile_call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        dst: u16,
    ) -> Result<(), VmError> {
        let callee_reg = self.alloc_temp();
        let this_reg = self.alloc_temp();
        if let Expr::Member { object, prop } = callee {
            self.compile_expr_into(object, this_reg)?;
            let key = self.heap.intern(prop);
            let ic = self.chunk.alloc_ic();
            self.chunk.emit(Op::GetProp {
                dst: callee_reg,
                obj: this_reg,
                key,
                ic,
            });
        } else if let Expr::OptionalMember { object, prop } = callee {
            // ES2020 §13.3.9: the reference base is the `this` value even
            // when the member access itself is optional (`a?.b()`).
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
        } else if let Expr::OptionalIndex { object, index } = callee {
            let idx_reg = self.alloc_temp();
            self.compile_expr_into(object, this_reg)?;
            self.compile_expr_into(index, idx_reg)?;
            let guard = Some(self.chain_guard_reg());
            self.chunk.emit(Op::OptionalGetIndex {
                dst: callee_reg,
                obj: this_reg,
                idx: idx_reg,
                guard,
            });
        } else if let Expr::SuperMember { prop } = callee {
            self.chunk.emit(Op::LoadThis(this_reg));
            let key = self.heap.intern(prop);
            self.chunk.emit(Op::SuperGet {
                dst: callee_reg,
                key,
            });
        } else {
            self.chunk.emit(Op::LoadUndef(this_reg));
            self.compile_expr_into(callee, callee_reg)?;
        }
        let arg_count = args.len() as u16;
        let arg_start = self.alloc_consecutive(arg_count);
        // ES2020 §13.3.9: once an optional chain aborts, the rest of the
        // chain -- including argument evaluation -- is skipped.
        let skip = self.chain_guard.map(|guard| {
            self.chunk.emit(Op::JumpIfTrue {
                cond: guard,
                target: 0,
            })
        });
        for (i, arg) in args.iter().enumerate() {
            self.compile_expr_into(arg, arg_start + i as u16)?;
        }
        let call_pc = if let Some(guard) = self.chain_guard {
            self.chunk.emit(Op::GuardedCall {
                dst,
                callee: callee_reg,
                this_reg,
                arg_start,
                arg_count: arg_count as u8,
                guard,
            })
        } else {
            self.chunk.emit(Op::Call {
                dst,
                callee: callee_reg,
                this_reg,
                arg_start,
                arg_count: arg_count as u8,
            })
        };
        if let Some(skip) = skip {
            self.chunk.patch_jump(skip, call_pc);
        }
        Ok(())
    }
    /// Member bases resolve strictly; bare `typeof x` stays lenient (§12.5.6).
    pub(super) fn compile_object_base(&mut self, object: &Expr, dst: u16) -> Result<(), VmError> {
        if let Expr::Ident(name) = object {
            let sid = self.heap.intern(name);
            let is_arguments = sid == self.heap.intern("arguments");
            if !self.top_level
                && (!self.uses_env || (is_arguments && !self.arguments_rebound))
                && let Some(&register) = self.locals.get(&sid)
            {
                if register != dst {
                    self.chunk.emit(Op::Move { dst, src: register });
                }
                return Ok(());
            }
            self.chunk.emit(Op::GetGlobalStrict { dst, name: sid });
            Ok(())
        } else {
            self.compile_expr_into(object, dst)
        }
    }
}
