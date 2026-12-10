//! Garbage-collection entry point for the VM (mark-and-sweep over the
//! arena). Split from `exec` for the per-file size cap.

use super::exec::Vm;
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
            if let Some(chunk) = self.heap.chunk(frame.chunk) {
                roots.extend_from_slice(&chunk.constants);
            }
        }
        self.push_promise_roots(&mut roots);
        let reclaimed = self.heap.gc_collect(&roots);
        self.stats.gc_collections += 1;
        self.stats.gc_reclaimed += reclaimed as u64;
        reclaimed
    }
}
