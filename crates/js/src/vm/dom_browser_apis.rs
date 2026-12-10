//! Browser-surface Web APIs (`print`, `Notification`, `Worker`, `navigator.permissions`,
//! `navigator.serviceWorker`, `document.fonts`, `activeElement`, `currentScript`) for `DomRuntime`.

use std::sync::{Arc, Mutex, PoisonError};

use megi_core::Document;

use super::dom_font_parse::{font_shorthand_families, normalize_family};
use super::dom_host_state::{NativeHostState, install_accessor, prop_by_name};
use super::heap::Heap;
use super::value::{ObjId, Value};

/// Installs `print`, `Notification`, `Worker`, `navigator`, `document.fonts`, `activeElement`, `currentScript`.
pub(super) fn install_browser_apis(heap: &mut Heap, global_obj: ObjId, doc_obj: ObjId) {
    for (name, id) in [("print", 433_u16), ("Notification", 434), ("Worker", 435)] {
        let k = heap.intern(name);
        heap.set_prop(global_obj, k, Value::NativeFunc(id));
    }
    for (name, id) in [
        ("AbortController", 621_u16),
        ("FormData", 626),
        ("IntersectionObserver", 634),
        ("__megiDynamicImport", 645),
        ("__megi_fetch_native", 664),
    ] {
        let k = heap.intern(name);
        heap.set_prop(global_obj, k, Value::NativeFunc(id));
    }

    let perms = heap.alloc_object(None);
    let qk = heap.intern("query");
    heap.set_prop(perms, qk, Value::NativeFunc(438));

    let sw = heap.alloc_object(None);
    let rk = heap.intern("register");
    heap.set_prop(sw, rk, Value::NativeFunc(439));

    let nav = heap.alloc_object(None);
    // Navigator.language/languages (HTML §8.9): the VM realm is en-US; a real
    // array so `navigator.languages.some(...)` works like in browsers.
    let lang_key = heap.intern("language");
    let en_us = heap.intern("en-US");
    heap.set_prop(nav, lang_key, Value::Str(en_us));
    let langs = heap.alloc_array(vec![Value::Str(en_us)]);
    let langs_key = heap.intern("languages");
    heap.set_prop(nav, langs_key, Value::Obj(langs));
    let pk = heap.intern("permissions");
    heap.set_prop(nav, pk, Value::Obj(perms));
    let swk = heap.intern("serviceWorker");
    heap.set_prop(nav, swk, Value::Obj(sw));
    let nk = heap.intern("navigator");
    heap.set_prop(global_obj, nk, Value::Obj(nav));
    super::webgpu_store::install_webgpu(heap, global_obj, nav);

    let fonts = heap.alloc_object(None);
    let ck = heap.intern("check");
    heap.set_prop(fonts, ck, Value::NativeFunc(440));
    install_accessor(heap, fonts, "size", Some(441), None);
    install_accessor(heap, fonts, "status", Some(444), None);
    let ready_p = fulfilled(Value::Obj(fonts), heap);
    let rdy_k = heap.intern("ready");
    heap.set_prop(fonts, rdy_k, ready_p);
    let fk = heap.intern("fonts");
    heap.set_prop(doc_obj, fk, Value::Obj(fonts));

    // performance.now() over the virtual clock (User Timing): the handler
    // (id 672) reads the host state's mirrored virtual time.
    let perf = heap.alloc_object(None);
    let now_key = heap.intern("now");
    heap.set_prop(perf, now_key, Value::NativeFunc(672));
    let origin_key = heap.intern("timeOrigin");
    heap.set_prop(perf, origin_key, Value::from_f64(0.0));
    let perf_key = heap.intern("performance");
    heap.set_prop(global_obj, perf_key, Value::Obj(perf));

    install_accessor(heap, doc_obj, "activeElement", Some(442), None);
    install_accessor(heap, doc_obj, "currentScript", Some(443), None);
}

/// Dispatches native ids `433..=444`.
pub(super) fn handle_browser_api(
    id: u16,
    this_val: Value,
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    doc: &Arc<Mutex<Document>>,
    heap: &mut Heap,
) -> Value {
    match id {
        433 => {
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.print_requests = st.print_requests.saturating_add(1);
            Value::Undefined
        }
        434 => create_notification(args, state, heap),
        435 => create_worker(args, state, heap),
        436 => {
            if let Value::Obj(oid) = this_val
                && let Some(wid_v) = prop_by_name(oid, "__wid", heap)
            {
                let wid = wid_v.to_i32(heap) as u32;
                // Structured-clone-lite: transport the JSON serialization so
                // objects/numbers survive into the worker realm.
                let msg = match args.first().copied() {
                    Some(
                        v @ (Value::Obj(_)
                        | Value::Str(_)
                        | Value::Int(_)
                        | Value::Num(_)
                        | Value::Bool(_)),
                    ) => super::exec_json::json_builtin(38, &[v], heap).format(heap),
                    Some(v) => v.format(heap),
                    None => String::new(),
                };
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .worker_inboxes
                    .entry(wid)
                    .or_default()
                    .push(msg);
            }
            Value::Undefined
        }
        437 => {
            if let Value::Obj(oid) = this_val
                && let Some(wid_v) = prop_by_name(oid, "__wid", heap)
            {
                let wid = wid_v.to_i32(heap) as u32;
                state
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .terminated_workers
                    .insert(wid);
            }
            Value::Undefined
        }
        438 => query_permission(args, state, heap),
        439 => register_service_worker(args, state, heap),
        440 => check_font(args, state, heap),
        441 => font_count(state),
        // CSS Font Loading §3.4: this engine loads fonts synchronously on the
        // pipeline stage, so an empty (or fully resolved) set is never pending
        // — `status` is "loaded" from construction, as is `fonts.ready`.
        444 => Value::Str(heap.intern("loaded")),
        442 | 443 => {
            let (nid, node_proto) = {
                let st = state.lock().unwrap_or_else(PoisonError::into_inner);
                let nid = if id == 442 {
                    st.active_element
                } else {
                    st.current_script
                };
                (nid, st.node_proto)
            };
            nid.map_or(Value::Null, |n| {
                let guard = doc.lock().unwrap_or_else(PoisonError::into_inner);
                super::dom_interfaces::wrap_node_in(&guard, n, node_proto, heap)
            })
        }
        _ => Value::Undefined,
    }
}

fn fulfilled(value: Value, heap: &mut Heap) -> Value {
    let obj = heap.alloc_object(None);
    let vk = heap.intern("__value");
    heap.set_prop(obj, vk, value);
    let tk = heap.intern("then");
    heap.set_prop(obj, tk, Value::NativeFunc(100));
    Value::Obj(obj)
}

fn create_notification(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    let title = args.first().map_or_else(String::new, |v| v.format(heap));
    let (body, tag) = if let Some(Value::Obj(opts)) = args.get(1).copied() {
        let body = prop_by_name(opts, "body", heap)
            .filter(|v| !matches!(v, Value::Undefined | Value::Null))
            .map_or_else(String::new, |v| v.format(heap));
        let tag = prop_by_name(opts, "tag", heap)
            .filter(|v| !matches!(v, Value::Undefined | Value::Null))
            .map(|v| v.format(heap));
        (body, tag)
    } else {
        (String::new(), None)
    };
    #[cfg(any(feature = "js", feature = "native-vm"))]
    state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .notifications
        .push(crate::host::HostNotification {
            title: title.clone(),
            body: body.clone(),
            tag,
        });
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let _ = (state, tag);

    let obj = heap.alloc_object(None);
    let tk = heap.intern("title");
    let tv = heap.intern(&title);
    heap.set_prop(obj, tk, Value::Str(tv));
    let bk = heap.intern("body");
    let bv = heap.intern(&body);
    heap.set_prop(obj, bk, Value::Str(bv));
    Value::Obj(obj)
}

fn create_worker(args: &[Value], state: &Arc<Mutex<NativeHostState>>, heap: &mut Heap) -> Value {
    let raw_url = args.first().map_or_else(String::new, |v| v.format(heap));
    let url = {
        #[cfg(any(feature = "js", feature = "native-vm"))]
        {
            let base = state
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .url
                .clone();
            crate::host::resolve_url_against(&base, &raw_url)
        }
        #[cfg(not(any(feature = "js", feature = "native-vm")))]
        {
            raw_url
        }
    };
    let obj = heap.alloc_object(None);
    let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
    let wid = st.next_worker;
    st.next_worker = st.next_worker.saturating_add(1);
    st.worker_requests.push((wid, url, obj));
    drop(st);

    let wk = heap.intern("__wid");
    heap.set_prop(obj, wk, Value::Int(wid as i32));
    for (m, id) in [
        ("postMessage", 436_u16),
        ("terminate", 437),
        ("addEventListener", 332),
        ("removeEventListener", 334),
    ] {
        let mk = heap.intern(m);
        heap.set_prop(obj, mk, Value::NativeFunc(id));
    }
    Value::Obj(obj)
}

fn query_permission(args: &[Value], state: &Arc<Mutex<NativeHostState>>, heap: &mut Heap) -> Value {
    let name = match args.first().copied() {
        Some(Value::Obj(oid)) => {
            prop_by_name(oid, "name", heap).map_or_else(String::new, |v| v.format(heap))
        }
        Some(v) => v.format(heap),
        None => String::new(),
    };
    #[cfg(any(feature = "js", feature = "native-vm"))]
    let perm_state = {
        let st = state.lock().unwrap_or_else(PoisonError::into_inner);
        st.permission_grants
            .iter()
            .find(|g| g.name == name)
            .map_or_else(|| "prompt".to_owned(), |g| g.state.clone())
    };
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let perm_state = {
        let _ = (state, name);
        "prompt".to_owned()
    };
    let res = heap.alloc_object(None);
    let sk = heap.intern("state");
    let sv = heap.intern(&perm_state);
    heap.set_prop(res, sk, Value::Str(sv));
    fulfilled(Value::Obj(res), heap)
}

fn register_service_worker(
    args: &[Value],
    state: &Arc<Mutex<NativeHostState>>,
    heap: &mut Heap,
) -> Value {
    let url = args.first().map_or_else(String::new, |v| v.format(heap));
    state
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .sw_registrations
        .push(url.clone());

    let active = heap.alloc_object(None);
    let uk = heap.intern("scriptURL");
    let uv = heap.intern(&url);
    heap.set_prop(active, uk, Value::Str(uv));

    let reg = heap.alloc_object(None);
    let sk = heap.intern("scope");
    let sv = heap.intern("/");
    heap.set_prop(reg, sk, Value::Str(sv));
    let ak = heap.intern("active");
    heap.set_prop(reg, ak, Value::Obj(active));
    fulfilled(Value::Obj(reg), heap)
}

fn check_font(args: &[Value], state: &Arc<Mutex<NativeHostState>>, heap: &Heap) -> Value {
    let spec = args.first().map_or_else(String::new, |v| v.format(heap));
    let families = font_shorthand_families(&spec);
    #[cfg(any(feature = "js", feature = "native-vm"))]
    let ok = {
        // CSS Font Loading §3.4 `check()`: true when no font in the list is
        // still loading. A family that was never declared with @font-face is
        // not pending (browsers return true for unknown families); a declared
        // family that did not become available is.
        let fp = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .font
            .clone();
        fp.is_none_or(|p| {
            let declared = (p.declared)();
            families.iter().all(|family| {
                (p.available)(family)
                    || !declared
                        .iter()
                        .any(|d| normalize_family(&d.family).eq_ignore_ascii_case(family))
            })
        })
    };
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let ok = {
        let _ = (state, &families);
        false
    };
    Value::Bool(ok)
}

fn font_count(state: &Arc<Mutex<NativeHostState>>) -> Value {
    #[cfg(any(feature = "js", feature = "native-vm"))]
    let count = {
        let fp = state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .font
            .clone();
        fp.map_or(0, |p| (p.declared)().len() as i32)
    };
    #[cfg(not(any(feature = "js", feature = "native-vm")))]
    let count = {
        let _ = state;
        0
    };
    Value::Int(count)
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use crate::providers::{FontFaceDescriptor, FontProvider};

    use super::super::dom_host_state::NativeHostState;
    use super::super::heap::Heap;
    use super::super::value::Value;
    use super::check_font;

    #[test]
    fn check_font_matches_quoted_and_multiword_families() {
        // CSS Font Loading §3.4: `check()` takes a font shorthand; the
        // family list after the size token (quoted or multi-word) must
        // match declared @font-face families case-insensitively.
        let mut heap = Heap::new();
        let descriptor = FontFaceDescriptor {
            family: "My Font".to_owned(),
            ..FontFaceDescriptor::default()
        };
        let mut state = NativeHostState::new(
            "about:blank".to_owned(),
            heap.alloc_object(None),
            heap.alloc_object(None),
            heap.alloc_object(None),
        );
        state.font = Some(FontProvider {
            declared: Arc::new(move || vec![descriptor.clone()]),
            available: Arc::new(|_| false),
        });
        let state = Arc::new(Mutex::new(state));
        for (spec, expected) in [
            ("16px \"My Font\"", false),
            ("16px My Font", false),
            ("italic 700 12px/1.5 \"My Font\", sans-serif", false),
            ("16px Nope", true),
            ("16px \"my font\"", false),
        ] {
            let args = vec![Value::Str(heap.intern(spec))];
            assert_eq!(
                check_font(&args, &state, &heap),
                Value::Bool(expected),
                "{spec}"
            );
        }
    }
}
