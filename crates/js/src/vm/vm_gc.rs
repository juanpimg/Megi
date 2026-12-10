//! Garbage-collection entry point for the VM (mark-and-sweep over the
//! arena). Split from `exec` for the per-file size cap.

use super::exec::Vm;
use super::token::VmError;
use super::value::Value;

impl Vm {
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
            if let Some(arguments) = frame.arguments {
                roots.push(Value::Obj(arguments));
            }
            if let Some(chunk) = self.heap.chunk(frame.chunk) {
                roots.extend_from_slice(&chunk.constants);
            }
        }
        self.push_promise_roots(&mut roots);
        // Values reachable only from VM bookkeeping: a pending thrown
        // error, callbacks queued by the host during a host call, and
        // whatever the host itself holds (timer/listener callbacks live
        // in NativeHostState, not in any register).
        if let Some(VmError::Thrown(value)) = &self.last_error {
            roots.push(*value);
        }
        for (func, this_val, args) in &self.pending_callbacks {
            roots.push(Value::Func(*func));
            roots.push(*this_val);
            roots.extend(args.iter().copied());
        }
        if let Some(host) = &self.host {
            let mut host_roots = Vec::new();
            host.gc_roots(&mut host_roots);
            roots.extend(host_roots);
        }
        let reclaimed = self.heap.gc_collect(&roots);
        self.stats.gc_collections += 1;
        self.stats.gc_reclaimed += reclaimed as u64;
        reclaimed
    }
}
