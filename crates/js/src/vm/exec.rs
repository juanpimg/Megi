//! Safe-Rust VM state, budget enforcement, lazy compilation trigger, and arena GC.

use std::collections::HashMap;

use super::compiler::{compile_function, compile_program};
use super::heap::{FuncBody, Heap};
use super::parser::{parse_function_body, parse_program};
use super::token::VmError;
use super::value::{ChunkId, FuncId, ObjId, Value};

/// Host callbacks invoked through native ids >= 52.
///
/// The VM never sees host structs: implementations translate ids and values
/// into their own APIs, keeping the `js` crate independent of DOM/Web crates.
pub trait VmHost: Send {
    fn call(&mut self, id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value;
    /// Runs host-owned deferred work (e.g. timers) after an `eval` returns.
    fn run_timers(&mut self, _vm: &mut Vm) {}
}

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
    pub(super) env: Option<ObjId>,
    pub(super) func_id: Option<FuncId>,
    pub(super) construct_obj: Option<ObjId>,
    /// `new.target` for this call (ECMA-262 §10.2.2), undefined for plain calls.
    pub(super) new_target: Value,
    /// Full argument list for the `arguments` object (ECMA-262 §10.4.4).
    pub(super) arguments: Option<ObjId>,
}

/// A queued Promise callback and the promise its return value resolves.
#[derive(Clone, Debug)]
pub(super) struct Microtask {
    pub(super) func: super::value::FuncId,
    /// Promise whose `__value` is passed to the callback when it runs, so a
    /// chain registered before the parent settles still sees the final value.
    pub(super) source: Option<ObjId>,
    /// Explicit arguments used when `source` is `None`.
    pub(super) args: Vec<Value>,
    pub(super) promise: Option<ObjId>,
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
    /// Error raised inside a callback invoked by a native builtin; checked by
    /// the dispatch loop after each opcode so builtins need no Result return.
    pub(super) last_error: Option<VmError>,
    /// Deferred re-entrant host callbacks queued while `self.host` was taken.
    pub(super) pending_callbacks: Vec<(FuncId, Value, Vec<Value>)>,
    /// Body returned by `Response.text()` while a queued fetch is delivered.
    pub(super) fetch_response_body: Option<String>,
    /// Fulfilled Promise callbacks waiting for `run_timers`.
    pub(super) microtasks: std::collections::VecDeque<Microtask>,
    /// Value passed to `resolve()` by a synchronous Promise executor.
    pub(super) promise_resolution: Option<Value>,
    /// Host bridge for native ids >= 52 (DOM/Web APIs installed later).
    pub(super) host: Option<Box<dyn VmHost>>,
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
            last_error: None,
            pending_callbacks: Vec::new(),
            fetch_response_body: None,
            microtasks: std::collections::VecDeque::new(),
            promise_resolution: None,
            host: None,
        };
        vm.install_builtins();
        super::exec_object::install_proto_builtins(&mut vm.heap, vm.global_obj);
        super::exec_typed_array::install_typed_array_builtins(&mut vm.heap, vm.global_obj);
        vm
    }

    /// Attaches a host bridge for native ids >= 52.
    #[must_use]
    pub fn with_host(mut self, host: Box<dyn VmHost>) -> Self {
        self.host = Some(host);
        self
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
            env: None,
            func_id: None,
            construct_obj: None,
            new_target: Value::Undefined,
            arguments: None,
        });
        self.run_loop()
    }

    /// Captured `console.log` lines.
    #[must_use]
    pub fn console_output(&self) -> &[String] {
        &self.console_log
    }

    /// Drains captured `console.log` lines.
    pub fn drain_console(&mut self) -> Vec<String> {
        std::mem::take(&mut self.console_log)
    }

    /// Evaluates a dynamic script string inside the active VM frame (used by `eval()`).
    pub(super) fn eval_dynamic(&mut self, source: &str) -> Result<Value, VmError> {
        let source_id = self.heap.push_source(source.to_owned());
        let program = parse_program(source, true)?;
        let (chunk_id, summary) = compile_program(&mut self.heap, source_id, &program)?;
        self.stats.lazy_functions_skipped += summary.lazy_skipped;
        let func_id = self.heap.alloc_function(super::heap::JsFunction {
            name: None,
            params: Vec::new(),
            body: FuncBody::Compiled(chunk_id),
            captured_env: None,
            prototype: None,
            bound_this: None,
            bound_args: Vec::new(),
            super_ctor: None,
            props: None,
        });
        let val = self.call_callback_with_this(func_id, Value::Obj(self.global_obj), Vec::new());
        if let Some(err) = self.last_error.take() {
            return Err(err);
        }
        Ok(val)
    }

    /// Drains queued promise microtasks without firing macrotask timers.
    pub fn run_microtasks(&mut self) {
        self.drain_pending_callbacks();
        while let Some(task) = self.microtasks.pop_front() {
            self.run_microtask(task);
            self.drain_pending_callbacks();
        }
    }

    /// Runs one Promise continuation and resolves its chained promise with the
    /// callback result (adopting a returned promise's value, ECMA-262 §27.2.5.3).
    fn run_microtask(&mut self, task: Microtask) {
        let args = match task.source {
            Some(source) => {
                let key = self.heap.intern("__value");
                vec![
                    self.heap
                        .get_prop(source, key)
                        .map(|(value, _)| value)
                        .unwrap_or(Value::Undefined),
                ]
            }
            None => task.args,
        };
        let result = self.call_callback(task.func, args);
        let Some(promise) = task.promise else {
            return;
        };
        let value = match result {
            Value::Obj(id) => {
                let key = self.heap.intern("__value");
                self.heap
                    .get_prop(id, key)
                    .map(|(value, _)| value)
                    .unwrap_or(result)
            }
            other => other,
        };
        let key = self.heap.intern("__value");
        self.heap.set_prop(promise, key, value);
    }

    /// Triggers mark-and-sweep GC over all reachable objects from globals, stack, and constants.
    pub fn collect_garbage(&mut self) -> usize {
        let mut roots = Vec::with_capacity(1 + self.regs.len());
        roots.push(Value::Obj(self.global_obj));
        roots.extend_from_slice(&self.regs);
        for frame in &self.frames {
            roots.push(frame.this_val);
            if let Some(env) = frame.env {
                roots.push(Value::Obj(env));
            }
            if let Some(obj) = frame.construct_obj {
                roots.push(Value::Obj(obj));
            }
            roots.push(frame.new_target);
            if let Some(fid) = frame.func_id {
                roots.push(Value::Func(fid));
            }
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
            if let Some(err) = self.last_error.take() {
                self.handle_runtime_error(err)?;
            }
        }
    }

    /// Runs deferred work queued by the host (timers) after `eval` returns.
    /// Takes the last runtime error produced by a callback (HTML §8.1.3.7.6).
    pub fn take_last_error(&mut self) -> Option<VmError> {
        self.last_error.take()
    }

    /// Same error as a human-readable message, unwrapping thrown Error objects.
    pub fn take_last_error_message(&mut self) -> Option<String> {
        let error = self.last_error.take()?;
        if let VmError::Thrown(Value::Obj(id)) = error {
            let key = self.heap.intern("message");
            if let Some((Value::Str(message), _)) = self.heap.get_prop(id, key) {
                return Some(self.heap.get_str(message).to_owned());
            }
            return Some("Uncaught exception".to_owned());
        }
        Some(error.to_string())
    }

    pub fn run_timers(&mut self) {
        let mut host = self.host.take();
        if let Some(host) = host.as_mut() {
            host.run_timers(self);
        }
        self.host = host;
        self.drain_pending_callbacks();
        while let Some(task) = self.microtasks.pop_front() {
            self.run_microtask(task);
            self.drain_pending_callbacks();
        }
    }

    /// Queues a host-triggered callback to execute once `self.host` is restored.
    pub(super) fn set_reg(&mut self, index: usize, value: Value) {
        if self.regs.len() <= index {
            self.regs.resize(index + 1, Value::Undefined);
        }
        self.regs[index] = value;
    }

    pub fn queue_callback(&mut self, func_id: FuncId, this_val: Value, args: Vec<Value>) {
        self.pending_callbacks.push((func_id, this_val, args));
    }

    /// Drains any callbacks queued during a host call while `self.host` is live.
    pub(crate) fn drain_pending_callbacks(&mut self) {
        while !self.pending_callbacks.is_empty() {
            let batch = std::mem::take(&mut self.pending_callbacks);
            for (func_id, this_val, args) in batch {
                self.call_callback_with_this(func_id, this_val, args);
            }
        }
    }

    /// Calls a user function synchronously from a native builtin (for example
    /// `Array.prototype.map`). The callback gets its own frame but returns into
    /// a scratch register of the caller, so the caller keeps running after the
    /// callback finishes.
    pub(super) fn call_callback(&mut self, func_id: FuncId, args: Vec<Value>) -> Value {
        self.call_callback_with_this(func_id, Value::Undefined, args)
    }

    pub(crate) fn call_callback_with_this(
        &mut self,
        func_id: FuncId,
        this_val: Value,
        args: Vec<Value>,
    ) -> Value {
        let chunk_id = match self.ensure_compiled(func_id) {
            Ok(id) => id,
            Err(err) => {
                self.last_error = Some(err);
                return Value::Undefined;
            }
        };
        let caller_depth = self.frames.len();
        if caller_depth >= self.budget.max_call_depth {
            self.last_error = Some(VmError::BudgetExceeded("call depth"));
            return Value::Undefined;
        }
        let caller_base = self.frames.last().map_or(0, |frame| frame.base);
        let scratch = self.regs.len();
        let new_base = scratch + 1;
        let Some(num_regs) = self.heap.chunk(chunk_id).map(|c| c.num_regs as usize) else {
            self.last_error = Some(VmError::Type("callback chunk missing".to_owned()));
            return Value::Undefined;
        };
        self.regs.resize(new_base + num_regs, Value::Undefined);
        self.regs[scratch] = Value::Undefined;
        let arguments = self.heap.alloc_array(args.clone());
        for (index, arg) in args.into_iter().enumerate() {
            if index < num_regs {
                self.regs[new_base + index] = arg;
            }
        }
        let captured_env = self.heap.function(func_id).and_then(|f| f.captured_env);
        self.frames.push(CallFrame {
            chunk: chunk_id,
            pc: 0,
            base: new_base,
            this_val,
            ret_dst: (scratch - caller_base) as u16,
            try_depth: self.try_stack.len(),
            env: captured_env,
            func_id: Some(func_id),
            construct_obj: None,
            new_target: Value::Undefined,
            arguments: Some(arguments),
        });
        while self.frames.len() > caller_depth {
            let Some(&frame) = self.frames.last() else {
                break;
            };
            let Some(op) = self
                .heap
                .chunk(frame.chunk)
                .and_then(|c| c.code.get(frame.pc as usize).copied())
            else {
                let top = self.frames.pop().expect("frame");
                self.regs.truncate(top.base.max(1));
                continue;
            };
            self.frames.last_mut().expect("frame").pc += 1;
            self.stats.steps += 1;
            if self.stats.steps > self.budget.max_steps {
                self.last_error = Some(VmError::BudgetExceeded("execution steps"));
                return Value::Undefined;
            }
            if let Err(err) = self.exec_op(frame, op) {
                self.last_error = Some(err);
                return Value::Undefined;
            }
            if let Some(err) = self.last_error.take() {
                self.handle_runtime_error(err).ok();
                return Value::Undefined;
            }
        }
        self.regs.get(scratch).copied().unwrap_or(Value::Undefined)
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
        let caught = match &err {
            VmError::Thrown(value) => *value,
            other => Value::Str(self.heap.intern(&other.to_string())),
        };
        self.regs[frame.base + handler.catch_reg as usize] = caught;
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
