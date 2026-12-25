use megi_js::JsRuntime;

#[test]
fn keyword_property_names_parse_after_dot_in_heritage_and_new() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let value = runtime
        .eval(
            r#"var ns = { default: function (value) { this.value = value; } };
               class Derived extends ns.default {}
               var instance = new ns.default(7);
               (typeof Derived) + ':' + instance.value"#,
            "keyword_property_access.js",
        )
        .expect("keyword property access");
    assert_eq!(value, "function:7");
}
