//! `CustomElementRegistry.define(name, constructor)` name rules.
//!
//! WHATWG HTML §4.13.5.1 («Custom element definition's name») words the check as:
//!
//! > If *name* is not a valid custom element name, then throw a `SyntaxError` DOMException.
//! > If *this*'s name-to-definition map contains *name*, then throw a `NotSupportedError`
//! > DOMException.
//!
//! A «valid custom element name» starts with a lowercase ASCII letter and contains a hyphen,
//! so any name carrying an uppercase ASCII letter — including `My-Widget`, whose ASCII lower
//! case it is not — is a `SyntaxError`. The names in the spec's reserved list
//! (`annotation-xml`, `color-profile`, `font-face`, `font-face-src`, `font-face-uri`,
//! `font-face-format`, `font-face-name`, `missing-glyph`) are rejected with
//! `NotSupportedError`, matching the reserved-name table browsers ship, and a name that is
//! already defined is a `NotSupportedError` as well.

#![cfg(feature = "js")]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "custom_element_name.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// HTML §4.13.5.1: invalid names are `SyntaxError`, reserved and repeated names are
/// `NotSupportedError`.
#[test]
fn define_rejects_uppercase_reserved_and_duplicate_names() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 function report(name) {
                   try {
                     customElements.define(name, function () {});
                     return 'no-throw';
                   } catch (e) {
                     return e.name;
                   }
                 }
                 return [report('My-Widget'),
                         report('-leading'),
                         report('font-face'),
                         report('missing-glyph'),
                         report('annotation-xml'),
                         report('color-profile'),
                         report('x-ok'),
                         report('x-ok')].join('|');
             })()"
        ),
        "SyntaxError|SyntaxError|NotSupportedError|NotSupportedError|NotSupportedError|\
NotSupportedError|no-throw|NotSupportedError",
        "HTML §4.13.5.1: invalid names are SyntaxError, reserved and repeated names \
NotSupportedError"
    );
}

/// HTML §4.13.5.1 + WebIDL §3.11: `IsConstructor` runs before the name check, so a valid
/// name with a non-constructor still reports `TypeError`; `get` cannot observe a reserved
/// name because it was never registered.
#[test]
fn constructor_check_precedes_the_name_check_and_reserved_names_stay_unregistered() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var badName = '';
                 try { customElements.define('My-Widget', 1); } catch (e) { badName = e.name; }
                 return [badName,
                         String(customElements.get('font-face')),
                         String(customElements.get('x-never'))].join('|');
             })()"
        ),
        "TypeError|undefined|undefined",
        "HTML §4.13.5.1 order: constructor first, then the name"
    );
}
