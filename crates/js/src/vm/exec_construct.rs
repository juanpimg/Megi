//! Constructors (`new`) for user functions and built-in constructor objects.
//!
//! Split out of `exec_closure.rs`, which is at the AGENTS.md §4 file-size cap.

use super::exec::{CallFrame, Vm};
use super::token::VmError;
use super::value::Value;

impl Vm {
    pub(super) fn exec_construct(
        &mut self,
        base: usize,
        dst: u16,
        callee_reg: u16,
        arg_start: u16,
        arg_count: u8,
    ) -> Result<(), VmError> {
        let callee = self.regs[base + callee_reg as usize];
        let args_begin = base + arg_start as usize;
        let argc = arg_count as usize;
        if let Some(marker) = self.marked_constructor(callee) {
            let args = self.regs[args_begin..args_begin + argc].to_vec();
            let result = self.construct_builtin(marker, &args);
            self.regs[base + dst as usize] = result;
            return Ok(());
        }
        match callee {
            Value::NativeFunc(id @ 210..=214) => {
                let args = self.regs[args_begin..args_begin + argc].to_vec();
                let res = super::exec_typed_array::typed_array_builtin(
                    id,
                    Value::Undefined,
                    &args,
                    &mut self.heap,
                );
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            Value::NativeFunc(id @ (13 | 14 | 15 | 46 | 90..=92)) => {
                // `new String/Number/Boolean(x)` returns a wrapper object.
                let primitive = self.call_native(id, Value::Undefined, args_begin, argc);
                let wrapper = self.heap.alloc_object(None);
                let key = self.heap.intern("value");
                self.heap.set_prop(wrapper, key, primitive);
                self.regs[base + dst as usize] = Value::Obj(wrapper);
                Ok(())
            }
            Value::NativeFunc(id) => {
                let res = self.call_native(id, Value::Undefined, args_begin, argc);
                self.regs[base + dst as usize] = res;
                Ok(())
            }
            Value::Func(func_id) => {
                if self.frames.len() >= self.budget.max_call_depth {
                    return Err(VmError::BudgetExceeded("call depth"));
                }
                self.ensure_heap_budget()?;
                let chunk_id = self.ensure_compiled(func_id)?;
                let proto = self.heap.ensure_function_prototype(func_id);
                let this_obj = self.heap.alloc_object(Some(proto));
                let (param_len, captured_env) = self
                    .heap
                    .function(func_id)
                    .map_or((0, None), |f| (f.params.len(), f.captured_env));
                let new_base = self.regs.len();
                let num_regs = self.heap.chunk(chunk_id).expect("chunk").num_regs as usize;
                self.regs
                    .resize(new_base + num_regs.max(param_len).max(1), Value::Undefined);
                let copy_count = argc.min(param_len);
                for i in 0..copy_count {
                    self.regs[new_base + i] = self.regs[args_begin + i];
                }
                self.frames.push(CallFrame {
                    chunk: chunk_id,
                    pc: 0,
                    base: new_base,
                    this_val: Value::Obj(this_obj),
                    ret_dst: dst,
                    try_depth: self.try_stack.len(),
                    env: captured_env,
                    func_id: Some(func_id),
                    construct_obj: Some(this_obj),
                });
                Ok(())
            }
            other => Err(VmError::Type(format!(
                "{} is not a constructor",
                other.typeof_str()
            ))),
        }
    }

    /// ECMA-262 §19/§22: creates the object for `Object`, `Array` and
    /// `Function` constructor objects (marker ids 241..=243).
    pub(super) fn construct_builtin(&mut self, id: u16, args: &[Value]) -> Value {
        match id {
            241 => match args.first().copied() {
                Some(Value::Obj(existing)) => Value::Obj(existing),
                _ => Value::Obj(self.heap.alloc_object(None)),
            },
            242 => Value::Obj(self.heap.alloc_array(args.to_vec())),
            243 => Value::NativeFunc(244), // an empty callable function
            245 => Value::Obj(self.heap.alloc_object(None)),
            _ => Value::Undefined,
        }
    }

    /// ECMA-262 §12.5.6: built-in constructor objects report "function".
    pub(super) fn typeof_value(&mut self, value: Value) -> &'static str {
        if self.marked_constructor(value).is_some() {
            "function"
        } else {
            value.typeof_str()
        }
    }

    pub(super) fn marked_constructor(&mut self, object: Value) -> Option<u16> {
        let Value::Obj(id) = object else {
            return None;
        };
        let key = self.heap.intern("__megiCtor");
        self.heap
            .get_prop(id, key)
            .and_then(|(value, _)| match value {
                Value::NativeFunc(marker @ (241..=245)) => Some(marker),
                _ => None,
            })
    }
}
