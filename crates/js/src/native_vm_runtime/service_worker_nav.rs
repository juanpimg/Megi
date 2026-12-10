//! Service-worker navigation interception: fetch-event dispatch with
//! `respondWith` settling and `waitUntil` draining (Service Workers
//! §5.2). Split from `service_worker` for the per-file size cap.

use std::sync::{Arc, Mutex, PoisonError};

use crate::SwNavigationResponse;
use crate::providers::WorkerLoader;
use crate::vm::{Value, Vm};

use super::service_worker::{SwCaches, SwState, eval_sw, extract_response};

/// Evaluates the latest registered Service Worker script and dispatches a `fetch` event.
pub(super) fn try_navigation(
    sw_url: &str,
    loader: Option<&WorkerLoader>,
    target_url: &str,
    caches: &SwCaches,
    realms: &mut super::service_worker::SwRealms,
) -> Option<SwNavigationResponse> {
    // Reuse the realm created at register/install time when present so
    // top-level worker state persists across navigations.
    let (mut vm, shared) = match realms.remove(sw_url) {
        Some(pair) => pair,
        None => {
            let source = loader?(sw_url).ok()?;
            let shared = Arc::new(Mutex::new(SwState::default()));
            let vm = eval_sw(&source, &shared, caches)?;
            (vm, shared)
        }
    };
    let result = try_navigation_inner(&mut vm, &shared, target_url);
    realms.insert(sw_url.to_owned(), (vm, shared));
    result
}

fn try_navigation_inner(
    vm: &mut Vm,
    shared: &Arc<Mutex<SwState>>,
    target_url: &str,
) -> Option<SwNavigationResponse> {
    let handler = shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .fetch_handler?;

    let req = vm.heap.alloc_object(None);
    let uk = vm.heap.intern("url");
    let uv = vm.heap.intern(target_url);
    vm.heap.set_prop(req, uk, Value::Str(uv));

    let ev_id = vm.heap.alloc_object(None);
    let ev = {
        let tk = vm.heap.intern("type");
        let tv = vm.heap.intern("fetch");
        vm.heap.set_prop(ev_id, tk, Value::Str(tv));
        let wk = vm.heap.intern("waitUntil");
        vm.heap.set_prop(ev_id, wk, Value::NativeFunc(676));
        let rqk = vm.heap.intern("request");
        vm.heap.set_prop(ev_id, rqk, Value::Obj(req));
        let rwk = vm.heap.intern("respondWith");
        vm.heap.set_prop(ev_id, rwk, Value::NativeFunc(447));
        Value::Obj(ev_id)
    };

    vm.call_callback_with_this(handler, Value::Obj(vm.global_obj), vec![ev]);
    // Drain until the respondWith promise (and any waitUntil promises)
    // settle, bounded; unsettled-after-budget falls through to network.
    for _ in 0..100 {
        vm.run_microtasks();
        {
            let mut st = shared.lock().unwrap_or_else(PoisonError::into_inner);
            st.wait_until.clear();
        }
        let pending = {
            let st = shared.lock().unwrap_or_else(PoisonError::into_inner);
            matches!(&st.respond_arg, Some(Value::Obj(id)) if crate::vm::exec_promise::is_pending_our_promise(&vm.heap, *id))
        };
        if !pending {
            break;
        }
    }
    let respond_arg = shared
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .respond_arg
        .take()?;
    let value = match respond_arg {
        Value::Obj(id) => {
            if crate::vm::exec_promise::is_pending_our_promise(&vm.heap, id) {
                return None;
            }
            match crate::vm::exec_promise::promise_state(&vm.heap, id) {
                Some((value, rejected)) => {
                    if rejected {
                        return None;
                    }
                    value
                }
                None => respond_arg,
            }
        }
        other => other,
    };
    Some(extract_response(value, vm))
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, PoisonError};

    use crate::providers::WorkerLoader;
    use crate::vm::dom_host_state::SwPendingRegistration;
    use crate::vm::{DomRuntime, Value};

    use super::super::service_worker::{drain_registrations, new_sw_caches};
    use super::try_navigation;

    fn loader_for(source: &str) -> WorkerLoader {
        let source = source.to_owned();
        Arc::new(move |_url| Ok(source.clone()))
    }

    #[test]
    fn install_wait_until_rejection_rejects_registration() {
        let doc = megi_html::parse_document("<html><body></body></html>", false);
        let mut inner = DomRuntime::new(doc, "https://x.test/");
        let promise = match inner.vm.eval("new Promise(function () {})") {
            Ok(Value::Obj(id)) => id,
            other => panic!("pending promise: {other:?}"),
        };
        {
            let state = inner.host_state();
            let mut st = state.lock().unwrap_or_else(PoisonError::into_inner);
            st.sw_pending_registrations.push(SwPendingRegistration {
                promise,
                url: "sw.js".to_owned(),
                scope: "/".to_owned(),
            });
        }
        let loader = loader_for(
            "self.addEventListener('install', function (e) {\
               e.waitUntil(Promise.reject(new Error('boom')));\
             });",
        );
        drain_registrations(
            &mut inner,
            Some(&loader),
            &new_sw_caches(),
            &mut std::collections::HashMap::new(),
        );
        assert_eq!(
            crate::vm::exec_promise::promise_state(&inner.vm.heap, promise).map(|(_, r)| r),
            Some(true),
            "registration promise must reject when install waitUntil rejects"
        );
    }

    #[test]
    fn respond_with_async_chain_yields_response_body() {
        let loader = loader_for(
            "self.addEventListener('fetch', function (e) {\
               e.respondWith(Promise.resolve().then(function () { return new Response('async-ok'); }));\
             });",
        );
        let resp = try_navigation(
            "sw.js",
            Some(&loader),
            "https://x.test/page",
            &new_sw_caches(),
            &mut std::collections::HashMap::new(),
        )
        .expect("response");
        assert_eq!(resp.body, b"async-ok");
    }

    #[test]
    fn service_worker_realm_persists_across_navigations() {
        // The worker realm is created once per script URL and reused:
        // top-level state survives across fetch events.
        let loader = loader_for(
            "globalThis.__n = 0; \
             self.addEventListener('fetch', function (e) { \
               globalThis.__n += 1; \
               e.respondWith(new Response('n=' + globalThis.__n)); \
             });",
        );
        let caches = new_sw_caches();
        let mut realms = std::collections::HashMap::new();
        let first = try_navigation(
            "sw.js",
            Some(&loader),
            "https://x.test/a",
            &caches,
            &mut realms,
        )
        .expect("first navigation");
        let second = try_navigation(
            "sw.js",
            Some(&loader),
            "https://x.test/b",
            &caches,
            &mut realms,
        )
        .expect("second navigation");
        assert_eq!(first.body, b"n=1");
        assert_eq!(second.body, b"n=2");
    }
}
