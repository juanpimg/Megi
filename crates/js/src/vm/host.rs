//! Minimal DOM host implementation built on [`megi_core`] (M-JS4).
//!
//! Node handles are opaque objects carrying the packed `NodeId` in a private
//! `__node` property; scripts never see raw indices or host structs.

use std::collections::HashMap;

use megi_core::{Attribute, Document, Namespace, NodeId};

use super::Vm;
use super::heap::Heap;
use super::value::{FuncId, Value};

/// Host bridge backed by an owned core DOM document.
pub struct DomHost {
    doc: Document,
    listeners: HashMap<(NodeId, String), Vec<FuncId>>,
    timers: Vec<(u32, FuncId)>,
    next_timer: u32,
}

impl DomHost {
    /// Creates a bridge over `doc`. The document is owned so scripts can safely
    /// query and mutate it without sharing mutable references with the VM.
    #[must_use]
    pub fn new(doc: Document) -> Self {
        Self {
            doc,
            listeners: HashMap::new(),
            timers: Vec::new(),
            next_timer: 1,
        }
    }

    fn wrap_node(id: NodeId, heap: &mut Heap) -> Value {
        let obj = heap.alloc_object(None);
        let key = heap.intern("__node");
        heap.set_prop(obj, key, Value::from_f64(f64::from(id.get())));
        for (name, native_id) in [
            ("textContent", 55_u16),
            ("setAttribute", 56),
            ("appendChild", 57),
            ("getAttribute", 60),
            ("children", 61),
            ("nodeName", 62),
            ("addEventListener", 63_u16),
            ("dispatchEvent", 64),
            // WHATWG DOM §7.3: innerHTML / outerHTML serialization.
            ("innerHTML", 69),
            ("outerHTML", 70),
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

    fn query(doc: &Document, selector: &str) -> Vec<NodeId> {
        if let Some(id) = selector.strip_prefix('#') {
            return doc.get_element_by_id(id).into_iter().collect();
        }
        if let Some(class) = selector.strip_prefix('.') {
            return doc.get_elements_by_class_name(class);
        }
        doc.get_elements_by_tag_name(selector)
    }
}

fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn serialize(doc: &Document, id: NodeId, out: &mut String, include_self: bool) {
    let Some(node) = doc.try_node(id) else {
        return;
    };
    let children: Vec<NodeId> = doc.children_ids(id).collect();
    if include_self {
        if let Some(text) = node.as_text() {
            out.push_str(&escape_html(text));
            return;
        }
        if let Some(element) = node.as_element() {
            out.push('<');
            out.push_str(&element.local_name);
            for attr in &element.attributes {
                let (name, value) = (&attr.local_name, &attr.value);
                out.push(' ');
                out.push_str(name);
                out.push_str("=\"");
                out.push_str(&escape_html(value));
                out.push('"');
            }
            out.push('>');
        }
    }
    for child in children {
        serialize(doc, child, out, true);
    }
    if include_self && node.as_element().is_some() {
        out.push_str("</");
        out.push_str(&node.as_element().unwrap().local_name);
        out.push('>');
    }
}

impl super::VmHost for DomHost {
    fn call(&mut self, id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        match id {
            65 => {
                let Some(Value::Func(func)) = args.first().copied() else {
                    return Value::Undefined;
                };
                let id = self.next_timer;
                self.next_timer += 1;
                self.timers.push((id, func));
                Value::Int(id as i32)
            }
            66 => {
                let Some(id) = args.first().map(|v| v.to_i32(&vm.heap)) else {
                    return Value::Bool(false);
                };
                let before = self.timers.len();
                self.timers.retain(|(timer_id, _)| *timer_id as i32 != id);
                Value::Bool(self.timers.len() < before)
            }
            // Node.addEventListener: synchronous callbacks stored in the host.
            63 => {
                let (Some(node), Some(Value::Func(func))) =
                    (Self::node_from(this_val, &vm.heap), args.get(1).copied())
                else {
                    return Value::Undefined;
                };
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                self.listeners.entry((node, ty)).or_default().push(func);
                Value::Bool(true)
            }
            // Node.dispatchEvent: invokes listeners with an event object.
            64 => {
                let Some(node) = Self::node_from(this_val, &vm.heap) else {
                    return Value::Undefined;
                };
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                let funcs = self
                    .listeners
                    .get(&(node, ty.clone()))
                    .cloned()
                    .unwrap_or_default();
                let event = vm.heap.alloc_object(None);
                let ty_key = vm.heap.intern("type");
                let ty_val = vm.heap.intern(&ty);
                vm.heap.set_prop(event, ty_key, Value::Str(ty_val));
                for func in funcs {
                    vm.call_callback(func, vec![Value::Obj(event)]);
                }
                Value::Bool(true)
            }
            _ => self.call_sync(id, this_val, args, &mut vm.heap),
        }
    }

    fn run_timers(&mut self, vm: &mut Vm) {
        let timers = std::mem::take(&mut self.timers);
        for (_, func) in timers {
            vm.call_callback(func, Vec::new());
        }
    }
}

impl DomHost {
    fn call_sync(&mut self, id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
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
            // document.body
            58 => self
                .doc
                .body()
                .map_or(Value::Null, |id| Self::wrap_node(id, heap)),
            // document.getElementsByTagName
            59 => {
                let tag = args.first().map_or_else(String::new, |v| v.format(heap));
                let nodes = self
                    .doc
                    .get_elements_by_tag_name(&tag)
                    .into_iter()
                    .map(|id| Self::wrap_node(id, heap))
                    .collect();
                Value::Obj(heap.alloc_array(nodes))
            }
            // document.querySelector / querySelectorAll: support the common
            // "#id", ".class" and tag-name selectors used by web scripts.
            67 => {
                let selector = args.first().map_or_else(String::new, |v| v.format(heap));
                Self::query(&self.doc, &selector)
                    .first()
                    .map_or(Value::Null, |&id| Self::wrap_node(id, heap))
            }
            68 => {
                let selector = args.first().map_or_else(String::new, |v| v.format(heap));
                let nodes = Self::query(&self.doc, &selector)
                    .into_iter()
                    .map(|id| Self::wrap_node(id, heap))
                    .collect();
                Value::Obj(heap.alloc_array(nodes))
            }
            // Node.getAttribute
            60 => {
                let (Some(id), Some(name)) = (
                    Self::node_from(this_val, heap),
                    args.first().map(|v| v.format(heap)),
                ) else {
                    return Value::Undefined;
                };
                self.doc
                    .node(id)
                    .as_element()
                    .and_then(|element| element.get_attribute(&name))
                    .map_or(Value::Null, |value| Value::Str(heap.intern(value)))
            }
            // Node.children
            61 => {
                let Some(id) = Self::node_from(this_val, heap) else {
                    return Value::Undefined;
                };
                let children = self
                    .doc
                    .children_ids(id)
                    .map(|child| Self::wrap_node(child, heap))
                    .collect();
                Value::Obj(heap.alloc_array(children))
            }
            // Node.nodeName
            62 => Self::node_from(this_val, heap).map_or(Value::Undefined, |id| {
                let name = self
                    .doc
                    .try_node(id)
                    .and_then(|node| node.as_element())
                    .map_or_else(|| "#text".to_owned(), |e| e.local_name.to_uppercase());
                Value::Str(heap.intern(&name))
            }),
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
            // innerHTML getter (WHATWG DOM §7.3): serialize the element's children.
            69 => Self::node_from(this_val, heap).map_or(Value::Undefined, |id| {
                Value::Str(heap.intern(&megi_html::serialize_fragment(&self.doc, id)))
            }),
            // outerHTML getter: serialize the element including itself.
            70 => Self::node_from(this_val, heap).map_or(Value::Undefined, |id| {
                Value::Str(heap.intern(&megi_html::serialize_outer_html(&self.doc, id)))
            }),
            _ => Value::Undefined,
        }
    }
}
