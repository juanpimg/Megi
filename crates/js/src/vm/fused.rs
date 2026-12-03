//! Peephole helpers for integer-literal operands.

use super::ast::{BinOp, Expr};
use super::bytecode::Op;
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
}

impl WithDstLhs for Op {
    fn with_dst_lhs(self, dst: u16, lhs: u16) -> Self {
        match self {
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
}
