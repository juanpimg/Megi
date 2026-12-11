//! Regression tests for JS event/document specs (#1619, #1620, #1621).

#![cfg(feature = "js")]

use megi_js::runtime::JsRuntime;

#[test]
fn custom_event_is_not_cancelable_by_default() {
    // #1619: CustomEventInit.cancelable defaults to false (DOM spec).
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new CustomEvent('x'); String([e.cancelable, e.bubbles].join(','));",
            "t",
        )
        .expect("CustomEvent");
    assert_eq!(out, "false,false", "custom event defaults: {out}");
}

#[test]
fn writeln_appends_a_newline() {
    // #1620: document.writeln must append a newline, unlike write.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "document.body.innerHTML=''; document.writeln('<b>X</b>'); String(document.body.innerHTML);",
            "t",
        )
        .expect("writeln");
    assert!(out.contains('\n'), "writeln must append a newline: {out:?}");
}

#[test]
fn event_without_type_throws_type_error() {
    // #1621: new Event() with no type must throw TypeError, not coerce to "undefined".
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var threw = false; try { new Event(); } catch (e) { threw = e instanceof TypeError; } String(threw);",
            "t",
        )
        .expect("Event()");
    assert_eq!(
        out, "true",
        "Event() without a type must throw TypeError: {out}"
    );
}

#[test]
fn document_title_setter_updates_dom_title() {
    // #1645: assigning document.title must update the DOM <title> element so the window/tab
    // title (composed from the DOM) reflects it.
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "document.title = 'Updated Title'; String(document.title);",
            "t",
        )
        .expect("title setter");
    let doc = runtime.document();
    let title = doc
        .get_elements_by_tag_name("title")
        .first()
        .map(|node| doc.text_content(*node))
        .unwrap_or_default();
    assert_eq!(
        title, "Updated Title",
        "DOM <title> must reflect the setter: {title:?}"
    );
}

#[test]
fn worker_error_does_not_leak_local_paths() {
    // #1646: errors delivered to page scripts must not echo absolute file:// paths.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var msg = ''; \
             try { new Worker('file:///tmp/sito/secreto/worker.js'); } \
             catch (e) { msg = e.message; } String(msg);",
            "t",
        )
        .expect("worker");
    assert!(
        !out.contains("/tmp") && !out.contains("secreto") && !out.contains("file:///"),
        "worker error leaked a local path: {out}"
    );
}

#[test]
fn only_one_xmlhttprequest_definition_is_installed() {
    // #1770: assert on the runtime, not on the source text. xhr.rs installs the
    // constructor with the full standard surface; a second PRELUDE install used to
    // overwrite it with a divergent, incomplete shim (#1624).
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var x = new XMLHttpRequest(); \
             String([ \
               typeof XMLHttpRequest, \
               x instanceof XMLHttpRequest, \
               typeof x.open, typeof x.send, typeof x.abort, \
               typeof x.setRequestHeader, typeof x.getAllResponseHeaders, \
               typeof x.upload, typeof x.responseType, \
               x.readyState, x.constructor === XMLHttpRequest \
             ].join(','));",
            "t",
        )
        .expect("XMLHttpRequest runtime shape");
    assert_eq!(
        out, "function,true,function,function,function,function,function,object,string,0,true",
        "unexpected XMLHttpRequest surface: {out}"
    );
}

#[test]
fn docs_no_longer_list_fetch_xhr_as_gaps() {
    // #1623: fetch/XHR are implemented; the crate docs must not call them gaps.
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/lib.rs"),
    )
    .expect("lib.rs source");
    assert!(
        !source.contains("`fetch`/XHR,"),
        "docs must not list fetch/XHR as remaining gaps"
    );
    assert!(
        source.contains("XMLHttpRequest"),
        "docs should mention XHR as implemented"
    );
}

#[test]
fn event_constructors_have_prototypes_and_instanceof_works() {
    // #1740: ECMA-262 §7.3.7 requires a `prototype` object on the RHS of instanceof.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new Event('x'); var c = new CustomEvent('y'); var m = new MessageEvent('z'); \
             String(typeof Event.prototype) + ':' + (e instanceof Event) + ':' + \
             (c instanceof CustomEvent) + ':' + (c instanceof Event) + ':' + \
             (m instanceof MessageEvent);",
            "t",
        )
        .expect("eval");
    assert_eq!(out, "object:true:true:true:true");
}

#[test]
fn debug_event_properties() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var k = new KeyboardEvent('keydown', { key: 'a', code: 'KeyA', ctrlKey: true, shiftKey: true, bubbles: true }); var i = new InputEvent('input', { data: 'x', inputType: 'insertText' }); var f = new FocusEvent('focus', { relatedTarget: null }); String(k.ctrlKey) + ':' + String(k.shiftKey) + ':' + String(k.code) + ':' + String(i.data) + ':' + String(i.inputType) + ':' + String(f.type) + ':' + String(f.relatedTarget);",
            "t",
        )
        .expect("eval");
    assert_eq!(out, "true:true:KeyA:x:insertText:focus:null");
}

#[test]
fn new_event_subclasses_keep_the_internal_event_marker() {
    // Regression after #1806: `Base.call(this, ...)` discarded the object
    // returned by the native constructor, leaving subclasses without the
    // `__megi_event` marker required by dispatchEvent's type check.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new KeyboardEvent('keydown', { key: 'A' });
             String([e.__megi_event, e.type, e.key, e instanceof Event,
                     typeof e.preventDefault].join(','))",
            "t",
        )
        .expect("keyboard event marker");
    assert_eq!(
        out, "true,keydown,A,true,function",
        "subclass lost Event state: {out}"
    );
}

#[test]
fn detached_node_events_do_not_reach_document_or_window() {
    // #1743: DOM §2.9 — the event path of a detached node ends at the node itself.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "window.__log = ''; \
             var d = document.createElement('div'); \
             d.addEventListener('click', function () { __log += 'd,'; }); \
             document.addEventListener('click', function () { __log += 'doc,'; }); \
             window.addEventListener('click', function () { __log += 'win,'; }); \
             d.dispatchEvent(new Event('click', { bubbles: true })); \
             __log;",
            "t",
        )
        .expect("eval");
    assert_eq!(out, "d,");
}

#[test]
fn once_listener_keeps_a_listener_added_inside_its_callback() {
    // #1741: DOM §2.7 — remove the `once` listener before invoking it.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "window.__log = ''; var t = document.createElement('div'); \
             function a() { __log += 'A,'; t.removeEventListener('click', a); \
               t.addEventListener('click', function () { __log += 'B,'; }); } \
             t.addEventListener('click', a, { once: true }); \
             t.dispatchEvent(new Event('click')); \
             t.dispatchEvent(new Event('click')); \
             __log;",
            "t",
        )
        .expect("eval");
    assert_eq!(out, "A,B,");
}

#[test]
fn bare_add_event_listener_is_bound_to_window() {
    // #1894: search.brave.com calls `addEventListener('error', o)` without a qualifier.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "window.__log = ''; \
             addEventListener('error', function () { __log += 'x'; }); \
             window.dispatchEvent(new Event('error')); \
             __log;",
            "t",
        )
        .expect("eval");
    assert_eq!(out, "x");
}

#[test]
fn null_and_undefined_listeners_are_noops() {
    // #1948: Web IDL converts null/undefined for `EventListener?` to null; DOM §2.7
    // says a null listener does nothing. Non-null primitives must still throw.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var el = document.createElement('div'); \
             var r = []; \
             function tryAdd(v) { try { el.addEventListener('x', v); r.push('ok'); } catch (e) { r.push(e.name); } } \
             tryAdd(null); tryAdd(undefined); tryAdd(0); tryAdd('x'); \
             try { el.removeEventListener('x', null); r.push('ok'); } catch (e) { r.push(e.name); } \
             r.join(',');",
            "t",
        )
        .expect("eval");
    assert_eq!(
        out, "ok,ok,TypeError,TypeError,ok",
        "null listener handling: {out}"
    );
}

#[test]
fn prevent_default_sets_default_prevented_on_cancelable_event() {
    // #1952: DOM §2.9 — preventDefault() sets the canceled flag when cancelable,
    // observable via the defaultPrevented attribute.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new Event('x', { cancelable: true }); \
             e.preventDefault(); \
             String(e.defaultPrevented);",
            "t",
        )
        .expect("preventDefault");
    assert_eq!(out, "true");
}

#[test]
fn prevent_default_ignored_on_non_cancelable_event() {
    // #1952: DOM §2.9 — cancelable defaults to false; preventDefault() is a no-op.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new Event('x'); \
             e.preventDefault(); \
             String(e.defaultPrevented);",
            "t",
        )
        .expect("preventDefault");
    assert_eq!(out, "false");
}

#[test]
fn native_constructor_prototypes_are_sealed() {
    // #1972: scripts feature-detect `writable`/`configurable` on `prototype`.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "function info(name) { var d = Object.getOwnPropertyDescriptor(globalThis[name], 'prototype'); \
               return d.writable + ':' + d.configurable; } \
             info('Event') + '|' + info('XMLHttpRequest');",
            "t",
        )
        .expect("eval");
    assert_eq!(out, "false:false|false:false");
}

#[test]
fn composition_event_constructor_and_dispatch() {
    // F7-IME: DOM CompositionEvent with `data`, dispatched via dispatch_ui_event.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "window.__log = ''; \
             var e = new CompositionEvent('compositionend', { \
               bubbles: true, data: 'にほん' \
             }); \
             if (!(e instanceof CompositionEvent) || !(e instanceof Event) || e.data !== 'にほん') { \
               throw new Error('bad CompositionEvent'); \
             } \
             document.addEventListener('compositionend', function (ev) { \
               __log += ev.data + ':' + (ev instanceof CompositionEvent); \
             }); \
             document.dispatchEvent(e); \
             __log;",
            "ime.js",
        )
        .expect("eval");
    assert_eq!(out, "にほん:true");
}

#[test]
fn abort_signal_cancels_signalled_listeners_and_dispatches_a_real_event() {
    // F6: `addEventListener(type, fn, { signal })` must remove the listener on abort,
    // and the `abort` event must be a real Event instance.
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "window.__log = ''; \
             var c = new AbortController(); var s = c.signal; \
             s.addEventListener('abort', function (e) { __log += 'abort:' + (e instanceof Event) + ';'; }); \
             var node = document.createElement('div'); var calls = 0; \
             node.addEventListener('click', function () { calls += 1; }, { signal: s }); \
             node.dispatchEvent(new Event('click')); __log += 'before:' + calls + ';'; \
             c.abort(); \
             node.dispatchEvent(new Event('click')); __log += 'after:' + calls; \
             __log;",
            "abort.js",
        )
        .expect("eval");
    assert_eq!(out, "before:1;abort:true;after:1");
}

#[test]
fn abort_signal_notifies_listeners_added_after_abort() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var c = new AbortController(); c.abort('done'); \
             var seen = ''; \
             c.signal.addEventListener('abort', function (e) { seen += e.type + ':' + c.signal.reason; }); \
             seen;",
            "abort-late.js",
        )
        .expect("eval");
    assert_eq!(out, "abort:done");
}

#[test]
fn derived_event_constructors_require_type_argument() {
    // #2150: CustomEvent, MessageEvent, and CompositionEvent require `type`.
    let mut runtime = JsRuntime::new().expect("runtime");
    for ctor in ["CustomEvent", "MessageEvent", "CompositionEvent"] {
        let code = format!(
            "var __out; try {{ new {ctor}(); __out = 'no-error'; }} catch (e) {{ __out = e.name + ':' + e.message; }} String(__out);"
        );
        let out = runtime.eval(&code, "ctor-type.js").expect("eval");
        assert!(
            out.starts_with("TypeError:") || out.contains("1 argument required"),
            "{ctor}() should throw TypeError: {out}"
        );
    }
}

#[test]
fn dispatch_event_handles_parent_cycle_without_hanging() {
    // #2149: A cycle in `parent` pointers must not hang `propagation_path`.
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "var a = document.createElement('div'); a.id = 'cycle-a'; \
             var b = document.createElement('div'); b.id = 'cycle-b'; \
             document.body.appendChild(a); document.body.appendChild(b);",
            "setup-cycle.js",
        )
        .expect("setup");
    {
        let mut doc = runtime.document_mut();
        let a = doc.get_element_by_id("cycle-a").expect("a");
        let b = doc.get_element_by_id("cycle-b").expect("b");
        doc.try_node_mut(a).unwrap().parent = Some(b);
        doc.try_node_mut(b).unwrap().parent = Some(a);
    }
    let out = runtime
        .eval(
            "var fired = 0; \
             a.addEventListener('ping', function() { fired += 1; }); \
             a.dispatchEvent(new Event('ping')); \
             String(fired);",
            "cycle.js",
        )
        .expect("eval");
    assert_eq!(out, "1");
}

#[test]
fn resolve_url_handles_scheme_relative_urls() {
    // #2151: `//host/path` must inherit the base scheme, not become `https://example.com//host/path`.
    let seen = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let seen_clone = std::sync::Arc::clone(&seen);
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_worker_loader(std::sync::Arc::new(move |url| {
        seen_clone.lock().unwrap().push(url.to_string());
        Ok(String::new())
    }));
    runtime
        .eval("new Worker('//evil.test/x');", "scheme-rel.js")
        .expect("eval");
    runtime.run_worker_tasks(10).expect("pump workers");
    let urls = seen.lock().unwrap().clone();
    assert_eq!(urls, vec!["https://evil.test/x".to_string()]);
}

// #2335: DOM §2.7 EventListener callback interface — an object listener is invoked
// through `handleEvent`, with the listener object as `this`.
#[test]
fn object_listeners_are_invoked_through_handle_event() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var calls = 0, receiver = null;
             var listener = { handleEvent: function (e) { calls += 1; receiver = this === listener; } };
             window.addEventListener('ping', listener);
             window.dispatchEvent(new Event('ping'));
             String([calls, receiver].join(','));",
            "handle-event.js",
        )
        .expect("eval");
    assert_eq!(out, "1,true", "handleEvent listener: {out}");
}

#[test]
fn non_callable_listeners_throw_a_type_error() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var name;
             try { window.addEventListener('ping', { notHandleEvent: 1 }); }
             catch (e) { name = e.name; }
             String(name);",
            "bad-listener.js",
        )
        .expect("eval");
    assert_eq!(out, "TypeError", "non-callable listener must throw");
}

// #2333: DOM §2.2 — `Event.timeStamp` and `initEvent()`.
#[test]
fn event_exposes_time_stamp_and_init_event() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new Event('x');
             var kind = typeof e.timeStamp;
             e.initEvent('y', true, true);
             String([e.type, e.bubbles, e.cancelable, e.target === null, kind].join(','));",
            "init-event.js",
        )
        .expect("eval");
    assert_eq!(out, "y,true,true,true,number", "initEvent/timeStamp: {out}");
}

// #2334: DOM §2.2 — Event IDL attributes are read-only; script assignment is ignored.
#[test]
fn event_idl_attributes_are_read_only() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var e = new Event('x');
             e.type = 'fake'; e.bubbles = true; e.cancelable = true;
             e.target = 'fake'; e.currentTarget = 'fake';
             e.defaultPrevented = true; e.eventPhase = 2;
             String([e.type, e.bubbles, e.cancelable, String(e.target),
                     String(e.currentTarget), e.defaultPrevented, e.eventPhase].join(','));",
            "readonly.js",
        )
        .expect("eval");
    assert_eq!(
        out, "x,false,false,null,null,false,0",
        "read-only attributes: {out}"
    );
}
