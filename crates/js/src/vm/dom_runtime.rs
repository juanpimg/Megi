//! Boa-free Web-standard DOM runtime built on [`super::Vm`] and [`megi_core::Document`].
//!
//! Unlike the legacy callback-style `DomHost` in `host.rs`, `DomRuntime` installs real
//! ECMAScript property accessors (`textContent`, `innerHTML`, `outerHTML`, `id`,
//! `className`, `tagName`, `children`, `parentNode`, `firstChild`, `nextSibling`,
//! `document.body`, `document.head`, `document.title`) backed by `Value::Accessor`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Attribute, Document, Namespace, NodeId};

use super::heap::Heap;
use super::value::{Accessor, FuncId, ObjId, Value};
use super::{Vm, VmError, VmHost};

/// Self-contained, `boa_engine`-free JS runtime bound to a `megi_core::Document`.
pub struct DomRuntime {
    pub vm: Vm,
    doc: Arc<Mutex<Document>>,
}

impl DomRuntime {
    /// Creates a native-VM runtime over `doc` and installs `document`/`window` globals.
    #[must_use]
    pub fn new(doc: Document, url: impl Into<String>) -> Self {
        let doc = Arc::new(Mutex::new(doc));
        let mut vm = Vm::new();
        let node_proto = install_node_prototype(&mut vm.heap, vm.global_obj);
        let url_str = url.into();
        install_document_global(&mut vm.heap, vm.global_obj, &url_str);
        vm = vm.with_host(Box::new(WebDomHost {
            doc: Arc::clone(&doc),
            node_proto,
            listeners: HashMap::new(),
            timers: Vec::new(),
            next_timer: 1,
        }));
        Self { vm, doc }
    }

    /// Evaluates a script string and returns its formatted completion value.
    pub fn eval(&mut self, script: &str) -> Result<String, VmError> {
        let value = self.vm.eval(script)?;
        Ok(value.format(&self.vm.heap))
    }

    /// Runs queued timers, microtasks, and resolved `Promise` continuations.
    pub fn run_timers(&mut self) {
        self.vm.run_timers();
    }

    /// Returns captured `console.log` lines.
    #[must_use]
    pub fn console_output(&self) -> &[String] {
        self.vm.console_output()
    }

    /// Shared handle to the live DOM document.
    #[must_use]
    pub fn document(&self) -> Arc<Mutex<Document>> {
        Arc::clone(&self.doc)
    }

    /// Consumes the runtime and returns the mutated [`Document`].
    #[must_use]
    pub fn into_document(self) -> Document {
        drop(self.vm);
        match Arc::try_unwrap(self.doc) {
            Ok(mutex) => mutex.into_inner().unwrap_or_else(PoisonError::into_inner),
            Err(arc) => arc.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }
}

struct WebDomHost {
    doc: Arc<Mutex<Document>>,
    node_proto: ObjId,
    listeners: HashMap<(NodeId, String), Vec<FuncId>>,
    timers: Vec<(u32, FuncId)>,
    next_timer: u32,
}

impl WebDomHost {
    fn lock_doc(&self) -> std::sync::MutexGuard<'_, Document> {
        self.doc.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wrap_opt(&self, id: Option<NodeId>, heap: &mut Heap) -> Value {
        id.map_or(Value::Null, |nid| wrap_node(nid, self.node_proto, heap))
    }
}

impl VmHost for WebDomHost {
    fn call(&mut self, id: u16, this_val: Value, args: &[Value], vm: &mut Vm) -> Value {
        match id {
            65 => {
                let Some(Value::Func(func)) = args.first().copied() else {
                    return Value::Undefined;
                };
                let tid = self.next_timer;
                self.next_timer += 1;
                self.timers.push((tid, func));
                Value::Int(tid as i32)
            }
            66 => {
                let Some(tid) = args.first().map(|v| v.to_i32(&vm.heap)) else {
                    return Value::Bool(false);
                };
                let before = self.timers.len();
                self.timers.retain(|(existing, _)| *existing as i32 != tid);
                Value::Bool(self.timers.len() < before)
            }
            98 => {
                let Some(Value::Func(func)) = args.first().copied() else {
                    return Value::Undefined;
                };
                self.timers.push((u32::MAX, func));
                Value::Undefined
            }
            332 => {
                let (Some(node), Some(Value::Func(func))) =
                    (node_from(this_val, &vm.heap), args.get(1).copied())
                else {
                    return Value::Undefined;
                };
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                self.listeners.entry((node, ty)).or_default().push(func);
                Value::Bool(true)
            }
            333 => {
                let Some(node) = node_from(this_val, &vm.heap) else {
                    return Value::Bool(false);
                };
                let (ty, event_val) = match args.first().copied() {
                    Some(Value::Obj(ev_oid)) => {
                        let tkey = vm.heap.intern("type");
                        let ty = vm
                            .heap
                            .get_prop(ev_oid, tkey)
                            .map_or_else(String::new, |(v, _)| v.format(&vm.heap));
                        (ty, Value::Obj(ev_oid))
                    }
                    other => {
                        let ty = other.map_or_else(String::new, |v| v.format(&vm.heap));
                        let ev = vm.heap.alloc_object(None);
                        let tkey = vm.heap.intern("type");
                        let tval = vm.heap.intern(&ty);
                        vm.heap.set_prop(ev, tkey, Value::Str(tval));
                        (ty, Value::Obj(ev))
                    }
                };
                let funcs = self.listeners.get(&(node, ty)).cloned().unwrap_or_default();
                for func in funcs {
                    vm.queue_callback(func, this_val, vec![event_val]);
                }
                Value::Bool(true)
            }
            _ => self.call_dom(id, this_val, args, &mut vm.heap),
        }
    }

    fn run_timers(&mut self, vm: &mut Vm) {
        let pending = std::mem::take(&mut self.timers);
        for (_, func) in pending {
            vm.queue_callback(func, Value::Undefined, Vec::new());
        }
    }
}

impl WebDomHost {
    fn call_dom(&mut self, id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
        match id {
            300 => {
                let b = self.lock_doc().body();
                self.wrap_opt(b, heap)
            }
            301 => {
                let h = self.lock_doc().head();
                self.wrap_opt(h, heap)
            }
            302 => {
                let de = self.lock_doc().document_element();
                self.wrap_opt(de, heap)
            }
            303 => {
                let title = {
                    let doc = self.lock_doc();
                    doc.get_elements_by_tag_name("title")
                        .first()
                        .map_or_else(String::new, |&tid| doc.text_content(tid))
                };
                Value::Str(heap.intern(&title))
            }
            304 => {
                let text = args.first().map_or_else(String::new, |v| v.format(heap));
                let mut doc = self.lock_doc();
                if let Some(&tid) = doc.get_elements_by_tag_name("title").first() {
                    let _ = doc.set_text_content(tid, &text);
                } else if let Some(hid) = doc.head() {
                    let tid = doc.create_element(Namespace::Html, "title", Vec::new());
                    let _ = doc.append_child(hid, tid);
                    let _ = doc.set_text_content(tid, &text);
                }
                Value::Undefined
            }
            305 => {
                let needle = args.first().map_or_else(String::new, |v| v.format(heap));
                let found = self.lock_doc().get_element_by_id(&needle);
                self.wrap_opt(found, heap)
            }
            306..=309 => self.query_dom(id, args, heap),
            310 => {
                let tag = args.first().map_or_else(String::new, |v| v.format(heap));
                let nid = self
                    .lock_doc()
                    .create_element(Namespace::Html, &tag, Vec::new());
                wrap_node(nid, self.node_proto, heap)
            }
            311 => {
                let data = args.first().map_or_else(String::new, |v| v.format(heap));
                let nid = self.lock_doc().create_text_node(&data);
                wrap_node(nid, self.node_proto, heap)
            }
            _ => self.call_node(id, this_val, args, heap),
        }
    }

    fn query_dom(&self, id: u16, args: &[Value], heap: &mut Heap) -> Value {
        let selector = args.first().map_or_else(String::new, |v| v.format(heap));
        let doc = self.lock_doc();
        let nodes = match id {
            306 => doc.get_elements_by_tag_name(&selector),
            307 => doc.get_elements_by_class_name(&selector),
            _ => query_selector(&doc, &selector),
        };
        if id == 308 {
            return self.wrap_opt(nodes.first().copied(), heap);
        }
        let wrapped = nodes
            .into_iter()
            .map(|nid| wrap_node(nid, self.node_proto, heap))
            .collect();
        Value::Obj(heap.alloc_array(wrapped))
    }

    fn call_node(&mut self, id: u16, this_val: Value, args: &[Value], heap: &mut Heap) -> Value {
        let Some(nid) = node_from(this_val, heap) else {
            return Value::Undefined;
        };
        match id {
            312 => Value::Str(heap.intern(&self.lock_doc().text_content(nid))),
            313 => {
                let text = args.first().map_or_else(String::new, |v| v.format(heap));
                let _ = self.lock_doc().set_text_content(nid, &text);
                Value::Undefined
            }
            314 => Value::Str(heap.intern(&megi_html::serialize_fragment(&self.lock_doc(), nid))),
            315 => {
                let html = args.first().map_or_else(String::new, |v| v.format(heap));
                let _ = megi_html::set_inner_html(&mut self.lock_doc(), nid, &html);
                Value::Undefined
            }
            316 => Value::Str(heap.intern(&megi_html::serialize_outer_html(&self.lock_doc(), nid))),
            317 | 319 => {
                let attr = if id == 317 { "id" } else { "class" };
                let s = self
                    .lock_doc()
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .and_then(|e| e.get_attribute(attr))
                    .unwrap_or("")
                    .to_owned();
                Value::Str(heap.intern(&s))
            }
            318 | 320 => {
                let attr = if id == 318 { "id" } else { "class" };
                let val = args.first().map_or_else(String::new, |v| v.format(heap));
                if let Some(el) = self
                    .lock_doc()
                    .try_node_mut(nid)
                    .and_then(|n| n.as_element_mut())
                {
                    el.set_attribute(Attribute::new(attr, &val), true);
                }
                Value::Undefined
            }
            321 => {
                let name = self
                    .lock_doc()
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .map_or_else(|| "#text".to_owned(), |e| e.local_name.to_uppercase());
                Value::Str(heap.intern(&name))
            }
            322 => {
                let children: Vec<Value> = {
                    let doc = self.lock_doc();
                    doc.children_ids(nid)
                        .filter(|&cid| doc.try_node(cid).and_then(|n| n.as_element()).is_some())
                        .map(|cid| wrap_node(cid, self.node_proto, heap))
                        .collect()
                };
                Value::Obj(heap.alloc_array(children))
            }
            323..=325 => {
                let rel = self.lock_doc().try_node(nid).and_then(|n| match id {
                    323 => n.parent,
                    324 => n.first_child,
                    _ => n.next_sibling,
                });
                self.wrap_opt(rel, heap)
            }
            326 => {
                let Some(attr) = args.first().map(|v| v.format(heap)) else {
                    return Value::Null;
                };
                self.lock_doc()
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .and_then(|e| e.get_attribute(&attr))
                    .map_or(Value::Null, |v| Value::Str(heap.intern(v)))
            }
            327 => {
                if let (Some(k), Some(v)) = (
                    args.first().map(|v| v.format(heap)),
                    args.get(1).map(|v| v.format(heap)),
                ) && let Some(el) = self
                    .lock_doc()
                    .try_node_mut(nid)
                    .and_then(|n| n.as_element_mut())
                {
                    el.set_attribute(Attribute::new(&k, &v), true);
                }
                Value::Undefined
            }
            328 => {
                if let Some(k) = args.first().map(|v| v.format(heap))
                    && let Some(el) = self
                        .lock_doc()
                        .try_node_mut(nid)
                        .and_then(|n| n.as_element_mut())
                {
                    el.remove_attribute(&k);
                }
                Value::Undefined
            }
            329 => Value::Bool(args.first().map(|v| v.format(heap)).is_some_and(|k| {
                self.lock_doc()
                    .try_node(nid)
                    .and_then(|n| n.as_element())
                    .is_some_and(|e| e.get_attribute(&k).is_some())
            })),
            330 => {
                let Some(child_val) = args.first().copied() else {
                    return Value::Undefined;
                };
                if let Some(cid) = node_from(child_val, heap) {
                    self.lock_doc().append_child(nid, cid);
                }
                child_val
            }
            331 => {
                let Some(child_val) = args.first().copied() else {
                    return Value::Null;
                };
                if let Some(cid) = node_from(child_val, heap) {
                    let _ = self.lock_doc().remove_child(nid, cid);
                }
                child_val
            }
            _ => Value::Undefined,
        }
    }
}

fn install_accessor(
    heap: &mut Heap,
    obj: ObjId,
    name: &str,
    get_id: Option<u16>,
    set_id: Option<u16>,
) {
    let key = heap.intern(name);
    let aid = heap.alloc_accessor(Accessor {
        get: get_id.map(Value::NativeFunc),
        set: set_id.map(Value::NativeFunc),
    });
    heap.set_prop(obj, key, Value::Accessor(aid));
}

fn install_node_prototype(heap: &mut Heap, global_obj: ObjId) -> ObjId {
    let proto = heap.alloc_object(None);
    let proto_key = heap.intern("__MegiNodeProto");
    heap.set_prop(global_obj, proto_key, Value::Obj(proto));
    for (name, get_id, set_id) in [
        ("textContent", Some(312_u16), Some(313_u16)),
        ("innerHTML", Some(314), Some(315)),
        ("outerHTML", Some(316), None),
        ("id", Some(317), Some(318)),
        ("className", Some(319), Some(320)),
        ("tagName", Some(321), None),
        ("nodeName", Some(321), None),
        ("children", Some(322), None),
        ("parentNode", Some(323), None),
        ("firstChild", Some(324), None),
        ("nextSibling", Some(325), None),
    ] {
        install_accessor(heap, proto, name, get_id, set_id);
    }
    for (name, id) in [
        ("getAttribute", 326_u16),
        ("setAttribute", 327),
        ("removeAttribute", 328),
        ("hasAttribute", 329),
        ("appendChild", 330),
        ("removeChild", 331),
        ("addEventListener", 332),
        ("dispatchEvent", 333),
    ] {
        let key = heap.intern(name);
        heap.set_prop(proto, key, Value::NativeFunc(id));
    }
    proto
}

fn install_document_global(heap: &mut Heap, global_obj: ObjId, url: &str) {
    let doc = heap.alloc_object(None);
    for (name, get_id, set_id) in [
        ("body", Some(300_u16), None),
        ("head", Some(301), None),
        ("documentElement", Some(302), None),
        ("title", Some(303), Some(304)),
    ] {
        install_accessor(heap, doc, name, get_id, set_id);
    }
    for (name, id) in [
        ("getElementById", 305_u16),
        ("getElementsByTagName", 306),
        ("getElementsByClassName", 307),
        ("querySelector", 308),
        ("querySelectorAll", 309),
        ("createElement", 310),
        ("createTextNode", 311),
    ] {
        let key = heap.intern(name);
        heap.set_prop(doc, key, Value::NativeFunc(id));
    }
    let url_key = heap.intern("URL");
    let url_val = heap.intern(url);
    heap.set_prop(doc, url_key, Value::Str(url_val));
    let doc_key = heap.intern("document");
    heap.set_prop(global_obj, doc_key, Value::Obj(doc));
    let win_key = heap.intern("window");
    heap.set_prop(global_obj, win_key, Value::Obj(global_obj));
}

fn wrap_node(id: NodeId, node_proto: ObjId, heap: &mut Heap) -> Value {
    let obj = heap.alloc_object(Some(node_proto));
    let key = heap.intern("__node");
    heap.set_prop(obj, key, Value::from_f64(f64::from(id.get())));
    Value::Obj(obj)
}

fn node_from(value: Value, heap: &Heap) -> Option<NodeId> {
    let Value::Obj(obj) = value else {
        return None;
    };
    let key = {
        let object = heap.object(obj)?;
        let shape = heap.shape(object.shape);
        shape
            .props
            .iter()
            .find(|&(&k, _)| heap.get_str(k) == "__node")
            .and_then(|(_, &slot)| object.slots.get(slot as usize).copied())?
    };
    NodeId::from_raw(u32::try_from(key.to_i32(heap)).ok()?)
}

fn query_selector(doc: &Document, selector: &str) -> Vec<NodeId> {
    if let Some(id) = selector.strip_prefix('#') {
        return doc.get_element_by_id(id).into_iter().collect();
    }
    if let Some(class) = selector.strip_prefix('.') {
        return doc.get_elements_by_class_name(class);
    }
    doc.get_elements_by_tag_name(selector)
}
