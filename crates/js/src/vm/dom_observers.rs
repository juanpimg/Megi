//! `MutationObserver` for the native VM (WHATWG DOM §4.4.1).
//!
//! Mutations in this VM go straight to `megi_core::Document` from many call
//! sites, so instead of recording at each one, registrations keep a snapshot
//! of the observed surface (attributes, child lists, character data) and the
//! microtask checkpoint diffs it — the same delivery timing the spec's
//! "notify mutation observers" microtask uses. Value-equal rewrites produce
//! no record, which also keeps self-triggering callbacks terminating.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use megi_core::{Document, NodeId};

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::{throw_named, wrap_node_in};
use super::value::{FuncId, ObjId, Value};

/// One `observe()` registration with its last-delivered snapshot.
pub(crate) struct MutationRegistration {
    pub observer: ObjId,
    pub callback: FuncId,
    pub target: NodeId,
    pub attributes: bool,
    pub child_list: bool,
    pub subtree: bool,
    pub character_data: bool,
    pub attribute_filter: Vec<String>,
    pub attrs_snapshot: HashMap<NodeId, Vec<(String, String)>>,
    pub children_snapshot: HashMap<NodeId, Vec<NodeId>>,
    pub text_snapshot: HashMap<NodeId, String>,
}

fn scope_nodes(doc: &Document, reg: &MutationRegistration) -> Vec<NodeId> {
    let mut nodes = vec![reg.target];
    if reg.subtree {
        for descendant in doc.descendants(reg.target) {
            if descendant != reg.target && !nodes.contains(&descendant) {
                nodes.push(descendant);
            }
        }
    }
    nodes
}

fn capture_attrs(doc: &Document, node: NodeId, filter: &[String]) -> Vec<(String, String)> {
    let Some(element) = doc.try_node(node).and_then(|n| n.as_element()) else {
        return Vec::new();
    };
    let mut attrs: Vec<(String, String)> = element
        .attributes
        .iter()
        .filter(|attr| filter.is_empty() || filter.iter().any(|f| f == &attr.local_name))
        .map(|attr| (attr.local_name.clone(), attr.value.clone()))
        .collect();
    attrs.sort();
    attrs
}

fn make_record(
    vm: &mut Vm,
    doc: &Document,
    node_proto: ObjId,
    target: NodeId,
    ty: &str,
    props: &[(&str, Value)],
) -> Value {
    let record = vm.heap.alloc_object(None);
    let type_key = vm.heap.intern("type");
    let type_val = vm.heap.intern(ty);
    vm.heap.set_prop(record, type_key, Value::Str(type_val));
    let target_val = wrap_node_in(doc, target, node_proto, &mut vm.heap);
    let target_key = vm.heap.intern("target");
    vm.heap.set_prop(record, target_key, target_val);
    for (name, value) in props {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(record, key, *value);
    }
    Value::Obj(record)
}

fn poll_registration(
    vm: &mut Vm,
    doc: &Document,
    node_proto: ObjId,
    reg: &mut MutationRegistration,
) -> Vec<Value> {
    let mut records = Vec::new();
    let scope = scope_nodes(doc, reg);
    let scope_set: HashSet<NodeId> = scope.iter().copied().collect();

    if reg.attributes {
        for &node in &scope {
            let current = capture_attrs(doc, node, &reg.attribute_filter);
            if let Some(previous) = reg.attrs_snapshot.get(&node) {
                let previous = previous.clone();
                for (name, value) in &current {
                    let old = previous
                        .iter()
                        .find(|(n, _)| n == name)
                        .map(|(_, v)| v.clone());
                    if old.as_ref() != Some(value) {
                        let name_id = vm.heap.intern(name);
                        let old_val = old.map_or(Value::Null, |v| {
                            let id = vm.heap.intern(&v);
                            Value::Str(id)
                        });
                        records.push(make_record(
                            vm,
                            doc,
                            node_proto,
                            node,
                            "attributes",
                            &[
                                ("attributeName", Value::Str(name_id)),
                                ("oldValue", old_val),
                            ],
                        ));
                    }
                }
                for (name, old) in &previous {
                    if !current.iter().any(|(n, _)| n == name) {
                        let name_id = vm.heap.intern(name);
                        let old_id = vm.heap.intern(old);
                        records.push(make_record(
                            vm,
                            doc,
                            node_proto,
                            node,
                            "attributes",
                            &[
                                ("attributeName", Value::Str(name_id)),
                                ("oldValue", Value::Str(old_id)),
                            ],
                        ));
                    }
                }
            }
            reg.attrs_snapshot.insert(node, current);
        }
        reg.attrs_snapshot
            .retain(|node, _| scope_set.contains(node));
    }

    if reg.child_list {
        for &node in &scope {
            let current: Vec<NodeId> = doc.children_ids(node).collect();
            if let Some(previous) = reg.children_snapshot.get(&node) {
                let previous = previous.clone();
                let added: Vec<NodeId> = current
                    .iter()
                    .copied()
                    .filter(|child| !previous.contains(child))
                    .collect();
                let removed: Vec<NodeId> = previous
                    .iter()
                    .copied()
                    .filter(|child| !current.contains(child))
                    .collect();
                if !added.is_empty() || !removed.is_empty() {
                    let wrap_all = |vm: &mut Vm, nodes: &[NodeId]| {
                        let wrapped: Vec<Value> = nodes
                            .iter()
                            .map(|&child| wrap_node_in(doc, child, node_proto, &mut vm.heap))
                            .collect();
                        let array = vm.heap.alloc_array(wrapped);
                        Value::Obj(array)
                    };
                    let added_val = wrap_all(vm, &added);
                    let removed_val = wrap_all(vm, &removed);
                    records.push(make_record(
                        vm,
                        doc,
                        node_proto,
                        node,
                        "childList",
                        &[("addedNodes", added_val), ("removedNodes", removed_val)],
                    ));
                }
            }
            reg.children_snapshot.insert(node, current);
        }
        reg.children_snapshot
            .retain(|node, _| scope_set.contains(node));
    }

    if reg.character_data {
        for &node in &scope {
            let is_text = matches!(
                doc.try_node(node).map(|n| &n.kind),
                Some(
                    megi_core::NodeKind::Text(_)
                        | megi_core::NodeKind::Comment(_)
                        | megi_core::NodeKind::ProcessingInstruction { .. }
                )
            );
            if !is_text {
                continue;
            }
            let current = doc.text_content(node);
            if let Some(previous) = reg.text_snapshot.get(&node)
                && *previous != current
            {
                let old_id = vm.heap.intern(previous);
                records.push(make_record(
                    vm,
                    doc,
                    node_proto,
                    node,
                    "characterData",
                    &[("oldValue", Value::Str(old_id))],
                ));
            }
            reg.text_snapshot.insert(node, current);
        }
        reg.text_snapshot.retain(|node, _| scope_set.contains(node));
    }

    records
}

/// Handles native ids `614..=616` (`observe`/`disconnect`/`takeRecords`).
pub(super) fn handle_observer_method(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    let Value::Obj(observer) = this_val else {
        return Value::Undefined;
    };
    match id {
        614 => {
            // observe(target, options)
            let Some(target) = args.first().and_then(|v| node_from(*v, &vm.heap)) else {
                throw_named(
                    vm,
                    "TypeError",
                    "MutationObserver.observe: parameter 1 is not of type 'Node'",
                );
                return Value::Undefined;
            };
            let opts = args.get(1).copied();
            let opt_bool = |name: &str| -> Option<bool> {
                let Value::Obj(obj) = opts? else {
                    return None;
                };
                prop_by_name(obj, name, &vm.heap).map(|v| v.to_bool(&vm.heap))
            };
            let attribute_filter: Vec<String> = match opts {
                Some(Value::Obj(obj)) => prop_by_name(obj, "attributeFilter", &vm.heap)
                    .and_then(|v| match v {
                        Value::Obj(array) => vm.heap.array_elements(array),
                        _ => None,
                    })
                    .map_or_else(Vec::new, |els| {
                        els.iter().map(|v| v.format(&vm.heap)).collect()
                    }),
                _ => Vec::new(),
            };
            let attributes = opt_bool("attributes").unwrap_or_else(|| {
                !attribute_filter.is_empty() || opt_bool("attributeOldValue").unwrap_or(false)
            });
            let child_list = opt_bool("childList").unwrap_or(false);
            let character_data = opt_bool("characterData").unwrap_or(false);
            if !attributes && !child_list && !character_data {
                throw_named(
                    vm,
                    "TypeError",
                    "MutationObserver.observe: An invalid/not suppported type of options specified",
                );
                return Value::Undefined;
            }
            let callback = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .mutation_callbacks
                .get(&observer)
                .copied();
            let Some(callback) = callback else {
                return Value::Undefined;
            };
            let subtree = opt_bool("subtree").unwrap_or(false);
            let mut reg = MutationRegistration {
                observer,
                callback,
                target,
                attributes,
                child_list,
                subtree,
                character_data,
                attribute_filter,
                attrs_snapshot: HashMap::new(),
                children_snapshot: HashMap::new(),
                text_snapshot: HashMap::new(),
            };
            {
                let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let scope = scope_nodes(&document, &reg);
                for node in scope {
                    if attributes {
                        let attrs = capture_attrs(&document, node, &reg.attribute_filter);
                        reg.attrs_snapshot.insert(node, attrs);
                    }
                    if child_list {
                        let children: Vec<NodeId> = document.children_ids(node).collect();
                        reg.children_snapshot.insert(node, children);
                    }
                    if character_data {
                        let text = document.text_content(node);
                        reg.text_snapshot.insert(node, text);
                    }
                }
            }
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.mutation_registrations
                .retain(|existing| !(existing.observer == observer && existing.target == target));
            st.mutation_registrations.push(reg);
            Value::Undefined
        }
        615 => {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.mutation_registrations.retain(|r| r.observer != observer);
            st.mutation_callbacks.remove(&observer);
            Value::Undefined
        }
        616 => {
            // takeRecords(): poll this observer synchronously and hand back
            // the records instead of queueing a callback delivery.
            let node_proto = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .node_proto;
            let mut regs = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                std::mem::take(&mut st.mutation_registrations)
            };
            let mut records: Vec<Value> = Vec::new();
            {
                let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
                for reg in regs.iter_mut() {
                    if reg.observer == observer {
                        records.extend(poll_registration(vm, &document, node_proto, reg));
                    }
                }
            }
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let mut restored = std::mem::take(&mut st.mutation_registrations);
                restored.append(&mut regs);
                st.mutation_registrations = restored;
            }
            let array = vm.heap.alloc_array(records);
            Value::Obj(array)
        }
        _ => Value::Undefined,
    }
}

/// Polls every registration; queues one callback per observer with records.
/// Returns how many observer callbacks were queued (0 = fully settled).
pub(super) fn poll_and_queue(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    let mut regs = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.mutation_registrations)
    };
    let node_proto = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .node_proto;
    let deliveries: Vec<(ObjId, FuncId, Vec<Value>)> = {
        let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
        let mut by_observer: Vec<(ObjId, FuncId, Vec<Value>)> = Vec::new();
        for reg in regs.iter_mut() {
            let records = poll_registration(vm, &document, node_proto, reg);
            if records.is_empty() {
                continue;
            }
            if let Some(entry) = by_observer.iter_mut().find(|(o, _, _)| *o == reg.observer) {
                entry.2.extend(records);
            } else {
                by_observer.push((reg.observer, reg.callback, records));
            }
        }
        by_observer
    };
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        // Registrations added while polling (none expected synchronously)
        // keep their place ahead of the restored ones.
        let mut restored = std::mem::take(&mut st.mutation_registrations);
        restored.append(&mut regs);
        st.mutation_registrations = restored;
    }
    let queued = deliveries.len();
    for (observer, callback, records) in deliveries {
        let array = vm.heap.alloc_array(records);
        vm.queue_callback(
            callback,
            Value::Obj(observer),
            vec![Value::Obj(array), Value::Obj(observer)],
        );
    }
    queued
}

// ---------------------------------------------------------------------------
// IntersectionObserver (W3C Intersection Observer §2, §3.2)
//
// Geometry comes from the same layout provider that backs
// getBoundingClientRect; entries are computed at the microtask checkpoint
// (after the layout the script stage can see), with first-delivery plus
// threshold-crossing semantics.
// ---------------------------------------------------------------------------

/// One rootMargin side as written (`10px` or `5%`).
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct IoMargin {
    pub px: f64,
    pub pct: f64,
}

/// Per-observer configuration captured at construction.
#[derive(Clone, Debug)]
pub(super) struct IoConfig {
    pub thresholds: Vec<f64>,
    pub root: Option<NodeId>,
    pub margins: [IoMargin; 4],
}

/// One observed target with its delivery state.
#[derive(Clone, Debug)]
pub(super) struct IoRegistration {
    pub observer: ObjId,
    pub callback: FuncId,
    pub target: NodeId,
    pub thresholds: Vec<f64>,
    pub root: Option<NodeId>,
    pub margins: [IoMargin; 4],
    delivered: bool,
    last_satisfied: usize,
    last_intersecting: bool,
}

fn parse_io_margin_side(token: &str) -> Option<IoMargin> {
    if let Some(v) = token.strip_suffix('%') {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|px| IoMargin { px: 0.0, pct: px })
    } else if let Some(v) = token.strip_suffix("px") {
        v.trim()
            .parse::<f64>()
            .ok()
            .filter(|v| v.is_finite())
            .map(|px| IoMargin { px, pct: 0.0 })
    } else {
        None
    }
}

fn parse_io_root_margin(text: &str) -> Option<[IoMargin; 4]> {
    let sides: Vec<IoMargin> = text
        .split_whitespace()
        .map(|t| parse_io_margin_side(t).unwrap_or_default())
        .collect();
    Some(match sides.as_slice() {
        [all] => [*all; 4],
        [vertical, horizontal] => [*vertical, *horizontal, *vertical, *horizontal],
        [top, horizontal, bottom] => [*top, *horizontal, *bottom, *horizontal],
        [top, right, bottom, left] => [*top, *right, *bottom, *left],
        _ => return None,
    })
}

fn format_io_margins(margins: &[IoMargin; 4]) -> String {
    margins
        .iter()
        .map(|m| {
            if m.pct != 0.0 {
                format!("{}%", m.pct)
            } else {
                format!("{}px", m.px)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn io_rect_obj(vm: &mut Vm, rect: (f64, f64, f64, f64)) -> Value {
    let (x, y, w, h) = rect;
    let obj = vm.heap.alloc_object(None);
    for (name, value) in [
        ("x", x),
        ("y", y),
        ("width", w),
        ("height", h),
        ("top", y),
        ("left", x),
        ("right", x + w),
        ("bottom", y + h),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(obj, key, Value::from_f64(value));
    }
    Value::Obj(obj)
}

#[cfg(any(feature = "js", feature = "native-vm"))]
fn io_target_rect(
    provider: &Option<crate::providers::LayoutProvider>,
    doc: &Document,
    node: NodeId,
) -> Option<(f64, f64, f64, f64)> {
    let provider = provider.as_ref()?;
    let rect = provider(doc, node)?;
    Some((
        f64::from(rect.border_box.0),
        f64::from(rect.border_box.1),
        f64::from(rect.border_box.2),
        f64::from(rect.border_box.3),
    ))
}

/// Computes the delivery entry for one registration, updating its delivery
/// state. `None` means nothing changed since the last delivery.
#[cfg(any(feature = "js", feature = "native-vm"))]
fn io_poll_one(
    vm: &mut Vm,
    doc: &Document,
    node_proto: ObjId,
    layout: &Option<crate::providers::LayoutProvider>,
    viewport: &Option<crate::providers::ViewportProvider>,
    now_ms: f64,
    reg: &mut IoRegistration,
) -> Option<Value> {
    let target_rect = io_target_rect(layout, doc, reg.target)?;
    let (root_rect_raw, root_is_viewport) = match reg.root {
        Some(root) => (io_target_rect(layout, doc, root)?, false),
        None => {
            let (w, h) = match viewport {
                Some(vp) => {
                    let info = vp();
                    (f64::from(info.width), f64::from(info.height))
                }
                None => (1280.0, 720.0),
            };
            ((0.0, 0.0, w, h), true)
        }
    };
    let _ = root_is_viewport;
    let resolve = |margin: IoMargin, basis: f64| margin.px + margin.pct / 100.0 * basis;
    let (rx, ry, rw, rh) = root_rect_raw;
    let root_rect = (
        rx - resolve(reg.margins[3], rw),
        ry - resolve(reg.margins[0], rh),
        rw + resolve(reg.margins[1], rw) + resolve(reg.margins[3], rw),
        rh + resolve(reg.margins[0], rh) + resolve(reg.margins[2], rh),
    );
    let (tx, ty, tw, th) = target_rect;
    let ix1 = tx.max(root_rect.0);
    let iy1 = ty.max(root_rect.1);
    let ix2 = (tx + tw).min(root_rect.0 + root_rect.2);
    let iy2 = (ty + th).min(root_rect.1 + root_rect.3);
    let iw = (ix2 - ix1).max(0.0);
    let ih = (iy2 - iy1).max(0.0);
    let target_area = tw.max(0.0) * th.max(0.0);
    let is_intersecting = if target_area > 0.0 {
        iw > 0.0 && ih > 0.0
    } else {
        ix2 >= ix1
            && iy2 >= iy1
            && tx >= root_rect.0
            && ty >= root_rect.1
            && tx <= root_rect.0 + root_rect.2
            && ty <= root_rect.1 + root_rect.3
    };
    let ratio = if target_area > 0.0 {
        (iw * ih / target_area).clamp(0.0, 1.0)
    } else if is_intersecting {
        1.0
    } else {
        0.0
    };
    let satisfied = reg
        .thresholds
        .iter()
        .filter(|&&t| {
            if t == 0.0 {
                is_intersecting
            } else {
                ratio >= t
            }
        })
        .count();
    if reg.delivered && satisfied == reg.last_satisfied && is_intersecting == reg.last_intersecting
    {
        return None;
    }
    reg.delivered = true;
    reg.last_satisfied = satisfied;
    reg.last_intersecting = is_intersecting;

    let entry = vm.heap.alloc_object(None);
    let target_val = wrap_node_in(doc, reg.target, node_proto, &mut vm.heap);
    for (name, value) in [
        ("target", target_val),
        ("isIntersecting", Value::Bool(is_intersecting)),
        ("intersectionRatio", Value::from_f64(ratio)),
        ("time", Value::from_f64(now_ms)),
    ] {
        let key = vm.heap.intern(name);
        vm.heap.set_prop(entry, key, value);
    }
    let bounding = io_rect_obj(vm, target_rect);
    let key = vm.heap.intern("boundingClientRect");
    vm.heap.set_prop(entry, key, bounding);
    let inter = io_rect_obj(vm, (ix1, iy1, iw, ih));
    let key = vm.heap.intern("intersectionRect");
    vm.heap.set_prop(entry, key, inter);
    let root_bounds = io_rect_obj(vm, root_rect);
    let key = vm.heap.intern("rootBounds");
    vm.heap.set_prop(entry, key, root_bounds);
    Some(Value::Obj(entry))
}

/// Handles native ids `634..=638` (IntersectionObserver ctor and methods).
pub(super) fn handle_io_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    match id {
        634 => {
            // IntersectionObserver(callback, options?)
            let Some(Value::Func(callback)) = args.first().copied() else {
                throw_named(
                    vm,
                    "TypeError",
                    "IntersectionObserver constructor: Argument 1 is not callable.",
                );
                return Value::Undefined;
            };
            let opts = args.get(1).copied();
            let opt_obj = match opts {
                Some(Value::Obj(o)) => Some(o),
                _ => None,
            };
            let opt_val = |name: &str| opt_obj.and_then(|o| prop_by_name(o, name, &vm.heap));
            // thresholds: number | number[] (default [0])
            let mut thresholds: Vec<f64> = vec![0.0];
            if let Some(v) = opt_val("threshold") {
                let nums: Vec<f64> = match v {
                    Value::Obj(array) => {
                        vm.heap.array_elements(array).map_or_else(Vec::new, |els| {
                            els.iter().map(|e| e.to_f64(&vm.heap)).collect()
                        })
                    }
                    other => vec![other.to_f64(&vm.heap)],
                };
                if nums.iter().all(|n| (0.0..=1.0).contains(n)) && !nums.is_empty() {
                    thresholds = nums;
                } else if !nums.is_empty() {
                    throw_named(
                        vm,
                        "RangeError",
                        "IntersectionObserver threshold value is out of range",
                    );
                    return Value::Undefined;
                }
            }
            let root = match opt_val("root") {
                Some(Value::Obj(o)) => node_from(Value::Obj(o), &vm.heap),
                _ => None,
            };
            let margin_text =
                opt_val("rootMargin").map_or_else(String::new, |v| v.format(&vm.heap));
            let margins = parse_io_root_margin(&margin_text).unwrap_or([IoMargin::default(); 4]);

            let obj = vm.heap.alloc_object(None);
            for (name, mid) in [
                ("observe", 635_u16),
                ("unobserve", 636),
                ("disconnect", 637),
                ("takeRecords", 638),
            ] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(obj, key, Value::NativeFunc(mid));
            }
            let thresh_values: Vec<Value> =
                thresholds.iter().map(|t| Value::from_f64(*t)).collect();
            let thresh_array = vm.heap.alloc_array(thresh_values);
            let tk = vm.heap.intern("thresholds");
            vm.heap.set_prop(obj, tk, Value::Obj(thresh_array));
            let mk = vm.heap.intern("rootMargin");
            let margin_str = vm.heap.intern(&format_io_margins(&margins));
            vm.heap.set_prop(obj, mk, Value::Str(margin_str));
            let rk = vm.heap.intern("root");
            let root_val = match root {
                Some(root_node) => {
                    let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                    let node_proto = state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .node_proto;
                    wrap_node_in(&guard, root_node, node_proto, &mut vm.heap)
                }
                None => Value::Null,
            };
            vm.heap.set_prop(obj, rk, root_val);

            #[cfg(any(feature = "js", feature = "native-vm"))]
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .intersection_configs
                .insert(
                    obj,
                    IoConfig {
                        thresholds,
                        root,
                        margins,
                    },
                );
            let _ = callback;
            // Stash the callback on the object for observe() to find.
            let ck = vm.heap.intern("__ioCallback");
            vm.heap.set_prop(obj, ck, Value::Func(callback));
            Value::Obj(obj)
        }
        635 => {
            // observe(target)
            let Value::Obj(observer) = this_val else {
                return Value::Undefined;
            };
            let Some(target) = args.first().and_then(|v| node_from(*v, &vm.heap)) else {
                throw_named(
                    vm,
                    "TypeError",
                    "IntersectionObserver.observe: parameter 1 is not of type 'Element'",
                );
                return Value::Undefined;
            };
            let callback = match prop_by_name(observer, "__ioCallback", &vm.heap) {
                Some(Value::Func(f)) => f,
                _ => return Value::Undefined,
            };
            #[cfg(any(feature = "js", feature = "native-vm"))]
            {
                let config = {
                    let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.intersection_configs.get(&observer).cloned()
                };
                let Some(config) = config else {
                    return Value::Undefined;
                };
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.intersection_registrations
                    .retain(|r| !(r.observer == observer && r.target == target));
                st.intersection_registrations.push(IoRegistration {
                    observer,
                    callback,
                    target,
                    thresholds: config.thresholds,
                    root: config.root,
                    margins: config.margins,
                    delivered: false,
                    last_satisfied: 0,
                    last_intersecting: false,
                });
            }
            Value::Undefined
        }
        636 => {
            let Value::Obj(observer) = this_val else {
                return Value::Undefined;
            };
            if let Some(target) = args.first().and_then(|v| node_from(*v, &vm.heap)) {
                #[cfg(any(feature = "js", feature = "native-vm"))]
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .intersection_registrations
                    .retain(|r| !(r.observer == observer && r.target == target));
            }
            Value::Undefined
        }
        637 => {
            let Value::Obj(observer) = this_val else {
                return Value::Undefined;
            };
            #[cfg(any(feature = "js", feature = "native-vm"))]
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .intersection_registrations
                .retain(|r| r.observer != observer);
            Value::Undefined
        }
        638 => {
            // takeRecords(): poll synchronously, return pending entries.
            let Value::Obj(observer) = this_val else {
                return Value::Obj(vm.heap.alloc_array(Vec::new()));
            };
            let entries = poll_intersection_observer(vm, doc, state, Some(observer));
            Value::Obj(vm.heap.alloc_array(entries))
        }
        _ => Value::Undefined,
    }
}

/// Polls registrations (all, or one observer) and returns entry values per
/// observer, marking them delivered. Used by both checkpoint delivery and
/// takeRecords().
#[cfg(any(feature = "js", feature = "native-vm"))]
fn poll_intersection_observer(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
    only: Option<ObjId>,
) -> Vec<Value> {
    let (layout, viewport, node_proto, now_ms) = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        (
            st.layout.clone(),
            st.viewport.clone(),
            st.node_proto,
            st.now_ms as f64,
        )
    };
    let mut regs = {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut st.intersection_registrations)
    };
    let mut entries = Vec::new();
    {
        let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
        for reg in regs.iter_mut() {
            if only.is_some_and(|observer| observer != reg.observer) {
                continue;
            }
            if let Some(entry) =
                io_poll_one(vm, &document, node_proto, &layout, &viewport, now_ms, reg)
            {
                entries.push(entry);
            }
        }
    }
    {
        let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
        let mut restored = std::mem::take(&mut st.intersection_registrations);
        restored.append(&mut regs);
        st.intersection_registrations = restored;
    }
    entries
}

/// Checkpoint delivery: computes entries for every registration and queues
/// one callback per observer with changed entries. Returns queued count.
pub(super) fn poll_and_queue_intersection(
    vm: &mut Vm,
    doc: &Arc<Mutex<Document>>,
    state: &Arc<Mutex<NativeHostState>>,
) -> usize {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let (layout, viewport, node_proto, now_ms) = {
            let st = state.lock().unwrap_or_else(PoisonError::into_inner);
            (
                st.layout.clone(),
                st.viewport.clone(),
                st.node_proto,
                st.now_ms as f64,
            )
        };
        let mut regs = {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            std::mem::take(&mut st.intersection_registrations)
        };
        let deliveries: Vec<(ObjId, FuncId, Vec<Value>)> = {
            let document = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let mut by_observer: Vec<(ObjId, FuncId, Vec<Value>)> = Vec::new();
            for reg in regs.iter_mut() {
                if let Some(entry) =
                    io_poll_one(vm, &document, node_proto, &layout, &viewport, now_ms, reg)
                {
                    if let Some(existing) =
                        by_observer.iter_mut().find(|(o, _, _)| *o == reg.observer)
                    {
                        existing.2.push(entry);
                    } else {
                        by_observer.push((reg.observer, reg.callback, vec![entry]));
                    }
                }
            }
            by_observer
        };
        {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let mut restored = std::mem::take(&mut st.intersection_registrations);
            restored.append(&mut regs);
            st.intersection_registrations = restored;
        }
        let queued = deliveries.len();
        for (observer, callback, entries) in deliveries {
            let array = vm.heap.alloc_array(entries);
            vm.queue_callback(
                callback,
                Value::Obj(observer),
                vec![Value::Obj(array), Value::Obj(observer)],
            );
        }
        queued
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    {
        let _ = (vm, doc, state);
        0
    }
}
