//! Arena heap, hidden-class shapes, string interner, and mark-and-sweep GC.

use std::collections::{HashMap, HashSet};

use super::bytecode::Chunk;
use super::token::Span;
use super::typed_data::{TypedElem, typed_get, typed_prop, typed_set};
use super::value::{Accessor, AccessorId, ChunkId, FuncId, ObjId, ShapeId, StrId, Value};

/// Hidden class mapping property keys (`StrId`) to dense slot indices and transition edges.
#[derive(Debug, Default)]
pub struct Shape {
    pub props: HashMap<StrId, u32>,
    pub transitions: HashMap<StrId, ShapeId>,
}

/// Arena-allocated JavaScript object (plain object or dense array).
#[derive(Debug)]
pub struct JsObject {
    pub shape: ShapeId,
    pub slots: Vec<Value>,
    pub proto: Option<ObjId>,
    pub array_elements: Option<Vec<Value>>,
    pub bytes: Option<Vec<u8>>,
    pub bytes_kind: u8,
    pub marked: bool,
}

/// Function body before or after lazy bytecode compilation.
#[derive(Clone, Debug)]
pub enum FuncBody {
    Lazy { source_id: u32, span: Span },
    Compiled(ChunkId),
}

/// JavaScript function closure/metadata descriptor.
#[derive(Clone, Debug)]
pub struct JsFunction {
    pub name: Option<StrId>,
    pub params: Vec<StrId>,
    pub body: FuncBody,
    pub captured_env: Option<ObjId>,
    pub prototype: Option<ObjId>,
    pub bound_this: Option<Value>,
    pub bound_args: Vec<Value>,
    pub super_ctor: Option<FuncId>,
    pub props: Option<ObjId>,
}

/// Contiguous arena heap owning strings, shapes, objects, functions, chunks, and sources.
#[derive(Debug, Default)]
pub struct Heap {
    strings: Vec<String>,
    string_map: HashMap<String, StrId>,
    shapes: Vec<Shape>,
    objects: Vec<Option<JsObject>>,
    free_objects: Vec<u32>,
    functions: Vec<JsFunction>,
    chunks: Vec<Chunk>,
    sources: Vec<String>,
    accessors: Vec<Accessor>,
    /// Own properties explicitly marked non-enumerable by defineProperty.
    non_enumerable: HashSet<(ObjId, StrId)>,
}

impl Heap {
    /// Creates an initialized heap with empty shape `0`.
    #[must_use]
    pub fn new() -> Self {
        let mut heap = Self::default();
        heap.shapes.push(Shape::default());
        heap
    }

    /// Interns a UTF-8 string and returns its `Copy` `StrId`.
    pub fn intern(&mut self, s: &str) -> StrId {
        if let Some(&id) = self.string_map.get(s) {
            return id;
        }
        let id = StrId(self.strings.len() as u32);
        let owned = s.to_owned();
        self.strings.push(owned.clone());
        self.string_map.insert(owned, id);
        id
    }

    /// Resolves an interned string handle.
    #[must_use]
    pub fn get_str(&self, id: StrId) -> &str {
        self.strings.get(id.0 as usize).map_or("", String::as_str)
    }

    /// Stores script source text and returns its `source_id`.
    pub fn push_source(&mut self, source: String) -> u32 {
        let id = self.sources.len() as u32;
        self.sources.push(source);
        id
    }

    /// Retrieves stored source text by id.
    #[must_use]
    pub fn get_source(&self, id: u32) -> &str {
        self.sources.get(id as usize).map_or("", String::as_str)
    }

    /// Allocates a new plain JS object (`kind=None`) or array (`Some(elems)`).
    pub fn alloc_object(&mut self, proto: Option<ObjId>) -> ObjId {
        self.alloc_bytes_raw(None, 0, None, proto)
    }

    /// Allocates a dense array object.
    pub fn alloc_array(&mut self, elements: Vec<Value>) -> ObjId {
        self.alloc_bytes_raw(None, 0, Some(elements), None)
    }

    /// Allocates an `ArrayBuffer` or `TypedArray` backed by contiguous raw bytes.
    pub fn alloc_bytes(&mut self, bytes: Vec<u8>, bytes_kind: u8) -> ObjId {
        self.alloc_bytes_raw(Some(bytes), bytes_kind, None, None)
    }

    fn alloc_bytes_raw(
        &mut self,
        bytes: Option<Vec<u8>>,
        bytes_kind: u8,
        array_elements: Option<Vec<Value>>,
        proto: Option<ObjId>,
    ) -> ObjId {
        self.alloc_raw(JsObject {
            shape: ShapeId(0),
            slots: Vec::new(),
            proto,
            array_elements,
            bytes,
            bytes_kind,
            marked: false,
        })
    }

    fn alloc_raw(&mut self, obj: JsObject) -> ObjId {
        if let Some(slot) = self.free_objects.pop() {
            self.objects[slot as usize] = Some(obj);
            ObjId(slot)
        } else {
            let id = ObjId(self.objects.len() as u32);
            self.objects.push(Some(obj));
            id
        }
    }

    /// Immutable access to a hidden-class shape.
    #[must_use]
    pub fn shape(&self, id: ShapeId) -> &Shape {
        &self.shapes[id.0 as usize]
    }

    /// Number of currently live objects in the arena.
    #[must_use]
    pub fn live_object_count(&self) -> usize {
        self.objects.len() - self.free_objects.len()
    }

    /// Immutable access to an object slot.
    #[must_use]
    pub fn object(&self, id: ObjId) -> Option<&JsObject> {
        self.objects.get(id.0 as usize).and_then(Option::as_ref)
    }

    /// Mutable access to an object slot.
    pub fn object_mut(&mut self, id: ObjId) -> Option<&mut JsObject> {
        self.objects.get_mut(id.0 as usize).and_then(Option::as_mut)
    }

    pub(crate) fn set_proto(&mut self, id: ObjId, proto: ObjId) {
        if let Some(object) = self.objects.get_mut(id.0 as usize).and_then(Option::as_mut) {
            object.proto = Some(proto);
        }
    }

    /// Marks an own property enumerable or not (ECMA-262 §6.1.7.1).
    pub(crate) fn set_enumerable(&mut self, id: ObjId, key: StrId, enumerable: bool) {
        if enumerable {
            self.non_enumerable.remove(&(id, key));
        } else {
            self.non_enumerable.insert((id, key));
        }
    }

    #[must_use]
    pub(crate) fn own_prop_count(&self, id: ObjId) -> usize {
        self.object(id)
            .map_or(0, |object| self.shape(object.shape).props.len())
    }

    #[must_use]
    pub(crate) fn is_enumerable(&self, id: ObjId, key: StrId) -> bool {
        !self.non_enumerable.contains(&(id, key))
    }

    /// Array backing slice if object is an array.
    #[must_use]
    pub(crate) fn array_elements_mut(&mut self, id: ObjId) -> Option<&mut Vec<Value>> {
        self.objects
            .get_mut(id.0 as usize)
            .and_then(|slot| slot.as_mut())
            .and_then(|object| object.array_elements.as_mut())
    }

    pub fn array_elements(&self, id: ObjId) -> Option<&[Value]> {
        self.object(id).and_then(|o| o.array_elements.as_deref())
    }

    /// Looks up a named property via the object's shape + prototype chain.
    /// Returns `(value, receiver_shape, slot_index)` when found directly on `id`.
    #[must_use]
    /// Finds a property by its textual name without mutating the string pool.
    pub(crate) fn find_prop_name(&self, id: ObjId, name: &str) -> Option<Value> {
        let mut current = Some(id);
        while let Some(oid) = current {
            let object = self.object(oid)?;
            let shape = self.shape(object.shape);
            for (&key, &slot) in &shape.props {
                if self.get_str(key) == name {
                    return object.slots.get(slot as usize).copied();
                }
            }
            current = object.proto;
        }
        None
    }

    pub fn get_prop(&self, id: ObjId, key: StrId) -> Option<(Value, Option<(ShapeId, u32)>)> {
        let mut cur = Some(id);
        let mut is_receiver = true;
        while let Some(obj_id) = cur {
            let obj = self.object(obj_id)?;
            if is_receiver
                && let Some(elems) = &obj.array_elements
                && self.get_str(key) == "length"
            {
                return Some((Value::Int(elems.len() as i32), None));
            }
            if is_receiver
                && let Some(bytes) = obj.bytes.as_deref()
                && let Some(n) = typed_prop(bytes, obj.bytes_kind, self.get_str(key))
            {
                return Some((Value::Int(n), None));
            }
            if let Some(&slot) = self.shapes[obj.shape.0 as usize].props.get(&key) {
                let val = obj
                    .slots
                    .get(slot as usize)
                    .copied()
                    .unwrap_or(Value::Undefined);
                let cache_info = if is_receiver {
                    Some((obj.shape, slot))
                } else {
                    None
                };
                return Some((val, cache_info));
            }
            cur = obj.proto;
            is_receiver = false;
        }
        None
    }

    /// Sets property `key` on `id`, transitioning shapes if adding a new own property.
    /// Returns `(new_shape, slot_index)`.
    pub fn set_prop(&mut self, id: ObjId, key: StrId, val: Value) -> (ShapeId, u32) {
        let Some(current_shape) = self.object(id).map(|o| o.shape) else {
            return (ShapeId(0), 0);
        };
        if let Some(&slot) = self.shapes[current_shape.0 as usize].props.get(&key) {
            if let Some(obj) = self.object_mut(id) {
                if obj.slots.len() <= slot as usize {
                    obj.slots.resize(slot as usize + 1, Value::Undefined);
                }
                obj.slots[slot as usize] = val;
            }
            return (current_shape, slot);
        }

        let next_shape =
            if let Some(&existing) = self.shapes[current_shape.0 as usize].transitions.get(&key) {
                existing
            } else {
                let mut props = self.shapes[current_shape.0 as usize].props.clone();
                let slot = props.len() as u32;
                props.insert(key, slot);
                let new_id = ShapeId(self.shapes.len() as u32);
                self.shapes.push(Shape {
                    props,
                    transitions: HashMap::new(),
                });
                self.shapes[current_shape.0 as usize]
                    .transitions
                    .insert(key, new_id);
                new_id
            };

        let slot = self.shapes[next_shape.0 as usize].props[&key];
        if let Some(obj) = self.object_mut(id) {
            obj.shape = next_shape;
            if obj.slots.len() <= slot as usize {
                obj.slots.resize(slot as usize + 1, Value::Undefined);
            }
            obj.slots[slot as usize] = val;
        }
        (next_shape, slot)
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
            } else if let Some(bytes) = obj.bytes.as_deref() {
                return match typed_get(bytes, obj.bytes_kind, i as usize) {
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
            if let Some(obj) = self.object_mut(id) {
                let kind = obj.bytes_kind;
                if let Some(bytes) = &mut obj.bytes {
                    typed_set(bytes, kind, i as usize, num);
                    return;
                } else if let Some(elems) = &mut obj.array_elements {
                    let pos = i as usize;
                    if pos >= elems.len() {
                        elems.resize(pos + 1, Value::Undefined);
                    }
                    elems[pos] = val;
                    return;
                }
            }
        }
        let key = self.index_key(idx);
        self.set_prop(id, key, val);
    }

    /// Registers a function descriptor and returns its `FuncId`.
    pub fn alloc_function(&mut self, func: JsFunction) -> FuncId {
        let id = FuncId(self.functions.len() as u32);
        self.functions.push(func);
        id
    }

    /// Immutable function access.
    #[must_use]
    pub fn function(&self, id: FuncId) -> Option<&JsFunction> {
        self.functions.get(id.0 as usize)
    }

    /// Mutable function access (used to replace `Lazy` with `Compiled`).
    pub fn function_mut(&mut self, id: FuncId) -> Option<&mut JsFunction> {
        self.functions.get_mut(id.0 as usize)
    }

    /// Registers an accessor getter/setter pair and returns its `AccessorId`.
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

    /// Removes own property `key` from `id`, rebuilding its slots cleanly.
    pub fn delete_prop(&mut self, id: ObjId, key: StrId) -> bool {
        let Some(obj) = self.object(id) else {
            return true;
        };
        if !self.shapes[obj.shape.0 as usize].props.contains_key(&key) {
            return true;
        }
        let entries: Vec<(StrId, Value)> = self.shapes[obj.shape.0 as usize]
            .props
            .iter()
            .filter(|&(&k, _)| k != key)
            .filter_map(|(&k, &slot)| obj.slots.get(slot as usize).copied().map(|v| (k, v)))
            .collect();
        if let Some(obj_mut) = self.object_mut(id) {
            obj_mut.shape = ShapeId(0);
            obj_mut.slots.clear();
        }
        for (k, v) in entries {
            self.set_prop(id, k, v);
        }
        true
    }

    /// Collects enumerable property keys across own + prototype chain (and array indices).
    pub fn enum_keys(&mut self, id: ObjId) -> Vec<StrId> {
        let mut keys = Vec::new();
        let mut seen = std::collections::HashSet::new();
        if let Some(elems) = self.array_elements(id) {
            let len = elems.len();
            for i in 0..len {
                let s = i.to_string();
                let sid = self.intern(&s);
                if seen.insert(sid) {
                    keys.push(sid);
                }
            }
        }
        let mut cur = Some(id);
        while let Some(oid) = cur {
            let Some(obj) = self.object(oid) else {
                break;
            };
            let shape_id = obj.shape;
            let next = obj.proto;
            let mut own: Vec<(u32, StrId)> = self.shapes[shape_id.0 as usize]
                .props
                .iter()
                .map(|(&k, &slot)| (slot, k))
                .collect();
            own.sort_unstable_by_key(|(slot, _)| *slot);
            for (_, k) in own {
                if seen.insert(k) {
                    keys.push(k);
                }
            }
            cur = next;
        }
        keys
    }

    /// Performs iterative mark-and-sweep collection over the object arena.
    /// Returns the number of objects reclaimed.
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
        reclaimed
    }
}
