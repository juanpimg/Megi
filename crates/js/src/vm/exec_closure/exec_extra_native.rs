//! Native ids 524..=527: `Object.prototype.propertyIsEnumerable`,
//! `Object.getOwnPropertyDescriptor`/`getOwnPropertyNames`, and
//! `%TypedArray%.prototype.byteLength`.
//!
//! Split out of `exec_function_native.rs` to stay under the AGENTS.md §4
//! file-size cap. These ids have no host bridge: `exec_ops` and
//! `exec_function_native` dispatch them here directly.

use super::super::exec::Vm;
use super::super::value::{Accessor, StrId, Value};

/// `Object.prototype.propertyIsEnumerable`'s native id.
pub(crate) const PROPERTY_IS_ENUMERABLE: u16 = 524;

/// `Object.getOwnPropertyDescriptor`'s native id.
pub(crate) const GET_OWN_PROPERTY_DESCRIPTOR: u16 = 525;

/// `Object.getOwnPropertyNames`'s native id.
pub(crate) const GET_OWN_PROPERTY_NAMES: u16 = 526;

/// `%TypedArray%.prototype.byteLength` getter's native id.
pub(crate) const TYPED_ARRAY_BYTE_LENGTH: u16 = 527;

impl Vm {
    /// `%TypedArray%` constructor `prototype` property: one stable object per
    /// constructor id, inheriting the shared `%TypedArray%.prototype`.
    pub(crate) fn typed_array_ctor_proto(&mut self, id: u16) -> Value {
        let cache = self.heap.intern(&format!("__megiCtorProto{id}"));
        if let Some((Value::Obj(existing), _)) = self.heap.get_prop(self.global_obj, cache) {
            return Value::Obj(existing);
        }
        let proto = self.heap.alloc_object(None);
        let typed_key = self.heap.intern("__megiTypedArrayProto");
        if let Some((Value::Obj(typed), _)) = self.heap.get_prop(self.global_obj, typed_key) {
            self.heap.set_proto(proto, typed);
        }
        self.heap
            .set_prop(self.global_obj, cache, Value::Obj(proto));
        Value::Obj(proto)
    }

    /// `Object.prototype.propertyIsEnumerable` (ECMA-262 §20.1.3.4) over the
    /// arena: dense array indices and `length`, then own named slots.
    pub(crate) fn property_is_enumerable(&mut self, this_val: Value, args: &[Value]) -> Value {
        let Value::Obj(object) = this_val else {
            return Value::Bool(false);
        };
        let key_text = self.key_text(args.first().copied().unwrap_or(Value::Undefined));
        if self.heap.array_elements(object).is_some() {
            if key_text == "length" {
                return Value::Bool(false);
            }
            if let Ok(index) = key_text.parse::<u32>()
                && index.to_string() == key_text
            {
                let in_bounds = self
                    .heap
                    .array_elements(object)
                    .is_some_and(|elements| (index as usize) < elements.len());
                return Value::Bool(in_bounds);
            }
        }
        let key = self.heap.intern(&key_text);
        let own = self
            .heap
            .object(object)
            .is_some_and(|obj| self.heap.shape(obj.shape).props.contains_key(&key));
        Value::Bool(own && self.heap.is_enumerable(object, key))
    }

    /// `ToString` of a property key as text (ECMA-262 §7.1.19).
    fn key_text(&self, value: Value) -> String {
        match value {
            Value::Str(id) => self.heap.get_str(id),
            other => other.format(&self.heap),
        }
    }

    /// Dispatches one of the ids 524..=527 into `dst`.
    pub(crate) fn exec_extra_native(
        &mut self,
        id: u16,
        base: usize,
        dst: u16,
        this_val: Value,
        args_begin: usize,
        argc: usize,
    ) {
        let args: Vec<Value> = self.regs[args_begin..args_begin + argc].to_vec();
        let result = match id {
            PROPERTY_IS_ENUMERABLE => self.property_is_enumerable(this_val, &args),
            GET_OWN_PROPERTY_DESCRIPTOR => self.own_property_descriptor(
                args.first().copied().unwrap_or(Value::Undefined),
                args.get(1).copied().unwrap_or(Value::Undefined),
            ),
            GET_OWN_PROPERTY_NAMES => {
                self.own_property_names(args.first().copied().unwrap_or(Value::Undefined))
            }
            TYPED_ARRAY_BYTE_LENGTH => self.typed_array_byte_length(this_val),
            _ => Value::Undefined,
        };
        self.regs[base + dst as usize] = result;
    }

    /// `Object.getOwnPropertyDescriptor(O, P)` (ECMA-262 §20.1.2.8) for the
    /// arena's dense arrays and named slots.
    fn own_property_descriptor(&mut self, target: Value, key_value: Value) -> Value {
        let key_text = self.key_text(key_value);
        // Function `prototype`: ordinary functions get writable+non-configurable;
        // WebIDL interface constructors (marked sealed) get neither writable
        // nor configurable (#1972). XMLHttpRequest is a native interface
        // constructor (id 404) with the same sealed shape.
        let object = match target {
            Value::Func(fid) if key_text == "prototype" => {
                let sealed = self.heap.is_sealed_prototype(fid);
                let proto = self
                    .heap
                    .function(fid)
                    .and_then(|f| f.prototype)
                    .map_or(Value::Undefined, Value::Obj);
                return self.data_descriptor(proto, !sealed, false, false);
            }
            Value::NativeFunc(404) if key_text == "prototype" => {
                return self.data_descriptor(Value::Undefined, false, false, false);
            }
            Value::Obj(object) => object,
            _ => return Value::Undefined,
        };
        if self.heap.array_elements(object).is_some() {
            if key_text == "length" {
                let len = self.heap.array_elements(object).map_or(0, <[Value]>::len);
                return self.data_descriptor(Value::Int(len as i32), true, false, false);
            }
            if let Ok(index) = key_text.parse::<u32>()
                && index.to_string() == key_text
                && let Some(element) = self
                    .heap
                    .array_elements(object)
                    .and_then(|elements| elements.get(index as usize))
                    .copied()
            {
                return self.data_descriptor(element, true, true, true);
            }
        }
        let key = self.heap.intern(&key_text);
        let Some(slot) = self
            .heap
            .object(object)
            .and_then(|obj| self.heap.shape(obj.shape).props.get(&key).copied())
        else {
            return Value::Undefined;
        };
        let value = self
            .heap
            .object(object)
            .and_then(|obj| obj.slots.get(slot as usize))
            .copied()
            .unwrap_or(Value::Undefined);
        let enumerable = self.heap.is_enumerable(object, key);
        match value {
            Value::Accessor(aid) => {
                let accessor = self.heap.accessor(aid).unwrap_or(Accessor {
                    get: None,
                    set: None,
                });
                let desc = self.heap.alloc_object(None);
                for (name, value) in [
                    ("get", accessor.get.unwrap_or(Value::Undefined)),
                    ("set", accessor.set.unwrap_or(Value::Undefined)),
                    ("enumerable", Value::Bool(enumerable)),
                    ("configurable", Value::Bool(true)),
                ] {
                    let prop = self.heap.intern(name);
                    self.heap.set_prop(desc, prop, value);
                }
                Value::Obj(desc)
            }
            data => {
                let immutable = self.heap.is_immutable(object, key);
                self.data_descriptor(data, !immutable, enumerable, !immutable)
            }
        }
    }

    /// Builds a data-property descriptor object (§6.2.5).
    fn data_descriptor(
        &mut self,
        value: Value,
        writable: bool,
        enumerable: bool,
        configurable: bool,
    ) -> Value {
        let desc = self.heap.alloc_object(None);
        for (name, value) in [
            ("value", value),
            ("writable", Value::Bool(writable)),
            ("enumerable", Value::Bool(enumerable)),
            ("configurable", Value::Bool(configurable)),
        ] {
            let key = self.heap.intern(name);
            self.heap.set_prop(desc, key, value);
        }
        Value::Obj(desc)
    }

    /// `Object.getOwnPropertyNames(O)` (ECMA-262 §20.1.2.10): array indices and
    /// `length` first, then named slots in insertion order.
    fn own_property_names(&mut self, target: Value) -> Value {
        let mut keys: Vec<Value> = Vec::new();
        if let Value::Obj(object) = target {
            let len = self.heap.array_elements(object).map(<[Value]>::len);
            if let Some(len) = len {
                for index in 0..len {
                    let text = index.to_string();
                    keys.push(Value::Str(self.heap.intern(&text)));
                }
                keys.push(Value::Str(self.heap.intern("length")));
            }
            let mut props: Vec<(u32, StrId)> = self
                .heap
                .object(object)
                .map(|obj| {
                    self.heap
                        .shape(obj.shape)
                        .props
                        .iter()
                        .map(|(&key, &slot)| (slot, key))
                        .collect()
                })
                .unwrap_or_default();
            props.sort_unstable_by_key(|(slot, _)| *slot);
            keys.extend(props.into_iter().map(|(_, key)| Value::Str(key)));
        }
        Value::Obj(self.heap.alloc_array(keys))
    }

    /// `%TypedArray%.prototype.byteLength` (ECMA-262 §23.2.3.2) for byte-backed
    /// objects; propertyHelper captures the getter itself, so it must be
    /// callable with any receiver.
    fn typed_array_byte_length(&self, this_val: Value) -> Value {
        let Value::Obj(object) = this_val else {
            return Value::Int(0);
        };
        self.heap
            .byte_view(object)
            .map_or(Value::Int(0), |(_, _, len)| Value::Int(len as i32))
    }
}
