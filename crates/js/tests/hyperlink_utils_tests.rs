//! `HTMLHyperlinkElementUtils` on `<a>` and `<area>` — WHATWG HTML §2.6.5.
//!
//! The interface mixes two behaviours that both have to hold:
//!
//! * `href` is the *parsed* URL (WHATWG URL §4.4) resolved against the
//!   document's URL, never the raw attribute, and the remaining members
//!   (`origin`, `protocol`, `username`, `password`, `host`, `hostname`,
//!   `port`, `pathname`, `search`, `hash`) are projections of that URL.
//! * every setter runs the "basic URL parse … with state override" dance of
//!   URL §4.4, writes the re-serialised result back into the `href`
//!   attribute and therefore drops ports that are the scheme's default port
//!   (URL §4.4 "default port").
//!
//! The defect this file pins: before the implementation those members were
//! `undefined` on elements, so mdBook's `parseURL()` helper —
//! `document.createElement('a')` + `a.href = url` + `a.protocol.replace(…)` —
//! threw `TypeError` and the whole book search died.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_html::parse_document;
use megi_js::runtime::JsRuntime;

const DOCUMENT_URL: &str = "https://example.com/dir/page.html";

fn runtime_with(body: &str) -> JsRuntime {
    let html = format!("<!DOCTYPE html><html><body>{body}</body></html>");
    JsRuntime::with_document(parse_document(&html, true), DOCUMENT_URL.to_string())
        .expect("runtime")
}

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "hyperlink.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// Reads the eleven members of `HTMLHyperlinkElementUtils` off `target` and
/// returns them joined by `|`, in interface order.
fn members(runtime: &mut JsRuntime, target: &str) -> String {
    eval(
        runtime,
        &format!(
            "(function (a) {{ return [a.href, a.origin, a.protocol, a.username, a.password, \
             a.host, a.hostname, a.port, a.pathname, a.search, a.hash].join('|'); }})({target});"
        ),
    )
}

fn expect(runtime: &mut JsRuntime, target: &str, want: &str) {
    let got = members(runtime, target);
    assert_eq!(got, want, "members of {target}");
}

/// HTML §2.6.5 + URL §4.4: an absolute `href` is parsed as a whole — userinfo,
/// host, explicit non-default port, path, query and fragment are all visible.
#[test]
fn absolute_href_exposes_every_url_component() {
    let mut runtime = runtime_with("");
    eval(
        &mut runtime,
        "var a = document.createElement('a');
         a.href = 'https://user:pass@example.com:8443/a/b?q=1#f';",
    );
    expect(
        &mut runtime,
        "a",
        "https://user:pass@example.com:8443/a/b?q=1#f|https://example.com:8443|https:|user|pass|\
         example.com:8443|example.com|8443|/a/b|?q=1|#f",
    );
}

/// URL §4.4 "relative state": `<a href>` with a relative value resolves against
/// the document's URL, which is `https://example.com/dir/page.html` here.
#[test]
fn relative_hrefs_resolve_against_the_document_url() {
    let mut runtime = runtime_with(
        r##"<a id="abs" href="/x/y"></a>
           <a id="query" href="?a=1"></a>
           <a id="frag" href="#frag"></a>"##,
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('abs').href"),
        "https://example.com/x/y"
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('abs').pathname"),
        "/x/y"
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('query').href"),
        "https://example.com/dir/page.html?a=1"
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('query').search"),
        "?a=1"
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('frag').href"),
        "https://example.com/dir/page.html#frag"
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('frag').hash"),
        "#frag"
    );
}

/// HTML §2.6.5: "if the `href` attribute is not present, then return the empty
/// string" — for every member, not just `href`.
#[test]
fn missing_href_attribute_answers_the_empty_string() {
    let mut runtime = runtime_with("");
    eval(&mut runtime, "var a = document.createElement('a');");
    expect(&mut runtime, "a", "||||||||||");
    assert_eq!(eval(&mut runtime, "typeof a.protocol"), "string");
}

/// URL §4.4 "opaque path state": `mailto:` has no host, authority, query or
/// fragment; its path is opaque and therefore exposed verbatim.
#[test]
fn mailto_href_has_an_opaque_path_and_no_host() {
    let mut runtime = runtime_with("");
    eval(
        &mut runtime,
        "var a = document.createElement('a'); a.href = 'mailto:a@example.com';",
    );
    expect(
        &mut runtime,
        "a",
        "mailto:a@example.com|null|mailto:||||||a@example.com||",
    );
}

/// URL §4.4 "default port": `:443` on `https` and `:80` on `http` are dropped
/// while parsing, so they never reach the serialisation.
#[test]
fn default_ports_are_omitted_when_parsing() {
    let mut runtime = runtime_with("");
    eval(
        &mut runtime,
        "var a = document.createElement('a'); a.href = 'https://example.com:443/x';",
    );
    assert_eq!(eval(&mut runtime, "a.href"), "https://example.com/x");
    assert_eq!(eval(&mut runtime, "a.port"), "");
    eval(&mut runtime, "a.href = 'http://example.com:80/x';");
    assert_eq!(eval(&mut runtime, "a.href"), "http://example.com/x");
    assert_eq!(eval(&mut runtime, "a.port"), "");
    assert_eq!(eval(&mut runtime, "a.host"), "example.com");
}

/// HTML §2.6.5 setter steps: the substituted URL is re-serialised back into the
/// `href` **attribute** — `getAttribute('href')` must observe the rewrite.
#[test]
fn setters_rewrite_the_href_attribute() {
    let mut runtime = runtime_with("");
    eval(
        &mut runtime,
        "var a = document.createElement('a');
         a.href = 'https://example.com/a/b';",
    );
    eval(&mut runtime, "a.hash = '#x';");
    assert_eq!(eval(&mut runtime, "a.href"), "https://example.com/a/b#x");
    assert_eq!(eval(&mut runtime, "a.hash"), "#x");
    assert_eq!(
        eval(&mut runtime, "a.getAttribute('href')"),
        "https://example.com/a/b#x"
    );

    eval(&mut runtime, "a.search = 'q=2';");
    assert_eq!(
        eval(&mut runtime, "a.href"),
        "https://example.com/a/b?q=2#x"
    );

    eval(&mut runtime, "a.pathname = '/c/d';");
    assert_eq!(
        eval(&mut runtime, "a.href"),
        "https://example.com/c/d?q=2#x"
    );
    assert_eq!(
        eval(&mut runtime, "a.getAttribute('href')"),
        "https://example.com/c/d?q=2#x"
    );
}

/// URL §4.4 "scheme start state" override: changing the scheme keeps the rest
/// of the URL but re-applies the default-port rule of the new scheme.
#[test]
fn protocol_setter_keeps_the_rest_and_retunes_the_port() {
    let mut runtime = runtime_with("");
    eval(
        &mut runtime,
        "var a = document.createElement('a');
         a.href = 'https://example.com:8443/a/b?q=1#f';",
    );
    eval(&mut runtime, "a.protocol = 'http';");
    assert_eq!(
        eval(&mut runtime, "a.href"),
        "http://example.com:8443/a/b?q=1#f"
    );
    assert_eq!(eval(&mut runtime, "a.protocol"), "http:");

    eval(&mut runtime, "a.port = '8080';");
    assert_eq!(
        eval(&mut runtime, "a.href"),
        "http://example.com:8080/a/b?q=1#f"
    );
    assert_eq!(eval(&mut runtime, "a.port"), "8080");

    eval(&mut runtime, "a.port = '80';");
    assert_eq!(eval(&mut runtime, "a.href"), "http://example.com/a/b?q=1#f");
    assert_eq!(eval(&mut runtime, "a.port"), "");
    assert_eq!(
        eval(&mut runtime, "a.getAttribute('href')"),
        "http://example.com/a/b?q=1#f"
    );
}

/// URL §4.4 "host state"/"port state" overrides: `host` carries the port,
/// `hostname` replaces it with the default port of the scheme.
#[test]
fn host_and_hostname_setters_reparse_the_authority() {
    let mut runtime = runtime_with("");
    eval(
        &mut runtime,
        "var a = document.createElement('a');
         a.href = 'https://example.com/a';",
    );
    eval(&mut runtime, "a.host = 'example.net:4443';");
    assert_eq!(eval(&mut runtime, "a.href"), "https://example.net:4443/a");
    assert_eq!(eval(&mut runtime, "a.host"), "example.net:4443");
    eval(&mut runtime, "a.hostname = 'EXAMPLE.org';");
    assert_eq!(eval(&mut runtime, "a.hostname"), "example.org");
    assert_eq!(eval(&mut runtime, "a.href"), "https://example.org:4443/a");

    eval(&mut runtime, "a.username = 'u'; a.password = 'p';");
    assert_eq!(
        eval(&mut runtime, "a.href"),
        "https://u:p@example.org:4443/a"
    );
    assert_eq!(eval(&mut runtime, "a.origin"), "https://example.org:4443");
}

/// HTML §2.6.5 applies the mixin to `<area>` exactly like to `<a>`; the members
/// must exist on the wrapper even before the element is inserted into a tree.
#[test]
fn area_shares_the_hyperlink_interface() {
    let mut runtime = runtime_with(
        r#"<map name="m"><area id="ar" href="https://example.com/p?q=1#h" coords="0,0,8,8"></map>"#,
    );
    assert_eq!(
        eval(&mut runtime, "document.getElementById('ar').href"),
        "https://example.com/p?q=1#h"
    );
    expect(
        &mut runtime,
        "document.getElementById('ar')",
        "https://example.com/p?q=1#h|https://example.com|https:|||example.com|example.com||/p|?q=1|#h",
    );

    eval(
        &mut runtime,
        "var area = document.createElement('area'); area.href = '/rel/x';",
    );
    assert_eq!(eval(&mut runtime, "area.href"), "https://example.com/rel/x");
    assert_eq!(eval(&mut runtime, "area.protocol"), "https:");
}

/// The measured defect: mdBook's own helper (`book.js` `parseURL`) builds an
/// `<a>`, assigns `href` and then calls string methods on the parsed members.
/// It must return data instead of throwing `TypeError`.
#[test]
fn mdbook_parse_url_helper_no_longer_throws() {
    let mut runtime = runtime_with("");
    let out = eval(
        &mut runtime,
        r#"(function parseURL(url) {
             var a = document.createElement('a');
             a.href = url;
             var params = {};
             var pairs = a.search.replace(/^\?/, '').split('&');
             for (var i = 0; i < pairs.length; i++) {
               if (!pairs[i]) continue;
               var kv = pairs[i].split('=');
               params[decodeURIComponent(kv[0])] = decodeURIComponent(kv[1] || '');
             }
             return [
               a.protocol.replace(':', ''),
               a.hostname,
               a.port,
               a.pathname.replace(/^([^/])/, '/$1'),
               a.hash.replace('#', ''),
               params.page || ''
             ].join('|');
           })('https://doc.rust-lang.org/book/ch01-00-getting-started.html?page=ch02&x=1#anchor')"#,
    );
    assert_eq!(
        out,
        "https|doc.rust-lang.org||/book/ch01-00-getting-started.html|anchor|ch02"
    );
}
