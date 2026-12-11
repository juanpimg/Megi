//! Arena heap, hidden-class shapes, string interner, and mark-and-sweep GC.

use std::collections::{HashMap, HashSet};

use super::bytecode::Chunk;
use super::token::Span;
use super::typed_data::typed_prop;
use super::value::{Accessor, ChunkId, FuncId, ObjId, ShapeId, StrId, Value};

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
    /// Byte-view link for TypedArrays: the object whose resolved storage
    /// backs this view. `Some` only on views; owned storage (ArrayBuffer
    /// roots) keeps `bytes` with `view_of == None` (ECMA-262 §23.2:
    /// a TypedArray is a view over an ArrayBuffer).
    pub view_of: Option<ObjId>,
    /// Byte offset of this view within the parent's resolved storage.
    pub view_offset: usize,
    /// Length of this view's window in bytes.
    pub view_len: usize,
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
    // WTF-16 storage (ECMA-262 unit sequences; lone surrogates round-trip).
    // Rust consumers use `get_str` (lossy); unit consumers use `get_units`.
    pub(super) strings: Vec<Vec<u16>>,
    pub(super) string_map: HashMap<Vec<u16>, StrId>,
    pub(super) shapes: Vec<Shape>,
    pub(super) objects: Vec<Option<JsObject>>,
    pub(super) free_objects: Vec<u32>,
    pub(super) functions: Vec<JsFunction>,
    pub(super) chunks: Vec<Chunk>,
    pub(super) sources: Vec<String>,
    pub(super) accessors: Vec<Accessor>,
    /// Own properties explicitly marked non-enumerable by defineProperty.
    pub(super) non_enumerable: HashSet<(ObjId, StrId)>,
    /// Non-writable/non-configurable own props (WebIDL read-only attrs).
    pub(super) immutable_props: HashSet<(ObjId, StrId)>,
    /// Interface constructors with sealed `prototype` descriptors.
    pub(super) sealed_prototypes: HashSet<FuncId>,
    /// Typed-array views over ArrayBuffers: (view, buffer, offset, length);
    /// owners (e.g. WebGPU unmap) sync writes through this registry.
    pub(super) views: Vec<(ObjId, ObjId, usize, usize)>,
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
        self.intern_units(&s.encode_utf16().collect::<Vec<u16>>())
    }

    /// Interns a WTF-16 unit sequence (lone surrogates preserved).
    pub fn intern_units(&mut self, units: &[u16]) -> StrId {
        if let Some(&id) = self.string_map.get(units) {
            return id;
        }
        let id = StrId(self.strings.len() as u32);
        let owned = units.to_vec();
        self.strings.push(owned.clone());
        self.string_map.insert(owned, id);
        id
    }

    /// Resolves an interned string handle (owned lossy UTF-16 decode:
    /// lone surrogates become U+FFFD). Unit-semantics consumers that
    /// must see lone halves use [`Self::get_units`].
    #[must_use]
    pub fn get_str(&self, id: StrId) -> String {
        self.strings
            .get(id.0 as usize)
            .map_or_else(String::new, |units| String::from_utf16_lossy(units))
    }

    /// Raw WTF-16 units of an interned string.
    #[must_use]
    pub fn get_units(&self, id: StrId) -> &[u16] {
        self.strings.get(id.0 as usize).map_or(&[], Vec::as_slice)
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

    /// Allocates a TypedArray view of `kind` over the resolved storage of
    /// `buffer` at byte `offset`, `len` bytes long (ECMA-262 §23.2.2):
    /// reads and writes through the view hit the shared root storage.
    /// Registers the view in `views` so GC keeps view and root alive
    /// together. `buffer` must be the root (absolute `offset`).
    pub fn alloc_typed_view(
        &mut self,
        buffer: ObjId,
        offset: usize,
        len: usize,
        kind: u8,
    ) -> ObjId {
        let view = self.alloc_bytes_raw(None, kind, None, None);
        if let Some(obj) = self.object_mut(view) {
            obj.view_of = Some(buffer);
            obj.view_offset = offset;
            obj.view_len = len;
        }
        self.views.push((view, buffer, offset, len));
        view
    }

    /// Resolves a byte-backed object (ArrayBuffer root or TypedArray view,
    /// possibly nested) to `(root id, byte offset in root storage, this
    /// object's window length in bytes)`.
    #[must_use]
    pub fn byte_view(&self, id: ObjId) -> Option<(ObjId, usize, usize)> {
        let first = self.object(id)?;
        let view_len = match first.view_of {
            Some(_) => first.view_len,
            None => first.bytes.as_ref()?.len(),
        };
        let mut root = id;
        let mut offset = 0_usize;
        loop {
            let obj = self.object(root)?;
            match obj.view_of {
                Some(parent) => {
                    offset += obj.view_offset;
                    root = parent;
                }
                None => return obj.bytes.is_some().then_some((root, offset, view_len)),
            }
        }
    }

    /// Whether `id` is byte-backed (an ArrayBuffer root or a TypedArray view).
    #[must_use]
    pub fn is_byte_backed(&self, id: ObjId) -> bool {
        self.byte_view(id).is_some()
    }

    /// Resolved byte window of a byte-backed object, with root and offset.
    #[must_use]
    pub fn typed_window(&self, id: ObjId) -> Option<(ObjId, usize, &[u8])> {
        let (root, offset, len) = self.byte_view(id)?;
        let bytes = self.object(root)?.bytes.as_deref()?;
        let window = bytes.get(offset..offset + len)?;
        Some((root, offset, window))
    }

    /// Mutable resolved byte window (see [`Self::typed_window`]).
    pub fn typed_window_mut(&mut self, id: ObjId) -> Option<(ObjId, usize, &mut [u8])> {
        let (root, offset, len) = self.byte_view(id)?;
        let bytes = self.object_mut(root)?.bytes.as_mut()?;
        let window = bytes.get_mut(offset..offset + len)?;
        Some((root, offset, window))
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
            view_of: None,
            view_offset: 0,
            view_len: 0,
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
                && let Some((_, byte_offset, window)) = self.typed_window(obj_id)
                && let Some(n) = typed_prop(
                    window,
                    obj.bytes_kind,
                    &self.get_str(key),
                    byte_offset as i32,
                )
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
}
