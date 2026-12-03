use megi_js_native::{Budget, Interpreter, JsError, Value, eval, parse_program};

fn run(source: &str) -> Value {
    eval(source).unwrap_or_else(|error| panic!("eval failed for {source:?}: {error:?}"))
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
fn gap_apis_prelude_advances_past_prototype_installation() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let base = root.join("../js/src");
    let source = [
        "runtime/gap_apis/prelude_a.js",
        "runtime/gap_apis/prelude_b.js",
    ]
    .iter()
    .map(|p| std::fs::read_to_string(base.join(p)).expect("readable"))
    .collect::<Vec<_>>()
    .join("\n");
    // The auto-prototype fix (§10.2.4) moved the prelude past
    // `Foo.prototype.bar = ...`. It now stops at a missing host global
    // (`Object.defineProperty requires an object`). Assert it is never a
    // parser or prototype error — that would be a regression.
    let result = megi_js_native::eval(&source);
    assert!(
        !matches!(result, Err(megi_js_native::JsError::Syntax { .. })),
        "prelude must not be a syntax error: {result:?}"
    );
    if let Err(megi_js_native::JsError::Runtime(message)) = &result {
        assert!(
            !message.contains("prototype"),
            "prototype installation regressed: {message}"
        );
    }
}
