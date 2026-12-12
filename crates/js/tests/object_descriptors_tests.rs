#![cfg(feature = "native-vm")]
//! ECMA-262 §19.1.2.3/§19.1.3.7: object literal methods and descriptors.

use megi_js::JsRuntime;

fn eval(source: &str) -> String {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval(source, "descriptors.js").expect("eval")
}

#[test]
fn object_literal_method_shorthand_is_callable() {
    assert_eq!(eval("({ get() { return 7; } }).get()"), "7");
    assert_eq!(
        eval("[1,2,3].map(function (x) { return x * 2; }).join(',')"),
        "2,4,6"
    );
}

#[test]
fn define_properties_installs_getter_accessors() {
    assert_eq!(
        eval(
            "var count = 0; var o = {}; \
             Object.defineProperties(o, { y: { get() { count++; return 1; } } }); \
             o.y + ':' + count + ':' + typeof o.y"
        ),
        "1:1:number"
    );
}
