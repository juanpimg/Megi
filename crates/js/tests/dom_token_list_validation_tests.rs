//! WHATWG DOM §7.1 (`DOMTokenList`) — the «validate» step of every token operation.
//!
//! > To **validate** *token*: if *token* is the empty string, then throw a `SyntaxError`
//! > DOMException. If *token* contains any ASCII whitespace, then throw an
//! > `InvalidCharacterError` DOMException.
//!
//! `contains(token)` and `remove(...tokens)` validate their argument with the same algorithm
//! as `add`, so `classList.contains("")` and `classList.remove("")` throw `SyntaxError`
//! instead of answering a question about a token that can never exist, and a token carrying
//! ASCII whitespace throws `InvalidCharacterError` — a `DOMException`, not a `TypeError`
//! that merely mentions the name in its message.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "dom_token_list_validation.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// DOM §7.1 «validate»: empty → `SyntaxError`, ASCII whitespace → `InvalidCharacterError`,
/// both as real `DOMException`s, and a valid token is still answered.
#[test]
fn contains_and_remove_validate_their_tokens() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.classList.add('a');
                 function probe(call) {
                   try { call(); return 'no-throw'; }
                   catch (e) { return (e instanceof DOMException) + ':' + e.name; }
                 }
                 return [probe(function () { el.classList.contains(''); }),
                         probe(function () { el.classList.remove(''); }),
                         probe(function () { el.classList.contains('a b'); }),
                         probe(function () { el.classList.remove('a b'); }),
                         probe(function () { el.classList.contains('\\ta'); }),
                         probe(function () { el.classList.contains('a'); }),
                         el.className].join('|');
             })()"
        ),
        "true:SyntaxError|true:SyntaxError|true:InvalidCharacterError|\
true:InvalidCharacterError|true:InvalidCharacterError|no-throw|a",
        "DOM §7.1: contains/remove run the same «validate» step as add"
    );
}
