//! IntersectionObserver entry computation and checkpoint delivery
//! (W3C Intersection Observer §3.2): polls registrations against the
//! layout provider and queues callbacks whose threshold state changed.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;
#[cfg(feature = "native-vm")]
use megi_core::NodeId;

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::dom_interfaces::{throw_named, wrap_node_in};
#[cfg(feature = "native-vm")]
use super::dom_intersection::{IoConfig, IoMargin, IoRegistration};
use super::dom_intersection::{format_io_margins, parse_io_root_margin};
#[cfg(feature = "native-vm")]
use super::value::FuncId;
use super::value::{ObjId, Value};

#[cfg_attr(not(feature = "native-vm"), allow(dead_code))]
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

#[cfg(feature = "native-vm")]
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
#[cfg(feature = "native-vm")]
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
            let Some(margins) = parse_io_root_margin(&margin_text) else {
                throw_named(
                    vm,
                    "SyntaxError",
                    "IntersectionObserver rootMargin is invalid",
                );
                return Value::Undefined;
            };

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

            #[cfg(feature = "native-vm")]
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
            #[cfg(feature = "native-vm")]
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
            #[cfg(not(feature = "native-vm"))]
            let _ = (observer, target, callback);
            Value::Undefined
        }
        636 => {
            let Value::Obj(observer) = this_val else {
                return Value::Undefined;
            };
            if let Some(target) = args.first().and_then(|v| node_from(*v, &vm.heap)) {
                #[cfg(feature = "native-vm")]
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .intersection_registrations
                    .retain(|r| !(r.observer == observer && r.target == target));
                #[cfg(not(feature = "native-vm"))]
                let _ = (observer, target);
            }
            Value::Undefined
        }
        637 => {
            let Value::Obj(observer) = this_val else {
                return Value::Undefined;
            };
            #[cfg(feature = "native-vm")]
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .intersection_registrations
                .retain(|r| r.observer != observer);
            #[cfg(not(feature = "native-vm"))]
            let _ = observer;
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
#[cfg(not(feature = "native-vm"))]
fn poll_intersection_observer(
    _vm: &mut Vm,
    _doc: &Arc<Mutex<Document>>,
    _state: &Arc<Mutex<NativeHostState>>,
    _only: Option<ObjId>,
) -> Vec<Value> {
    Vec::new()
}

#[cfg(feature = "native-vm")]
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
    #[cfg(feature = "native-vm")]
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
    #[cfg(not(feature = "native-vm"))]
    {
        let _ = (vm, doc, state);
        0
    }
}
