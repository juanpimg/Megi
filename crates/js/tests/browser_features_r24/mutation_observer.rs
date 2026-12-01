use megi_js::runtime::JsRuntime;

#[test]
fn mutation_observer_child_list_delivers_on_microtasks() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__records = [];
             var obs = new MutationObserver(function (records) {
                 for (var i = 0; i < records.length; i++) __records.push(records[i].type);
             });
             obs.observe(document.body, { childList: true });
             var p = document.createElement('p');
             document.body.appendChild(p);",
            "t",
        )
        .expect("observe");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("__records.join(',')", "t").unwrap(),
        "childList"
    );
}

#[test]
fn mutation_observer_take_records_and_disconnect() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__records = [];
             var obs2 = new MutationObserver(function (records) { __records.push(records.length); });
             obs2.observe(document.body, { attributes: true, subtree: true });
             document.body.setAttribute('data-x', '1');",
            "t",
        )
        .expect("observe");
    assert_eq!(runtime.eval("obs2.takeRecords().length", "t").unwrap(), "1");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("__records.length", "t").unwrap(),
        "0",
        "takeRecords drained the queue"
    );
    runtime
        .eval(
            "obs2.disconnect(); document.body.setAttribute('data-x', '2')",
            "t",
        )
        .expect("disconnect");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("__records.length", "t").unwrap(), "0");
}

#[test]
fn mutation_observer_subtree_attributes() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__types = [];
             var obs3 = new MutationObserver(function (records) { for (var i = 0; i < records.length; i++) __types.push(records[i].type + ':' + records[i].attributeName); });
             var child = document.createElement('span');
             document.body.appendChild(child);
             obs3.observe(document.body, { attributes: true, subtree: true });
             child.setAttribute('data-k', 'v');",
            "t",
        )
        .expect("observe");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("__types.join('|')", "t").unwrap(),
        "attributes:data-k"
    );
}

#[test]
fn mutation_observer_character_data() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__cd = [];
             var obs4 = new MutationObserver(function (records) { __cd.push(records[0].type); });
             var p = document.createElement('p');
             document.body.appendChild(p);
             p.textContent = 'hello';
             obs4.observe(p, { characterData: true, subtree: true });",
            "t",
        )
        .expect("observe");
    // Observe before the mutation so the record is queued.
    runtime
        .eval("p.textContent = 'world'", "t")
        .expect("mutate");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("__cd.join(',')", "t").unwrap(),
        "characterData"
    );
}

#[test]
fn mutation_observer_observe_replaces_options_for_the_same_node() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__types = [];
             var obs = new MutationObserver(function (records) {
                 for (var i = 0; i < records.length; i++) __types.push(records[i].type);
             });
             // Re-observing the same node updates its options instead of adding a second
             // registration (DOM spec, `observe()`). With two entries the childList mutation
             // below would be delivered as well (#437).
             obs.observe(document.body, { childList: true });
             obs.observe(document.body, { attributes: true });
             document.body.appendChild(document.createElement('p'));
             document.body.setAttribute('data-x', '1');",
            "t",
        )
        .expect("observe");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("__types.join(',')", "t").unwrap(),
        "attributes"
    );
}

#[test]
fn mutation_observer_target_limit_is_enforced() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let error = runtime
        .eval(
            "var obs = new MutationObserver(function () {});
             for (var i = 0; i < 2048; i++) {
                 obs.observe(document.createElement('div'), { attributes: true });
             }",
            "t",
        )
        .expect_err("observer target cap");
    let message = error.to_string();
    assert!(
        message.contains("MutationObserver target limit"),
        "unexpected error: {message}"
    );
}

#[test]
fn mutation_observer_ignores_a_target_freed_before_delivery() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__delivered = 0;
             var obs = new MutationObserver(function (records) { __delivered += records.length; });
             obs.observe(document.body, { attributes: true, subtree: true });
             var d = document.createElement('div');
             document.body.appendChild(d);
             d.setAttribute('x', '1');
             d.outerHTML = '<span></span>';   // frees d; the record target is now stale
             __delivered += obs.takeRecords().length;
             document.body.setAttribute('y', '2');",
            "t",
        )
        .expect("mutations");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("__delivered", "t").expect("delivered"),
        "1",
        "only the live mutation is delivered"
    );
}

#[test]
fn mutation_observer_cap_throws_range_error_above_limit() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var count = 0;
             var lastErr = '';
             for (var i = 0; i < 1030; i++) {
                 try {
                     new MutationObserver(function () {});
                     count++;
                 } catch (err) {
                     lastErr = err.name + ':' + err.message;
                     break;
                 }
             }
             count + '|' + lastErr",
            "t",
        )
        .expect("eval");
    assert!(
        out.starts_with("1024|RangeError:"),
        "expected cap at 1024 with RangeError: {out}"
    );
}

#[test]
fn mutation_observer_scales_with_depth_not_unrelated_observers() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__unrelated = 0;
             window.__matched = 0;
             for (var i = 0; i < 1023; i++) {
                 var detached = document.createElement('div');
                 var o = new MutationObserver(function (records) { window.__unrelated += records.length; });
                 o.observe(detached, { childList: true, attributes: true, subtree: true });
             }
             var target = document.createElement('div');
             var cur = document.body;
             for (var d = 0; d < 32; d++) {
                 var next = document.createElement('div');
                 cur.appendChild(next);
                 cur = next;
             }
             cur.appendChild(target);
             var live = new MutationObserver(function (records) { window.__matched += records.length; });
             live.observe(target, { attributes: true, attributeOldValue: true });",
            "t",
        )
        .expect("setup 1024 observers");
    let started = std::time::Instant::now();
    runtime
        .eval(
            "for (var m = 0; m < 500; m++) {
                 target.setAttribute('data-n', String(m));
             }",
            "t",
        )
        .expect("500 mutations");
    let elapsed = started.elapsed();
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("window.__unrelated", "t").unwrap(), "0");
    assert_eq!(runtime.eval("window.__matched", "t").unwrap(), "500");
    // Even on heavily loaded CI runners, 500 indexed mutations take a few milliseconds;
    // keep a very generous ceiling (scaled via MEGI_PERF_BUDGET_SCALE) to avoid flakiness.
    let scale = std::env::var("MEGI_PERF_BUDGET_SCALE")
        .ok()
        .and_then(|v| v.parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v > 0.0)
        .unwrap_or(1.0)
        .clamp(0.1, 1000.0);
    let max_budget = std::time::Duration::from_secs_f64(2.0 * scale);
    assert!(
        elapsed < max_budget,
        "500 mutations with 1023 unrelated subtree observers took {elapsed:?} (budget {max_budget:?})"
    );
}

#[test]
fn mutation_observer_remove_attribute_node_records_old_value() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__records = [];
             var el = document.createElement('div');
             el.setAttribute('data-role', 'initial');
             var obs = new MutationObserver(function (records) {
                 for (var i = 0; i < records.length; i++) {
                     window.__records.push(records[i].type + ':' + records[i].attributeName + ':' + records[i].oldValue);
                 }
             });
             obs.observe(el, { attributes: true, attributeOldValue: true });
             var attr = el.getAttributeNode('data-role');
             var removed = el.removeAttributeNode(attr);
             window.__removed = removed ? removed.name + '=' + removed.value : 'none';",
            "t",
        )
        .expect("eval");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("window.__removed", "t").unwrap(),
        "data-role=initial"
    );
    assert_eq!(
        runtime.eval("window.__records.join('|')", "t").unwrap(),
        "attributes:data-role:initial"
    );
}

/// WHATWG DOM §4.3: a `childList` record carries the nodes that were added and removed,
/// so selector watchers (arrive.js, used by Primer) can resolve what changed. Without the
/// fields the callback throws `TypeError: cannot convert 'null' or 'undefined' to object`
/// on `record.addedNodes.length` and the site never mounts.
#[test]
fn mutation_observer_child_list_record_exposes_added_and_removed_nodes() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__seen = [];
             var host = document.createElement('div');
             document.body.appendChild(host);
             var obs = new MutationObserver(function (records) {
                 for (var i = 0; i < records.length; i++) {
                     __seen.push(records[i].addedNodes.length + '/' + records[i].removedNodes.length);
                 }
             });
             obs.observe(host, { childList: true });
             window.__added = document.createElement('span');
             window.__added.textContent = 'x';
             host.appendChild(__added);",
            "t",
        )
        .expect("append");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("__seen.join(',')", "t").unwrap(), "1/0");
    assert_eq!(
        runtime
            .eval("String(__seen.length).length > 0 && true", "t")
            .unwrap(),
        "true"
    );
    runtime
        .eval(
            "window.__seen = [];
             host.removeChild(__added);",
            "t",
        )
        .expect("remove");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("__seen.join(',')", "t").unwrap(), "0/1");
}
