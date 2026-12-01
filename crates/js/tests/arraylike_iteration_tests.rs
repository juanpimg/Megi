//! Iteration of the array-like collections reachable from CSSOM.
//!
//! WebIDL §3.7.9 «Iterable declarations» (`define the iteration methods`, step 1):
//! "If *definition* has an indexed property getter, then: Perform
//! DefineMethodProperty(*target*, %Symbol.iterator%, %Array.prototype.values%, false)."
//! So an interface whose IDL declares `getter T item(unsigned long index)` is iterable
//! even when it declares no `iterable<T>`; `iterable<T>` only adds the value-iterator
//! members (`entries`/`keys`/`values`/`forEach`).
//!
//! Which of the four interfaces in this file have an indexed getter is decided by their
//! IDL, not by convenience:
//!
//! - `DOMTokenList` (DOM §7.1): `getter DOMString? item(unsigned long index)` **and**
//!   `iterable<DOMString>` → `%Symbol.iterator%` plus the four value-iterator members,
//!   yielding the class tokens.
//! - `CSSStyleDeclaration` (CSSOM §6.6.1): `getter CSSOMString item(unsigned long index)`
//!   → `%Symbol.iterator%` only; the indices are *property names*, the values are read
//!   with `getPropertyValue()` (CSSOM §6.6.1).
//! - `DOMRectList` (Geometry Interfaces §4): `getter DOMRect? item(unsigned long index)`
//!   → `%Symbol.iterator%` only.
//! - `MediaQueryList` (CSSOM View §4.2): no indexed getter and no `iterable<T>` → **not**
//!   iterable; the spread must keep throwing `TypeError` like in a browser.
//!
//! The objects must stay platform objects, not Arrays: `Array.isArray` is `false` in
//! browsers, so "return an Array instead" is not an acceptable fix.

#![cfg(feature = "js")]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "arraylike_iteration.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// DOM §7.1: `DOMTokenList` (element.classList) is a token set with an indexed getter and
/// an `iterable<DOMString>` declaration, so spread/`for...of` walk the tokens in order and
/// the value-iterator members exist as well.
#[test]
fn dom_token_list_iterates_over_class_names() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.className = 'alpha beta gamma';
                 try {
                     var spread = [...el.classList];
                     var walked = [];
                     for (const token of el.classList) {
                         walked.push(token);
                     }
                     return [spread.join(','), walked.join(','), el.classList.length,
                             el.classList[1], Array.isArray(el.classList),
                             typeof el.classList[Symbol.iterator],
                             typeof el.classList.forEach,
                             typeof el.classList.entries].join('|');
                 } catch (e) {
                     return 'throw:' + e.name + ':' + e.message;
                 }
             })()"
        ),
        "alpha,beta,gamma|alpha,beta,gamma|3|beta|false|function|function|function"
    );
}
