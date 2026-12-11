//! Interface-object prototypes needed by real sites (github.com blank-page triage).
//!
//! WHATWG DOM §4.4 makes the `document` a `Document`, so its `[[Prototype]]` is
//! `Document.prototype` and `document instanceof Document` is true. WebIDL §3.7.5
//! gives every interface object a `prototype` object, which is what `class X
//! extends EventTarget { ... }` needs (ECMA-262 §15.7.1 ClassDefinitionEvaluation
//! reads `superclass.prototype`). Without both, minified bundles abort with
//! `TypeError: not a callable function` / `superclass prototype must be an object
//! or null` and the whole React module graph dies.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "interface_prototypes.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

#[test]
fn document_is_an_instance_of_document() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(&mut runtime, "String(document instanceof Document)"),
        "true"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "String(Object.getPrototypeOf(document) === Document.prototype)"
        ),
        "true"
    );
}

#[test]
fn event_target_prototype_is_an_object() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(eval(&mut runtime, "typeof EventTarget.prototype"), "object");
}

#[test]
fn event_target_can_be_subclassed() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "globalThis.__sub = class Sub extends EventTarget { constructor() { super(); this.tag = 'sub'; } \
             }; String(new globalThis.__sub() instanceof EventTarget)"
        ),
        "true"
    );
    assert_eq!(eval(&mut runtime, "new globalThis.__sub().tag"), "sub");
}

/// ECMA-262 §10.2.2 ([[Construct]]) plus Web IDL §3.7.5: an instance built by a host
/// constructor must have `Constructor.prototype` as its `[[Prototype]]`. The TextEncoder/
/// TextDecoder host constructors returned bare objects, so `new TextDecoder().decode` was
/// `undefined` and protobuf's `decodeUtf8` helper died with "not a callable function".
#[test]
fn encoding_constructors_link_their_prototype() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(&mut runtime, "typeof new TextDecoder().decode"),
        "function"
    );
    assert_eq!(
        eval(&mut runtime, "typeof new TextEncoder().encode"),
        "function"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "new TextDecoder().decode(new Uint8Array([104, 105]))"
        ),
        "hi"
    );
    assert_eq!(
        eval(
            &mut runtime,
            "String(new TextDecoder() instanceof TextDecoder)"
        ),
        "true"
    );
}

/// ECMA-262 §10.1.13 (GetPrototypeFromConstructor): `new Sub()` where `Sub extends
/// EventTarget` must yield an object whose `[[Prototype]]` is `Sub.prototype`. The host
/// constructor read `EventTarget.prototype` unconditionally, so every subclass instance
/// lost its own methods and minified bundles died in their own constructors
/// (`this.addToCart.bind(this)` on a bare EventTarget).
#[test]
fn a_subclass_instance_inherits_its_own_prototype() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "globalThis.__cart = class CartModel extends EventTarget { constructor(){ super(); \
             this.kind = this.fetchKind(); } fetchKind(){ return 'cart'; } }; \
             String(Object.getPrototypeOf(new globalThis.__cart()) === globalThis.__cart.prototype)"
        ),
        "true"
    );
    assert_eq!(eval(&mut runtime, "new globalThis.__cart().kind"), "cart");
    assert_eq!(
        eval(&mut runtime, "typeof new globalThis.__cart().fetchKind"),
        "function"
    );
}
