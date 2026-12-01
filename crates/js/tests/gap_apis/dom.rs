//! DOM gap APIs: URL, dataset, innerText, attributes, normalize, events.

use super::helpers::*;

#[test]
fn url_and_search_params_subset() {
    let mut rt = runtime();
    assert_eq!(
        rt.eval("new URL('https://example.com/a/b?x=1#h').pathname", "t")
            .unwrap(),
        "/a/b"
    );
    assert_eq!(
        rt.eval("new URL('https://example.com/a/b?x=1#h').origin", "t")
            .unwrap(),
        "https://example.com"
    );
    assert_eq!(
        rt.eval("new URL('/c', 'https://example.com/a/b').pathname", "t")
            .unwrap(),
        "/c"
    );
    let params = rt
        .eval(
            "var p = new URLSearchParams('a=1&b=2'); p.append('a','3'); p.set('b','4'); p.delete('x'); p.has('a') + ':' + p.get('a') + ':' + p.toString()",
            "t",
        )
        .unwrap();
    assert_eq!(params, "true:1:a=1&b=4&a=3");
}

#[test]
fn dataset_reads_data_attributes() {
    let mut rt = runtime();
    rt.eval("var el = document.createElement('div'); el.setAttribute('data-foo-bar','x'); el.setAttribute('data-id','7')", "t").unwrap();
    assert_eq!(rt.eval("el.dataset.fooBar", "t").unwrap(), "x");
    assert_eq!(rt.eval("el.dataset.id", "t").unwrap(), "7");
}

#[test]
fn inner_text_approximation() {
    let mut rt = runtime();
    rt.eval(
        "var el = document.createElement('div'); el.textContent = 'hello world'",
        "t",
    )
    .unwrap();
    assert_eq!(rt.eval("el.innerText", "t").unwrap(), "hello world");
}

#[test]
fn attributes_named_node_map() {
    let mut rt = runtime();
    rt.eval("var el = document.createElement('div'); el.setAttribute('id','a'); el.setAttribute('class','b')", "t").unwrap();
    assert_eq!(rt.eval("el.attributes.length", "t").unwrap(), "2");
    assert_eq!(
        rt.eval("el.attributes.getNamedItem('id').value", "t")
            .unwrap(),
        "a"
    );
    assert_eq!(rt.eval("el.attributes.item(1).name", "t").unwrap(), "class");
    assert_eq!(
        rt.eval("el.attributes.removeNamedItem('class').value", "t")
            .unwrap(),
        "b"
    );
    assert_eq!(rt.eval("el.attributes.length", "t").unwrap(), "1");
}

#[test]
fn normalize_merges_text_nodes() {
    let mut rt = runtime();
    rt.eval("var el = document.createElement('p'); el.appendChild(document.createTextNode('a')); el.appendChild(document.createTextNode('b')); el.appendChild(document.createTextNode(''))", "t").unwrap();
    assert_eq!(rt.eval("el.childNodes.length", "t").unwrap(), "3");
    assert_eq!(rt.eval("el.normalize()", "t").unwrap(), "undefined");
    assert_eq!(rt.eval("el.childNodes.length", "t").unwrap(), "1");
    assert_eq!(rt.eval("el.textContent", "t").unwrap(), "ab");
}

#[test]
fn compare_document_position_bits() {
    let mut rt = runtime();
    rt.eval("var a = document.createElement('div'); var b = document.createElement('span'); a.appendChild(b)", "t").unwrap();
    assert_eq!(rt.eval("a.compareDocumentPosition(b)", "t").unwrap(), "20"); // CONTAINED_BY|FOLLOWING
    assert_eq!(rt.eval("b.compareDocumentPosition(a)", "t").unwrap(), "10"); // CONTAINS|PRECEDING
    assert_eq!(rt.eval("a.compareDocumentPosition(a)", "t").unwrap(), "0");
    assert_eq!(
        rt.eval("Node.DOCUMENT_POSITION_FOLLOWING", "t").unwrap(),
        "4"
    );
}

#[test]
fn queue_microtask_runs_on_flush() {
    let mut rt = runtime();
    rt.eval(
        "window.__micro = 0; queueMicrotask(function(){ __micro = 1; })",
        "t",
    )
    .unwrap();
    assert_eq!(rt.eval("__micro", "t").unwrap(), "0");
    rt.run_microtasks().expect("microtasks");
    assert_eq!(rt.eval("__micro", "t").unwrap(), "1");
}

#[test]
fn request_idle_callback_is_deterministic() {
    let mut rt = runtime();
    rt.eval(
        "window.__idle = 0; requestIdleCallback(function(d){ __idle = d.timeRemaining(); })",
        "t",
    )
    .unwrap();
    rt.run_tasks(64).expect("tasks");
    assert_eq!(rt.eval("__idle", "t").unwrap(), "50");
}

#[test]
fn mouse_and_pointer_events_related_target() {
    let mut rt = runtime();
    let result = rt
        .eval(
            "var a = document.createElement('a'); var b = document.createElement('b'); var seen = null; a.addEventListener('click', function(e){ seen = e.relatedTarget; }); var ev = new MouseEvent('click', {relatedTarget: b}); a.dispatchEvent(ev); seen === b",
            "t",
        )
        .unwrap();
    assert_eq!(result, "true");
    assert_eq!(
        rt.eval("new PointerEvent('click', {pointerId: 3}).pointerId", "t")
            .unwrap(),
        "3"
    );
}

#[test]
fn focus_and_blur_bookkeeping() {
    let mut rt = runtime();
    rt.eval(
        "var el = document.createElement('input'); document.body.appendChild(el); el.focus()",
        "t",
    )
    .unwrap();
    assert_eq!(
        rt.eval("document.activeElement === el", "t").unwrap(),
        "true"
    );
    rt.eval("el.blur()", "t").unwrap();
    assert_eq!(rt.eval("document.activeElement", "t").unwrap(), "null");
}

#[test]
fn scroll_into_view_is_noop() {
    let mut rt = runtime();
    let before_x = rt.eval("window.scrollX", "t").unwrap();
    let before_y = rt.eval("window.scrollY", "t").unwrap();
    rt.eval(
        "var el = document.createElement('div'); el.scrollIntoView()",
        "t",
    )
    .unwrap();
    assert_eq!(rt.eval("window.scrollX", "t").unwrap(), before_x);
    assert_eq!(rt.eval("window.scrollY", "t").unwrap(), before_y);
}

#[test]
fn structured_clone_subset() {
    let mut rt = runtime();
    assert_eq!(rt.eval("var o = {a:1,b:[2,3],c:{d:4}}; var c = structuredClone(o); c.a = 9; o.a + ':' + c.b[1]", "t").unwrap(), "1:3");
    assert_eq!(
        rt.eval(
            "var m = new Map([['k',1]]); structuredClone(m).get('k')",
            "t"
        )
        .unwrap(),
        "1"
    );
}

#[test]
fn base64_roundtrip() {
    let mut rt = runtime();
    assert_eq!(rt.eval("btoa('Megi')", "t").unwrap(), "TWVnaQ==");
    assert_eq!(rt.eval("atob('TWVnaQ==')", "t").unwrap(), "Megi");
}

#[test]
fn no_default_stub_still_compiles() {
    // #2438: a discarded `Budget::default()` only proves the type exists. Pin the
    // anti-DoS values so a future stub (all zeroes or an unbounded budget) fails.
    let budget = Budget::default();
    assert_eq!(
        budget,
        Budget {
            loop_iterations: 5_000_000,
            recursion_limit: 512,
            stack_size_limit: 20_480,
        },
        "default anti-DoS budget changed"
    );
    assert!(budget.loop_iterations > 0);
    assert!(budget.recursion_limit > 0);
    assert!(budget.stack_size_limit > 0);
    assert!(
        budget.loop_iterations > Budget::SMALL.loop_iterations
            && budget.recursion_limit > Budget::SMALL.recursion_limit
            && budget.stack_size_limit > Budget::SMALL.stack_size_limit,
        "the default budget must be larger than the conservative SMALL budget"
    );
}

/// CSSOM View §4.2: `document.scrollingElement` is the document element (no-quirks mode)
/// or the body element (quirks mode). mdBook's bundle (`doc.rust-lang.org/book`) runs
/// `document.scrollingElement.scrollTop` at load time, so a missing alias aborts the whole
/// UI script with `TypeError: cannot convert 'null' or 'undefined' to object` and the page
/// loses its sidebar/toolbar behaviour.
#[test]
fn document_scrolling_element_and_element_scroll_methods() {
    let mut rt = runtime();
    assert_eq!(
        rt.eval(
            "document.scrollingElement === document.documentElement",
            "t"
        )
        .unwrap(),
        "true",
        "scrollingElement must alias the root element in no-quirks mode"
    );
    // Reading `.scrollTop` on the alias is the mdBook load-time read.
    assert_eq!(
        rt.eval("typeof document.scrollingElement.scrollTop", "t")
            .unwrap(),
        "number"
    );
    // CSSOM View §7.3: `scrollTo()` with an options dictionary must not throw.
    assert!(
        rt.eval(
            "document.scrollingElement.scrollTo({ top: 0, behavior: 'smooth' }); 1",
            "t"
        )
        .is_ok(),
        "element scrollTo(options) threw"
    );
    assert!(
        rt.eval("document.scrollingElement.scrollBy(0, 10); 1", "t")
            .is_ok(),
        "element scrollBy() threw"
    );
    assert!(
        rt.eval("document.documentElement.scrollTo(0, 0); 1", "t")
            .is_ok(),
        "element scrollTo(x, y) threw"
    );
}
