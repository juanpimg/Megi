//! Tests for Megi's native safe-Rust JS VM (M-JS1/M-JS2): works with `--no-default-features`.

use megi_js::vm::{Value, Vm, VmBudget, VmError};

#[test]
fn arithmetic_precedence_and_strings() {
    let mut vm = Vm::new();
    let v = vm.eval("1 + 2 * 3 - (4 / 2) + 2 ** 3").expect("arith");
    assert_eq!(v, Value::Int(13));

    let s = vm.eval("'hello' + ' ' + (20 + 22)").expect("concat");
    assert_eq!(s.format(&vm.heap), "hello 42");
}

#[test]
fn loops_functions_and_recursion() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            function fib(n) {
                if (n <= 1) return n;
                return fib(n - 1) + fib(n - 2);
            }
            let sum = 0;
            for (let i = 0; i < 10; i++) {
                if (i === 5) continue;
                sum += i;
                if (i === 8) break;
            }
            fib(15) + sum;
            "#,
        )
        .expect("fib");
    // sum of 0..=8 minus 5 = 36 - 5 = 31; fib(15) = 610
    assert_eq!(res, Value::Int(641));
}

#[test]
fn arrow_functions_and_console_log() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            const add = (a, b) => a + b;
            const sq = x => { return x * x; };
            console.log("val", add(3, sq(4)));
            add(3, sq(4));
            "#,
        )
        .expect("arrow");
    assert_eq!(res, Value::Int(19));
    assert_eq!(vm.console_output(), &["val 19".to_owned()]);
}

#[test]
fn objects_arrays_and_inline_cache_hits() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            function sumPoint(p) {
                return p.x + p.y;
            }
            let pts = [];
            for (let i = 0; i < 20; i++) {
                pts.push({ x: i, y: i * 2 });
            }
            let total = 0;
            for (let i = 0; i < pts.length; i++) {
                total += sumPoint(pts[i]);
            }
            total;
            "#,
        )
        .expect("ic loop");
    // sum_{i=0..19} 3*i = 3 * 190 = 570
    assert_eq!(res, Value::Int(570));
    assert!(vm.stats.ic_hits > 10, "expected IC hits: {:?}", vm.stats);
}

#[test]
fn try_catch_and_throw() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            let out = "";
            try {
                throw "boom";
            } catch (e) {
                out = "caught:" + e;
            }
            out;
            "#,
        )
        .expect("try/catch");
    assert_eq!(res.format(&vm.heap), "caught:boom");
}

#[test]
fn lazy_parsing_skips_uncalled_functions() {
    let mut vm = Vm::new();
    let mut src = String::new();
    for i in 0..100 {
        src.push_str(&format!(
            "function unused_{i}(x) {{ let a = x + 1; let b = a * 2; return b - 1; }}\n"
        ));
    }
    src.push_str("function used(n) { return n * 3; }\nused(14);");

    let res = vm.eval(&src).expect("lazy eval");
    assert_eq!(res, Value::Int(42));
    assert_eq!(vm.stats.lazy_functions_skipped, 101);
    assert_eq!(vm.stats.lazy_functions_compiled, 1);
}

#[test]
fn arena_gc_reclaims_dead_objects() {
    let mut vm = Vm::new();
    vm.eval(
        r#"
        let live = { keep: 1 };
        for (let i = 0; i < 50; i++) {
            let garbage = { a: i, b: i + 1 };
        }
        "#,
    )
    .expect("alloc");
    let before = vm.heap.live_object_count();
    let reclaimed = vm.collect_garbage();
    let after = vm.heap.live_object_count();
    assert!(reclaimed >= 49, "reclaimed={reclaimed}, before={before}");
    assert!(after < before);
}

#[test]
fn step_budget_halts_infinite_loop() {
    let mut vm = Vm::new();
    vm.budget = VmBudget {
        max_steps: 1_000,
        ..VmBudget::default()
    };
    let err = vm.eval("while (true) {}").expect_err("must exhaust budget");
    assert_eq!(err, VmError::BudgetExceeded("execution steps"));
}

#[test]
fn global_parse_int_and_parse_float_builtins() {
    let mut vm = Vm::new();
    assert_eq!(vm.eval("parseInt('  42px')").expect("int"), Value::Int(42));
    assert_eq!(vm.eval("parseInt('ff', 16)").expect("hex"), Value::Int(255));
    assert_eq!(vm.eval("parseInt('0x10')").expect("prefix"), Value::Int(16));
    assert_eq!(vm.eval("parseInt('10', 2)").expect("binary"), Value::Int(2));
    let nan = vm.eval("parseInt('xyz')").expect("nan");
    assert!(nan.to_f64(&vm.heap).is_nan(), "{nan:?}");
    assert_eq!(
        vm.eval("parseFloat('3.14abc')").expect("float"),
        Value::Num(314.0 / 100.0)
    );
    assert_eq!(
        vm.eval("parseFloat(' -0.5e2!')").expect("exponent"),
        Value::Int(-50)
    );
    assert_eq!(
        vm.eval("parseFloat('Infinity')").expect("inf"),
        Value::Num(f64::INFINITY)
    );
}

#[test]
fn global_constructor_builtins() {
    let mut vm = Vm::new();
    assert_eq!(
        vm.eval("String(42)").expect("string").format(&vm.heap),
        "42"
    );
    assert_eq!(vm.eval("Number('7')").expect("number"), Value::Int(7));
    let nan = vm.eval("Number('x')").expect("bad number");
    assert!(nan.to_f64(&vm.heap).is_nan(), "{nan:?}");
    assert_eq!(vm.eval("Boolean(0)").expect("bool"), Value::Bool(false));
    assert_eq!(vm.eval("Boolean('x')").expect("bool"), Value::Bool(true));
}

#[test]
fn math_rounding_and_power_builtins() {
    let mut vm = Vm::new();
    assert_eq!(vm.eval("Math.round(2.5)").expect("round"), Value::Int(3));
    assert_eq!(
        vm.eval("Math.round(-2.5)").expect("neg round"),
        Value::Int(-2)
    );
    assert_eq!(vm.eval("Math.trunc(-2.7)").expect("trunc"), Value::Int(-2));
    assert_eq!(vm.eval("Math.sign(-9)").expect("sign"), Value::Int(-1));
    assert_eq!(vm.eval("Math.pow(2, 10)").expect("pow"), Value::Int(1024));
    let root = vm.eval("Math.pow(2, 0.5)").expect("fractional pow");
    assert!(
        (root.to_f64(&vm.heap) - 2.0_f64.sqrt()).abs() < 1e-12,
        "{root:?}"
    );
}

#[test]
fn string_prototype_builtins() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            const s = 'AbCdef';
            s.toLowerCase() + ':' + s.charAt(2) + ':' + s.indexOf('C') + ':'
                + s.slice(1, 4) + ':' + s.toUpperCase() + ':' + s.includes('cd');
            "#,
        )
        .expect("string builtins");
    assert_eq!(res.format(&vm.heap), "abcdef:C:2:bCd:ABCDEF:false");
    assert_eq!(vm.eval("'  hi  '.trim()").unwrap().format(&vm.heap), "hi");
    assert_eq!(vm.eval("'a,b,c'.split(',').length").unwrap(), Value::Int(3));
    assert_eq!(vm.eval("'abc'.slice(-2)").unwrap().format(&vm.heap), "bc");
}

#[test]
fn array_prototype_builtins() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            const a = [1, 2, 3];
            const popped = a.pop();
            const shifted = a.shift();
            a.push(4);
            const joined = a.join('-');
            const found = a.indexOf(4);
            const missing = a.includes(9);
            const sliced = a.slice(1).join(',');
            const reversed = a.reverse().join('');
            popped + ':' + shifted + ':' + joined + ':' + found + ':'
                + missing + ':' + sliced + ':' + reversed;
            "#,
        )
        .expect("array builtins");
    assert_eq!(res.format(&vm.heap), "3:1:2-4:1:false:4:42");
    assert_eq!(
        vm.eval("[1, 2].concat([3], 4).join(',')")
            .unwrap()
            .format(&vm.heap),
        "1,2,3,4"
    );
    assert_eq!(vm.eval("[].pop()").unwrap(), Value::Undefined);
    assert_eq!(
        vm.eval("[1, null, 2].join('-')").unwrap().format(&vm.heap),
        "1--2"
    );
}

#[test]
fn json_parse_and_stringify_builtins() {
    let mut vm = Vm::new();
    let res = vm
        .eval(
            r#"
            var parsed = JSON.parse('{"a":1,"b":[true,null,"x"]}');
            var round = JSON.stringify(parsed);
            parsed.a + ':' + parsed.b.length + ':' + round;
            "#,
        )
        .expect("json builtins");
    assert_eq!(
        res.format(&vm.heap),
        "1:3:{\"a\":1,\"b\":[true,null,\"x\"]}"
    );
    assert_eq!(
        vm.eval("JSON.stringify([1,'a',null])")
            .unwrap()
            .format(&vm.heap),
        "[1,\"a\",null]"
    );
    assert_eq!(
        vm.eval("JSON.stringify({x: 1/0})")
            .unwrap()
            .format(&vm.heap),
        "{\"x\":null}"
    );
}

#[test]
fn string_extras_and_object_assign() {
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            var s = "hello";
            var a = Object.assign({a: 1}, {b: 2}, {a: 3});
            [
                s.charCodeAt(1), s.substring(1, 4), s.startsWith("he"),
                s.endsWith("lo"), s.padStart(7, "-"), s.replace("l", "L"),
                a.a, a.b
            ].join("|")
            "#,
        )
        .expect("string extras and Object.assign");
    assert_eq!(
        result.format(&vm.heap),
        "101|ell|true|true|--hello|heLlo|3|2"
    );
}

#[test]
fn date_instance_getters_cover_local_and_utc_fields() {
    let mut vm = Vm::new();
    let value = vm
        .eval(
            "var d = new Date(2024, 0, 15, 9, 5, 7); \
             [d.getFullYear(), d.getMonth(), d.getDate(), d.getDay(), d.getHours(), \
              d.getMinutes(), d.getSeconds(), d.getUTCFullYear(), d.getUTCMonth(), \
              d.getUTCDate(), d.getUTCDay(), d.getUTCHours(), d.getTime()].join(',');",
        )
        .expect("date getters");
    assert_eq!(
        value.format(&vm.heap),
        "2024,0,15,1,9,5,7,2024,0,15,1,9,1705309507000"
    );
    let epoch = vm
        .eval(
            "var e = new Date(0); [e.getUTCFullYear(), e.getUTCMonth(), e.getUTCDate(), e.getUTCDay(), e.getTime()].join(',');",
        )
        .expect("epoch date");
    assert_eq!(epoch.format(&vm.heap), "1970,0,1,4,0");
}

#[test]
fn arguments_stays_bound_when_the_body_declares_a_nested_function() {
    // Regression (PAC dateRange/timeRange shape): a nested function
    // declaration switches the outer body to env mode, but `arguments` is
    // register-resident in both modes and must still resolve.
    // JsRuntime (not bare Vm): Array.prototype.slice is installed by the DOM
    // realm setup, which is also the layer PAC scripts run on.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            "function f() { function inner(x) { return x; } \
             var a = Array.prototype.slice.call(arguments); \
             return [a.length, arguments[1], inner(7)].join(','); } f(1, 'JAN', 1970);",
            "t",
        )
        .expect("arguments with nested function");
    assert_eq!(value, "3,JAN,7");
}

#[test]
fn for_of_const_binding_is_per_iteration_for_closures() {
    // ECMA-262 §14.7.5: each iteration gets a fresh binding environment for
    // let/const loop variables, so closures capture their own iteration's
    // value instead of sharing the final one.
    let mut vm = Vm::new();
    let value = vm
        .eval(
            "var fns = []; \
             for (const t of ['a', 'b', 'c']) { fns.push(function () { return t; }); } \
             fns[0]() + fns[1]() + fns[2]();",
        )
        .expect("for-of const closures");
    assert_eq!(value.format(&vm.heap), "abc");
    let value = vm
        .eval(
            "var fns2 = []; \
             for (var k in { x: 1, y: 2 }) { fns2.push(function () { return k; }); } \
             fns2.length;",
        )
        .expect("for-in closures evaluate");
    assert_eq!(value.format(&vm.heap), "2");
}

#[test]
fn number_prototype_methods_format_like_ecma262() {
    let mut vm = Vm::new();
    let value = vm
        .eval(
            "[(1.005).toFixed(2), (1.5).toFixed(2), (255).toString(16), (1.5).toPrecision(4), \
             (12345).toPrecision(3), (1500).toExponential(), (1500).toExponential(2), \
             (0.0000123).toPrecision(2), (42).valueOf(), true.toString()].join('|');",
        )
        .expect("number prototype methods");
    assert_eq!(
        value.format(&vm.heap),
        "1.00|1.50|ff|1.500|1.23e+4|1.5e+3|1.50e+3|0.000012|42|true"
    );
}

#[test]
fn var_arguments_rebinding_is_seen_by_nested_closures() {
    // A user `var arguments = [...]` (WebDriver execute/async shape) creates
    // an env-mode function when the body also creates closures; reads of
    // `arguments` must then hit the env binding, not the implicit object.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "globalThis.__r = 'init'; \
             (function () { \
               var arguments = [function (x) { globalThis.__r = 'cb' + x; }]; \
               var done = arguments[arguments.length - 1]; \
               Promise.resolve(40).then(function (v) { done(v + 2); }); \
             })();",
            "t",
        )
        .expect("arguments rebound script");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("globalThis.__r", "t").expect("result"), "cb42");
}

#[test]
fn window_postmessage_deliveries_are_counted_by_run_frame_tasks() {
    // HTML §9.4: postMessage queues a task; run_frame_tasks must deliver
    // one `message` event per queued entry and count each delivery.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "window.__n = 0; \
             window.addEventListener('message', function () { \
               window.__n += 1; \
               if (window.__n < 1000) { window.postMessage('again', '*'); } \
             }); \
             window.postMessage('go', '*');",
            "t",
        )
        .expect("postMessage script");
    let delivered = runtime.run_frame_tasks(4).expect("frame tasks");
    assert_eq!(delivered, 4);
    assert_eq!(runtime.eval("window.__n", "t").expect("__n"), "4");
}

#[test]
fn atob_throws_invalid_character_error_dom_exception() {
    // HTML §8.3.1: forgiving-base64 failures throw an InvalidCharacterError
    // DOMException (name-checked by WPT atob/base64.html), not a TypeError.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for script in [
        "(function () { try { atob(' abcd==='); return 'no-throw'; } \
          catch (e) { return e.name; } })()",
        "(function () { try { atob('a'); return 'no-throw'; } \
          catch (e) { return e.name; } })()",
        "(function () { try { atob('####'); return 'no-throw'; } \
          catch (e) { return e.name; } })()",
        "(function () { try { btoa('\\u0100'); return 'no-throw'; } \
          catch (e) { return e.name; } })()",
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("atob/btoa script"),
            "InvalidCharacterError",
            "{script}"
        );
    }
    assert_eq!(
        runtime
            .eval("atob('abcd').length", "t")
            .expect("valid atob"),
        "3"
    );
    // Forgiving-base64 (WHATWG HTML §8.3.2): unpadded tails decode, excess
    // padding or mid-string `=` throw, custom `toString` input converts.
    assert_eq!(
        runtime.eval("atob('ab').charCodeAt(0)", "t").expect("ab"),
        "105"
    );
    assert_eq!(
        runtime.eval("atob('abc').charCodeAt(1)", "t").expect("abc"),
        "183"
    );
    assert_eq!(runtime.eval("atob('YQ')", "t").expect("YQ"), "a");
    for script in [
        "atob('====')",
        "atob('abcd====')",
        "atob('a=b=')",
        "atob('abfcd')",
    ] {
        let wrapped = format!(
            "(function () {{ try {{ {script}; return 'no-throw'; }} \
             catch (e) {{ return e.name; }} }})()"
        );
        assert_eq!(
            runtime.eval(&wrapped, "t").expect("atob forgiving reject"),
            "InvalidCharacterError",
            "{script}"
        );
    }
    assert_eq!(
        runtime
            .eval(
                "atob({ toString: function () { return 'abcd'; } }).charCodeAt(0)",
                "t"
            )
            .expect("atob toString input"),
        "105"
    );
    assert_eq!(
        runtime
            .eval("String({ toString: function () { return 'foo'; } })", "t")
            .expect("String toString"),
        "foo"
    );
}

#[test]
fn string_literal_bfv_escapes_decode_to_control_characters() {
    // ECMA-262 §12.9.3 CharacterEscapeSequence: \b U+0008, \f U+000C, \v U+000B.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("'\\b'.charCodeAt(0)", "8"),
        ("'\\f'.charCodeAt(0)", "12"),
        ("'\\v'.charCodeAt(0)", "11"),
        ("'a\\fb'.length", "3"),
        ("`x\\fy`.charCodeAt(1)", "12"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("escape script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn node_name_matches_node_kind() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "[document.nodeName, document.createComment('x').nodeName, \
              document.createTextNode('t').nodeName, \
              document.createDocumentFragment().nodeName, \
              document.createElement('div').nodeName].join('|');",
            "t",
        )
        .expect("nodeName script");
    assert_eq!(out, "#document|#comment|#text|#document-fragment|DIV");
}

#[test]
fn main_element_is_a_valid_shadow_host() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var m = document.createElement('main'); \
             m.attachShadow({ mode: 'open' }); \
             m.shadowRoot ? 'attached' : 'missing';",
            "t",
        )
        .expect("attachShadow script");
    assert_eq!(out, "attached");
}

#[test]
fn dialog_close_without_open_queues_no_events() {
    // HTML §4.14.4: show()/close() on a dialog in the wrong state throw
    // InvalidStateError; show()/close() on an open one queue toggle (and
    // close) events.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "var d = document.createElement('dialog'); document.body.appendChild(d); \
             globalThis.__log = ''; \
             d.addEventListener('toggle', function () { globalThis.__log += 'toggle;'; }); \
             d.addEventListener('close', function () { globalThis.__log += 'close;'; }); \
             try { d.close(); } catch (e) { globalThis.__log += e.name + ';'; } \
             d.show(); \
             try { d.show(); } catch (e) { globalThis.__log += e.name + ';'; } \
             d.close();",
            "t",
        )
        .expect("dialog script");
    runtime.run_microtasks().expect("microtasks");
    let out = runtime.eval("globalThis.__log", "t").expect("dialog log");
    // Throws are synchronous; toggle/close are queued tasks drained at
    // the microtask checkpoint after the script.
    assert_eq!(
        out,
        "InvalidStateError;InvalidStateError;toggle;toggle;close;"
    );
}

#[test]
fn canvas_context_identity_and_mode_claim() {
    // HTML §4.12.5: repeated getContext(sameType) returns the same object;
    // a different type after a claim returns null.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var a = document.createElement('canvas'); \
             var a1 = a.getContext('2d'); var a2 = a.getContext('2d'); \
             var b = document.createElement('canvas'); \
             var bgl = b.getContext('webgl'); \
             [a1 === a2, a.getContext('webgl') === null, b.getContext('2d') === null, bgl === null].join('|');",
            "t",
        )
        .expect("canvas context script");
    assert_eq!(out, "true|true|true|false");
}

#[test]
fn string_prototype_at_counts_from_the_end() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("'abc'.at(-1)", "c"),
        ("'abc'.at(0)", "a"),
        ("'abc'.at(5)", "undefined"),
        ("'abc'.at(-4)", "undefined"),
        ("'😀x'.at(-1)", "x"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("at script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn intersection_observer_rejects_invalid_root_margin() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "(function () { try { new IntersectionObserver(function () {}, { rootMargin: '10qq' }); return 'no-throw'; } catch (e) { return e.name; } })()",
            "t",
        )
        .expect("IO script");
    assert_eq!(out, "SyntaxError");
}

#[test]
fn get_root_node_returns_a_document_wrapper() {
    // The root wrapper must carry Document.prototype, not just Node's.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var div = document.createElement('div'); document.body.appendChild(div); \
             var r = div.getRootNode(); \
             typeof r.createElement + ',' + r.nodeName + ',' + r.createElement('span').tagName;",
            "t",
        )
        .expect("getRootNode script");
    assert_eq!(out, "function,#document,SPAN");
}

#[test]
fn optional_index_is_not_evaluated_when_base_is_nullish() {
    // ECMA-262 §13.3.2/§13.3.9: a nullish base short-circuits the whole
    // chain, including index and argument evaluation.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        (
            "var c = 0; function idx() { c++; return 'x'; } var o = null; var r = o?.[idx()]?.(); c + ',' + String(r)",
            "0,undefined",
        ),
        (
            "var c = 0; function idx() { c++; return 'x'; } var o = { x: function () { return 7; } }; o?.[idx()]?.() + ',' + c",
            "7,1",
        ),
        (
            "var c = 0; function idx() { c++; return 'x'; } var o = null; var r = o?.[idx()]; c + ',' + String(r)",
            "0,undefined",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("optional script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn compound_assignment_evaluates_target_reference_once() {
    // ECMA-262 §13.15.2/§13.15.3: the LHS reference (base + key) is
    // evaluated once, before the RHS, for both plain and compound
    // assignment and for ++/--.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        (
            "var o = {x: 1}; var c = 0; function getO() { c++; return o; } getO().x += 5; c + ',' + o.x",
            "1,6",
        ),
        (
            "var a = [1]; var c = 0; function idx() { c++; return 0; } a[idx()] += 10; c + ',' + a[0]",
            "1,11",
        ),
        (
            "var o2 = {x: 1}; var c2 = 0; function getO2() { c2++; return o2; } getO2().x++; c2 + ',' + o2.x",
            "1,2",
        ),
        (
            "var oo = {}; var log = ''; function base() { log += 'b'; return oo; } function rhs() { log += 'r'; return 9; } base().x = rhs(); log + ',' + oo.x",
            "br,9",
        ),
        (
            "var o3 = {x: 1}; var log3 = ''; function b3() { log3 += 'b'; return o3; } function r3() { log3 += 'r'; return 10; } b3().x += r3(); log3 + ',' + o3.x",
            "br,11",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("assign script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn legacy_octal_string_escapes_decode() {
    // Annex B: \0..\377 octal escapes in sloppy strings (\\101 = 'A',
    // \\0 before 8/9 is NUL followed by the digit).
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("'\\101'.charCodeAt(0)", "65"),
        ("'\\0'.length", "1"),
        ("'\\08'.length", "2"),
        ("'\\08'.charCodeAt(1)", "56"),
        ("'\\377'.charCodeAt(0)", "255"),
        ("'\\400'.length", "2"),
        ("'\\1'.charCodeAt(0)", "1"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("octal escape script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn legacy_octal_literals_and_split_empty_separator() {
    // Annex B legacy octal (sloppy): 0123 = 83; 08/09 stay decimal.
    // String split("") splits into UTF-16 code units.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("0123", "83"),
        ("08", "8"),
        ("0o123", "83"),
        ("'😀x'.split('').length", "3"),
        ("'abc'.split('').join('-')", "a-b-c"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("literal script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn uint32_array_reads_back_large_values() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("new Uint32Array([4294967295])[0]", "4294967295"),
        ("new Uint32Array([-1])[0]", "4294967295"),
        (
            "(function () { var a = new Uint32Array(1); a[0] = 3000000000; return a[0]; })()",
            "3000000000",
        ),
        (
            "(function () { var a = new Uint8ClampedArray([0.5, 1.5, 2.5]); return [a[0], a[1], a[2]].join(','); })()",
            "0,2,2",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("typed array script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn composed_path_reports_the_propagation_route() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var span = document.createElement('span'); \
             var div = document.createElement('div'); \
             div.appendChild(span); document.body.appendChild(div); \
             globalThis.__ev = null; globalThis.__path = ''; \
             span.addEventListener('click', function (e) { \
               globalThis.__ev = e; \
               globalThis.__path = e.composedPath().map(function (n) { return n === window ? 'win' : n.nodeName; }).join(','); \
             }); \
             span.dispatchEvent(new Event('click', { bubbles: true })); \
             globalThis.__path + '|' + globalThis.__ev.composedPath().length;",
            "t",
        )
        .expect("composedPath script");
    assert_eq!(out, "SPAN,DIV,BODY,HTML,#document,win|0");
}

#[test]
fn document_cookie_upserts_by_name() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("document.cookie = 'a=1'; document.cookie", "a=1"),
        ("document.cookie = 'b=2'; document.cookie", "a=1; b=2"),
        ("document.cookie = 'a=9'; document.cookie", "a=9; b=2"),
        (
            "document.cookie = 'c=3; Path=/'; document.cookie",
            "a=9; b=2; c=3",
        ),
        (
            "document.cookie = 'b=; Max-Age=0'; document.cookie",
            "a=9; c=3",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("cookie script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn mutation_records_carry_old_values_only_when_requested() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "globalThis.__recs = []; \
             var el = document.createElement('div'); document.body.appendChild(el); \
             globalThis.__el = el; \
             var obs = new MutationObserver(function (rs) { globalThis.__recs.push.apply(globalThis.__recs, rs); }); \
             globalThis.__obs = obs; \
             obs.observe(el, { attributes: true, childList: true }); \
             el.setAttribute('data-x', '1'); \
             var kid = document.createElement('span'); el.appendChild(kid);",
            "t",
        )
        .expect("mutation setup");
    runtime.run_microtasks().expect("microtasks");
    let out = runtime
        .eval(
            "globalThis.__recs.map(function (r) { \
               return r.type === 'attributes' ? 'attr:' + r.attributeName + ':' + r.oldValue \
                 : 'list:' + (r.previousSibling ? r.previousSibling.nodeName : 'null') + ':' + (r.nextSibling ? r.nextSibling.nodeName : 'null'); \
             }).join('|');",
            "t",
        )
        .expect("record summary");
    assert_eq!(out, "attr:data-x:null|list:null:null");

    // With attributeOldValue the previous value is reported; childList
    // records name the insertion neighbours.
    runtime
        .eval(
            "globalThis.__recs = []; \
             globalThis.__obs.disconnect(); \
             globalThis.__el.appendChild(document.createElement('b')); \
             var obs2 = new MutationObserver(function (rs) { globalThis.__recs.push.apply(globalThis.__recs, rs); }); \
             obs2.observe(globalThis.__el, { attributes: true, attributeOldValue: true, childList: true }); \
             globalThis.__el.setAttribute('data-x', '2'); \
             globalThis.__el.appendChild(document.createElement('span'));",
            "t",
        )
        .expect("mutation setup 2");
    runtime.run_microtasks().expect("microtasks 2");
    let out = runtime
        .eval(
            "globalThis.__recs.map(function (r) { \
               return r.type === 'attributes' ? 'attr:' + r.oldValue \
                 : 'list:' + (r.previousSibling ? r.previousSibling.nodeName : 'null') + ':' + (r.nextSibling ? r.nextSibling.nodeName : 'null'); \
             }).join('|');",
            "t",
        )
        .expect("record summary 2");
    assert_eq!(out, "attr:1|list:B:null");
}

#[test]
fn event_dispatch_runs_capture_target_bubble_phases() {
    // WHATWG DOM §2.9: capture (window→parent), at-target (both kinds in
    // registration order), bubble (parent→window, bubbling events only),
    // with eventPhase 1/2/3 in listeners.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var log = []; \
             var span = document.createElement('span'); \
             var div = document.createElement('div'); \
             div.appendChild(span); document.body.appendChild(div); \
             var rec = function (name) { return function (e) { log.push(name + ':' + e.eventPhase); }; }; \
             window.addEventListener('x', rec('win-cap'), true); \
             div.addEventListener('x', rec('div-cap'), true); \
             span.addEventListener('x', rec('span-bub')); \
             span.addEventListener('x', rec('span-cap'), true); \
             div.addEventListener('x', rec('div-bub')); \
             window.addEventListener('x', rec('win-bub')); \
             span.dispatchEvent(new Event('x', { bubbles: true })); \
             log.join(',');",
            "t",
        )
        .expect("capture script");
    assert_eq!(
        out,
        "win-cap:1,div-cap:1,span-bub:2,span-cap:2,div-bub:3,win-bub:3"
    );

    // Non-bubbling events still capture, but do not bubble.
    let out = runtime
        .eval(
            "var log2 = []; \
             div.addEventListener('y', function () { log2.push('div-cap'); }, true); \
             div.addEventListener('y', function () { log2.push('div-bub'); }); \
             span.dispatchEvent(new Event('y')); \
             log2.join(',');",
            "t",
        )
        .expect("capture script 2");
    assert_eq!(out, "div-cap");
}

#[test]
fn event_stop_immediate_and_remove_listener() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var log = []; \
             var el = document.createElement('div'); document.body.appendChild(el); \
             var first = function (e) { log.push('first'); e.stopImmediatePropagation(); }; \
             var second = function () { log.push('second'); }; \
             el.addEventListener('z', first); \
             el.addEventListener('z', second); \
             el.dispatchEvent(new Event('z')); \
             el.removeEventListener('z', second); \
             el.dispatchEvent(new Event('z')); \
             typeof el.removeEventListener + ',' + log.join(',');",
            "t",
        )
        .expect("stopImmediate script");
    assert_eq!(out, "function,first,first");
}

#[test]
fn mutation_observer_reobserve_after_disconnect_still_delivers() {
    // disconnect() drops registrations, not the observer's callback:
    // observing again with the same observer must deliver mutations.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "globalThis.__count = 0; \
             var obs = new MutationObserver(function () { globalThis.__count += 1; }); \
             obs.observe(document.body, { childList: true }); \
             obs.disconnect(); \
             obs.observe(document.body, { childList: true }); \
             document.body.appendChild(document.createElement('div'));",
            "t",
        )
        .expect("observer script");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(runtime.eval("globalThis.__count", "t").expect("count"), "1");
}

#[test]
fn when_defined_resolves_with_undefined_per_spec() {
    // WHATWG HTML §4.13.11 (and WPT CustomElementRegistry): whenDefined
    // promises resolve with undefined, both pending-at-define and
    // already-defined.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "globalThis.__got = 'pending'; \
             customElements.whenDefined('x-foo').then(function (c) { globalThis.__got = String(c); }); \
             class XFoo {} \
             customElements.define('x-foo', XFoo);",
            "t",
        )
        .expect("whenDefined script");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime
            .eval("globalThis.__got", "t")
            .expect("resolved value"),
        "undefined"
    );
    runtime
        .eval(
            "globalThis.__got2 = 'pending'; \
             customElements.whenDefined('x-foo').then(function (c) { globalThis.__got2 = String(c); });",
            "t",
        )
        .expect("whenDefined again");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime
            .eval("globalThis.__got2", "t")
            .expect("resolved value2"),
        "undefined"
    );
}

#[test]
fn object_spread_copies_array_and_string_indices() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        (
            "var o = {...[10, 20], a: 1}; [o[0], o[1], o.a].join(',')",
            "10,20,1",
        ),
        ("var s = {...'ab'}; [s[0], s[1]].join(',')", "a,b"),
        ("Object.keys({...[7, 8]}).join(',')", "0,1"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("spread script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn numeric_literal_separators_must_sit_between_digits() {
    // ECMA-262 §12.9: `_` in numeric literals only between digits.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("1_000", "1000"),
        ("0xFF_FF", "65535"),
        ("0b1010_1010", "170"),
        ("1_0.5", "10.5"),
        ("1e1_0", "10000000000"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("valid literal"),
            expected,
            "{script}"
        );
    }
    for script in ["1__2", "1_", "1_.5", "1._5", "1e_5", "0x_FF", "0xFF_"] {
        assert!(
            runtime.eval(script, "t").is_err(),
            "{script} must be a syntax error"
        );
    }
}

#[test]
fn timer_callbacks_validate_callable_and_clear_returns_undefined() {
    // HTML §8.1.5: clearTimeout/clearInterval return undefined; scheduling
    // a non-callable (other than a string) throws TypeError.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        (
            "typeof clearTimeout(setTimeout(function () {}, 100))",
            "undefined",
        ),
        (
            "typeof clearInterval(setInterval(function () {}, 100))",
            "undefined",
        ),
        (
            "(function () { try { setTimeout(42, 1); return 'no-throw'; } catch (e) { return e.name; } })()",
            "TypeError",
        ),
        (
            "(function () { try { setInterval(null, 1); return 'no-throw'; } catch (e) { return e.name; } })()",
            "TypeError",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("timer script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn date_parse_keeps_fractional_seconds() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    assert_eq!(
        runtime
            .eval("new Date('1970-01-01T00:00:00.250Z').getTime()", "t")
            .expect("date parse"),
        "250"
    );
}

#[test]
fn math_imul_and_clz32_use_to_int32_semantics() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("Math.clz32(-1)", "0"),
        ("Math.clz32(4294967296)", "32"),
        ("Math.imul(4294967297, 1)", "1"),
        ("Math.imul(-1, 3)", "-3"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("math script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn string_repeat_rejects_negative_and_infinite_counts() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("'ab'.repeat(3)", "ababab"),
        (
            "(function () { try { 'ab'.repeat(-1); return 'no-throw'; } catch (e) { return e.name; } })()",
            "RangeError",
        ),
        (
            "(function () { try { 'ab'.repeat(Infinity); return 'no-throw'; } catch (e) { return e.name; } })()",
            "RangeError",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("repeat script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn object_number_wrapper_exposes_tofixed() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    assert_eq!(
        runtime
            .eval("Object(1.5).toFixed(1)", "t")
            .expect("toFixed"),
        "1.5"
    );
}

#[test]
fn style_objectfit_and_outline_accessors_roundtrip() {
    // STYLE_PROPS has 62 entries; getters/setters for the last ones
    // (objectFit, outline) must dispatch instead of falling through.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var el = document.createElement('div'); \
             el.style.objectFit = 'cover'; el.style.outline = '1px solid red'; \
             [el.style.objectFit, el.style.outline, el.getAttribute('style')].join('|');",
            "t",
        )
        .expect("style script");
    assert_eq!(
        out,
        "cover|1px solid red|object-fit: cover; outline: 1px solid red;"
    );
}

#[test]
fn gc_keeps_host_timer_callback_closures_alive() {
    // The only reference to this closure (and its captured environment) is
    // the host timer queue; a collection between scheduling and firing
    // must not reclaim the environment.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "globalThis.__fired = 0; \
             (function () { var secret = { v: 7 }; \
               setTimeout(function () { globalThis.__fired = secret.v; }, 10); })();",
            "t",
        )
        .expect("schedule timer");
    runtime.collect_garbage();
    runtime
        .advance(std::time::Duration::from_millis(20))
        .expect("advance clock");
    assert_eq!(runtime.eval("globalThis.__fired", "t").expect("fired"), "7");
}

#[test]
fn string_indices_count_utf16_code_units() {
    // ECMA-262: string length and indexing are in UTF-16 code units, so an
    // astral character occupies two indices (surrogate pair).
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("'😀'.length", "2"),
        ("'a😀b'.length", "4"),
        ("'😀'.charCodeAt(0)", "55357"),
        ("'😀'.charCodeAt(1)", "56832"),
        ("'a😀b'[3]", "b"),
        ("'a😀b'.slice(1, 3)", "😀"),
        ("'a😀b'.indexOf('b')", "3"),
        ("'😀x'.substring(2)", "x"),
        ("String.fromCharCode(0xD83D, 0xDE00)", "😀"),
        ("'ab'.length", "2"),
        ("'ab'.charCodeAt(1)", "98"),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("UTF-16 script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn array_constructor_treats_single_numeric_argument_as_length() {
    // ECMA-262 §22.1.1: Array(len) creates that many holes; a single
    // non-length number (or negative) throws RangeError; any other
    // argument list is the element list.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("new Array(3).length", "3"),
        ("Array(3).length", "3"),
        ("new Array(3)[0]", "undefined"),
        ("Array(1, 2).join(',')", "1,2"),
        ("Array('x').length", "1"),
        ("new Array().length", "0"),
        (
            "(function () { try { new Array(1.5); return 'no-throw'; } catch (e) { return e.name; } })()",
            "RangeError",
        ),
        (
            "(function () { try { Array(-1); return 'no-throw'; } catch (e) { return e.name; } })()",
            "RangeError",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("Array ctor script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn canvas_get_image_data_pads_outside_surface_and_rejects_zero_size() {
    // WHATWG HTML §4.12.5.1.3: rectangles extending past the canvas read
    // transparent black outside; zero width/height throws IndexSizeError.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "var c = document.createElement('canvas'); c.width = 4; c.height = 4; \
             var ctx = c.getContext('2d'); \
             ctx.fillStyle = '#ff0000'; ctx.fillRect(1, 1, 2, 2); \
             var oob = ctx.getImageData(-2, -2, 4, 4); \
             var at = function (d, x, y) { var i = (y * 4 + x) * 4; return [d[i], d[i+1], d[i+2], d[i+3]].join(','); }; \
             var err = 'none'; \
             try { ctx.getImageData(0, 0, 0, 1); } catch (e) { err = e.name; } \
             [oob.width, oob.height, oob.data.length, at(oob.data, 0, 0), at(oob.data, 3, 3), at(oob.data, 2, 2), err].join('|');",
            "t",
        )
        .expect("canvas script");
    assert_eq!(out, "4|4|64|0,0,0,0|255,0,0,255|0,0,0,0|IndexSizeError");
}

#[test]
fn object_call_boxes_primitives_for_valueof_and_arithmetic() {
    // ECMA-262 §20.4.3: Object(1)/Object(Symbol) are wrappers whose
    // valueOf yields the primitive (mixing BigInt with the unwrapped
    // number/symbol then throws TypeError, it does not stringify).
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    for (script, expected) in [
        ("typeof Object(1)", "object"),
        ("Object(1) + 1", "2"),
        ("String(Object(1))", "1"),
        ("Object('x').valueOf()", "x"),
        (
            "(function () { try { 1n + Object(1); return 'no-throw'; } catch (e) { return e.name; } })()",
            "TypeError",
        ),
        (
            "(function () { try { Object(Symbol('s')) + 0n; return 'no-throw'; } catch (e) { return e.name; } })()",
            "TypeError",
        ),
    ] {
        assert_eq!(
            runtime.eval(script, "t").expect("Object boxing script"),
            expected,
            "{script}"
        );
    }
}

#[test]
fn promise_reaction_try_catch_continues_and_uncaught_throw_rejects() {
    // A throw caught *inside* a promise reaction must not abandon the
    // reaction: the catch runs and the rest of the callback executes
    // (ECMA-262 §27.2.5.3). An uncaught throw rejects the derived promise.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    runtime
        .eval(
            "globalThis.__log = ''; \
             Promise.resolve().then(function () { \
               try { atob('a'); } catch (e) { globalThis.__log += 'caught:' + e.name + ';'; } \
               globalThis.__log += 'after;'; \
             }); \
             Promise.resolve().then(function () { throw new Error('boom'); }) \
               .catch(function (e) { globalThis.__log += 'rejected:' + e.message + ';'; });",
            "t",
        )
        .expect("promise script");
    runtime.run_microtasks().expect("microtasks");
    assert_eq!(
        runtime.eval("globalThis.__log", "t").expect("log"),
        "caught:InvalidCharacterError;after;rejected:boom;"
    );
}

#[test]
fn media_elements_expose_html_media_element_surface() {
    // HTMLMediaElement (§4.8) via the media prelude: instanceof chain,
    // canPlayType answers, and idle-state getters on a fresh element.
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    let out = runtime
        .eval(
            "document.body.innerHTML = '<video id=\"v\"></video><audio id=\"a\"></audio>'; \
             var v = document.getElementById('v'); var a = document.getElementById('a'); \
             [v instanceof HTMLVideoElement, v instanceof HTMLMediaElement, \
              a instanceof HTMLAudioElement, \
              v.canPlayType('video/webm; codecs=\"vp8\"'), \
              v.canPlayType('video/mp4'), a.canPlayType('audio/wav'), \
              v.paused, v.currentTime, typeof v.play, typeof v.pause].join('|');",
            "t",
        )
        .expect("media surface");
    assert_eq!(
        out,
        "true|true|true|probably||probably|true|0|function|function"
    );
    let out = runtime
        .eval(
            "var ms = new MediaSource(); \
             [typeof ms.addSourceBuffer, MediaSource.isTypeSupported('video/webm; codecs=\"vp8\"'), \
              MediaSource.isTypeSupported('video/mp4')].join('|');",
            "t",
        )
        .expect("mse surface");
    assert_eq!(out, "function|true|false");
}

#[test]
fn date_now_and_math_random_builtins() {
    let mut vm = Vm::new();
    let value = vm
        .eval("Date.now() > 1000000000000;")
        .expect("date builtin");
    assert_eq!(value.format(&vm.heap), "true");
    let value = vm
        .eval("var a = Math.random(); var b = Math.random(); a >= 0 && a < 1 && b >= 0 && b < 1 && a != b;")
        .expect("random builtin");
    assert_eq!(value.format(&vm.heap), "true");
}

#[test]
fn array_callback_builtins() {
    let script = r#"
        var a = [1, 2, 3];
        var doubled = a.map(function(x) { return x * 2; });
        var big = a.filter(function(x) { return x > 1; });
        var sum = a.reduce(function(acc, x) { return acc + x; }, 0);
        var seen = 0;
        a.forEach(function(x) { seen = seen + x; });
        doubled.join(",") + "|" + big.join(",") + "|" + sum + "|" + seen;
    "#;
    let mut vm = Vm::new();
    let result = vm.eval(script).expect("array callback builtins");
    assert_eq!(result.format(&vm.heap), "2,4,6|2,3|6|6");
}

struct AddHost;

impl megi_js::vm::VmHost for AddHost {
    fn call(&mut self, id: u16, _this: Value, args: &[Value], vm: &mut Vm) -> Value {
        if id == 52 && args.len() == 2 {
            Value::Int(args[0].to_i32(&vm.heap) + args[1].to_i32(&vm.heap))
        } else {
            Value::Undefined
        }
    }
}

#[test]
fn host_bridge_calls_native_code() {
    let mut vm = Vm::new().with_host(Box::new(AddHost));
    let result = vm.eval("host.add(20, 22);").expect("host bridge");
    assert_eq!(result, Value::Int(42));
}

#[test]
fn dom_host_bridge_reads_real_core_dom() {
    use megi_core::{Attribute, Document, Namespace};
    use megi_js::vm::host::DomHost;

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    let heading = doc.create_element(Namespace::Html, "h1", vec![Attribute::new("id", "title")]);
    doc.set_text_content(heading, "Hello")
        .expect("text content");
    doc.append_child(html, heading);
    doc.append_child(doc.root(), html);
    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    let result = vm
        .eval("var el = document.getElementById('title'); el.textContent() + '!';")
        .expect("dom host bridge");
    assert_eq!(result.format(&vm.heap), "Hello!");
}

#[test]
fn dom_host_bridge_collections_and_attributes() {
    use megi_core::{Attribute, Document, Namespace};
    use megi_js::vm::host::DomHost;

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    let body = doc.create_element(Namespace::Html, "body", Vec::new());
    let heading = doc.create_element(Namespace::Html, "h1", vec![Attribute::new("id", "title")]);
    doc.node_mut(heading)
        .as_element_mut()
        .expect("element")
        .set_attribute(Attribute::new("class", "hero"), true);
    doc.set_text_content(heading, "Hello")
        .expect("text content");
    doc.append_child(body, heading);
    doc.append_child(html, body);
    doc.append_child(doc.root(), html);
    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    let result = vm
        .eval("var b = document.body(); var list = document.getElementsByTagName('h1'); b.nodeName() + ':' + list.length + ':' + list[0].getAttribute('class') + ':' + b.children().length;")
        .expect("dom collections");
    assert_eq!(result.format(&vm.heap), "BODY:1:hero:1");
}

#[test]
fn dom_host_bridge_events() {
    use megi_core::{Document, Namespace};
    use megi_js::vm::host::DomHost;

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    let body = doc.create_element(Namespace::Html, "body", Vec::new());
    let para = doc.create_element(Namespace::Html, "p", Vec::new());
    doc.append_child(body, para);
    doc.append_child(html, body);
    doc.append_child(doc.root(), html);
    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    let result = vm
        .eval("var b = document.body(); var count = 0; b.addEventListener('click', function(ev) { count = count + 1; if (ev.type === 'click') { count = count + 10; } }); b.dispatchEvent('click'); count;")
        .expect("dom events");
    assert_eq!(result, Value::Int(11));
}

#[test]
fn host_timers_are_queued_and_run_on_demand() {
    use megi_core::Document;
    use megi_js::vm::host::DomHost;
    let doc = Document::new();
    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    vm.eval("var order = 'now'; setTimeout(function(){ order = order + ',late'; }, 0);")
        .expect("queue timer");
    assert_eq!(vm.eval("order;").expect("before").format(&vm.heap), "now");
    vm.run_timers();
    assert_eq!(
        vm.eval("order;").expect("after").format(&vm.heap),
        "now,late"
    );
}

#[test]
fn dom_host_bridge_query_selector() {
    use megi_core::{Attribute, Document, Namespace};
    use megi_js::vm::host::DomHost;

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    let body = doc.create_element(Namespace::Html, "body", Vec::new());
    let heading = doc.create_element(Namespace::Html, "h1", vec![Attribute::new("id", "title")]);
    doc.node_mut(heading)
        .as_element_mut()
        .expect("element")
        .set_attribute(Attribute::new("class", "hero"), true);
    doc.set_text_content(heading, "Hello").expect("text");
    doc.append_child(body, heading);
    doc.append_child(html, body);
    doc.append_child(doc.root(), html);
    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    let result = vm.eval("var a = document.querySelector('#title').textContent(); var b = document.querySelector('.hero').nodeName(); var all = document.querySelectorAll('h1'); a + ':' + b + ':' + all.length + ':' + all[0].textContent();").expect("query selector");
    assert_eq!(result.format(&vm.heap), "Hello:H1:1:Hello");
}

#[test]
fn dom_host_bridge_window_alias() {
    use megi_core::{Attribute, Document, Namespace};
    use megi_js::vm::host::DomHost;

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    doc.append_child(doc.root(), html);
    let title = doc.create_element(Namespace::Html, "h1", vec![Attribute::new("id", "title")]);
    doc.set_text_content(title, "Hello").ok();
    doc.append_child(html, title);

    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    let result = vm
        .eval("window.document.getElementById('title').textContent() + '!'")
        .expect("window alias");
    assert_eq!(result, Value::Str(vm.heap.intern("Hello!")));
}

#[test]
fn dom_host_bridge_serializes_inner_html() {
    use megi_core::{Attribute, Document, Namespace};
    use megi_js::vm::Vm;
    use megi_js::vm::host::DomHost;

    let mut doc = Document::new();
    let html = doc.create_element(Namespace::Html, "html", Vec::new());
    let body = doc.create_element(Namespace::Html, "body", Vec::new());
    doc.append_child(html, body);
    doc.append_child(doc.root(), html);
    let p = doc.create_element(
        Namespace::Html,
        "p",
        vec![
            Attribute::new("class", "hero"),
            Attribute::new("id", "title"),
        ],
    );
    doc.append_child(body, p);
    doc.set_text_content(p, "Hello").unwrap();

    let mut vm = Vm::new().with_host(Box::new(DomHost::new(doc)));
    let inner = vm
        .eval("document.body().innerHTML();")
        .expect("innerHTML getter");
    assert_eq!(
        inner.format(&vm.heap),
        "<p class=\"hero\" id=\"title\">Hello</p>"
    );
    let outer = vm
        .eval("document.getElementById('title').outerHTML();")
        .expect("outerHTML getter");
    assert_eq!(
        outer.format(&vm.heap),
        "<p class=\"hero\" id=\"title\">Hello</p>"
    );
}
#[test]
fn console_warn_and_error_builtins() {
    let mut vm = Vm::new();
    let result = vm
        .eval("console.log('a', 1); console.warn('b'); console.error('c'); 'done';")
        .expect("console builtins");
    assert_eq!(result.format(&vm.heap), "done");
    assert_eq!(
        vm.console_output().to_vec(),
        vec!["a 1", "[warn] b", "[error] c"]
    );
}

#[test]
fn fetch_builtin_queues_a_response() {
    let doc = megi_core::Document::new();
    let host = megi_js::vm::host::DomHost::new(doc).with_fetch_body("hello");
    let mut vm = Vm::new().with_host(Box::new(host));
    let queued = vm
        .eval("var out=''; fetch('/x', function(r) { out = r.status + ':' + r.text(); }); out;")
        .expect("fetch queues the callback");
    assert_eq!(queued.format(&vm.heap), "");
    vm.run_timers();
    let done = vm.eval("out;").expect("read fetch result");
    assert_eq!(done.format(&vm.heap), "200:hello");
}

#[test]
fn array_predicate_builtins() {
    let script = r#"
        var a = [1, 2, 3];
        a.every(function(x) { return x > 0; }) + ":" +
        a.every(function(x) { return x > 1; }) + ":" +
        a.some(function(x) { return x == 2; }) + ":" +
        a.some(function(x) { return x > 9; }) + ":" +
        a.find(function(x) { return x > 1; }) + ":" +
        a.findIndex(function(x) { return x > 1; }) + ":" +
        a.find(function(x) { return x > 9; });
    "#;
    let mut vm = Vm::new();
    let result = vm.eval(script).expect("array predicate builtins");
    assert_eq!(
        result.format(&vm.heap),
        "true:false:true:false:2:1:undefined"
    );
}

#[test]
fn map_builtin_collection() {
    let mut vm = Vm::new();
    let result = vm
        .eval("var m = Map([['a', 1], ['b', 2], ['a', 3]]); m.get('a') + ':' + m.get('b') + ':' + m.has('c') + ':' + m.size();")
        .expect("map builtin");
    assert_eq!(result.format(&vm.heap), "3:2:false:2");
    let result = vm
        .eval("m.set('c', 9); m.get('c') + ':' + m.size();")
        .expect("map set");
    assert_eq!(result.format(&vm.heap), "9:3");
}

#[test]
fn error_builtin_factories() {
    let mut vm = Vm::new();
    let script = r#"
        var e = Error("boom");
        e.name + ':' + e.message + ':' + e.toString() + ':' + TypeError("t").name;
    "#;
    let result = vm.eval(script).expect("error factories");
    assert_eq!(result.format(&vm.heap), "Error:boom:Error: boom:TypeError");
}

#[test]
fn number_predicate_builtins() {
    let mut vm = Vm::new();
    let script = "Number.isInteger(42) + ':' + Number.isInteger(4.2) + ':' + Number.isFinite(1/0) + ':' + Number.isFinite(2);";
    let result = vm.eval(script).expect("number predicates");
    assert_eq!(result.format(&vm.heap), "true:false:false:true");
}

#[test]
fn queue_microtask_runs_on_timers() {
    let host = megi_js::vm::host::DomHost::new(megi_core::Document::new());
    let mut vm = Vm::new().with_host(Box::new(host));
    let script = r#"
        var out = 'now';
        queueMicrotask(function() { out = out + ':later'; });
        out;
    "#;
    let result = vm.eval(script).expect("queueMicrotask");
    assert_eq!(result.format(&vm.heap), "now");
    vm.run_timers();
    let result = vm.eval("out;").expect("after microtask");
    assert_eq!(result.format(&vm.heap), "now:later");
}

#[test]
fn promise_resolve_and_then() {
    let mut vm = Vm::new();
    let script = r#"
        var out = 'now';
        Promise.resolve('ok').then(function(v) { out = v + '!'; });
        out;
    "#;
    let result = vm.eval(script).expect("Promise.resolve/then");
    assert_eq!(result.format(&vm.heap), "now");
    vm.run_timers();
    let result = vm.eval("out;").expect("after microtask");
    assert_eq!(result.format(&vm.heap), "ok!");
}

#[test]
fn promise_then_returns_a_chainable_promise() {
    let mut vm = Vm::new();
    let script = r#"
        var out = '';
        Promise.resolve(2)
            .then(function(v) { return v * 3; })
            .then(function(v) { out = 'value:' + v; });
        out;
    "#;
    let result = vm.eval(script).expect("promise chain");
    assert_eq!(result.format(&vm.heap), "");
    vm.run_timers();
    let result = vm.eval("out;").expect("after microtasks");
    assert_eq!(result.format(&vm.heap), "value:6");
}

#[test]
fn promise_executor_factory() {
    let script = r#"
        var p = Promise(function(resolve) { resolve(42); });
        var out = 'pending';
        p.then(function(value) { out = value; });
        out;
    "#;
    let mut vm = Vm::new();
    let result = vm.eval(script).expect("promise executor");
    assert_eq!(result.format(&vm.heap), "pending");
    vm.run_timers();
    let result = vm.eval("out;").expect("promise microtask");
    assert_eq!(result.format(&vm.heap), "42");
}

#[test]
fn regexp_builtin_subset() {
    let mut vm = Vm::new();
    let result = vm
        .eval("var r = RegExp('a.c'); r.test('abc') + ':' + r.test('xbc') + ':' + RegExp('^ab$').test('ab') + ':' + RegExp('[0-9]+').test('x42y');")
        .expect("RegExp test");
    assert_eq!(result.format(&vm.heap), "true:false:true:true");
    let result = vm
        .eval("RegExp('b+').exec('abbc')[0];")
        .expect("RegExp exec");
    assert_eq!(result.format(&vm.heap), "bb");
}

#[test]
fn regexp_matches_code_units_without_u_flag() {
    // ECMA-262 §22.2: without the `u` flag a pattern matches UTF-16 code
    // units (`.` consumes one unit, a quantifier binds to the preceding
    // unit, indices count units); with `u` it matches code points.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /^.$/.test("𝄞"),
                /^.$/u.test("𝄞"),
                /^𝄞*$/.test(""),
                /^𝄞*$/u.test(""),
                /./.exec("𝄞")[0].length,
                RegExp("b").exec("a𝄞b").index,
                "𝄞".match(/./u)[0].length,
            ].join(",");
            "#,
        )
        .expect("regexp code units");
    assert_eq!(result.format(&vm.heap), "false,true,false,true,1,3,2");
}

#[test]
fn regexp_groups_backrefs_alternation_and_bounds() {
    // ECMA-262 §22.2: capturing groups, backreferences, alternation,
    // bounded quantifiers, lazy quantifiers and the `i`/`m` flags.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /^(a+)(b*)$/.exec("aabb")[1],
                /^(a+)(b*)$/.exec("aabb")[2],
                /(foo|bar)+/.exec("foobarbar")[0],
                /(a|b)*abb/.test("ababb"),
                /(ab)\1/.test("abab"),
                /(ab)\1/.test("abac"),
                /a{2,3}/.exec("aaaa")[0],
                /a{2,}/.exec("aaaa")[0],
                /a{2}/.exec("aaaa")[0],
                /a+?/.exec("aaa")[0],
                /a*?/.exec("aaa")[0],
                /HELLO/i.test("hello"),
                /^b/m.test("a\nb"),
                /^b/.test("a\nb"),
                /(?:xy)+z/.test("xyxyz"),
                "abc123def".match(/([a-z]+)(\d+)/)[2],
                /(a)|(b)/.exec("b")[1] === undefined,
                /\bword\b/.test("a word here"),
                RegExp("^b$", "m").test("a\nb"),
            ].join(",");
            "#,
        )
        .expect("regexp groups");
    assert_eq!(
        result.format(&vm.heap),
        "aa,bb,foobarbar,true,true,false,aaa,aaaa,aa,a,,true,true,false,true,123,true,true,true"
    );
}

#[test]
fn regexp_lookahead_and_lookbehind() {
    // ECMA-262 §22.2.2.6.3/§22.2.2.6.4: lookahead and lookbehind assertions
    // are zero-width; captures inside a positive assertion persist.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /a(?=b)/.test("ab"),
                /a(?=c)/.test("ab"),
                /a(?!b)/.test("ac"),
                /a(?!b)/.test("ab"),
                /(?<=a)b/.test("ab"),
                /(?<=a)b/.test("cb"),
                /(?<!a)b/.test("cb"),
                /(?<!a)b/.test("ab"),
                /(?=(a+))\1/.test("aaaa"),
                /(?=(a+))\1/.exec("aaaa")[1],
                /(?<=a+)b/.exec("aaab")[0],
                /x(?<=x)/.test("x"),
                /(?=a)a/.test("a"),
                /(?<=ab)c/.test("abc"),
                /(?<name>\d+)-(?<name2>\d+)/.test("12-34"),
            ].join(",");
            "#,
        )
        .expect("regexp lookaround");
    assert_eq!(
        result.format(&vm.heap),
        "true,false,true,false,true,false,true,false,true,aaaa,b,true,true,true,true"
    );
}

#[test]
fn regexp_named_groups_expose_groups_object() {
    // ECMA-262 §22.2.7.1: exec/String.match results carry a `groups`
    // object (null-prototyped) with named captures, or `undefined` when
    // the pattern has no named groups.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /(?<y>\d{4})-(?<m>\d{2})/.exec("2026-12").groups.y,
                /(?<y>\d{4})-(?<m>\d{2})/.exec("2026-12").groups.m,
                /(\d+)/.exec("42").groups === undefined,
                "2026-12".match(/(?<y>\d{4})-(?<m>\d{2})/).groups.m,
                /(?<x>a)|(?<x>b)/.exec("b").groups.x,
                /(?<word>\w+)/.exec("hello").groups.word,
                Object.getPrototypeOf(/(?<y>\d{4})/.exec("2026").groups) === null,
            ].join(",");
            "#,
        )
        .expect("regexp named groups");
    assert_eq!(result.format(&vm.heap), "2026,12,true,12,b,hello,true");
}

#[test]
fn regexp_class_escapes_expand() {
    // ECMA-262 §22.2.2.5.2.1 (ClassRanges): \d \w \s and negations expand
    // inside [...] as set unions; \n etc. are literal escapes there too.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            [
                /[\d]+/.exec("ab12cd")[0],
                /[\D]+/.exec("12ab34")[0],
                /[\w-]+/.exec("!!a-b_1!!")[0],
                /[\W]+/.exec("ab!!cd")[0],
                /[\s]+/.test("a b"),
                /[\S]+/.exec("  ab ")[0],
                /[^\d]+/.exec("12ab")[0],
                /[a\d]+/.exec("xa1b")[0],
                /[\n]/.test("\n"),
                /[\]]/.test("]"),
                /[\b]/.test("\b"),
            ].join(",");
            "#,
        )
        .expect("regexp class escapes");
    assert_eq!(
        result.format(&vm.heap),
        "12,ab,a-b_1,!!,true,ab,ab,a1,true,true,true"
    );
}

#[test]
fn regexp_last_index_global_and_sticky() {
    // ECMA-262 §22.2.7.2/§22.2.7.3: with `g` or `y`, exec/test start at
    // lastIndex (sticky anchors there), advance it to the match end on
    // success and reset it to 0 on failure; without either flag the
    // property is ignored and left untouched.
    let mut vm = Vm::new();
    let result = vm
        .eval(
            r#"
            var out = [];
            out.push(RegExp("a").lastIndex);
            var re = /a/g;
            out.push(re.exec("aaba")[0]);
            out.push(re.lastIndex);
            out.push(re.exec("aaba")[0]);
            out.push(re.lastIndex);
            out.push(re.exec("aaba")[0]);
            out.push(re.lastIndex);
            out.push(re.exec("aaba") === null);
            out.push(re.lastIndex);
            var ys = /a*/y;
            out.push(ys.exec("aaa")[0]);
            out.push(ys.lastIndex);
            out.push(ys.exec("aaa")[0]);
            out.push(ys.lastIndex);
            var st = /a/y;
            st.lastIndex = 1;
            out.push(st.exec("ba")[0]);
            out.push(st.lastIndex);
            var st2 = /b/y;
            st2.lastIndex = 2;
            out.push(st2.exec("caa") === null);
            out.push(st2.lastIndex);
            var ng = /a/;
            ng.lastIndex = 2;
            out.push(ng.exec("aaa")[0]);
            out.push(ng.lastIndex);
            var gt = /a/g;
            out.push(gt.test("ba"));
            out.push(gt.lastIndex);
            var rst = /z/g;
            rst.lastIndex = 5;
            out.push(rst.exec("abc") === null);
            out.push(rst.lastIndex);
            var ln = /a/g;
            ln.lastIndex = -3;
            out.push(ln.exec("ba")[0]);
            out.push(ln.lastIndex);
            out.join(",");
            "#,
        )
        .expect("regexp lastIndex");
    assert_eq!(
        result.format(&vm.heap),
        "0,a,1,a,2,a,4,true,0,aaa,3,,3,a,2,true,0,a,2,true,2,true,0,a,2"
    );
}

#[test]
fn promise_all_builtin() {
    let mut vm = Vm::new();
    let result = vm
        .eval("var p = Promise.all([Promise.resolve(1), Promise.resolve(2)]); var out = ''; p.then(function(v) { out = v.join('-'); }); out;")
        .expect("Promise.all");
    assert_eq!(result.format(&vm.heap), "");
    vm.run_timers();
    let result = vm.eval("out;").expect("microtask result");
    assert_eq!(result.format(&vm.heap), "1-2");
}

#[test]
fn string_trim_start_and_end_builtins() {
    let mut vm = Vm::new();
    let result = vm
        .eval("var s = '  hi  '; s.trimStart() + '|' + s.trimEnd();")
        .expect("trimStart/trimEnd builtins");
    assert_eq!(result.format(&vm.heap), "hi  |  hi");
}

#[test]
fn string_repeat_and_pad_end_builtins() {
    let mut vm = Vm::new();
    let result = vm
        .eval("'ab'.repeat(3) + ':' + 'x'.padEnd(3, '-');")
        .expect("repeat/padEnd builtins");
    assert_eq!(result.format(&vm.heap), "ababab:x--");
}

#[test]
fn array_flat_builtin() {
    let mut vm = Vm::new();
    let result = vm
        .eval("[1, [2, 3], 4].flat().join(',');")
        .expect("flat builtin");
    assert_eq!(result.format(&vm.heap), "1,2,3,4");
}

#[test]
fn array_fill_builtin() {
    let mut vm = Vm::new();
    let result = vm.eval("[1,2,3].fill(7).join(',');").expect("fill builtin");
    assert_eq!(result.format(&vm.heap), "7,7,7");
}

#[test]
fn number_parse_aliases() {
    let mut vm = Vm::new();
    let result = vm
        .eval("Number.parseInt('42px') + ':' + Number.parseFloat('3.5em');")
        .expect("Number parseInt/parseFloat aliases");
    assert_eq!(result.format(&vm.heap), "42:3.5");
}

#[test]
fn array_unshift_builtin() {
    let mut vm = Vm::new();
    let result = vm
        .eval("var a = [2, 3]; a.unshift(0, 1) + ':' + a.join(',');")
        .expect("Array.prototype.unshift");
    assert_eq!(result.format(&vm.heap), "4:0,1,2,3");
}

#[test]
fn array_last_index_of_builtin() {
    let mut vm = Vm::new();
    let result = vm
        .eval("[1,2,1,3].lastIndexOf(1) + ':' + [1,2].lastIndexOf(9);")
        .expect("lastIndexOf builtin");
    assert_eq!(result.format(&vm.heap), "2:-1");
}

#[test]
fn array_reduce_right_builtin() {
    let mut vm = Vm::new();
    let result = vm
        .eval("[1,2,3].reduceRight(function(a, b) { return a - b; }, 0);")
        .expect("reduceRight builtin");
    assert_eq!(result.format(&vm.heap), "-6");
}
