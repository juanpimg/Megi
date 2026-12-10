//! Provider installation and CSSOM/layout/history/cookie handlers for `DomRuntime`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_host_state::{NativeHostState, install_accessor, node_from};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs CSSOM, layout, viewport, media, history, location methods, cookie,
/// readyState, EventTarget (window/document), fetch/XHR/WS, Canvas, rAF, and eval.
pub(super) fn install_provider_apis(
    heap: &mut Heap,
    global_obj: ObjId,
    node_proto: ObjId,
    doc_obj: ObjId,
    state: &mut NativeHostState,
) {
    for (name, id) in [
        ("getComputedStyle", 380_u16),
        ("scrollTo", 391),
        ("scrollBy", 392),
        ("matchMedia", 393),
        ("fetch", 401),
        ("XMLHttpRequest", 404),
        ("WebSocket", 410),
        ("requestAnimationFrame", 418),
        ("cancelAnimationFrame", 419),
        ("eval", 420),
        ("addEventListener", 332),
        ("dispatchEvent", 333),
    ] {
        let k = heap.intern(name);
        heap.set_prop(global_obj, k, Value::NativeFunc(id));
    }
    for (name, gid, sid) in [
        ("innerWidth", Some(386_u16), None),
        ("innerHeight", Some(387), None),
        ("devicePixelRatio", Some(388), None),
        ("pageXOffset", Some(389), None),
        ("pageYOffset", Some(390), None),
    ] {
        install_accessor(heap, global_obj, name, gid, sid);
    }

    for (name, id) in [("getBoundingClientRect", 383_u16), ("getContext", 413)] {
        let k = heap.intern(name);
        heap.set_prop(node_proto, k, Value::NativeFunc(id));
    }
    super::dom_node_extras::install_node_extras(heap, node_proto);
    install_accessor(heap, node_proto, "offsetWidth", Some(384), None);
    install_accessor(heap, node_proto, "offsetHeight", Some(385), None);

    install_accessor(heap, doc_obj, "cookie", Some(424), Some(425));
    install_accessor(heap, doc_obj, "readyState", Some(426), None);
    for (name, id) in [("addEventListener", 332_u16), ("dispatchEvent", 333)] {
        let k = heap.intern(name);
        heap.set_prop(doc_obj, k, Value::NativeFunc(id));
    }

    let hist = heap.alloc_object(None);
    for (name, id) in [
        ("pushState", 394_u16),
        ("replaceState", 395),
        ("back", 396),
        ("forward", 397),
        ("go", 398),
    ] {
        let k = heap.intern(name);
        heap.set_prop(hist, k, Value::NativeFunc(id));
    }
    install_accessor(heap, hist, "length", Some(399), None);
    install_accessor(heap, hist, "state", Some(400), None);
    let hk = heap.intern("history");
    heap.set_prop(global_obj, hk, Value::Obj(hist));

    let lk = heap.intern("location");
    if let Some((Value::Obj(loc), _)) = heap.get_prop(global_obj, lk) {
        for (name, id) in [("assign", 421_u16), ("replace", 422), ("reload", 423)] {
            let mk = heap.intern(name);
            heap.set_prop(loc, mk, Value::NativeFunc(id));
        }
        install_accessor(heap, loc, "href", Some(470), Some(421));
    }

    state.canvas_ctx_proto = Some(super::dom_canvas_ops::install_canvas_context_proto(heap));
}

/// Handles CSSOM, layout, viewport, media, history, location, cookies, readyState.
pub(super) fn handle_provider_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    match id {
        380 => build_computed_style(args.first().copied(), state, doc, heap),
        381 => {
            let prop = args.first().map_or_else(String::new, |v| v.format(heap));
            let Value::Obj(oid) = this_val else {
                return Value::Str(heap.intern(""));
            };
            let pk = heap.intern(&prop);
            heap.get_prop(oid, pk)
                .map_or_else(|| Value::Str(heap.intern("")), |(v, _)| v)
        }
        382 => {
            let idx = args.first().map_or(0, |v| v.to_i32(heap));
            let Value::Obj(oid) = this_val else {
                return Value::Str(heap.intern(""));
            };
            let ik = heap.intern(&idx.to_string());
            heap.get_prop(oid, ik)
                .map_or_else(|| Value::Str(heap.intern("")), |(v, _)| v)
        }
        383 => bounding_rect(this_val, state, doc, heap),
        384 | 385 => {
            let (_, _, w, h) = rect_tuple(this_val, state, doc, heap);
            Value::from_f64(if id == 384 { w } else { h })
        }
        386..=390 => read_viewport(id, state),
        391 | 392 => {
            let x = args.first().map_or(0.0, |v| v.to_f64(heap));
            let y = args.get(1).map_or(0.0, |v| v.to_f64(heap));
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            if id == 391 {
                st.scroll = (x.max(0.0), y.max(0.0));
            } else {
                st.scroll = ((st.scroll.0 + x).max(0.0), (st.scroll.1 + y).max(0.0));
            }
            Value::Undefined
        }
        393 => match_media(args.first(), state, heap),
        394..=400 => super::dom_history::handle_history(id, args, state, heap),
        421..=423 => super::dom_history::handle_location_action(id, args, state, heap),
        470 => {
            let url = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .url
                .clone();
            Value::Str(heap.intern(&url))
        }
        424 => read_cookie(state, heap),
        425 => write_cookie(args.first(), state, heap),
        426 => {
            let rs = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .ready_state
                .clone();
            Value::Str(heap.intern(&rs))
        }
        _ => Value::Undefined,
    }
}

fn read_cookie(state: &Arc<Mutex<NativeHostState>>, heap: &mut Heap) -> Value {
    let st = state.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(g) = st.cookie_get.clone() {
        let url = st.url.clone();
        drop(st);
        return Value::Str(heap.intern(&g(&url)));
    }
    let c = st.cookies.clone();
    Value::Str(heap.intern(&c))
}

/// RFC 6265 §5.3: storing a cookie upserts by name. The first segment is
/// name=value (attributes after ';' never appear in the getter); an empty
/// value with `Max-Age=0` deletes the entry.
fn upsert_cookie(stored: &str, set_cookie: &str) -> String {
    let (pair, attrs) = match set_cookie.split_once(';') {
        Some((pair, attrs)) => (pair, attrs),
        None => (set_cookie, ""),
    };
    let (name, value) = match pair.split_once('=') {
        Some((name, value)) => (name.trim(), value.trim()),
        None => (pair.trim(), ""),
    };
    if name.is_empty() && !set_cookie.is_empty() {
        return stored.to_owned();
    }
    let expired = attrs.split(';').any(|attr| {
        let attr = attr.trim().to_ascii_lowercase();
        attr.strip_prefix("max-age=")
            .and_then(|n| n.trim().parse::<i64>().ok())
            .is_some_and(|n| n <= 0)
    });
    let mut entries: Vec<String> = stored
        .split(';')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(ToOwned::to_owned)
        .collect();
    // Replace in place (position preserved) or append when new.
    let existing = entries
        .iter()
        .position(|entry| entry.split('=').next().map(str::trim) == Some(name));
    match (existing, expired) {
        (Some(index), true) => {
            entries.remove(index);
        }
        (Some(index), false) => {
            entries[index] = format!("{name}={value}");
        }
        (None, false) => entries.push(format!("{name}={value}")),
        (None, true) => {}
    }
    entries.join("; ")
}

fn write_cookie(arg: Option<&Value>, state: &Arc<Mutex<NativeHostState>>, heap: &Heap) -> Value {
    let v = arg.map_or_else(String::new, |x| x.format(heap));
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    st.cookies = upsert_cookie(&st.cookies, &v);
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(s) = st.cookie_set.clone() {
        let url = st.url.clone();
        drop(st);
        s(&url, &v);
    }
    Value::Undefined
}

/// `flex-wrap` -> `flexWrap`, matching CSSOM IDL attributes.
fn camel_case(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut upper = false;
    for ch in name.chars() {
        if ch == '-' {
            upper = true;
        } else if upper {
            out.extend(ch.to_uppercase());
            upper = false;
        } else {
            out.push(ch);
        }
    }
    out
}

fn build_computed_style(
    arg: Option<Value>,
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let obj = heap.alloc_object(None);
    let Some(nid) = arg.and_then(|v| node_from(v, heap)) else {
        return Value::Obj(obj);
    };
    let mut pairs: Vec<(String, String)> = Vec::new();
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(p) = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .computed_style
        .clone()
    {
        let d = doc.lock().unwrap_or_else(PoisonError::into_inner);
        pairs = p(&d, nid);
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = state;
    if pairs.is_empty()
        && let Some(raw) = doc
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .try_node(nid)
            .and_then(|n| n.as_element())
            .and_then(|e| e.get_attribute("style"))
    {
        for decl in raw.split(';').filter(|s| !s.trim().is_empty()) {
            if let Some((k, v)) = decl.split_once(':') {
                pairs.push((k.trim().to_ascii_lowercase(), v.trim().to_owned()));
            }
        }
    }
    let len = pairs.len() as i32;
    let css_text = pairs
        .iter()
        .map(|(k, v)| format!("{k}: {v}"))
        .collect::<Vec<_>>()
        .join("; ");
    for (idx, (k, v)) in pairs.into_iter().enumerate() {
        let pk = heap.intern(&k);
        let ik = heap.intern(&idx.to_string());
        let vv = Value::Str(heap.intern(&v));
        let kv = Value::Str(heap.intern(&k));
        heap.set_prop(obj, pk, vv);
        heap.set_prop(obj, ik, kv);
        // CSSOM §6.2: dashed CSS names are also exposed as camelCase IDs.
        let camel = camel_case(&k);
        if camel != k {
            let ck = heap.intern(&camel);
            let cv = heap.intern(&v);
            heap.set_prop(obj, ck, Value::Str(cv));
        }
    }
    let lk = heap.intern("length");
    heap.set_prop(obj, lk, Value::Int(len));
    let ck = heap.intern("cssText");
    let cv = Value::Str(heap.intern(&css_text));
    heap.set_prop(obj, ck, cv);
    for (m, fid) in [("getPropertyValue", 381_u16), ("item", 382)] {
        let mk = heap.intern(m);
        heap.set_prop(obj, mk, Value::NativeFunc(fid));
    }
    Value::Obj(obj)
}

fn rect_tuple(
    this_val: Value,
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &Heap,
) -> (f64, f64, f64, f64) {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(nid) = node_from(this_val, heap)
        && let Some(p) = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .layout
            .clone()
    {
        let d = doc.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(r) = p(&d, nid) {
            return (
                f64::from(r.border_box.0),
                f64::from(r.border_box.1),
                f64::from(r.border_box.2),
                f64::from(r.border_box.3),
            );
        }
    }
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (this_val, state, doc, heap);
    (0.0, 0.0, 0.0, 0.0)
}

fn bounding_rect(
    this_val: Value,
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    let (x, y, w, h) = rect_tuple(this_val, state, doc, heap);
    let obj = heap.alloc_object(None);
    for (k, v) in [
        ("x", x),
        ("y", y),
        ("left", x),
        ("top", y),
        ("width", w),
        ("height", h),
        ("right", x + w),
        ("bottom", y + h),
    ] {
        let pk = heap.intern(k);
        heap.set_prop(obj, pk, Value::from_f64(v));
    }
    Value::Obj(obj)
}

fn read_viewport(id: u16, state: &Arc<Mutex<NativeHostState>>) -> Value {
    let st = state.lock().unwrap_or_else(PoisonError::into_inner);
    #[cfg(any(feature = "js", feature = "native-vm"))]
    if let Some(vp) = st.viewport.clone() {
        let scroll = st.scroll;
        drop(st);
        let info = vp();
        return match id {
            386 => Value::from_f64(f64::from(info.width)),
            387 => Value::from_f64(f64::from(info.height)),
            388 => Value::from_f64(info.device_pixel_ratio),
            389 => Value::from_f64(if scroll.0 != 0.0 {
                scroll.0
            } else {
                info.scroll_x
            }),
            _ => Value::from_f64(if scroll.1 != 0.0 {
                scroll.1
            } else {
                info.scroll_y
            }),
        };
    }
    match id {
        386 => Value::Int(1280),
        387 => Value::Int(720),
        388 => Value::from_f64(1.0),
        389 => Value::from_f64(st.scroll.0),
        _ => Value::from_f64(st.scroll.1),
    }
}

fn match_media(arg: Option<&Value>, state: &Arc<Mutex<NativeHostState>>, heap: &mut Heap) -> Value {
    let query = arg.map_or_else(String::new, |v| v.format(heap));
    #[cfg(any(feature = "js", feature = "native-vm"))]
    let matches = state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .media
        .clone()
        .is_some_and(|p| p(&query));
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let matches = {
        let _ = state;
        false
    };
    let obj = heap.alloc_object(None);
    let mk = heap.intern("matches");
    heap.set_prop(obj, mk, Value::Bool(matches));
    let qk = heap.intern("media");
    let qv = heap.intern(&query);
    heap.set_prop(obj, qk, Value::Str(qv));
    for noop in [
        "addListener",
        "removeListener",
        "addEventListener",
        "removeEventListener",
    ] {
        let k = heap.intern(noop);
        heap.set_prop(obj, k, Value::NativeFunc(417));
    }
    Value::Obj(obj)
}
