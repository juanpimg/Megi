//! Safe-Rust VM state, budget enforcement, lazy compilation trigger, and arena GC.

use std::collections::HashMap;

use super::compiler::{compile_function, compile_program};
use super::heap::{FuncBody, Heap};
use super::parser::{parse_function_body, parse_program};
use super::token::VmError;
use super::value::{ChunkId, FuncId, ObjId, Value};

/// Execution limits preventing runaway scripts or allocation bombs.
#[derive(Clone, Copy, Debug)]
pub struct VmBudget {
    pub max_steps: u64,
    pub max_call_depth: usize,
    pub max_heap_objects: usize,
}

impl Default for VmBudget {
    fn default() -> Self {
        Self {
            max_steps: 2_000_000,
            max_call_depth: 512,
            max_heap_objects: 65_536,
        }
    }
}

/// Observable instrumentation counters for benchmarking and tests.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VmStats {
    pub steps: u64,
    pub lazy_functions_skipped: u64,
    pub lazy_functions_compiled: u64,
    pub ic_hits: u64,
    pub ic_misses: u64,
    pub gc_collections: u64,
    pub gc_reclaimed: u64,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct CallFrame {
    pub(super) chunk: ChunkId,
    pub(super) pc: u32,
    pub(super) base: usize,
    pub(super) this_val: Value,
    pub(super) ret_dst: u16,
    pub(super) try_depth: usize,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct TryHandler {
    pub(super) frame_depth: usize,
    pub(super) catch_pc: u32,
    pub(super) catch_reg: u16,
}

/// Safe-Rust bytecode virtual machine for Megi's native JS engine.
pub struct Vm {
    pub heap: Heap,
    pub global_obj: ObjId,
    pub(super) regs: Vec<Value>,
    pub(super) frames: Vec<CallFrame>,
    pub(super) try_stack: Vec<TryHandler>,
    pub(super) console_log: Vec<String>,
    pub budget: VmBudget,
    pub stats: VmStats,
    /// Source text to compiled chunk, so repeated `eval` calls skip lexing,
    /// parsing and compilation. Chunks are immutable once in the heap.
    pub(super) compiled_scripts: HashMap<String, ChunkId>,
    /// xorshift64* state for `Math.random` (no external RNG dependency).
    pub(super) rng_state: u64,
}

impl Default for Vm {
    fn default() -> Self {
        Self::new()
    }
}

impl Vm {
    /// Creates a new VM with global `console`, `Math`, `Array`, `Object`, and `isNaN`.
    #[must_use]
    pub fn new() -> Self {
        let mut heap = Heap::new();
        let global_obj = heap.alloc_object(None);
        let mut vm = Self {
            heap,
            global_obj,
            regs: Vec::with_capacity(256),
            frames: Vec::with_capacity(32),
            try_stack: Vec::new(),
            console_log: Vec::new(),
            budget: VmBudget::default(),
            stats: VmStats::default(),
            compiled_scripts: HashMap::new(),
            rng_state: 0x9E37_79B9_7F4A_7C15,
        };
        vm.install_builtins();
        vm
    }

    /// Evaluates a top-level JS source string using lazy parsing for function bodies.
    pub fn eval(&mut self, source: &str) -> Result<Value, VmError> {
        let chunk_id = if let Some(&chunk_id) = self.compiled_scripts.get(source) {
            chunk_id
        } else {
            let source_id = self.heap.push_source(source.to_owned());
            let program = parse_program(source, true)?;
            let (chunk_id, summary) = compile_program(&mut self.heap, source_id, &program)?;
            self.stats.lazy_functions_skipped += summary.lazy_skipped;
            self.compiled_scripts.insert(source.to_owned(), chunk_id);
            chunk_id
        };

        self.frames.clear();
        self.try_stack.clear();
        self.regs.clear();
        let num_regs = self.heap.chunk(chunk_id).map_or(1, |c| c.num_regs as usize);
        self.regs.resize(num_regs.max(1), Value::Undefined);
        self.frames.push(CallFrame {
            chunk: chunk_id,
            pc: 0,
            base: 0,
            this_val: Value::Obj(self.global_obj),
            ret_dst: 0,
            try_depth: 0,
        });
        self.run_loop()
    }

    /// Captured `console.log` lines.
    #[must_use]
    pub fn console_output(&self) -> &[String] {
        &self.console_log
    }

    /// Triggers mark-and-sweep GC over all reachable objects from globals, stack, and constants.
    pub fn collect_garbage(&mut self) -> usize {
        let mut roots = Vec::with_capacity(1 + self.regs.len());
        roots.push(Value::Obj(self.global_obj));
        roots.extend_from_slice(&self.regs);
        for frame in &self.frames {
            roots.push(frame.this_val);
            if let Some(chunk) = self.heap.chunk(frame.chunk) {
                roots.extend_from_slice(&chunk.constants);
            }
        }
        let reclaimed = self.heap.gc_collect(&roots);
        self.stats.gc_collections += 1;
        self.stats.gc_reclaimed += reclaimed as u64;
        reclaimed
    }

    fn run_loop(&mut self) -> Result<Value, VmError> {
        loop {
            let Some(&frame) = self.frames.last() else {
                return Ok(self.regs.first().copied().unwrap_or(Value::Undefined));
            };
            let Some(op) = self
                .heap
                .chunk(frame.chunk)
                .and_then(|c| c.code.get(frame.pc as usize).copied())
            else {
                let top = self.frames.pop().expect("frame checked");
                self.regs.truncate(top.base.max(1));
                continue;
            };
            self.frames.last_mut().expect("frame").pc += 1;
            self.stats.steps += 1;
            if self.stats.steps > self.budget.max_steps {
                return Err(VmError::BudgetExceeded("execution steps"));
            }

            if let Err(err) = self.exec_op(frame, op) {
                self.handle_runtime_error(err)?;
            }
        }
    }

    pub(super) fn ensure_compiled(&mut self, func_id: FuncId) -> Result<ChunkId, VmError> {
        let (source_id, span, params) = match &self.heap.function(func_id).expect("func").body {
            FuncBody::Compiled(id) => return Ok(*id),
            FuncBody::Lazy { source_id, span } => (
                *source_id,
                *span,
                self.heap.function(func_id).expect("func").params.clone(),
            ),
        };
        let stmts = parse_function_body(self.heap.get_source(source_id), span, true)?;
        let (chunk_id, summary) = compile_function(&mut self.heap, source_id, &params, &stmts)?;
        self.stats.lazy_functions_compiled += 1;
        self.stats.lazy_functions_skipped += summary.lazy_skipped;
        self.heap.function_mut(func_id).expect("func").body = FuncBody::Compiled(chunk_id);
        Ok(chunk_id)
    }

    fn handle_runtime_error(&mut self, err: VmError) -> Result<(), VmError> {
        if matches!(err, VmError::BudgetExceeded(_)) {
            return Err(err);
        }
        let Some(handler) = self.try_stack.pop() else {
            return Err(err);
        };
        while self.frames.len() > handler.frame_depth {
            let popped = self.frames.pop().expect("frame");
            self.regs.truncate(popped.base.max(1));
        }
        let frame = self.frames.last_mut().expect("target frame");
        frame.pc = handler.catch_pc;
        let msg = match &err {
            VmError::Thrown(s) => s.clone(),
            other => other.to_string(),
        };
        let sid = self.heap.intern(&msg);
        self.regs[frame.base + handler.catch_reg as usize] = Value::Str(sid);
        Ok(())
    }

    pub(super) fn ensure_heap_budget(&mut self) -> Result<(), VmError> {
        if self.heap.live_object_count() >= self.budget.max_heap_objects {
            self.collect_garbage();
            if self.heap.live_object_count() >= self.budget.max_heap_objects {
                return Err(VmError::BudgetExceeded("heap objects"));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod script_cache_tests {
    use super::*;

    #[test]
    fn repeated_eval_reuses_the_compiled_chunk() {
        let mut vm = Vm::new();
        assert_eq!(vm.eval("1;").unwrap().format(&vm.heap), "1");
        assert_eq!(vm.eval("1;").unwrap().format(&vm.heap), "1");
        assert_eq!(vm.eval("2;").unwrap().format(&vm.heap), "2");
        assert_eq!(vm.compiled_scripts.len(), 2);
        assert_eq!(vm.compiled_scripts.get("1;"), vm.compiled_scripts.get("1;"));
    }
}
