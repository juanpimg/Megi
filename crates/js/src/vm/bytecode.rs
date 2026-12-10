//! Register-based bytecode instructions and polymorphic-ready inline caches.

use super::value::{FuncId, ShapeId, StrId, Value};

/// Sentinel value indicating an empty inline cache entry.
pub const UNINIT_SHAPE: ShapeId = ShapeId(u32::MAX);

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

/// Comparison kind for a fused compare-and-jump instruction.
#[derive(Clone, Copy, Debug)]
pub enum ImmCmp {
    Lt,
    Le,
    Gt,
    Ge,
}

/// Register-based bytecode instruction.
#[derive(Clone, Copy, Debug)]
pub enum Op {
    LoadConst {
        dst: u16,
        idx: u16,
    },
    LoadInt {
        dst: u16,
        val: i32,
    },
    /// Fused `lhs + immediate`; emitted for integer literal right operands.
    AddImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    SubImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    MulImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    /// Fused `local += immediate`; writes the new value to both `slot` and `dst`.
    AddLocalImm {
        slot: u16,
        dst: u16,
        val: i32,
    },
    SubLocalImm {
        slot: u16,
        dst: u16,
        val: i32,
    },
    MulLocalImm {
        slot: u16,
        dst: u16,
        val: i32,
    },
    /// Fused `local = local <op> local`; reads both operands from local slots.
    AddLocalLocal {
        slot: u16,
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    SubLocalLocal {
        slot: u16,
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    MulLocalLocal {
        slot: u16,
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    LtImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    LeImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    GtImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    GeImm {
        dst: u16,
        lhs: u16,
        val: i32,
    },
    LoadUndef(u16),
    LoadNull(u16),
    LoadBool {
        dst: u16,
        val: bool,
    },
    Move {
        dst: u16,
        src: u16,
    },
    LoadThis(u16),
    /// `new.target` of the current call (undefined outside constructors).
    LoadNewTarget(u16),

    GetGlobal {
        dst: u16,
        name: StrId,
    },
    /// GetGlobal that throws ReferenceError when the binding is absent (§6.2.3).
    GetGlobalStrict {
        dst: u16,
        name: StrId,
    },
    SetGlobal {
        name: StrId,
        src: u16,
    },

    Add {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Sub {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Mul {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Div {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Mod {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Pow {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    BitAnd {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    BitOr {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    BitXor {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Shl {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Shr {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Ushr {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },

    Eq {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    StrictEq {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Ne {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    StrictNe {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Lt {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Le {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Gt {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    Ge {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },

    Neg {
        dst: u16,
        src: u16,
    },
    Pos {
        dst: u16,
        src: u16,
    },
    Not {
        dst: u16,
        src: u16,
    },
    BitNot {
        dst: u16,
        src: u16,
    },
    TypeOf {
        dst: u16,
        src: u16,
    },

    /// Evaluate `lhs <cmp> val` and jump when the result is false.
    JumpIfFalseImm {
        lhs: u16,
        val: i32,
        cmp: ImmCmp,
        target: u32,
    },
    Jump(u32),
    JumpIfFalse {
        cond: u16,
        target: u32,
    },
    JumpIfTrue {
        cond: u16,
        target: u32,
    },
    JumpIfNullish {
        cond: u16,
        target: u32,
    },

    Call {
        dst: u16,
        callee: u16,
        this_reg: u16,
        arg_start: u16,
        arg_count: u8,
    },
    Return(u16),
    /// Allocates the pending promise an async function returns (ES2017 §25.7).
    CreateAsyncPromise {
        dst: u16,
    },
    /// Fulfils `promise` with `value`, adopting a returned promise (§25.6.1.3).
    ResolvePromise {
        promise: u16,
        value: u16,
    },
    /// Rejects `promise` with `value`.
    RejectPromise {
        promise: u16,
        value: u16,
    },
    /// Suspends the async frame until `src` settles, then writes the awaited
    /// value to `dst` and resumes through the microtask queue (§25.7.5.3).
    Await {
        src: u16,
        dst: u16,
        promise: u16,
    },

    NewObject(u16),
    NewArray {
        dst: u16,
        start: u16,
        count: u16,
    },
    /// Appends every element of `src` to the array in `dst` (array spread).
    SpreadArray {
        dst: u16,
        src: u16,
    },
    /// Optional chain: short-circuit to undefined on a nullish base.
    OptionalGetProp {
        dst: u16,
        obj: u16,
        key: StrId,
        ic: u16,
        /// Set to true when an enclosing optional chain short-circuits.
        guard: Option<u16>,
    },
    OptionalGetIndex {
        dst: u16,
        obj: u16,
        idx: u16,
        guard: Option<u16>,
    },
    OptionalCall {
        dst: u16,
        callee: u16,
        /// `this` for the call: the member base, or the frame's `this` for `super`.
        this_reg: u16,
        arg_start: u16,
        arg_count: u8,
        guard: Option<u16>,
    },
    /// A regular call inside an optional chain: skipped once the chain aborts.
    GuardedCall {
        dst: u16,
        callee: u16,
        this_reg: u16,
        arg_start: u16,
        arg_count: u8,
        guard: u16,
    },
    /// Materialises the current frame's `arguments` object (§10.4.4).
    LoadFrameArguments {
        dst: u16,
    },
    /// Copies enumerable own properties from `src` into object `dst`.
    SpreadObject {
        dst: u16,
        src: u16,
    },
    /// Spreads an iterable into an array using the standard iterator protocol.
    SpreadIter {
        dst: u16,
        src: u16,
    },
    /// Appends `src`'s array elements to `dst` (post-spread literal segment).
    AppendArray {
        dst: u16,
        src: u16,
    },
    /// Installs a compiled function as a getter/setter on an object literal.
    SetAccessor {
        obj: u16,
        key: StrId,
        src: u16,
        is_get: bool,
    },
    /// Sets a property whose key is a runtime value (computed key).
    SetComputedProp {
        obj: u16,
        key: u16,
        val: u16,
    },
    /// Creates an iterator record for `src` (`GetIterator`, ECMA-262 §7.4.2).
    GetIterator {
        dst: u16,
        src: u16,
    },
    /// Advances an iterator record (§7.4.4): writes the step value and a
    /// boolean `done` flag.
    IteratorNext {
        value: u16,
        done: u16,
        iter: u16,
    },
    /// Calls the iterator's `return` method on early exit (§7.4.6).
    IteratorClose {
        iter: u16,
    },

    GetProp {
        dst: u16,
        obj: u16,
        key: StrId,
        ic: u16,
    },
    SetProp {
        obj: u16,
        key: StrId,
        val: u16,
        ic: u16,
    },
    GetIndex {
        dst: u16,
        obj: u16,
        idx: u16,
    },
    SetIndex {
        obj: u16,
        idx: u16,
        val: u16,
    },

    Throw(u16),
    PushTry {
        catch_pc: u32,
        catch_reg: u16,
    },
    PopTry,

    PushEnv,
    PopEnv,
    DefLex {
        name: StrId,
        src: u16,
    },
    MakeClosure {
        dst: u16,
        func: FuncId,
    },
    Construct {
        dst: u16,
        callee: u16,
        arg_start: u16,
        arg_count: u8,
    },
    InstanceOf {
        dst: u16,
        lhs: u16,
        rhs: u16,
    },
    HasProp {
        dst: u16,
        key: u16,
        obj: u16,
    },
    DeleteProp {
        dst: u16,
        obj: u16,
        key: StrId,
    },
    DeleteIndex {
        dst: u16,
        obj: u16,
        idx: u16,
    },
    Keys {
        dst: u16,
        obj: u16,
    },
    SetClassSuper {
        ctor: u16,
        super_ctor: u16,
    },
    SuperCall {
        dst: u16,
        arg_start: u16,
        arg_count: u8,
    },
    SuperGet {
        dst: u16,
        key: StrId,
    },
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
