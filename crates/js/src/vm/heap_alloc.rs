//! Heap allocation helpers (accessors, chunks, function prototypes) and
//! mark-and-sweep collection. Split from `heap` for the size cap.

use super::bytecode::Chunk;
use super::heap::Heap;
use super::typed_data::{TypedElem, typed_get, typed_set};
use super::value::{Accessor, AccessorId, ChunkId, FuncId, ObjId, StrId, Value};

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
        // Drop per-property registries for reclaimed objects (ids get reused).
        let alive = |id: ObjId| self.objects.get(id.0 as usize).is_some_and(Option::is_some);
        self.non_enumerable.retain(|(id, _)| alive(*id));
        self.immutable_props.retain(|(id, _)| alive(*id));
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
    /// Reads an array element or stringified object property by index `Value`.
    #[must_use]
    /// Maps well-known Symbols to stable internal string keys.
    pub(crate) fn index_key(&mut self, idx: Value) -> StrId {
        if let Value::Obj(id) = idx
            && self.find_prop_name(id, "__megiSymbolToPrimitive").is_some()
        {
            return self.intern("__megiToPrimitive");
        }
        if let Value::Obj(id) = idx
            && self.find_prop_name(id, "__megiSymbolIterator").is_some()
        {
            return self.intern("__megiIterator");
        }
        if let Value::Obj(id) = idx
            && self
                .find_prop_name(id, "__megiSymbolAsyncIterator")
                .is_some()
        {
            return self.intern("__megiAsyncIterator");
        }
        if let Value::Obj(symbol) = idx
            && self.find_prop_name(symbol, "__megiSymbol").is_some()
        {
            // ES2020 §6.1.5: symbol keys are never string enumerable keys.
            return self.intern(&format!("\u{0}symbol:{}", symbol.0));
        }
        let text = idx.format(self);
        self.intern(&text)
    }

    pub fn get_index(&mut self, id: ObjId, idx: Value) -> Value {
        if let Value::Int(i) = idx
            && i >= 0
            && let Some(obj) = self.object(id)
        {
            if let Some(elems) = &obj.array_elements {
                return elems.get(i as usize).copied().unwrap_or(Value::Undefined);
            } else if let Some((_, _, window)) = self.typed_window(id) {
                return match typed_get(window, obj.bytes_kind, i as usize) {
                    Some(TypedElem::Int(n)) => Value::Int(n),
                    Some(TypedElem::Float(f)) => Value::from_f64(f),
                    None => Value::Undefined,
                };
            }
        }
        let key = self.index_key(idx);
        self.get_prop(id, key).map_or(Value::Undefined, |(v, _)| v)
    }

    /// Writes an array element or property by index `Value`.
    pub fn set_index(&mut self, id: ObjId, idx: Value, val: Value) {
        if let Value::Int(i) = idx
            && i >= 0
        {
            let num = val.to_f64(self);
            // Byte-backed writes go through the resolved window so views
            // write into their shared root storage.
            if let Some(kind) = self.object(id).map(|o| o.bytes_kind)
                && let Some((_, _, window)) = self.typed_window_mut(id)
            {
                typed_set(window, kind, i as usize, num);
                return;
            }
            if let Some(obj) = self.object_mut(id)
                && let Some(elems) = &mut obj.array_elements
            {
                let pos = i as usize;
                if pos >= elems.len() {
                    elems.resize(pos + 1, Value::Undefined);
                }
                elems[pos] = val;
                return;
            }
        }
        let key = self.index_key(idx);
        self.set_prop(id, key, val);
    }
    /// Marks an own property non-writable and non-configurable.
    pub(crate) fn mark_immutable(&mut self, id: ObjId, key: StrId) {
        self.immutable_props.insert((id, key));
    }

    #[must_use]
    pub(crate) fn is_immutable(&self, id: ObjId, key: StrId) -> bool {
        self.immutable_props.contains(&(id, key))
    }

    /// Marks a constructor's `prototype` property sealed (WebIDL).
    pub(crate) fn mark_sealed_prototype(&mut self, fid: FuncId) {
        self.sealed_prototypes.insert(fid);
    }

    #[must_use]
    pub(crate) fn is_sealed_prototype(&self, fid: FuncId) -> bool {
        self.sealed_prototypes.contains(&fid)
    }
}
