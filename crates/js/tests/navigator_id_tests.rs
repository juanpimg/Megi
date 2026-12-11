//! WHATWG HTML §8.1.1 `NavigatorID`: the legacy members libraries sniff for.
//!
//! `ace.js`, jQuery UI and old feature-detection code call `navigator.appName.indexOf(...)`
//! directly, so an undefined member is not a silent degradation: it aborts the whole bundle
//! with "cannot convert 'null' or 'undefined' to object". `doc.rust-lang.org/rust-by-example`
//! lost all four of its editor scripts that way.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "navigator.js")
        .unwrap_or_else(|error| panic!("{source} failed: {error:?}"))
}

#[test]
fn legacy_navigator_id_members_are_strings() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let types = eval(
        &mut runtime,
        "['appName', 'appVersion', 'appCodeName', 'vendor', 'product', 'platform']\
             .map(function (key) { return typeof navigator[key]; }).join()",
    );
    assert_eq!(
        types, "string,string,string,string,string,string",
        "every legacy NavigatorID member must be a string"
    );
}

#[test]
fn app_name_supports_the_sniffing_idiom() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(&mut runtime, "navigator.appName.indexOf('Opera')"),
        "-1"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "navigator.appName == 'Microsoft Internet Explorer'"
        ),
        "false"
    );
}
