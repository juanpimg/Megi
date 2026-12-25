use megi_js::JsRuntime;

#[test]
fn named_function_expression_binds_its_own_name_inside_its_body() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var e = [9];
               var fn = function e() {
                   return e;
               };
               (fn() === fn) + ':' + (typeof e)"#,
            "named_function_expression.js",
        )
        .expect("named function expression");
    assert_eq!(value, "true:object");
}

#[test]
fn parameters_shadow_the_named_expression_binding_and_methods_do_not_bind_one() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var e = [9];
               var param = function e(e) { return e; };
               var method = { e() { return e; } };
               var declared = function e() { var e = 7; return e; };
               param(5) + ':' + (method.e() === e) + ':' + declared()"#,
            "named_function_expression_scopes.js",
        )
        .expect("named function expression scopes");
    assert_eq!(value, "5:true:7");
}
