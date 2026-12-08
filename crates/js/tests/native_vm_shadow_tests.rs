//! Shadow DOM, slots and classList smoke tests for the Boa-free runtime.
//!
//! Split from `native_vm_runtime_tests.rs` to stay within the per-file cap.

#![cfg(all(not(feature = "js"), feature = "native-vm"))]

use megi_core::{Document, Namespace, ShadowRootMode};
use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

#[test]
fn selects_slotted_elements() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var host = document.createElement('div');
             var root = host.attachShadow({ mode: 'open' });
             var slot = document.createElement('slot');
             slot.className = 'named';
             root.appendChild(slot);
             var matched = document.createElement('span');
             var other = document.createElement('i');
             host.appendChild(matched);
             host.appendChild(other);
             globalThis.slottedSpan = matched.matches('::slotted(span)');
             globalThis.slottedSlotClass = matched.matches('.named::slotted(span)');
             globalThis.wrongSlotClass = matched.matches('.other::slotted(span)');
             globalThis.wrongInner = matched.matches('::slotted(i)');
             globalThis.notSlotted = other.matches('::slotted(span)');
             globalThis.querySlotted = host.querySelectorAll('::slotted(span)').length;",
            "slotted.js",
        )
        .unwrap();
    for (expression, expected) in [
        ("slottedSpan", "true"),
        ("slottedSlotClass", "true"),
        ("wrongSlotClass", "false"),
        ("wrongInner", "false"),
        ("notSlotted", "false"),
        ("querySlotted", "1"),
    ] {
        assert_eq!(
            runtime.eval(expression, "slotted.js").unwrap(),
            expected,
            "{expression}"
        );
    }
}

#[test]
fn fires_slotchange_when_distribution_changes() {
    let mut runtime = runtime();
    runtime
        .eval(
            "var host = document.createElement('div');
             var root = host.attachShadow({ mode: 'open' });
             var slot = document.createElement('slot');
             root.appendChild(slot);
             document.body.appendChild(host);
             globalThis.changes = 0;
             slot.addEventListener('slotchange', function (event) {
                 changes += 1;
                 globalThis.lastType = event.type;
             });",
            "slotchange.js",
        )
        .unwrap();
    runtime
        .eval(
            "host.appendChild(document.createElement('span'));",
            "slotchange.js",
        )
        .unwrap();
    assert_eq!(runtime.eval("changes", "slotchange.js").unwrap(), "1");
    assert_eq!(
        runtime.eval("lastType", "slotchange.js").unwrap(),
        "slotchange"
    );
    runtime
        .eval("host.firstChild.remove();", "slotchange.js")
        .unwrap();
    assert_eq!(runtime.eval("changes", "slotchange.js").unwrap(), "2");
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

