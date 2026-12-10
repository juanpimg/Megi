//! Network (`fetch`, `XMLHttpRequest`, `WebSocket`), Canvas 2D, and `requestAnimationFrame`
//! handlers for `DomRuntime`. Zero `boa_engine`, zero `unsafe`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::Vm;
use super::dom_host_state::{NativeHostState, node_from, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Dispatches native ids `401..=419 | 427..=430 | 581..=601 | 621..=632 | 645`.
pub(super) fn handle_net_canvas_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    vm: &mut Vm,
) -> Value {
    match id {
        401 => super::dom_fetch::handle_fetch(args, state, vm),
        402 | 403 => super::dom_fetch::handle_fetch_response_method(id, this_val, &mut vm.heap),
        404 => super::dom_xhr_ws::create_xhr(state, &mut vm.heap),
        405..=409 => super::dom_xhr_ws::handle_xhr_method(id, this_val, args, state, vm),
        410 => super::dom_xhr_ws::create_websocket(args, state, vm),
        411 | 412 => super::dom_xhr_ws::handle_ws_method(id, this_val, args, state, &mut vm.heap),
        413 => handle_get_context(this_val, args, state, doc, &mut vm.heap),
        414..=417 | 427..=430 | 581..=601 => {
            super::dom_canvas_ops::handle_canvas_op(id, this_val, args, state, &mut vm.heap)
        }
        418 => {
            let Some(Value::Func(func)) = args.first().copied() else {
                return Value::Int(0);
            };
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let rid = st.next_raf;
            st.next_raf = st.next_raf.saturating_add(1);
            st.raf_timers.push((rid, func));
            Value::Int(rid as i32)
        }
        419 => {
            let rid = args.first().map_or(0, |v| v.to_i32(&vm.heap));
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.raf_timers.retain(|(id, _)| *id as i32 != rid);
            Value::Undefined
        }
        621 => {
            // AbortController constructor (DOM §4.1): { signal, abort() }.
            let signal = vm.heap.alloc_object(None);
            let aborted_key = vm.heap.intern("aborted");
            vm.heap.set_prop(signal, aborted_key, Value::Bool(false));
            for (name, mid) in [("addEventListener", 663_u16), ("removeEventListener", 665)] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(signal, key, Value::NativeFunc(mid));
            }
            let controller = vm.heap.alloc_object(None);
            let signal_key = vm.heap.intern("signal");
            vm.heap.set_prop(controller, signal_key, Value::Obj(signal));
            let abort_key = vm.heap.intern("abort");
            vm.heap
                .set_prop(controller, abort_key, Value::NativeFunc(622));
            Value::Obj(controller)
        }
        622 => {
            if let Value::Obj(controller) = this_val
                && let Some(Value::Obj(signal)) = prop_by_name(controller, "signal", &vm.heap)
            {
                let aborted_key = vm.heap.intern("aborted");
                vm.heap.set_prop(signal, aborted_key, Value::Bool(true));
                let listeners = state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .signal_listeners
                    .get(&signal)
                    .cloned()
                    .unwrap_or_default();
                if !listeners.is_empty() {
                    let ev = vm.heap.alloc_object(None);
                    let type_key = vm.heap.intern("type");
                    let type_id = vm.heap.intern("abort");
                    vm.heap.set_prop(ev, type_key, Value::Str(type_id));
                    for func in listeners {
                        vm.queue_callback(func, Value::Obj(signal), vec![Value::Obj(ev)]);
                    }
                }
            }
            Value::Undefined
        }
        663 => {
            // AbortSignal.addEventListener("abort", fn) (native fallback;
            // the prelude AbortSignal normally replaces this).
            if let (Value::Obj(signal), Some(Value::Func(func))) = (this_val, args.get(1).copied())
            {
                let ty = args
                    .first()
                    .map_or_else(String::new, |v| v.format(&vm.heap));
                if ty == "abort" {
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .signal_listeners
                        .entry(signal)
                        .or_default()
                        .push(func);
                }
            }
            Value::Undefined
        }
        665 => {
            if let (Value::Obj(signal), Some(Value::Func(func))) = (this_val, args.get(1).copied())
            {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(list) = st.signal_listeners.get_mut(&signal) {
                    list.retain(|f| *f != func);
                }
            }
            Value::Undefined
        }
        664 => super::dom_fetch::handle_fetch_native_bridge(args, state, vm),
        623 => {
            // ReadableStream.getReader(): reader over the buffered bytes.
            let Value::Obj(stream) = this_val else {
                return Value::Undefined;
            };
            let reader = vm.heap.alloc_object(None);
            let stream_key = vm.heap.intern("__stream");
            vm.heap.set_prop(reader, stream_key, Value::Obj(stream));
            let pos_key = vm.heap.intern("__pos");
            vm.heap.set_prop(reader, pos_key, Value::Int(0));
            for (name, id) in [("read", 624_u16), ("cancel", 625)] {
                let key = vm.heap.intern(name);
                vm.heap.set_prop(reader, key, Value::NativeFunc(id));
            }
            Value::Obj(reader)
        }
        624 => {
            // ReadableStream reader.read(): one buffered chunk, then done.
            let Value::Obj(reader) = this_val else {
                return super::dom_fetch::fulfilled_promise(Value::Undefined, &mut vm.heap);
            };
            let pos = prop_by_name(reader, "__pos", &vm.heap)
                .map_or(0, |v| v.to_i32(&vm.heap))
                .max(0) as usize;
            let bytes_value = prop_by_name(reader, "__stream", &vm.heap).and_then(|v| match v {
                Value::Obj(stream) => prop_by_name(stream, "__bytes", &vm.heap),
                _ => None,
            });
            let bytes: Vec<Value> = match bytes_value {
                Some(Value::Obj(array)) => vm
                    .heap
                    .array_elements(array)
                    .map_or_else(Vec::new, <[Value]>::to_vec),
                _ => Vec::new(),
            };
            let result = vm.heap.alloc_object(None);
            if pos < bytes.len() {
                let pos_key = vm.heap.intern("__pos");
                vm.heap
                    .set_prop(reader, pos_key, Value::Int(bytes.len() as i32));
                let chunk = vm.heap.alloc_array(bytes);
                let done_key = vm.heap.intern("done");
                vm.heap.set_prop(result, done_key, Value::Bool(false));
                let value_key = vm.heap.intern("value");
                vm.heap.set_prop(result, value_key, Value::Obj(chunk));
            } else {
                let done_key = vm.heap.intern("done");
                vm.heap.set_prop(result, done_key, Value::Bool(true));
                let value_key = vm.heap.intern("value");
                vm.heap.set_prop(result, value_key, Value::Undefined);
            }
            super::dom_fetch::fulfilled_promise(Value::Obj(result), &mut vm.heap)
        }
        625 => super::dom_fetch::fulfilled_promise(Value::Undefined, &mut vm.heap),
        540 => Value::Int(0),
        541 => {
            let buffer = vm.heap.alloc_object(None);
            Value::Obj(buffer)
        }
        542..=544 => Value::Undefined,
        666..=669 => handle_webgl_op(id, this_val, args, state, &mut vm.heap),
        645 => {
            // __megiDynamicImport(specifier, baseUrl): deferred to the
            // microtask checkpoint, where the runtime loads the graph.
            let specifier = args
                .first()
                .map_or_else(String::new, |v| v.format(&vm.heap));
            let base_url = args.get(1).map_or_else(String::new, |v| v.format(&vm.heap));
            let base_url = if base_url.is_empty() {
                #[cfg(any(feature = "js", feature = "native-vm"))]
                {
                    state
                        .lock()
                        .unwrap_or_else(PoisonError::into_inner)
                        .url
                        .clone()
                }
                #[cfg(not(any(feature = "js", feature = "native-vm")))]
                {
                    base_url
                }
            } else {
                base_url
            };
            let promise = vm.new_pending_promise();
            #[cfg(any(feature = "js", feature = "native-vm"))]
            state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .pending_dynamic_imports
                .push(super::dom_host_state::PendingDynamicImport {
                    promise,
                    specifier,
                    base_url,
                });
            Value::Obj(promise)
        }
        626 => super::dom_form_data::create_form_data(args, doc, &mut vm.heap),
        627..=632 => {
            super::dom_form_data::handle_form_data_method(id, this_val, args, &mut vm.heap)
        }
        _ => Value::Undefined,
    }
}

/// WHATWG URL §5: resolve a same-origin path against the document URL. The
/// JS crate has no `net` dependency (DAG §3), so only the base origin is needed
/// here; the embedder's provider parses and validates the full URL.
/// `__megi_fetch_native(url, method, headersText, body, redirect, isBinary,
/// credentials)` bridge for the JS fetch wrapper in the gap prelude:
/// runs the provider synchronously and returns a raw response map, or
/// throws a TypeError the wrapper converts into a rejection.
/// Software WebGL draw ops on the shared CanvasSurface.
fn handle_webgl_op(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let Some(nid) = node_from(this_val, heap) else {
            return Value::Undefined;
        };
        let farg = |i: usize| args.get(i).map_or(0.0, |v| v.to_f64(heap));
        match id {
            666 => {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store.with_surface_mut(nid, |s| {
                    s.webgl_clear_color(
                        farg(0) as f32,
                        farg(1) as f32,
                        farg(2) as f32,
                        farg(3) as f32,
                    );
                });
            }
            667 => {
                let mask = farg(0) as u32;
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store
                    .with_surface_mut(nid, |s| s.webgl_clear(mask));
            }
            668 => {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                st.canvas_store.with_surface_mut(nid, |s| {
                    s.webgl_viewport(
                        farg(0) as i32,
                        farg(1) as i32,
                        farg(2) as i32,
                        farg(3) as i32,
                    );
                });
            }
            669 => {
                // drawArrays(mode, first, count): TRIANGLES only; vertices
                // come from the `gl.vertices` convenience array (the same
                // software path the Boa binding feeds).
                let mode = farg(0) as i32;
                let first = farg(1).max(0.0) as usize;
                let count = farg(2).max(0.0) as usize;
                if mode == 4 {
                    let flat: Vec<f32> = match prop_by_name(
                        match this_val {
                            Value::Obj(o) => o,
                            _ => return Value::Undefined,
                        },
                        "vertices",
                        heap,
                    ) {
                        Some(Value::Obj(array)) => {
                            heap.array_elements(array).map_or_else(Vec::new, |els| {
                                els.iter().map(|v| v.to_f64(heap) as f32).collect()
                            })
                        }
                        _ => Vec::new(),
                    };
                    let pairs: Vec<(f32, f32)> = flat
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .skip(first)
                        .take(count)
                        .map(|pair| (pair[0], pair[1]))
                        .collect();
                    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                    st.canvas_store.with_surface_mut(nid, |s| {
                        s.set_webgl_vertices(pairs);
                        s.webgl_draw_arrays(mode as u32, first, count);
                    });
                }
            }
            _ => {}
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (id, this_val, args, state, heap);
    Value::Undefined
}

fn handle_get_context(
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let kind = args.first().map_or_else(String::new, |v| v.format(heap));
    if kind == "webgl" || kind == "experimental-webgl" {
        // Software WebGL 1 context backed by the shared CanvasSurface (the
        // deterministic rasterizer in canvas/webgl.rs paints from it): the
        // context object carries __node so draw calls land on this canvas.
        let Some(nid) = node_from(this_val, heap) else {
            return Value::Null;
        };
        #[cfg(any(feature = "js", feature = "native-vm"))]
        {
            let (w, h) = {
                let d = doc.lock().unwrap_or_else(PoisonError::into_inner);
                let el = d.try_node(nid).and_then(|n| n.as_element());
                let parse_dim = |attr: &str, def: u32| {
                    if let Value::Obj(wrapper) = this_val
                        && let Some(v) = prop_by_name(wrapper, attr, heap)
                    {
                        let n = v.to_f64(heap);
                        if n > 0.0 && n.is_finite() {
                            return n as u32;
                        }
                    }
                    el.and_then(|e| e.get_attribute(attr))
                        .and_then(|v| v.trim().parse::<u32>().ok())
                        .filter(|&n| n > 0)
                        .unwrap_or(def)
                };
                (parse_dim("width", 300), parse_dim("height", 150))
            };
            let claimed = {
                let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
                match st.canvas_store.surface_for(nid, w, h) {
                    Some(surface) => {
                        if !surface.claim_context(true) {
                            false
                        } else if let Some(existing) = surface.webgl_obj {
                            return Value::Obj(ObjId(existing));
                        } else {
                            true
                        }
                    }
                    None => false,
                }
            };
            if !claimed {
                return Value::Null;
            }
        }
        let context = heap.alloc_object(None);
        let nk = heap.intern("__node");
        heap.set_prop(context, nk, Value::from_f64(f64::from(nid.get())));
        for (name, id) in [
            ("getError", 540_u16),
            ("createBuffer", 541),
            ("bindBuffer", 542),
            ("bufferData", 543),
            ("bufferSubData", 544),
            ("clearColor", 666),
            ("clear", 667),
            ("viewport", 668),
            ("drawArrays", 669),
        ] {
            let key = heap.intern(name);
            heap.set_prop(context, key, Value::NativeFunc(id));
        }
        for (name, value) in [
            ("ARRAY_BUFFER", 34962),
            ("ELEMENT_ARRAY_BUFFER", 34963),
            ("STATIC_DRAW", 35044),
            ("DYNAMIC_DRAW", 35048),
            ("COLOR_BUFFER_BIT", 16384),
            ("DEPTH_BUFFER_BIT", 256),
            ("TRIANGLES", 4),
            ("NO_ERROR", 0),
        ] {
            let key = heap.intern(name);
            heap.set_prop(context, key, Value::Int(value));
        }
        #[cfg(any(feature = "js", feature = "native-vm"))]
        {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(surface) = st.canvas_store.surface_for(nid, 1, 1) {
                surface.webgl_obj = Some(context.0);
            }
        }
        return Value::Obj(context);
    }
    if kind != "2d" {
        return Value::Null;
    }
    let Some(nid) = node_from(this_val, heap) else {
        return Value::Null;
    };
    #[cfg(any(feature = "js", feature = "native-vm"))]
    {
        let (w, h) = {
            let d = doc.lock().unwrap_or_else(PoisonError::into_inner);
            let el = d.try_node(nid).and_then(|n| n.as_element());
            // HTMLCanvasElement width/height reflect the content attributes,
            // but scripts commonly assign the JS properties before calling
            // getContext (`stamp.width = 8`); the reflected property wins
            // when present, matching the Boa binding's behaviour.
            let parse_dim = |attr: &str, def: u32| {
                if let Value::Obj(wrapper) = this_val
                    && let Some(v) = prop_by_name(wrapper, attr, heap)
                {
                    let n = v.to_f64(heap);
                    if n > 0.0 && n.is_finite() {
                        return n as u32;
                    }
                }
                el.and_then(|e| e.get_attribute(attr))
                    .and_then(|v| v.trim().parse::<u32>().ok())
                    .filter(|&n| n > 0)
                    .unwrap_or(def)
            };
            (parse_dim("width", 300), parse_dim("height", 150))
        };
        let (proto, existing) = {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            let proto = st.canvas_ctx_proto;
            match st.canvas_store.surface_for(nid, w, h) {
                Some(surface) => {
                    if !surface.claim_context(false) {
                        return Value::Null;
                    }
                    (proto, surface.ctx2d_obj.map(ObjId))
                }
                None => return Value::Null,
            }
        };
        if let Some(existing) = existing {
            return Value::Obj(existing);
        }
        let obj = heap.alloc_object(proto);
        let nk = heap.intern("__node");
        heap.set_prop(obj, nk, Value::from_f64(f64::from(nid.get())));
        for (k, v) in [("fillStyle", "#000000"), ("strokeStyle", "#000000")] {
            let pk = heap.intern(k);
            let pv = heap.intern(v);
            heap.set_prop(obj, pk, Value::Str(pv));
        }
        let lk = heap.intern("lineWidth");
        heap.set_prop(obj, lk, Value::from_f64(1.0));
        {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if let Some(surface) = st.canvas_store.surface_for(nid, w, h) {
                surface.ctx2d_obj = Some(obj.0);
            }
        }
        Value::Obj(obj)
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    {
        let _ = (state, doc, nid);
        Value::Null
    }
}
