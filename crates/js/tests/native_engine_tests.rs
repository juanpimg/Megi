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
