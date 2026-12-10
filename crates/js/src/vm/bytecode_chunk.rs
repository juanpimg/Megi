//! Compiled bytecode chunks and inline-cache entries for the VM.

use super::bytecode::{Op, UNINIT_SHAPE};
use super::value::{ShapeId, Value};

/// Monomorphic inline cache entry for `GetProp` / `SetProp`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InlineCache {
    pub shape: ShapeId,
    pub slot: u32,
}

impl Default for InlineCache {
    fn default() -> Self {
        Self {
            shape: UNINIT_SHAPE,
            slot: 0,
        }
    }
}

/// Compiled bytecode chunk with constant pool and inline cache vector.
#[derive(Debug, Default)]
pub struct Chunk {
    pub code: Vec<Op>,
    pub constants: Vec<Value>,
    pub ic_slots: Vec<InlineCache>,
    pub num_regs: u16,
}

impl Chunk {
    /// Appends an opcode and returns its PC index.
    pub fn emit(&mut self, op: Op) -> u32 {
        let pc = self.code.len() as u32;
        self.code.push(op);
        pc
    }

    /// Adds or reuses a constant in the constant pool.
    pub fn add_const(&mut self, val: Value) -> u16 {
        if let Some(pos) = self.constants.iter().position(|c| c == &val) {
            return pos as u16;
        }
        let idx = self.constants.len() as u16;
        self.constants.push(val);
        idx
    }

    /// Allocates a new inline cache slot index.
    pub fn alloc_ic(&mut self) -> u16 {
        let idx = self.ic_slots.len() as u16;
        self.ic_slots.push(InlineCache::default());
        idx
    }

    /// Patches a jump instruction at `pc` to jump to `target`.
    pub fn patch_jump(&mut self, pc: u32, target: u32) {
        match &mut self.code[pc as usize] {
            Op::Jump(dst) => *dst = target,
            Op::JumpIfFalseImm { target: dst, .. } => *dst = target,
            Op::JumpIfFalse { target: dst, .. }
            | Op::JumpIfTrue { target: dst, .. }
            | Op::JumpIfNullish { target: dst, .. } => *dst = target,
            _ => {}
        }
    }
}
