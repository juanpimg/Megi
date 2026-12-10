//! Call-frame invocation for the VM dispatch loop (native, closure, and
//! constructor calls).

use super::exec::Vm;
use super::token::VmError;
use super::value::Value;

impl Vm {
    pub(super) fn exec_call(
        &mut self,
        base: usize,
        dst: u16,
        callee_reg: u16,
        this_reg: u16,
        arg_start: u16,
        arg_count: u8,
    ) -> Result<(), VmError> {
        let callee = self.regs[base + callee_reg as usize];
        let this_val = self.regs[base + this_reg as usize];
        let args_begin = base + arg_start as usize;
        let argc = arg_count as usize;

        match callee {
            Value::NativeFunc(id @ (200..=206 | 210..=218)) => {
                self.exec_native_func_method(id, base, dst, this_val, args_begin, argc)
            }
            Value::NativeFunc(420) => {
                let args = self.regs[args_begin..args_begin + argc].to_vec();
                let mut host = self.host.take();
                let allowed = host
                    .as_mut()
                    .is_none_or(|h| h.call(420, Value::Undefined, &[], self).to_bool(&self.heap));
                self.host = host;
                if !allowed {
                    // CSP §4.2: a blocked eval()/Function throws an EvalError
                    // (name/message readable by the catching script), not a
                    // bare TypeError string.
                    super::dom_interfaces::throw_named(
                        self,
                        "EvalError",
                        "Content-Security-Policy: 'unsafe-eval' is required for eval/Function",
                    );
                    let error = self.last_error.take().unwrap_or(VmError::Type(
                        "Content-Security-Policy: 'unsafe-eval' is required for eval/Function"
                            .to_owned(),
                    ));
                    return Err(error);
                }
                let val = if let Some(src) = args.first() {
                    let s = src.format(&self.heap);
                    self.eval_dynamic(&s)?
                } else {
                    Value::Undefined
                };
                self.regs[base + dst as usize] = val;
                self.drain_pending_callbacks();
                Ok(())
            }
            Value::NativeFunc(262) => self.exec_reflect_construct(base, dst, arg_start, arg_count),
            // `Promise.reject` is dispatched here because the central native
            // table is owned by exec_builtins.rs.
            Value::NativeFunc(super::exec_promise::PROMISE_REJECT) => {
                self.call_promise_reject(base, dst, args_begin, argc);
                Ok(())
            }
            Value::NativeFunc(id @ 524..=527) => {
                self.exec_extra_native(id, base, dst, this_val, args_begin, argc);
                Ok(())
            }
            Value::NativeFunc(id) => {
                let caller_depth = self.frames.len();
                let res = self.call_native(id, this_val, args_begin, argc);
                // A re-entrant native may have routed an exception to an outer
                // handler, unwinding the frame that issued this call. Its
                // destination register is gone, so the result is discarded.
                if self.frames.len() < caller_depth
                    || self.frames.last().map(|frame| frame.base) != Some(base)
                {
                    return Ok(());
                }
                self.regs[base + dst as usize] = res;
                self.drain_pending_callbacks();
                Ok(())
            }
            Value::Func(func_id) => {
                let call_args = self.regs[args_begin..args_begin + argc].to_vec();
                self.push_func_frame(base, dst, func_id, this_val, &call_args)
            }
            Value::Obj(callee_obj) => {
                // WebAssembly exported functions are callable objects
                // carrying their instance and function index.
                let wasm_index = self
                    .heap
                    .find_prop_name(callee_obj, "__wasmFuncIndex")
                    .map(|v| v.to_i32(&self.heap));
                let wasm_instance = self
                    .heap
                    .find_prop_name(callee_obj, "__wasmInstance")
                    .and_then(|v| match v {
                        Value::Obj(id) => Some(id),
                        _ => None,
                    });
                if let (Some(func_idx), Some(instance_id)) = (wasm_index, wasm_instance) {
                    let call_args: Vec<super::wasm_interp::WasmValue> = self.regs
                        [args_begin..args_begin + argc]
                        .iter()
                        .map(|v| super::wasm_interp::WasmValue::from_js(*v, &self.heap))
                        .collect();
                    let result = self.call_wasm_exported(instance_id, func_idx as u32, call_args);
                    let value = result?;
                    self.set_reg(base + dst as usize, value);
                    self.drain_pending_callbacks();
                    return Ok(());
                }
                let owned = self.regs[args_begin..args_begin + argc].to_vec();
                if let Some(marker) = self.marked_constructor(callee) {
                    let result = if marker == 245 {
                        // Date() is callable and returns a string; `new Date()` constructs.
                        self.call_native(46, Value::Undefined, args_begin, argc)
                    } else {
                        self.construct_builtin(marker, &owned)
                    };
                    self.set_reg(base + dst as usize, result);
                    self.drain_pending_callbacks();
                    return Ok(());
                }
                Err(VmError::Type("object is not a function".to_owned()))
            }
            other => Err(VmError::Type(format!(
                "{} is not a function",
                other.typeof_str()
            ))),
        }
    }
}
