//! Minimal DOM host implementation built on [`megi_core`] (M-JS4).
//!
//! Node handles are opaque objects carrying the packed `NodeId` in a private
//! `__node` property; scripts never see raw indices or host structs.

use megi_core::{Attribute, Document, Namespace, NodeId};

use super::heap::Heap;
use super::value::Value;

/// Host bridge backed by an owned core DOM document.
pub struct DomHost {
    doc: Document,
}

impl DomHost {
    /// Creates a bridge over `doc`. The document is owned so scripts can safely
    /// query and mutate it without sharing mutable references with the VM.
    #[must_use]
    pub fn new(doc: Document) -> Self {
        Self { doc }
    }

    fn wrap_node(id: NodeId, heap: &mut Heap) -> Value {
        let obj = heap.alloc_object(None);
        let key = heap.intern("__node");
        heap.set_prop(obj, key, Value::from_f64(f64::from(id.get())));
        for (name, native_id) in [
            ("textContent", 55_u16),
            ("setAttribute", 56),
            ("appendChild", 57),
        ] {
            let key = heap.intern(name);
            heap.set_prop(obj, key, Value::NativeFunc(native_id));
        }
        Value::Obj(obj)
    }

    fn node_from(value: Value, heap: &Heap) -> Option<NodeId> {
        let Value::Obj(obj) = value else {
            return None;
        };
        let object = heap.object(obj)?;
        let shape = heap.shape(object.shape);
        for (&key, &slot) in &shape.props {
            if heap.get_str(key) == "__node" {
                let raw = (*object.slots.get(slot as usize)?).to_i32(heap);
                return NodeId::from_raw(u32::try_from(raw).ok()?);
            }
        }
        None
    }
}

impl super::VmHost for DomHost {
    fn call(&mut self, id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
        match id {
            // document.getElementById
            53 => {
                let needle = args.first().map_or_else(String::new, |v| v.format(heap));
                self.doc
                    .get_element_by_id(&needle)
                    .map_or(Value::Null, |id| Self::wrap_node(id, heap))
            }
            // document.createElement
            54 => {
                let tag = args.first().map_or_else(String::new, |v| v.format(heap));
                let id = self.doc.create_element(Namespace::Html, &tag, Vec::new());
                Self::wrap_node(id, heap)
            }
            // Node.textContent getter
            55 => Self::node_from(this_val, heap).map_or(Value::Undefined, |id| {
                Value::Str(heap.intern(&self.doc.text_content(id)))
            }),
            // Node.setAttribute
            56 => {
                let Some(id) = Self::node_from(this_val, heap) else {
                    return Value::Undefined;
                };
                let Some(name) = args.first() else {
                    return Value::Undefined;
                };
                let name = name.format(heap);
                let value = args.get(1).map_or_else(String::new, |v| v.format(heap));
                let ok = self
                    .doc
                    .node_mut(id)
                    .as_element_mut()
                    .is_some_and(|element| {
                        element.set_attribute(Attribute::new(&name, &value), true)
                    });
                Value::Bool(ok)
            }
            // Node.appendChild
            57 => {
                let (Some(parent), Some(child)) = (
                    Self::node_from(this_val, heap),
                    args.first().and_then(|v| Self::node_from(*v, heap)),
                ) else {
                    return Value::Undefined;
                };
                Value::Bool(self.doc.append_child(parent, child))
            }
            _ => Value::Undefined,
        }
    }
}
