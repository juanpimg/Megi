use megi_js::JsRuntime;

#[test]
fn named_class_expression_binds_its_name_inside_methods() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var e = {};
               var C = class e {
                   constructor(value) { this.value = value; }
                   static create(value) { return new e(value); }
                   owner() { return e; }
               };
               var instance = C.create(3);
               (instance instanceof C) + ':' + (instance.owner() === C) + ':' + (typeof e)"#,
            "named_class_expression.js",
        )
        .expect("named class expression");
    assert_eq!(value, "true:true:object");
}
