//! Property-access cache invalidation around accessor redefinition.
//!
//! ECMA-262 §10.1.8.1 (`OrdinaryGet`) step 2 resolves the property's **current**
//! descriptor on every access, and §10.1.6.3 (`ValidateAndApplyPropertyDescriptor`)
//! converts an accessor property into a data property when `Desc` carries
//! `[[Value]]` and both descriptors are configurable: afterwards `[[Get]]` is
//! `undefined`, `[[Value]]` is the new value and the old getter is never called
//! again.
//!
//! A getter is allowed to redefine the very property being read (zod v4 does
//! exactly this: `$ZodObject` installs a `shape` accessor on the definition
//! object whose getter materialises the shape and rewrites the property as a
//! data property). The engine keeps a per-call-site inline cache keyed by object
//! shape; because the cache records the slot *before* the getter runs and the
//! shape *after* it, the entry pairs the post-getter shape with the stale
//! accessor slot, and the next access through that call site calls the data
//! value as if it were `[[Get]]`.

#![cfg(feature = "js")]

use megi_js::{Budget, JsRuntime};

fn runtime() -> JsRuntime {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_budget(Budget::SMALL);
    runtime
}

/// ECMA-262 §10.1.6.3: converting a configurable accessor into a data property
/// is legal and the following read returns `[[Value]]`.
#[test]
fn accessor_can_be_redefined_as_a_data_property() {
    let mut runtime = runtime();
    let out = runtime
        .eval(
            "var t = { shape: { a: 1 } }; \
             Object.defineProperty(t, 'shape', { get: function () { return 'getter'; } }); \
             var viaGetter = t.shape; \
             Object.defineProperty(t, 'shape', { value: { a: 2 } }); \
             viaGetter + '|' + t.shape.a;",
            "accessor_redefine.js",
        )
        .expect("eval");
    assert_eq!(out, "getter|2");
}

/// Control for the case below: a getter that leaves its own property alone must
/// keep working across repeated accesses from the same call site.
#[test]
fn getter_that_leaves_its_property_alone_stays_readable() {
    let mut runtime = runtime();
    let out = runtime
        .eval(
            "function read(o) { return o.shape; } \
             var t = {}; \
             Object.defineProperty(t, 'shape', { get: function () { return { a: 1 }; } }); \
             var r1 = read(t).a; \
             var r2 = read(t).a; \
             var r3 = read(t).a; \
             r1 + ',' + r2 + ',' + r3;",
            "getter_stable.js",
        )
        .expect("eval");
    assert_eq!(out, "1,1,1");
}

/// ECMA-262 §10.1.8.1: reading a property whose getter redefined it as a data
/// property must return `[[Value]]` on every subsequent access through the same
/// property-access site.
///
/// BLOCKED on `boa_engine 0.22.0`: the `GetPropertyByName` inline cache is
/// populated with the shape captured *after* `OrdinaryGet` returns and the slot
/// captured *before* the getter ran, so the second access calls the data value
/// (`{ a: 2 }`) as a function and throws `TypeError: not a callable function`.
/// The same script passes on every conforming engine; the repro is 12 lines and
/// needs no zod code.
#[test]
#[ignore = "boa_engine 0.22.0 pairs the post-getter shape with the stale accessor slot in the GetPropertyByName inline cache; needs an upstream patch, cannot be worked around from the host"]
fn getter_that_redefines_its_own_property_stays_readable() {
    let mut runtime = runtime();
    let out = runtime
        .eval(
            "function read(o) { return o.shape; } \
             var t = { shape: { a: 1 } }; \
             Object.defineProperty(t, 'shape', { get: function () { \
                 var next = { a: 2 }; \
                 Object.defineProperty(t, 'shape', { value: next }); \
                 return next; \
             } }); \
             var r1 = read(t).a; \
             var r2 = read(t).a; \
             var r3 = read(t).a; \
             r1 + ',' + r2 + ',' + r3;",
            "getter_redefines_own_property.js",
        )
        .expect("eval");
    assert_eq!(out, "2,2,2");
}
