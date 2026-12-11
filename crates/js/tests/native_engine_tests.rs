//! Native realm integration (#1189): a runtime opts into the native engine only
//! when every script is native-safe, and the observable contracts (globals,
//! script cache, syntax fallback) hold on that path.

#![cfg(all(feature = "js", feature = "engine-native"))]

use megi_js::native::Budget;
use megi_js::native::eval_native;
use megi_js::{JsRuntime, script_runs_natively};

fn native_runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_allow_native_engine(true);
    runtime
}

#[test]
fn a_pure_script_runs_natively() {
    let mut runtime = native_runtime();
    runtime.eval("var total = 1 + 2;", "pure.js").expect("eval");
    assert_eq!(runtime.eval("String(total)", "pure.js").expect("read"), "3");
    assert!(
        runtime.native_evaluations() >= 2,
        "both scripts are native-safe: {}",
        runtime.native_evaluations()
    );
}

#[test]
fn top_level_lexical_bindings_are_visible_on_the_global_object() {
    let mut runtime = native_runtime();
    runtime
        .eval("let shared = 1;", "scope.js")
        .expect("declare");
    assert_eq!(
        runtime
            .eval("String(globalThis.shared)", "scope.js")
            .expect("read"),
        "1"
    );
    runtime.eval("shared = 2;", "scope.js").expect("assign");
    assert_eq!(
        runtime
            .eval("String(globalThis.shared)", "scope.js")
            .expect("read"),
        "2"
    );
}

#[test]
fn console_methods_run_natively() {
    let mut runtime = native_runtime();
    runtime
        .eval(
            "console.log('hello'); console.debug('dbg'); console.assert(true, 'hidden'); \
             console.assert(false, 'boom'); console.group('g'); console.groupEnd(); \
             console.unknownMember('safe');",
            "console.js",
        )
        .expect("console must be native");
    assert!(runtime.native_evaluations() > 0, "console.js ran natively");
    let entries = runtime.take_console();
    let messages: Vec<(String, String)> = entries
        .iter()
        .map(|entry| (entry.level.clone(), entry.message_str()))
        .collect::<Vec<_>>();
    assert_eq!(
        messages,
        [
            ("log", "hello"),
            ("debug", "dbg"),
            ("assert", "Assertion failed boom"),
        ],
        "group is a no-op and unknown members never throw"
    );
}

#[test]
fn queue_microtask_runs_after_the_current_script() {
    let mut runtime = native_runtime();
    runtime
        .eval(
            "globalThis.order = ['sync']; \
             queueMicrotask(function () { globalThis.order.push('micro'); }); \
             globalThis.order.push('end');",
            "microtask.js",
        )
        .expect("queueMicrotask must be native");
    assert_eq!(
        runtime
            .eval("globalThis.order.join(',')", "probe.js")
            .expect("probe"),
        "sync,end,micro"
    );
}

#[test]
fn repeated_source_is_parsed_once_by_the_native_cache() {
    let mut runtime = native_runtime();
    let source = "globalThis.native_runs = (globalThis.native_runs || 0) + 1;";
    runtime.eval(source, "bundle.js").expect("first");
    runtime.eval(source, "bundle.js").expect("second");
    assert_eq!(runtime.script_parses(), 1, "the second eval is a cache hit");
    assert_eq!(runtime.script_cache_hits(), 1);
    assert_eq!(
        runtime
            .eval("String(globalThis.native_runs)", "probe.js")
            .expect("probe"),
        "2",
        "both evaluations still run"
    );
}

#[test]
fn a_script_with_a_leading_comma_still_evaluates() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval("const a = 1\n,b = 2;\nString(a + b)", "leading-comma.js")
        .expect("valid ECMAScript must parse");
    assert_eq!(value, "3");
}

#[test]
fn promises_and_async_functions_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            "globalThis.done = 'no'; \
             async function work() { \
                 const value = await Promise.resolve(41); \
                 globalThis.done = value + 1; \
             } \
             work(); \
             globalThis.done",
            "async.js",
        )
        .expect("async/await must be native");
    assert_eq!(value, "42", "microtasks drain before eval returns");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert!(runtime.native_evaluations() > 0);
}

#[test]
fn advanced_ecmascript_runs_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            "class Base { constructor(v) { this.v = v; } } \
             class Child extends Base { constructor(v) { super(v); this.kind = 'child'; } } \
             const child = new Child(21); \
             let caught = 'none'; \
             try { throw new Error('boom'); } catch (error) { caught = error.message; } finally { caught += '!'; } \
             const target = { a: 1 }; \
             Object.defineProperty(target, 'b', { value: 2, enumerable: true }); \
             const described = Object.getOwnPropertyDescriptor(target, 'b').value; \
             const created = Object.create({ inherited: 5 }); \
             Object.assign(created, { own: 2 }); \
             Object.setPrototypeOf(created, { replaced: 8 }); \
             [child.v, child.kind, child instanceof Base, caught, target.b, described, created.own, Object.getPrototypeOf(created).replaced].join(',')",
            "modern.js",
        )
        .expect("modern ECMAScript must be native");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert_eq!(value, "21,child,true,boom!,2,2,2,8");
    assert!(runtime.native_evaluations() > 0);
}

#[test]
fn array_prototype_helpers_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            r#"[
                [1,2,3].at(-1),
                [1,2,1].lastIndexOf(1),
                [1,2,3].fill(0, 1).join(','),
                [1,[2,[3]]].flat(2).join(','),
                [1,2].flatMap(function (x) { return [x, x * 2]; }).join(','),
                [1,2,3].findLast(function (x) { return x < 3; }),
                [1,2,3].findLastIndex(function (x) { return x < 3; })
            ].join('|')"#,
            "arrays.js",
        )
        .expect("array helpers must be native");
    assert_eq!(value, "3|2|1,0,0|1,2,3|1,2,2,4|2|1");
}

#[test]
fn object_statics_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            r#"Object.entries({ a: 1, b: 2 }).map(function (entry) { return entry.join(':'); }).join(',') +
                '|' + Object.values({ a: 1, b: 2 }).join(',') +
                '|' + Object.fromEntries([['x', 1], ['y', 2]])['y'] +
                '|' + Object.is(NaN, NaN) + Object.is(1, 1)"#,
            "objects.js",
        )
        .expect("object statics must be native");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert_eq!(value, "a:1,b:2|1,2|2|truetrue");
}

#[test]
fn math_helpers_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            "Math.abs(-3) + Math.sqrt(16) + Math.pow(2, 10) + Math.trunc(-4.7) + Math.sign(-2) + Math.hypot(3, 4)",
            "math.js",
        )
        .expect("math helpers must be native");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert_eq!(value, "1031");
}

#[test]
fn standard_library_helpers_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            r#"Array.from('abc').join('-') +
                '|' + Array.from([1,2], function (x) { return x * 2; }).join(',') +
                '|' + 'a'.concat('b', 'c') +
                '|' + 'a-b-a'.replaceAll('a', 'x') +
                '|' + Number.isInteger(2) + Number.isInteger(2.5) +
                Number.isNaN(NaN) + Number.isFinite(1) +
                '|' + String(new Error('oops'))"#,
            "stdlib.js",
        )
        .expect("standard library helpers must be native");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert_eq!(value, "a-b-c|2,4|abc|x-b-x|truefalsetruetrue|Error: oops");
}

#[test]
fn host_bridges_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            r#"[
                new TextDecoder().decode(new TextEncoder().encode('h\u{00e9}')),
                new URL('https://example.com/a?x=1').searchParams.get('x'),
                new URLSearchParams('a=1&b=2').get('b'),
                structuredClone({ a: 1, b: [2] }).b[0],
                crypto.getRandomValues(new Uint8Array(4)).length,
                localStorage.setItem('k', 'v') === undefined ? localStorage.getItem('k') : 'set',
                sessionStorage.setItem('s', 'w') === undefined ? sessionStorage.getItem('s') : 'set',
                performance.now() >= 0
            ].join('|')"#,
            "bridges.js",
        )
        .expect("host bridges must be native");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert_eq!(value, "h\u{00e9}|1|2|2|4|v|w|true");
}

#[test]
fn dom_and_events_run_natively() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            r#"var element = document.createElement('div');
               element.id = 'probe';
               element.textContent = 'hello';
               document.body.appendChild(element);
               var custom = 'no';
               document.addEventListener('custom', function (event) { custom = event.detail; });
               document.dispatchEvent(new CustomEvent('custom', { detail: 'ok' }));
               [document.getElementById('probe').textContent,
                document.querySelector('#probe') === element,
                custom,
                typeof element.addEventListener,
                new Event('click').type,
                new KeyboardEvent('keydown').type,
                element instanceof Node,
                element instanceof Element,
                element instanceof HTMLElement,
                window.document === document,
                new Blob(['ab']).size,
                (1234.5).toLocaleString()].join('|')"#,
            "dom.js",
        )
        .expect("DOM and events must be native");
    assert_eq!(runtime.native_fallbacks(), 0, "no Boa fallback allowed");
    assert_eq!(
        value,
        "hello|true|ok|function|click|keydown|true|true|true|true|2|1,234.5"
    );
}

#[test]
fn prelude_gaps_in_string_array_and_number_are_filled() {
    let mut runtime = native_runtime();
    let value = runtime
        .eval(
            "[
                'hello'.includes('ell'),
                'hello'.startsWith('he'),
                'hello'.endsWith('lo'),
                'abc'.repeat(2),
                Array.of(3, 1).join(','),
                Number.parseInt('42px'),
                Number.parseFloat('3.5em'),
                Number.parseInt('0xff', 16),
                [1, 2, 3].reduceRight(function (a, b) { return a - b; }),
                'a'.localeCompare('b'),
                '  pad  '.trimLeft() + '|' + '  pad  '.trimRight(),
                [1, 2, 3, 4, 5].copyWithin(0, 3).join(',')
            ].join('|')",
            "prelude.js",
        )
        .expect("prelude helpers");
    assert_eq!(
        value,
        "true|true|true|abcabc|3,1|42|3.5|255|0|-1|pad  |  pad|4,5,3,4,5"
    );
    assert_eq!(runtime.native_fallbacks(), 0);
}

#[test]
fn policies_gate_the_native_engine() {
    assert!(script_runs_natively("var a = 1;", "a.js"));
    assert!(script_runs_natively("setTimeout(f, 1);", "a.js"));
    assert!(!script_runs_natively("setInterval(f, 1);", "a.js"));
    assert!(script_runs_natively("document.body;", "a.js"));
    assert!(!script_runs_natively("document.dispatchEvent(e);", "a.js"));
    assert!(script_runs_natively("new Promise(function () {});", "a.js"));
    assert!(script_runs_natively("localStorage.getItem('k');", "a.js"));
    assert!(script_runs_natively(
        "new TextEncoder().encode('x');",
        "a.js"
    ));
    assert!(script_runs_natively(
        "new URL('https://example.com').hostname;",
        "a.js"
    ));
    assert!(!script_runs_natively("MediaSource;", "a.js"));

    // Without opt-in the runtime stays on Boa even for pure scripts.
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval("var a = 1;", "a.js").expect("eval");
    assert_eq!(runtime.native_evaluations(), 0);
}

#[test]
fn native_engine_reports_error_name_and_message() {
    // ECMA-262 §9.2.2 / §20.5.1: an uncaught thrown Error surfaces as
    // `Name: message`, matching the Boa realm's reporting.
    let error = eval_native("throw new TypeError('bad thing')", Budget::default())
        .expect_err("the script must throw");
    let message = error.to_string();
    assert!(message.contains("TypeError: bad thing"), "{message}");
}

#[test]
fn native_engine_reports_the_line_of_a_syntax_error() {
    let error = eval_native("var ok = 1;\nvar broken = ;", Budget::default())
        .expect_err("the script must not parse");
    let message = error.to_string();
    assert!(message.contains("line 2"), "{message}");
}
