//! Smoke tests for the Boa-free `JsRuntime` backed by Megi's own VM.
//!
//! Runs with `cargo test -p megi-js --no-default-features --features native-vm`.

#![cfg(all(not(feature = "js"), feature = "native-vm"))]

use megi_core::{Document, Namespace, ShadowRootMode};
use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

#[test]
fn evaluates_scripts_and_keeps_globals() {
    let mut runtime = runtime();
    assert_eq!(runtime.eval("1 + 2", "t.js").unwrap(), "3");
    runtime.eval("globalThis.total = 5;", "t.js").unwrap();
    assert_eq!(runtime.eval("total + 1", "t.js").unwrap(), "6");
}

#[test]
fn mutates_the_document() {
    let mut runtime = runtime();
    runtime
        .eval("var p = document.createElement('p');", "dom.js")
        .unwrap();
    runtime.eval("p.textContent = 'hola';", "dom.js").unwrap();
    assert_eq!(
        runtime.eval("typeof document.body", "dom.js").unwrap(),
        "object"
    );
    assert_eq!(
        runtime.eval("typeof p.appendChild", "dom.js").unwrap(),
        "function"
    );
    assert_eq!(
        runtime
            .eval("typeof document.body.getAttribute", "dom.js")
            .unwrap(),
        "function"
    );
    assert_eq!(
        runtime
            .eval("typeof document.body.appendChild", "dom.js")
            .unwrap(),
        "function"
    );
    runtime
        .eval("document.body.appendChild(p);", "dom.js")
        .unwrap();
    let document = runtime.take_document();
    let body = document.body().expect("body");
    let paragraph = document.children(body).next().expect("paragraph");
    assert_eq!(document.text_content(paragraph), "hola");
}

#[test]
fn captures_console_output() {
    let mut runtime = runtime();
    runtime.eval("console.log('hola', 42);", "c.js").unwrap();
    let entries = runtime.take_console();
    assert!(
        entries
            .iter()
            .any(|entry| entry.level == "log" && entry.message.contains("hola")),
        "{entries:?}"
    );
}

#[test]
fn runs_timers_on_the_virtual_clock() {
    let mut runtime = runtime();
    let base = runtime.advance(std::time::Duration::ZERO).unwrap();
    runtime
        .eval(
            "globalThis.fired = 0; setTimeout(function () { fired = 1; }, 10);",
            "timer.js",
        )
        .unwrap();
    runtime.run_until(base + 10).unwrap();
    assert_eq!(runtime.eval("fired", "timer.js").unwrap(), "1");
}

#[test]
fn dispatches_events_to_listeners() {
    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.clicks = 0;
             window.addEventListener('click', function () { clicks += 1; });",
            "event.js",
        )
        .unwrap();
    runtime.dispatch_simple_event(None, "click", false).unwrap();
    assert_eq!(runtime.eval("clicks", "event.js").unwrap(), "1");
}

#[test]
fn stops_infinite_loops() {
    let mut runtime = runtime();
    assert!(runtime.eval("while (true) {}", "loop.js").is_err());
}

#[test]
fn evaluates_es_modules() {
    let mut runtime = runtime();
    let outcome = runtime
        .eval_module(
            "export const answer = 42;",
            "mem://main",
            "mem://main",
            &Budget::default(),
        )
        .expect("module");
    assert!(
        outcome
            .exports
            .iter()
            .any(|(name, value)| name == "answer" && value == "42"),
        "{:?}",
        outcome.exports
    );
}

#[test]
fn exposes_title_and_web_storage() {
    let mut runtime = runtime();
    runtime.eval("document.title = 'Megi';", "doc.js").unwrap();
    assert_eq!(runtime.eval("document.title", "doc.js").unwrap(), "Megi");
    runtime
        .eval("localStorage.setItem('k', 'v');", "storage.js")
        .unwrap();
    assert_eq!(
        runtime
            .eval("localStorage.getItem('k')", "storage.js")
            .unwrap(),
        "v"
    );
    assert_eq!(
        runtime.eval("localStorage.length", "storage.js").unwrap(),
        "1"
    );
}

#[test]
fn round_trips_inner_html() {
    let mut runtime = runtime();
    runtime
        .eval("document.body.innerHTML = '<b>hola</b>';", "html.js")
        .unwrap();
    assert_eq!(
        runtime
            .eval("document.body.firstChild.tagName", "html.js")
            .unwrap(),
        "B"
    );
    assert_eq!(
        runtime.eval("document.body.innerHTML", "html.js").unwrap(),
        "<b>hola</b>"
    );
}

#[test]
fn exposes_the_injected_viewport() {
    use megi_js::ViewportInfo;
    use std::sync::Arc;

    let mut runtime = runtime();
    runtime.set_viewport_provider(Arc::new(|| ViewportInfo {
        width: 1024,
        height: 768,
        device_pixel_ratio: 2.0,
        scroll_x: 3.0,
        scroll_y: 4.0,
    }));
    assert_eq!(runtime.eval("innerWidth", "v.js").unwrap(), "1024");
    assert_eq!(runtime.eval("innerHeight", "v.js").unwrap(), "768");
}

#[test]
fn fetches_through_the_injected_provider() {
    use megi_js::host::FetchResult;
    use std::sync::Arc;

    let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let seen = Arc::clone(&calls);
    let mut runtime = runtime();
    runtime.set_fetch_provider(Arc::new(move |request| {
        seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        Ok(FetchResult {
            status: 200,
            status_text: "OK".to_owned(),
            url: request.url,
            headers: Vec::new(),
            body: b"hola".to_vec(),
        })
    }));
    runtime
        .eval(
            "globalThis.body = '';
             globalThis.status = 0;
             fetch('https://example.com')
                 .then(function (response) { status = response.status; return response.text(); })
                 .then(function (text) { body = text; });",
            "fetch.js",
        )
        .unwrap();
    runtime.run_microtasks().unwrap();
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
    assert_eq!(runtime.eval("status", "fetch.js").unwrap(), "200");
    assert_eq!(runtime.eval("body", "fetch.js").unwrap(), "hola");
}

#[test]
fn dispatches_keyboard_ui_events() {
    use megi_js::{JsEventTarget, JsUiEventKind};

    let mut runtime = runtime();
    runtime
        .eval(
            "globalThis.got = '';
             window.addEventListener('keydown', function (event) { got = event.key; });",
            "ui.js",
        )
        .unwrap();
    runtime
        .dispatch_ui_event(
            JsEventTarget::Window,
            "keydown",
            false,
            true,
            &JsUiEventKind::Keyboard {
                key: "Enter".to_owned(),
                code: "Enter".to_owned(),
                ctrl_key: false,
                shift_key: false,
                alt_key: false,
                meta_key: false,
                repeat: false,
            },
        )
        .unwrap();
    assert_eq!(runtime.eval("got", "ui.js").unwrap(), "Enter");
}

#[test]
fn events_bubble_from_nodes_to_window() {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", Vec::new());
    let body = document.create_element(Namespace::Html, "body", Vec::new());
    document.append_child(document.root(), html);
    document.append_child(html, body);
    let mut runtime = JsRuntime::with_document(document, "about:blank").unwrap();
    runtime.set_budget(Budget::SMALL);
    runtime
        .eval(
            "globalThis.hits = [];
             document.body.addEventListener('ping', function () { hits.push('body'); });
             window.addEventListener('ping', function () { hits.push('window'); });",
            "bubble.js",
        )
        .unwrap();
    runtime
        .dispatch_simple_event(Some(body), "ping", true)
        .unwrap();
    assert_eq!(
        runtime.eval("hits.join(',')", "bubble.js").unwrap(),
        "body,window"
    );
}

#[test]
fn evaluates_against_a_borrowed_document() {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", Vec::new());
    let body = document.create_element(Namespace::Html, "body", Vec::new());
    document.append_child(document.root(), html);
    document.append_child(html, body);
    JsRuntime::eval_on_document(
        &mut document,
        "document.body.appendChild(document.createElement('span'));",
        "borrowed.js",
        &Budget::SMALL,
    )
    .unwrap();
    assert_eq!(document.children(body).count(), 1);
}

#[test]
fn reports_host_ready_state() {
    let mut runtime = runtime();
    assert_eq!(
        runtime.eval("document.readyState", "r.js").unwrap(),
        "loading"
    );
    runtime.set_ready_state("complete");
    assert_eq!(runtime.ready_state(), "complete");
    assert_eq!(
        runtime.eval("document.readyState", "r.js").unwrap(),
        "complete"
    );
}

#[test]
fn forwards_history_actions_to_the_provider() {
    use std::sync::{Arc, Mutex};

    let seen = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&seen);
    let mut runtime = runtime();
    runtime.set_history_provider(Arc::new(move |action| {
        sink.lock().unwrap().push(format!("{action:?}"));
    }));
    runtime
        .eval("history.pushState('state', '', '/next');", "h.js")
        .unwrap();
    let seen = seen.lock().unwrap();
    assert!(seen[0].contains("Push"), "{seen:?}");
    assert!(seen[0].contains("/next"), "{seen:?}");
}

#[test]
fn runs_workers_bidirectionally() {
    use std::sync::Arc;

    let mut runtime = runtime();
    runtime.set_worker_loader(Arc::new(|_url| {
        Ok("onmessage = function (event) { postMessage('echo:' + event.data); };".to_owned())
    }));
    runtime
        .eval(
            "globalThis.received = '';
             var worker = new Worker('worker.js');
             worker.onmessage = function (event) { received = event.data; };
             worker.postMessage('hi');",
            "worker-main.js",
        )
        .unwrap();
    runtime.run_tasks(16).unwrap();
    assert_eq!(
        runtime.eval("received", "worker-main.js").unwrap(),
        "echo:hi"
    );
}

#[test]
fn supports_tree_node_methods() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var parent = document.createElement('div');
             var first = document.createElement('b');
             var second = document.createElement('span');
             document.body.appendChild(parent);
             parent.appendChild(first);
             parent.insertBefore(second, first);
             globalThis.order = parent.children[0].tagName + ',' + parent.children[1].tagName;
             globalThis.hasChildren = parent.hasChildNodes();
             globalThis.containsSecond = parent.contains(second);
             globalThis.cloneTag = second.cloneNode(true).tagName;
             globalThis.matchesSpan = second.matches('span');
             // Wrapper identity is not cached in the VM yet, so compare by tag.
             globalThis.closestDiv = second.closest('div').tagName;
             globalThis.found = parent.querySelector('span').tagName;
             globalThis.querySame = parent.querySelector('span') === second;
             globalThis.closestSame = second.closest('div') === parent;
             globalThis.bodySame = document.body === document.body;
             globalThis.all = parent.querySelectorAll('b').length;
             globalThis.rootIsDocument = second.getRootNode().nodeType;
             second.remove();
             globalThis.afterRemove = parent.contains(second);",
            "tree.js",
        )
        .unwrap();
    for (expression, expected) in [
        ("order", "SPAN,B"),
        ("hasChildren", "true"),
        ("containsSecond", "true"),
        ("cloneTag", "SPAN"),
        ("matchesSpan", "true"),
        ("closestDiv", "DIV"),
        ("found", "SPAN"),
        ("querySame", "true"),
        ("closestSame", "true"),
        ("bodySame", "true"),
        ("all", "1"),
        ("rootIsDocument", "9"),
        ("afterRemove", "false"),
    ] {
        assert_eq!(
            runtime.eval(expression, "tree.js").unwrap(),
            expected,
            "{expression}"
        );
    }
}

#[test]
fn supports_class_list() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var el = document.createElement('div');
             el.classList.add('a', 'b');
             globalThis.added = el.className;
             globalThis.hasA = el.classList.contains('a');
             el.classList.remove('a');
             globalThis.removed = el.className;
             globalThis.toggledOff = el.classList.toggle('b');
             globalThis.toggledOn = el.classList.toggle('c');
             globalThis.final = el.className;
             globalThis.listLength = el.classList.length;",
            "classlist.js",
        )
        .unwrap();
    for (expression, expected) in [
        ("added", "a b"),
        ("hasA", "true"),
        ("removed", "b"),
        ("toggledOff", "false"),
        ("toggledOn", "true"),
        ("final", "c"),
        ("listLength", "1"),
    ] {
        assert_eq!(
            runtime.eval(expression, "classlist.js").unwrap(),
            expected,
            "{expression}"
        );
    }
}

#[test]
fn attaches_and_exposes_shadow_roots() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var host = document.createElement('div');
             var root = host.attachShadow({ mode: 'open' });
             var inside = document.createElement('b');
             inside.textContent = 'shadow';
             root.appendChild(inside);
             globalThis.openRoot = host.shadowRoot !== null;
             globalThis.shadowText = host.shadowRoot.textContent;
             var closedHost = document.createElement('div');
             var closedRoot = closedHost.attachShadow({ mode: 'closed' });
             closedRoot.appendChild(document.createElement('i'));
             globalThis.closedHidden = closedHost.shadowRoot === null;",
            "shadow.js",
        )
        .unwrap();
    assert_eq!(runtime.eval("openRoot", "shadow.js").unwrap(), "true");
    assert_eq!(runtime.eval("shadowText", "shadow.js").unwrap(), "shadow");
    assert_eq!(runtime.eval("closedHidden", "shadow.js").unwrap(), "true");
}

#[test]
fn distributes_slots_in_the_shadow_tree() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var host = document.createElement('div');
             var root = host.attachShadow({ mode: 'open' });
             var named = document.createElement('slot');
             named.setAttribute('name', 'title');
             root.appendChild(named);
             var defaultSlot = document.createElement('slot');
             root.appendChild(defaultSlot);
             var a = document.createElement('span');
             var b = document.createElement('b');
             b.slot = 'title';
             var c = document.createElement('u');
             c.setAttribute('slot', 'other');
             host.appendChild(a);
             host.appendChild(b);
             globalThis.cSlotAttribute = c.getAttribute('slot');
             globalThis.bSlotAttribute = b.getAttribute('slot');
             globalThis.defaultNode = defaultSlot.assignedNodes()[0].tagName;
             globalThis.namedNode = named.assignedNodes()[0].tagName;
             globalThis.namedElements = named.assignedElements().length;
             globalThis.aHasSlot = a.assignedSlot !== null;
             globalThis.bSlotIdentity = b.assignedSlot === named;
             globalThis.bSlotName = b.slot;",
            "slots.js",
        )
        .unwrap();
    for (expression, expected) in [
        ("bSlotAttribute", "title"),
        ("cSlotAttribute", "other"),
        ("defaultNode", "SPAN"),
        ("namedNode", "B"),
        ("namedElements", "1"),
        ("aHasSlot", "true"),
        ("bSlotIdentity", "true"),
        ("bSlotName", "title"),
    ] {
        assert_eq!(
            runtime.eval(expression, "slots.js").unwrap(),
            expected,
            "{expression}"
        );
    }
}

#[test]
fn retargets_events_across_shadow_boundaries() {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", Vec::new());
    document.append_child(document.root(), html);
    let host = document.create_element(Namespace::Html, "div", Vec::new());
    document.append_child(html, host);
    let root = document
        .attach_shadow(host, ShadowRootMode::Open)
        .unwrap();
    let inner = document.create_element(Namespace::Html, "span", Vec::new());
    document.append_child(root, inner);

    let mut runtime = JsRuntime::with_document(document, "about:blank").unwrap();
    runtime.set_budget(Budget::SMALL);
    runtime.eval("globalThis.seen = [];", "retarget.js").unwrap();
    runtime
        .eval("var host = document.querySelector('div');", "retarget.js")
        .unwrap();
    runtime
        .eval(
            "var inner = host.shadowRoot.querySelector('span');",
            "retarget.js",
        )
        .unwrap();
    runtime
        .eval(
            "inner.addEventListener('click', function (e) { seen.push('inner:' + e.target.tagName); });",
            "retarget.js",
        )
        .unwrap();
    runtime
        .eval(
            "host.addEventListener('click', function (e) { seen.push('host:' + (e.target === host)); });",
            "retarget.js",
        )
        .unwrap();
    runtime
        .eval(
            "document.addEventListener('click', function (e) { seen.push('doc:' + (e.target === host)); });",
            "retarget.js",
        )
        .unwrap();
    runtime
        .dispatch_simple_event(Some(inner), "click", true)
        .unwrap();
    assert_eq!(
        runtime.eval("seen.join('|')", "retarget.js").unwrap(),
        "inner:SPAN|host:true|doc:true"
    );
}

#[test]
fn assigns_slots_manually() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var host = document.createElement('div');
             var root = host.attachShadow({ mode: 'open' });
             var named = document.createElement('slot');
             named.setAttribute('name', 'title');
             root.appendChild(named);
             var defaultSlot = document.createElement('slot');
             root.appendChild(defaultSlot);
             var a = document.createElement('span');
             var b = document.createElement('b');
             b.setAttribute('slot', 'title');
             host.appendChild(a);
             host.appendChild(b);
             named.assign(a);
             globalThis.manualNode = named.assignedNodes()[0].tagName;
             globalThis.aSlotIsNamed = a.assignedSlot === named;
             globalThis.defaultEmpty = defaultSlot.assignedNodes().length;
             named.assign();
             globalThis.restoredNamed = named.assignedNodes()[0].tagName;
             globalThis.restoredDefault = defaultSlot.assignedNodes()[0].tagName;",
            "assign.js",
        )
        .unwrap();
    for (expression, expected) in [
        ("manualNode", "SPAN"),
        ("aSlotIsNamed", "true"),
        ("defaultEmpty", "0"),
        ("restoredNamed", "B"),
        ("restoredDefault", "SPAN"),
    ] {
        assert_eq!(
            runtime.eval(expression, "assign.js").unwrap(),
            expected,
            "{expression}"
        );
    }
}

#[test]
fn dispatches_events_to_dom_nodes() {
    let mut document = Document::new();
    let html = document.create_element(Namespace::Html, "html", Vec::new());
    let body = document.create_element(Namespace::Html, "body", Vec::new());
    document.append_child(document.root(), html);
    document.append_child(html, body);
    let mut runtime = JsRuntime::with_document(document, "about:blank").unwrap();
    runtime.set_budget(Budget::SMALL);
    runtime
        .eval(
            "globalThis.clicks = 0;
             document.body.addEventListener('click', function () { clicks += 1; });",
            "node-event.js",
        )
        .unwrap();
    runtime
        .dispatch_simple_event(Some(body), "click", false)
        .unwrap();
    assert_eq!(runtime.eval("clicks", "node-event.js").unwrap(), "1");
}
