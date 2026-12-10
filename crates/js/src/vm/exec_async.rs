//! Async function suspension/resumption and the microtask queue (ES2017 §25.7).
//!
//! `await` cannot block the interpreter loop, so the frame is snapshotted into
//! an [`AsyncContinuation`], popped, and its promise is delivered to the call
//! site. When the awaited value settles, a microtask restores the registers,
//! try handlers and program counter and keeps running where it stopped.

use super::exec::{CallFrame, TryHandler, Vm};
use super::exec_promise::{is_pending_our_promise, promise_state};
use super::token::VmError;
use super::value::{FuncId, ObjId, Value};

/// One queued promise job: a `then` callback or a suspended async frame.
#[derive(Clone, Debug)]
pub(super) enum Microtask {
    Callback {
        func: FuncId,
        /// Promise whose `__value` is passed to the callback when it runs, so a
        /// chain registered before the parent settles still sees the final value.
        source: Option<ObjId>,
        /// Explicit arguments used when `source` is `None`.
        args: Vec<Value>,
        promise: Option<ObjId>,
    },
    Resume(Box<AsyncContinuation>),
}

impl Microtask {
    /// Registers heap handles held by this task so GC keeps them alive.
    pub(super) fn push_roots(&self, roots: &mut Vec<Value>) {
        match self {
            Self::Callback {
                func,
                source,
                args,
                promise,
            } => {
                roots.push(Value::Func(*func));
                if let Some(source) = source {
                    roots.push(Value::Obj(*source));
                }
                roots.extend(args.iter().copied());
                if let Some(promise) = promise {
                    roots.push(Value::Obj(*promise));
                }
            }
            Self::Resume(continuation) => continuation.push_roots(roots),
        }
    }
}

/// Reaction registered on a promise that has not settled yet.
#[derive(Clone, Debug)]
pub(super) enum PromiseSubscriber {
    /// `parent.then(on_fulfilled, on_rejected)` resolving `child`.
    Then {
        on_fulfilled: Value,
        on_rejected: Value,
        child: ObjId,
    },
    /// A suspended async frame waiting for the parent.
    Resume(Box<AsyncContinuation>),
    /// `target` adopts the parent's settlement (promise-returning `return`).
    Adopt(ObjId),
}

impl PromiseSubscriber {
    /// Registers heap handles held by this subscriber so GC keeps them alive.
    pub(super) fn push_roots(&self, roots: &mut Vec<Value>) {
        match self {
            Self::Then {
                on_fulfilled,
                on_rejected,
                child,
            } => {
                roots.push(*on_fulfilled);
                roots.push(*on_rejected);
                roots.push(Value::Obj(*child));
            }
            Self::Resume(continuation) => continuation.push_roots(roots),
            Self::Adopt(target) => roots.push(Value::Obj(*target)),
        }
    }
}

/// The value an `await` resumed with.
#[derive(Clone, Copy, Debug)]
pub(super) enum AwaitedValue {
    /// Not a promise-like object: awaited as-is.
    Value(Value),
    /// Promise read again at resume time, in case it settles later.
    Promise(ObjId),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Evaluates `source`, drains the microtask queue and formats `result`.
    fn run(source: &str) -> String {
        let mut vm = Vm::new();
        vm.eval(source).expect("source evaluates");
        vm.run_microtasks();
        vm.eval("result").expect("result reads").format(&vm.heap)
    }

    #[test]
    fn await_fulfilled_promise_resumes_with_its_value() {
        assert_eq!(
            run("var result; async function f() { result = await Promise.resolve(5); } f();"),
            "5"
        );
    }

    #[test]
    fn await_non_promise_still_yields_and_resumes() {
        assert_eq!(
            run("var result; async function f() { result = await 7; } f();"),
            "7"
        );
    }

    #[test]
    fn async_return_settles_the_promise_after_await() {
        assert_eq!(
            run(
                "var result; async function f() { return await Promise.resolve(9); } \
                 f().then(function (v) { result = v; });"
            ),
            "9"
        );
    }

    #[test]
    fn uncaught_await_rejection_rejects_the_promise() {
        assert_eq!(
            run(
                "var result; async function f() { await Promise.reject(3); } \
                 f().then(null, function (v) { result = v; });"
            ),
            "3"
        );
    }

    #[test]
    fn await_inside_try_resumes_at_the_catch_handler() {
        assert_eq!(
            run("var result; async function f() { \
                   try { await Promise.reject(4); } catch (e) { result = e; } \
                 } f();"),
            "4"
        );
    }
}

/// Snapshot of a suspended async frame plus the register receiving the
/// awaited value.
#[derive(Clone, Debug)]
pub(super) struct AsyncContinuation {
    pub(super) frame: CallFrame,
    /// Registers relative to `frame.base`.
    pub(super) registers: Vec<Value>,
    /// Try handlers owned by the frame, restored on resume.
    pub(super) try_handlers: Vec<TryHandler>,
    /// Register written with the awaited value before resuming.
    pub(super) dst: u16,
    pub(super) awaited: AwaitedValue,
    /// Promise returned to the call site; rejected if resumption escapes.
    pub(super) promise: Value,
}

impl AsyncContinuation {
    /// Registers heap handles held by the continuation so GC keeps them alive.
    pub(super) fn push_roots(&self, roots: &mut Vec<Value>) {
        roots.push(self.promise);
        if let AwaitedValue::Promise(id) = self.awaited {
            roots.push(Value::Obj(id));
        }
        roots.push(self.frame.this_val);
        roots.push(self.frame.new_target);
        if let Some(env) = self.frame.env {
            roots.push(Value::Obj(env));
        }
        if let Some(arguments) = self.frame.arguments {
            roots.push(Value::Obj(arguments));
        }
        roots.extend(self.registers.iter().copied());
    }
}

impl Vm {
    /// Adds the promise prototype, queued jobs and pending reactions to the GC roots.
    pub(super) fn push_promise_roots(&self, roots: &mut Vec<Value>) {
        if let Some(proto) = self.promise_proto {
            roots.push(Value::Obj(proto));
        }
        for task in &self.microtasks {
            task.push_roots(roots);
        }
        for (promise, subscribers) in &self.promise_subscribers {
            roots.push(Value::Obj(*promise));
            for subscriber in subscribers {
                subscriber.push_roots(roots);
            }
        }
    }

    /// Runs one queued promise job.
    pub(super) fn run_microtask(&mut self, task: Microtask) {
        match task {
            Microtask::Callback {
                func,
                source,
                args,
                promise,
            } => {
                let args = match source {
                    Some(source) => {
                        let key = self.heap.intern("__value");
                        vec![
                            self.heap
                                .get_prop(source, key)
                                .map(|(value, _)| value)
                                .unwrap_or(Value::Undefined),
                        ]
                    }
                    None => args,
                };
                let result = self.call_callback(func, args);
                if let Some(error) = self.last_error.take() {
                    if let Some(promise) = promise {
                        // §27.2.5.3: a throwing reaction rejects its result.
                        let value = match error {
                            VmError::Thrown(value) => value,
                            other => Value::Str(self.heap.intern(&other.to_string())),
                        };
                        self.settle_promise(promise, value, true);
                    } else {
                        self.last_error = Some(error);
                    }
                    return;
                }
                let Some(promise) = promise else {
                    return;
                };
                self.resolve_promise_with(promise, result);
            }
            Microtask::Resume(continuation) => self.run_async_continuation(continuation),
        }
    }

    /// Suspends the current async frame at `await`: snapshot it, pop it, hand
    /// its promise to the call site and queue the resumption.
    pub(super) fn exec_await(
        &mut self,
        src: u16,
        dst: u16,
        promise_reg: u16,
    ) -> Result<(), VmError> {
        let live = *self.frames.last().expect("await frame");
        let base = live.base;
        let awaited_value = self.regs[base + src as usize];
        let promise = self.regs[base + promise_reg as usize];
        let registers = self.regs[base..].to_vec();
        let try_handlers = self.try_stack.split_off(live.try_depth);
        let popped = self.frames.pop().expect("await frame");
        if let Some(caller) = self.frames.last() {
            let caller_base = caller.base;
            self.regs.truncate(popped.base);
            self.regs[caller_base + popped.ret_dst as usize] = promise;
        } else {
            self.set_reg(popped.ret_dst as usize, promise);
        }
        let mut continuation = AsyncContinuation {
            frame: CallFrame {
                base: 0,
                ret_dst: 0,
                ..popped
            },
            registers,
            try_handlers,
            dst,
            awaited: AwaitedValue::Value(awaited_value),
            promise,
        };
        match awaited_value {
            Value::Obj(id) => {
                if promise_state(&self.heap, id).is_some() {
                    continuation.awaited = AwaitedValue::Promise(id);
                    self.microtasks
                        .push_back(Microtask::Resume(Box::new(continuation)));
                } else if is_pending_our_promise(&self.heap, id) {
                    continuation.awaited = AwaitedValue::Promise(id);
                    self.promise_subscribers
                        .entry(id)
                        .or_default()
                        .push(PromiseSubscriber::Resume(Box::new(continuation)));
                } else {
                    // Not a promise we can drive: await it as an opaque value.
                    self.microtasks
                        .push_back(Microtask::Resume(Box::new(continuation)));
                }
            }
            _ => self
                .microtasks
                .push_back(Microtask::Resume(Box::new(continuation))),
        }
        Ok(())
    }

    /// Restores a suspended frame with the awaited value and runs it until it
    /// returns or awaits again.
    fn run_async_continuation(&mut self, continuation: Box<AsyncContinuation>) {
        let state = match &continuation.awaited {
            AwaitedValue::Value(value) => Some((*value, false)),
            AwaitedValue::Promise(id) => promise_state(&self.heap, *id),
        };
        let Some((value, rejected)) = state else {
            // Still pending: subscribe again instead of resuming too early.
            if let AwaitedValue::Promise(id) = continuation.awaited {
                self.promise_subscribers
                    .entry(id)
                    .or_default()
                    .push(PromiseSubscriber::Resume(continuation));
            }
            return;
        };
        let promise = continuation.promise;
        let dst = continuation.dst;
        let depth = self.frames.len() + 1;
        let base = self.regs.len().max(1);
        self.regs
            .resize(base + continuation.registers.len(), Value::Undefined);
        self.regs[base..base + continuation.registers.len()]
            .copy_from_slice(&continuation.registers);
        let mut frame = continuation.frame;
        frame.base = base;
        frame.ret_dst = 0;
        frame.try_depth = self.try_stack.len();
        self.frames.push(frame);
        for handler in continuation.try_handlers {
            self.try_stack.push(TryHandler {
                frame_depth: depth,
                catch_pc: handler.catch_pc,
                catch_reg: handler.catch_reg,
            });
        }
        if rejected {
            // A rejection must be caught inside the async function; a caller's
            // try handler must not see it (ECMA-262 §27.7.5.3).
            if !self.handler_within(depth) {
                self.abandon_continuation(depth, base, promise, VmError::Thrown(value));
                return;
            }
            if let Err(escape) = self.handle_runtime_error(VmError::Thrown(value)) {
                self.abandon_continuation(depth, base, promise, escape);
                return;
            }
        } else {
            self.regs[base + dst as usize] = value;
        }
        self.resume_loop(depth, base, promise);
    }

    /// Runs the restored frame (and any callees) until it leaves the stack.
    fn resume_loop(&mut self, depth: usize, base: usize, promise: Value) {
        loop {
            if self.frames.len() < depth {
                break;
            }
            let Some(&frame) = self.frames.last() else {
                break;
            };
            let Some(op) = self
                .heap
                .chunk(frame.chunk)
                .and_then(|chunk| chunk.code.get(frame.pc as usize).copied())
            else {
                let top = self.frames.pop().expect("frame");
                self.regs.truncate(top.base.max(1));
                continue;
            };
            self.frames.last_mut().expect("frame").pc += 1;
            self.stats.steps += 1;
            if self.stats.steps > self.budget.max_steps {
                self.abandon_continuation(
                    depth,
                    base,
                    promise,
                    VmError::BudgetExceeded("execution steps"),
                );
                return;
            }
            if let Err(err) = self.exec_op(frame, op) {
                if !self.handler_within(depth) {
                    self.abandon_continuation(depth, base, promise, err);
                    return;
                }
                if let Err(escape) = self.handle_runtime_error(err) {
                    self.abandon_continuation(depth, base, promise, escape);
                    return;
                }
            }
            if let Some(err) = self.last_error.take() {
                if !self.handler_within(depth) {
                    self.abandon_continuation(depth, base, promise, err);
                    return;
                }
                if let Err(escape) = self.handle_runtime_error(err) {
                    self.abandon_continuation(depth, base, promise, escape);
                    return;
                }
            }
        }
        self.regs.truncate(base);
    }

    /// True when the innermost try handler belongs to the frame at `depth` (or
    /// a callee above it), never to a caller below.
    fn handler_within(&self, depth: usize) -> bool {
        self.try_stack
            .last()
            .is_some_and(|handler| handler.frame_depth >= depth)
    }

    /// Settles the async promise as rejected when resumption cannot continue,
    /// then drops the restored frame.
    fn abandon_continuation(&mut self, depth: usize, base: usize, promise: Value, error: VmError) {
        self.frames.truncate(depth - 1);
        self.regs.truncate(base);
        let value = match error {
            VmError::Thrown(value) => value,
            other => Value::Str(self.heap.intern(&other.to_string())),
        };
        if let Value::Obj(promise) = promise {
            self.settle_promise(promise, value, true);
        }
    }
}
