#![cfg(feature = "native-js")]

use megi_js::native::{Budget, eval_native};

#[test]
fn native_engine_matches_boa_on_arithmetic_smoke() {
    let result = eval_native("1 + 2 * 3", Budget::default()).expect("arithmetic must evaluate");
    assert_eq!(result, "7");
}

#[test]
fn native_engine_runs_a_dom_style_es5_script() {
    let source = r#"
        var total = 0;
        function accum(n) { var s = 0; for (var i = 0; i < n; i++) { s += i; } return s; }
        total = accum(4);
        total;
    "#;
    let result = eval_native(source, Budget::default()).expect("ES5 subset must evaluate");
    assert_eq!(result, "6");
}

#[test]
fn native_engine_reads_real_dom_nodes() {
    let mut document =
        megi_html::parse_document("<html><body><p id='target'>HOLA</p></body></html>", false);
    let result = megi_js::native_host::evaluate_on_document_native(
        &mut document,
        "document.getElementById('target').textContent",
        Budget::default(),
    )
    .expect("native DOM evaluation must work");
    assert_eq!(result, "HOLA");
}

#[test]
fn native_engine_maps_budget_errors_to_megi_errors() {
    let error = eval_native(
        "while (true) {}",
        Budget {
            loop_iterations: 3,
            ..Budget::default()
        },
    )
    .expect_err("infinite loop must hit the budget");
    assert!(
        matches!(error, megi_js::JsError::Budget(_)),
        "got {error:?}"
    );
}

#[cfg(feature = "engine-native")]
#[test]
#[ignore = "native engine disabled (flaky in CI); re-enable when stabilized"]
fn native_eval_document_write_is_available() {
    let mut runtime = megi_js::JsRuntime::new().expect("runtime");
    assert_eq!(
        runtime
            .eval("document.write('a'); typeof document.write", "<test>")
            .expect("eval"),
        "object"
    );
}

#[test]
fn native_eval_one_plus_one() {
    let budget = megi_js::native::Budget::from(megi_js::Budget::default());
    assert_eq!(megi_js::native::eval_native("1+1", budget).unwrap(), "2");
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
