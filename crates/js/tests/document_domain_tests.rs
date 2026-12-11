//! `document.domain` — WHATWG HTML §7.1.1.2 ("Relaxing the same-origin restriction").
//!
//! GitHub reads it at module scope (`let o = document.domain; if (null == o) throw
//! Error("Unable to get document domain")`) before writing a cookie. With the accessor
//! absent the value is `undefined`, the throw rejects the module graph and the bundle
//! never runs. The getter serializes the origin's *effective domain*: the host for a
//! tuple origin, the empty string for an opaque one.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn runtime_at(url: &str) -> JsRuntime {
    JsRuntime::with_document(megi_core::Document::new(), url.to_owned()).expect("runtime")
}

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "document_domain.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn document_domain_returns_the_host() {
    let mut runtime = runtime_at("https://github.com/features/copilot?x=1");
    assert_eq!(eval(&mut runtime, "document.domain"), "github.com");
}

#[test]
fn document_domain_drops_a_default_port() {
    let mut runtime = runtime_at("https://example.com:443/a");
    assert_eq!(eval(&mut runtime, "document.domain"), "example.com");
}

#[test]
fn document_domain_is_empty_for_an_opaque_origin() {
    let mut runtime = runtime_at("file:///var/tmp/esmrep/ghlocal.html");
    assert_eq!(eval(&mut runtime, "document.domain"), "");
    assert_eq!(eval(&mut runtime, "typeof document.domain"), "string");
}

#[test]
fn document_domain_setter_rejects_a_foreign_domain() {
    let mut runtime = runtime_at("https://github.com/a");
    let error = runtime
        .eval("document.domain = 'example.com'", "document_domain.js")
        .expect_err("cross-domain assignment throws");
    assert!(
        error.to_string().contains("SecurityError"),
        "expected SecurityError, got {error}"
    );
}

#[test]
fn document_domain_setter_accepts_a_parent_domain() {
    let mut runtime = runtime_at("https://gist.github.com/a");
    assert_eq!(
        eval(
            &mut runtime,
            "document.domain = 'github.com'; document.domain"
        ),
        "github.com"
    );
}
