//! Heap allocation helpers (accessors, chunks, function prototypes) and
//! mark-and-sweep collection. Split from `heap` for the size cap.

use super::bytecode::Chunk;
use super::heap::Heap;
use super::value::{Accessor, AccessorId, ChunkId, FuncId, ObjId, Value};

impl Heap {
    pub fn alloc_accessor(&mut self, accessor: Accessor) -> AccessorId {
        let id = AccessorId(self.accessors.len() as u32);
        self.accessors.push(accessor);
        id
    }

    /// Immutable access to a stored getter/setter pair.
    #[must_use]
    pub fn accessor(&self, id: AccessorId) -> Option<Accessor> {
        self.accessors.get(id.0 as usize).copied()
    }

    pub(crate) fn accessor_mut(&mut self, id: AccessorId) -> Option<&mut Accessor> {
        self.accessors.get_mut(id.0 as usize)
    }

    /// Registers a compiled bytecode chunk.
    pub fn alloc_chunk(&mut self, chunk: Chunk) -> ChunkId {
        let id = ChunkId(self.chunks.len() as u32);
        self.chunks.push(chunk);
        id
    }

    /// Immutable chunk access.
    #[must_use]
    pub fn chunk(&self, id: ChunkId) -> Option<&Chunk> {
        self.chunks.get(id.0 as usize)
    }

    /// Mutable chunk access (updates inline caches).
    pub fn chunk_mut(&mut self, id: ChunkId) -> Option<&mut Chunk> {
        self.chunks.get_mut(id.0 as usize)
    }

    /// Ensures `func_id.prototype` exists (with `.constructor = func_id`) and returns it.
    pub fn ensure_function_prototype(&mut self, func_id: FuncId) -> ObjId {
        if let Some(proto) = self
            .functions
            .get(func_id.0 as usize)
            .and_then(|f| f.prototype)
        {
            return proto;
        }
        let proto = self.alloc_object(None);
        let ctor_key = self.intern("constructor");
        self.set_prop(proto, ctor_key, Value::Func(func_id));
        if let Some(f) = self.functions.get_mut(func_id.0 as usize) {
            f.prototype = Some(proto);
        }
        proto
    }

    /// Runs mark-and-sweep collection from `roots`, freeing unreachable
    /// objects. Functions are never freed (their slots persist); only
    /// objects are reclaimed and their ids recycled.
    pub fn gc_collect(&mut self, roots: &[Value]) -> usize {
        fn push_val(v: Value, objs: &mut Vec<ObjId>, funcs: &mut Vec<FuncId>, accs: &[Accessor]) {
            match v {
                Value::Obj(id) => objs.push(id),
                Value::Func(fid) => funcs.push(fid),
                Value::Accessor(aid) => {
                    if let Some(a) = accs.get(aid.0 as usize) {
                        for inner in [a.get, a.set].into_iter().flatten() {
                            push_val(inner, objs, funcs, &[]);
                        }
                    }
                }
                _ => {}
            }
        }
        let (mut worklist, mut func_worklist) = (Vec::new(), Vec::new());
        // Views keep their buffers alive and vice versa.
        let mut view_edges: std::collections::HashMap<ObjId, Vec<ObjId>> =
            std::collections::HashMap::new();
        for &(view, buffer, _, _) in &self.views {
            view_edges.entry(buffer).or_default().push(view);
            view_edges.entry(view).or_default().push(buffer);
        }
        let mut marked_funcs = vec![false; self.functions.len()];
        for &val in roots {
            push_val(val, &mut worklist, &mut func_worklist, &self.accessors);
        }
        while !worklist.is_empty() || !func_worklist.is_empty() {
            while let Some(fid) = func_worklist.pop() {
                let idx = fid.0 as usize;
                if idx < marked_funcs.len() && !marked_funcs[idx] {
                    marked_funcs[idx] = true;
                    let f = &self.functions[idx];
                    worklist.extend([f.captured_env, f.prototype, f.props].into_iter().flatten());
                    func_worklist.extend(f.super_ctor);
                    for val in f.bound_this.into_iter().chain(f.bound_args.iter().copied()) {
                        push_val(val, &mut worklist, &mut func_worklist, &self.accessors);
                    }
                }
            }
            while let Some(id) = worklist.pop() {
                let Some(obj) = self.objects.get_mut(id.0 as usize).and_then(Option::as_mut) else {
                    continue;
                };
                if obj.marked {
                    continue;
                }
                obj.marked = true;
                worklist.extend(obj.proto);
                if let Some(peers) = view_edges.get(&id) {
                    worklist.extend(peers.iter().copied());
                }
                for &val in obj.slots.iter().chain(obj.array_elements.iter().flatten()) {
                    push_val(val, &mut worklist, &mut func_worklist, &self.accessors);
                }
            }
        }

        let mut reclaimed = 0;
        for (idx, slot) in self.objects.iter_mut().enumerate() {
            if let Some(obj) = slot
                && obj.marked
            {
                obj.marked = false;
            } else if slot.take().is_some() {
                self.free_objects.push(idx as u32);
                reclaimed += 1;
            }
        }
        // Drop view links whose objects were reclaimed (ids get reused).
        self.views.retain(|&(view, buffer, _, _)| {
            self.objects
                .get(view.0 as usize)
                .is_some_and(Option::is_some)
                && self
                    .objects
                    .get(buffer.0 as usize)
                    .is_some_and(Option::is_some)
        });
        reclaimed
    }
}
