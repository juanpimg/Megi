//! Peephole helpers for integer-literal operands.

use super::ast::{AssignOp, BinOp, Expr};
use super::bytecode::{ImmCmp, Op};
use super::value::Value;

/// Integer literal right operands avoid a `LoadInt` plus a temporary register.
pub(super) fn integer_literal(expr: &Expr) -> Option<i32> {
    match expr {
        Expr::Number(n) => match Value::from_f64(*n) {
            Value::Int(i) => Some(i),
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn fused_op(op: BinOp, val: i32) -> Option<Op> {
    Some(match op {
        BinOp::Add => Op::AddImm {
            dst: 0,
            lhs: 0,
            val,
        },
        BinOp::Sub => Op::SubImm {
            dst: 0,
            lhs: 0,
            val,
        },
        BinOp::Mul => Op::MulImm {
            dst: 0,
            lhs: 0,
            val,
        },
        BinOp::Lt => Op::LtImm {
            dst: 0,
            lhs: 0,
            val,
        },
        BinOp::Le => Op::LeImm {
            dst: 0,
            lhs: 0,
            val,
        },
        BinOp::Gt => Op::GtImm {
            dst: 0,
            lhs: 0,
            val,
        },
        BinOp::Ge => Op::GeImm {
            dst: 0,
            lhs: 0,
            val,
        },
        _ => return None,
    })
}

pub(super) trait WithDstLhs {
    fn with_dst_lhs(self, dst: u16, lhs: u16) -> Self;
    fn with_slot_dst(self, slot: u16, dst: u16) -> Self;
    fn with_local_local(self, slot: u16, dst: u16, lhs: u16, rhs: u16) -> Self;
}

impl WithDstLhs for Op {
    fn with_dst_lhs(self, dst: u16, lhs: u16) -> Self {
        match self {
            Op::JumpIfFalseImm { val, cmp, .. } => Op::JumpIfFalseImm {
                lhs,
                val,
                cmp,
                target: 0,
            },
            Op::AddImm { val, .. } => Op::AddImm { dst, lhs, val },
            Op::SubImm { val, .. } => Op::SubImm { dst, lhs, val },
            Op::MulImm { val, .. } => Op::MulImm { dst, lhs, val },
            Op::LtImm { val, .. } => Op::LtImm { dst, lhs, val },
            Op::LeImm { val, .. } => Op::LeImm { dst, lhs, val },
            Op::GtImm { val, .. } => Op::GtImm { dst, lhs, val },
            Op::GeImm { val, .. } => Op::GeImm { dst, lhs, val },
            other => other,
        }
    }

    fn with_local_local(self, slot: u16, dst: u16, lhs: u16, rhs: u16) -> Self {
        match self {
            Op::AddLocalLocal { .. } => Op::AddLocalLocal {
                slot,
                dst,
                lhs,
                rhs,
            },
            Op::SubLocalLocal { .. } => Op::SubLocalLocal {
                slot,
                dst,
                lhs,
                rhs,
            },
            Op::MulLocalLocal { .. } => Op::MulLocalLocal {
                slot,
                dst,
                lhs,
                rhs,
            },
            other => other,
        }
    }

    fn with_slot_dst(self, slot: u16, dst: u16) -> Self {
        match self {
            Op::AddLocalImm { val, .. } => Op::AddLocalImm { slot, dst, val },
            Op::SubLocalImm { val, .. } => Op::SubLocalImm { slot, dst, val },
            Op::MulLocalImm { val, .. } => Op::MulLocalImm { slot, dst, val },
            other => other,
        }
    }
}

/// Fuses a loop condition like `i < 8` into one compare-and-jump opcode.
pub(super) fn fused_jump_if_false(op: BinOp, val: i32) -> Option<Op> {
    let cmp = match op {
        BinOp::Lt => ImmCmp::Lt,
        BinOp::Le => ImmCmp::Le,
        BinOp::Gt => ImmCmp::Gt,
        BinOp::Ge => ImmCmp::Ge,
        _ => return None,
    };
    Some(Op::JumpIfFalseImm {
        lhs: 0,
        val,
        cmp,
        target: 0,
    })
}

/// Compound assignment to a local slot with an integer literal right operand.
pub(super) fn local_assign_op(op: AssignOp, val: i32) -> Option<Op> {
    Some(match op {
        AssignOp::AddAssign => Op::AddLocalImm {
            slot: 0,
            dst: 0,
            val,
        },
        AssignOp::SubAssign => Op::SubLocalImm {
            slot: 0,
            dst: 0,
            val,
        },
        AssignOp::MulAssign => Op::MulLocalImm {
            slot: 0,
            dst: 0,
            val,
        },
        _ => return None,
    })
}

/// Fuses `local = local <op> local` into one arithmetic opcode.
pub(super) fn local_local_op(op: BinOp) -> Option<Op> {
    Some(match op {
        BinOp::Add => Op::AddLocalLocal {
            slot: 0,
            dst: 0,
            lhs: 0,
            rhs: 0,
        },
        BinOp::Sub => Op::SubLocalLocal {
            slot: 0,
            dst: 0,
            lhs: 0,
            rhs: 0,
        },
        BinOp::Mul => Op::MulLocalLocal {
            slot: 0,
            dst: 0,
            lhs: 0,
            rhs: 0,
        },
        _ => return None,
    })
}
