//! Host-triggered and builtin-invoked callback execution for the VM:
//! queued callbacks drain into `call_callback_with_this`, which runs a
//! user function in its own frame above the caller (promise reactions,
//! `Array.prototype.map` callbacks, timer callbacks). Split from `exec`
//! for the per-file size cap.

use super::exec::{CallFrame, Vm};
use super::token::VmError;
use super::value::{FuncId, Value};

impl Vm {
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
        // Bound native markers (bind results, promise resolve/reject,
        // wrapped timer callbacks) dispatch straight to their native id
        // with bound args prepended, like `dispatch_call` does for Op::Call.
        if let Some(native_id) = self.bound_native_target(func_id) {
            let (bound_this, bound_args) = self
                .heap
                .function(func_id)
                .map_or((None, Vec::new()), |f| (f.bound_this, f.bound_args.clone()));
            let mut full = bound_args;
            full.extend_from_slice(&args);
            let begin = self.regs.len();
            self.regs.extend_from_slice(&full);
            let result =
                self.call_native(native_id, bound_this.unwrap_or(this_val), begin, full.len());
            self.regs.truncate(begin);
            return result;
        }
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
            // ECMA-262 §27.2.5.3: a throw escaping the callback rejects its
            // promise (callers read `last_error`); a throw caught by a
            // handler *inside* the callback transfers control there and
            // execution continues, like the main dispatch loop. A handler in
            // the caller frame below must not be consumed here: the caller
            // (a builtin via `call_aborted`, or the dispatch loop) owns it.
            if let Err(err) = self.exec_op(frame, op) {
                let within = self
                    .try_stack
                    .last()
                    .is_some_and(|handler| handler.frame_depth > caller_depth);
                if within {
                    match self.handle_runtime_error(err) {
                        Ok(()) => continue,
                        Err(escape) => {
                            self.last_error = Some(escape);
                            return Value::Undefined;
                        }
                    }
                }
                self.last_error = Some(err);
                return Value::Undefined;
            }
            if let Some(err) = self.last_error.take() {
                let within = self
                    .try_stack
                    .last()
                    .is_some_and(|handler| handler.frame_depth > caller_depth);
                if within {
                    match self.handle_runtime_error(err) {
                        Ok(()) => continue,
                        Err(escape) => {
                            self.last_error = Some(escape);
                            return Value::Undefined;
                        }
                    }
                }
                self.last_error = Some(err);
                return Value::Undefined;
            }
        }
        self.regs.get(scratch).copied().unwrap_or(Value::Undefined)
    }
}
