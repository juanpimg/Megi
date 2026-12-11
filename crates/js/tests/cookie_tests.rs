//! Tests for `document.cookie` backed by an injectable `CookieProvider` and fallback store.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::sync::{Arc, Mutex};

use megi_js::{CookieProvider, JsRuntime};

#[test]
fn document_cookie_delegates_to_cookie_provider() {
    let mut runtime = JsRuntime::with_document(
        megi_core::Document::new(),
        "https://app.example.test/checkout".to_owned(),
    )
    .expect("runtime");

    let seen_reads = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen_writes = Arc::new(Mutex::new(Vec::<(String, String)>::new()));
    let store = Arc::new(Mutex::new(String::from("prefs=dark")));

    let reads_clone = Arc::clone(&seen_reads);
    let writes_clone = Arc::clone(&seen_writes);
    let store_get = Arc::clone(&store);
    let store_set = Arc::clone(&store);

    runtime.set_cookie_provider(CookieProvider {
        get: Arc::new(move |url| {
            reads_clone.lock().unwrap().push(url.to_owned());
            store_get.lock().unwrap().clone()
        }),
        set: Arc::new(move |url, value| {
            writes_clone
                .lock()
                .unwrap()
                .push((url.to_owned(), value.to_owned()));
            let pair = value.split(';').next().unwrap_or("").trim();
            let mut s = store_set.lock().unwrap();
            if !s.is_empty() {
                s.push_str("; ");
            }
            s.push_str(pair);
        }),
    });

    let result = runtime
        .eval(
            r#"
            const initial = document.cookie;
            document.cookie = "consent=true; Path=/; SameSite=Lax";
            initial + "|" + document.cookie;
            "#,
            "cookie.js",
        )
        .expect("eval");

    assert_eq!(result, "prefs=dark|prefs=dark; consent=true");
    assert_eq!(seen_reads.lock().unwrap().len(), 2);
    assert_eq!(
        seen_writes.lock().unwrap().as_slice(),
        &[(
            "https://app.example.test/checkout".to_owned(),
            "consent=true; Path=/; SameSite=Lax".to_owned()
        )]
    );
}

#[test]
fn document_cookie_standalone_fallback_updates_and_ignores_http_only() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let result = runtime
        .eval(
            r#"
            document.cookie = "a=1";
            document.cookie = "b=2; HttpOnly";
            document.cookie = "a=updated";
            document.cookie = "temp=x";
            document.cookie = "temp=; Max-Age=0";
            document.cookie;
            "#,
            "fallback.js",
        )
        .expect("eval");

    assert_eq!(result, "a=updated");
}

fn runtime_at(url: &str) -> JsRuntime {
    JsRuntime::with_document(megi_core::Document::new(), url.to_owned()).expect("runtime")
}

// #2341: RFC 6265 §5.3/§5.4 — the fallback jar honours Path scoping.
#[test]
fn fallback_cookie_path_scopes_the_jar() {
    let mut runtime = runtime_at("https://example.test/admin/page");
    let result = runtime
        .eval(
            r#"
            document.cookie = "admin=1; Path=/admin";
            document.cookie = "other=1; Path=/other";
            document.cookie = "public=1; Path=/";
            document.cookie;
            "#,
            "path.js",
        )
        .expect("eval");
    assert!(result.contains("admin=1"), "admin cookie visible: {result}");
    assert!(result.contains("public=1"), "root cookie visible: {result}");
    assert!(
        !result.contains("other=1"),
        "out-of-path cookie hidden: {result}"
    );
}

// #2341: Domain must domain-match the document host.
#[test]
fn fallback_cookie_domain_must_match_the_document_host() {
    let mut runtime = runtime_at("https://www.example.test/");
    let result = runtime
        .eval(
            r#"
            document.cookie = "parent=1; Domain=example.test";
            document.cookie = "foreign=1; Domain=other.test";
            document.cookie;
            "#,
            "domain.js",
        )
        .expect("eval");
    assert!(
        result.contains("parent=1"),
        "matching domain accepted: {result}"
    );
    assert!(
        !result.contains("foreign=1"),
        "foreign domain rejected: {result}"
    );
}

// #2341: a Secure cookie cannot be set from an insecure origin.
#[test]
fn fallback_secure_cookie_requires_https() {
    let mut http = runtime_at("http://example.test/");
    let insecure = http
        .eval(
            "document.cookie = 's=1; Secure'; document.cookie;",
            "secure-http.js",
        )
        .expect("eval");
    assert!(
        insecure.is_empty(),
        "Secure cookie rejected over http: {insecure}"
    );

    let mut https = runtime_at("https://example.test/");
    let secure = https
        .eval(
            "document.cookie = 's=1; Secure'; document.cookie;",
            "secure-https.js",
        )
        .expect("eval");
    assert_eq!(secure, "s=1", "Secure cookie accepted over https");
}

// #2341: Expires and Max-Age control persistence instead of being ignored.
#[test]
fn fallback_cookie_expiry_attributes_are_honoured() {
    let mut runtime = runtime_at("https://example.test/");
    let result = runtime
        .eval(
            r#"
            document.cookie = "long=1; Expires=Wed, 09 Jun 2100 10:18:14 GMT";
            document.cookie = "short=1; Max-Age=3600";
            document.cookie;
            "#,
            "expiry.js",
        )
        .expect("eval");
    assert!(result.contains("long=1"), "future Expires kept: {result}");
    assert!(
        result.contains("short=1"),
        "positive Max-Age kept: {result}"
    );
    assert!(!result.contains("gone=1"), "past Expires dropped: {result}");
}
