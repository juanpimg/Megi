use megi_js::JsRuntime;

#[test]
fn computed_object_destructuring_supports_rest_exclusion() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var source = { alpha: 1, beta: 2 };
               var key = 'alpha';
               var { [key]: value, ...rest } = source;
               value + ':' + Object.keys(rest).join(',')"#,
            "computed_destructuring.js",
        )
        .expect("computed destructuring");
    assert_eq!(value, "1:beta");
}
