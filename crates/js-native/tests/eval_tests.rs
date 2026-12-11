use megi_js_native::{Budget, Interpreter, JsError, Value, eval, parse_program};

fn run(source: &str) -> Value {
    eval(source).unwrap_or_else(|error| panic!("eval failed for {source:?}: {error:?}"))
}

#[test]
fn error_objects_inherit_from_the_error_prototype() {
    assert_eq!(
        run("Object.getPrototypeOf(new Error('x')) === Error.prototype"),
        Value::Bool(true)
    );
    assert_eq!(
        run("new Error('x').name + ':' + new Error('x').message"),
        Value::String("Error:x".into())
    );
    assert_eq!(run("new Error('x') instanceof Error"), Value::Bool(true));
    assert_eq!(run("[1] instanceof Array"), Value::Bool(true));
    assert_eq!(run("'a' instanceof String"), Value::Bool(false));
}

#[test]
fn object_to_string_uses_own_methods() {
    assert_eq!(
        run("var o = { toString: function () { return 'custom'; } }; 'x' + o"),
        Value::String("xcustom".into())
    );
    assert_eq!(
        run("var o = { valueOf: function () { return 7; } }; o + 1"),
        Value::Number(8.0)
    );
}

#[test]
fn string_match_and_search_handle_regexps() {
    assert_eq!(run("'abc'.match(/b/)[0]"), Value::String("b".into()));
    assert_eq!(run("'abc'.match(/z/) === null"), Value::Bool(true));
    assert_eq!(run("'abc'.search(/c/)"), Value::Number(2.0));
    assert_eq!(run("'abc'.search(/z/)"), Value::Number(-1.0));
}

#[test]
fn arguments_object_exposes_call_arguments() {
    assert_eq!(
        run("function f() { return arguments.length + ':' + arguments[1]; } f('a', 'b');"),
        Value::String("2:b".into())
    );
    assert_eq!(
        run("function g(x) { return x + arguments[0]; } g(1);"),
        Value::Number(2.0)
    );
}

#[test]
fn string_literal_escapes_decode() {
    // ECMA-262 §12.9.4.
    assert_eq!(run("'a\\u00ffb'.length"), Value::Number(3.0));
    assert_eq!(run("'a\\u00ffb'.charCodeAt(1)"), Value::Number(255.0));
    assert_eq!(run("'\\u{1F600}'.length"), Value::Number(1.0));
    assert_eq!(run("'\\x41\\n\\t'"), Value::String("A\n\t".into()));
    assert_eq!(run("'a\\\nb'"), Value::String("ab".into()));
    assert_eq!(run("'\\uD83D\\uDE00'.length"), Value::Number(1.0));
}

#[test]
fn parses_arithmetic_with_precedence() {
    assert!(parse_program("var x = 2 + 3 * 4;").is_ok());
    assert_eq!(run("(2 + 3) * 4"), Value::Number(20.0));
    assert_eq!(run("2 + 3 * 4"), Value::Number(14.0));
}

#[test]
fn evaluates_strings_booleans_and_strict_equality() {
    assert_eq!(run("'a' + 1"), Value::String("a1".into()));
    assert_eq!(run("1 === '1'"), Value::Bool(false));
    assert_eq!(run("null == undefined"), Value::Bool(true));
}

#[test]
fn closures_capture_lexical_environment() {
    assert_eq!(
        run("function f(){var x=1; return function(){return x+1;};} f()()"),
        Value::Number(2.0)
    );
}

#[test]
fn loops_and_conditionals_work() {
    assert_eq!(
        run("var s=0; for(var i=0;i<4;i++){s+=i;} s"),
        Value::Number(6.0)
    );
    assert_eq!(run("var i=0; while(i<3){i++;} i"), Value::Number(3.0));
}

#[test]
fn console_log_is_captured() {
    let mut interpreter = Interpreter::new(Budget::default());
    interpreter.eval("console.log('hola', 2);", "test").unwrap();
    assert_eq!(interpreter.console_output(), vec!["hola 2".to_string()]);
}

#[test]
fn loop_budget_is_enforced() {
    let budget = Budget {
        loop_iterations: 3,
        ..Budget::default()
    };
    let error = Interpreter::new(budget)
        .eval("while(true){}", "test")
        .unwrap_err();
    assert!(matches!(error, JsError::Budget("loop_iterations")));
}

#[test]
fn interpreter_is_send_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Interpreter>();
    assert_send_sync::<Value>();
}

#[test]
fn eval_ast_reuses_parsed_program() {
    let mut interpreter = megi_js_native::Interpreter::new(megi_js_native::Budget::default());
    let program = megi_js_native::parse_program("var x = 1; x + 2;").expect("parse");
    assert_eq!(interpreter.eval_ast(&program).unwrap().to_js_string(), "3");
}

#[test]
fn spreading_a_non_iterable_throws_catchable_type_error() {
    // ECMA-262 §7.4.7: `[...42]` raises a TypeError, observable via catch.
    assert_eq!(
        run("try { var x = [...42]; return 'no-throw'; } catch (e) { return e.name; }"),
        Value::String("TypeError".into())
    );
    // for...of over a non-iterable raises the same error.
    assert_eq!(
        run("try { for (var v of null) {} return 'no-throw'; } catch (e) { return e.name; }"),
        Value::String("TypeError".into())
    );
    // Strings and arrays remain iterable.
    assert_eq!(
        run("var a = [...'ab']; var b = [...[1,2]]; return a.join('') + b.join('');"),
        Value::String("ab12".into())
    );
}

#[test]
fn strict_equality_separates_null_and_undefined() {
    // ECMA-262 §7.2.16 IsStrictlyEqual: `null === undefined` is false, while
    // abstract equality (§7.2.14) treats them as equal.
    assert_eq!(run("null === undefined"), Value::Bool(false));
    assert_eq!(run("null == undefined"), Value::Bool(true));
}

#[test]
fn object_create_links_the_prototype() {
    // ECMA-262 §20.1.2.2: Object.create(proto) sets [[Prototype]].
    assert_eq!(
        run("var p = {f: 7}; var o = Object.create(p); o.f + Object.getPrototypeOf(o).f"),
        Value::Number(14.0)
    );
}

#[test]
fn var_in_a_function_shadows_an_outer_binding() {
    // ECMA-262 §10.2.11 / §14.3.2: `var` is function-scoped; a local `var d`
    // must not assign to a global `d`.
    assert_eq!(
        run("var d = 1; function f() { var d = 2; return d; } f() + d"),
        Value::Number(3.0)
    );
    assert_eq!(
        run("var d = 1; function f() { var d; return d; } f(); d"),
        Value::Number(1.0)
    );
}

#[test]
fn missing_methods_are_named_in_the_error() {
    // Diagnostics: a failed call names the property, keeping the original text
    // so existing `is not a function` matches still hold.
    let error = megi_js_native::eval("[].missingMethod()").unwrap_err();
    let message = format!("{error:?}");
    assert!(
        message.contains("missingMethod: undefined is not a function"),
        "{message}"
    );
}

#[test]
fn gap_apis_prelude_advances_past_prototype_installation() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = root.join("../js/src");
    let source = [
        "vm/preludes/prelude_early.js",
        "vm/preludes/prelude_late.js",
        "vm/preludes/prelude_after.js",
    ]
        .iter()
        .map(|p| std::fs::read_to_string(base.join(p)).expect("readable"))
        .collect::<Vec<_>>()
        .join("\n");
    // The bare interpreter has no DOM host globals (EventTarget, ...), so the
    // prelude legitimately stops at `Object.create(EventTarget.prototype)`
    // once Object.create enforces ECMA-262 §20.1.2.2 step 2. Assert it is
    // never a parser error and never the old prototype-installation crash.
    let result = megi_js_native::eval(&source);
    assert!(
        !matches!(result, Err(megi_js_native::JsError::Syntax { .. })),
        "prelude must not be a syntax error: {result:?}"
    );
    if let Err(megi_js_native::JsError::Runtime(message)) = &result {
        assert!(
            !message.contains("is not a function"),
            "prototype installation regressed: {message}"
        );
    }
}

#[test]
fn parenthesized_arrow_functions_stay_callable() {
    let mut interpreter = Interpreter::new(Budget::default());
    // `(() => 2)()` used to end the parameter scan at the inner `)`.
    assert_eq!(
        interpreter.eval("(() => 2)()", "<host>").unwrap(),
        Value::Number(2.0)
    );
    assert_eq!(
        interpreter.eval("((x) => x + 1)(1)", "<host>").unwrap(),
        Value::Number(2.0)
    );
    assert_eq!(
        interpreter
            .eval("var out = 0; (() => { out = 7; })(); out", "<host>")
            .unwrap(),
        Value::Number(7.0)
    );
}

#[test]
fn comma_expressions_evaluate_left_to_right() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval("var a = 0; a = (1, 2, 3); a", "<host>")
            .unwrap(),
        Value::Number(3.0)
    );
    assert_eq!(
        interpreter
            .eval("var b = ''; b += 'x', b += 'y'; b", "<host>")
            .unwrap(),
        Value::String("xy".into())
    );
    // The webpack pattern that failed: a comma expression inside try/finally.
    assert_eq!(
        interpreter
            .eval(
                "var t = 0; try { (t = 1), (t = 2) } finally { } t",
                "<host>"
            )
            .unwrap(),
        Value::Number(2.0)
    );
}

#[test]
fn for_loops_accept_multiple_declarators() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval(
                "var sum = 0; for (var i = 0, j = 3; i < j; i++) { sum += i; } sum",
                "<host>"
            )
            .unwrap(),
        Value::Number(3.0)
    );
    // `let` initializers used to be discarded.
    assert_eq!(
        interpreter
            .eval(
                "var out = ''; for (let i = 1; i < 3; i++) { out += i; } out",
                "<host>"
            )
            .unwrap(),
        Value::String("12".into())
    );
}

#[test]
fn destructures_array_patterns() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval("var [a, b] = [1, 2]; a + b", "<host>")
            .unwrap(),
        Value::Number(3.0)
    );
    assert_eq!(
        interpreter
            .eval("var x = 0, y = 0; [x, y] = [4, 5]; x * 10 + y", "<host>")
            .unwrap(),
        Value::Number(45.0)
    );
    assert_eq!(
        interpreter
            .eval("var [, second] = [1, 2]; second", "<host>")
            .unwrap(),
        Value::Number(2.0)
    );
    assert_eq!(
        interpreter
            .eval(
                "var out = 0; for (var [i, j] = [1, 2]; out === 0; out = i + j) {} out",
                "<host>"
            )
            .unwrap(),
        Value::Number(3.0)
    );
}

#[test]
fn parses_real_bundle_shapes() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval("var o=[1,2,3]; var n,i,[l,a,u]=o,f=0; l+a+u+f", "<host>")
            .unwrap(),
        Value::Number(6.0)
    );
    assert_eq!(
        interpreter.eval("[1,2].some(r=>0!==r)", "<host>").unwrap(),
        Value::Bool(true)
    );
    assert_eq!(
        interpreter
            .eval(
                "var r=(r,o)=>{var n,i,[l,a,u]=o,f=0; return l+a+u+f}; r(0,[1,2,3])",
                "<host>"
            )
            .unwrap(),
        Value::Number(6.0)
    );
}

#[test]
fn for_in_and_for_of_accept_existing_bindings() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval(
                "var o = {a: 1, b: 2}; var out = ''; for (k in o) { out += k; } out",
                "<host>"
            )
            .unwrap(),
        Value::String("ab".into())
    );
    assert_eq!(
        interpreter
            .eval("var sum = 0; for (v of [3, 4]) { sum += v; } sum", "<host>")
            .unwrap(),
        Value::Number(7.0)
    );
}

#[test]
fn webpack_global_probe_does_not_need_the_function_constructor() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter.eval("typeof globalThis", "<host>").unwrap(),
        Value::String("object".into())
    );
    assert_eq!(
        interpreter
            .eval(
                "var t = {};
                 t.g = function () {
                   if ('object' === typeof globalThis) { return globalThis; }
                   try { return this || Function('return this')(); }
                   catch (e) { if ('object' === typeof window) { return window; } }
                 }();
                 typeof t.g",
                "<host>"
            )
            .unwrap(),
        Value::String("object".into())
    );
}

#[test]
fn native_functions_expose_bind_and_call() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval(
                "var o = [1]; var p = o.push.bind(o); p(2); o.length",
                "<host>"
            )
            .unwrap(),
        Value::Number(2.0)
    );
    assert_eq!(
        interpreter
            .eval(
                "var u = [3].push; var a = []; u.call(a, 9); a.length",
                "<host>"
            )
            .unwrap(),
        Value::Number(1.0)
    );
}

#[test]
fn function_constructor_compiles_source() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter.eval("typeof Function", "<host>").unwrap(),
        Value::String("function".into())
    );
    assert_eq!(
        interpreter
            .eval("Function('return 7')()", "<host>")
            .unwrap(),
        Value::Number(7.0)
    );
    assert_eq!(
        interpreter
            .eval(
                "var add = Function('a', 'b', 'return a + b'); add(2, 3)",
                "<host>"
            )
            .unwrap(),
        Value::Number(5.0)
    );
}

#[test]
fn spreads_call_arguments() {
    let mut interpreter = Interpreter::new(Budget::default());
    assert_eq!(
        interpreter
            .eval(
                "function f(a, b) { return a + b; } var xs = [1, 2]; f(...xs)",
                "<host>"
            )
            .unwrap(),
        Value::Number(3.0)
    );
    assert_eq!(
        interpreter.eval("Math.max(...[3, 4])", "<host>").unwrap(),
        Value::Number(4.0)
    );
}
