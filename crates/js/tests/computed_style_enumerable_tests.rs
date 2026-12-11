//! CSSOM §6.6.1 («CSSStyleDeclaration»): the declaration returned by
//! `getComputedStyle()` is a *resolved* style — "its supported property indices are the
//! numbers from zero to the length of the list of CSS properties minus one, in ascending
//! order", and the properties it enumerates are the CSS properties themselves.
//!
//! An internal bookkeeping slot is not a CSS property: `Object.keys()` on the resolved
//! declaration must yield only the property names and their indices, so a selector library
//! that walks `Object.keys(getComputedStyle(el))` cannot see engine markers (`__megi_*`) nor
//! the interface members `length`/`cssText`, which live on `CSSStyleDeclaration` in a
//! browser rather than being enumerable own properties of each declaration.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "computed_style_enumerable.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// CSSOM §6.6.1: only the CSS properties (and their indices) are enumerable.
#[test]
fn object_keys_lists_only_css_properties() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.style.color = 'red';
                 var cs = getComputedStyle(el);
                 var keys = Object.keys(cs);
                 return [keys.join(','),
                         cs.length,
                         cs[0],
                         cs.getPropertyValue('color')].join('|');
             })()"
        ),
        "0,color|1|color|red",
        "CSSOM §6.6.1: enumerable own properties are the CSS properties"
    );
}

/// CSSOM §6.6.1: a resolved declaration is read-only; hiding the marker slots must not turn
/// them into writable configuration, and `getPropertyValue` still answers for own properties.
#[test]
fn markers_stay_non_enumerable_and_the_declaration_stays_read_only() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 var cs = getComputedStyle(el);
                 var markerEnumerable = Object.getOwnPropertyDescriptor(cs, '__megi_computed').enumerable;
                 var lengthEnumerable = Object.getOwnPropertyDescriptor(cs, 'length').enumerable;
                 var cssTextEnumerable = Object.getOwnPropertyDescriptor(cs, 'cssText').enumerable;
                 var readOnly = 'no-throw';
                 try { cs.setProperty('color', 'red'); } catch (e) { readOnly = 'throws'; }
                 return [markerEnumerable, lengthEnumerable, cssTextEnumerable, readOnly].join('|');
             })()"
        ),
        "false|false|false|throws",
        "CSSOM §6.6.1: internal markers are not enumerable, resolved style is read-only"
    );
}

/// CSSOM §6.5.1: every CSS property is reachable both by its dashed attribute and by the
/// camel-cased one, so a library that reads `getComputedStyle(el).backgroundColor` (the form
/// every style-reading library uses) must see the same value as `getPropertyValue`.
#[test]
fn camel_cased_attributes_alias_the_dashed_properties() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.style.backgroundColor = 'rgb(1, 2, 3)';
                 el.style['border-top-left-radius'] = '4px';
                 var cs = getComputedStyle(el);
                 return [cs.backgroundColor,
                         cs.getPropertyValue('background-color'),
                         cs.borderTopLeftRadius,
                         ('backgroundColor' in cs),
                         (cs.notAProperty === undefined)].join('|');
             })()"
        ),
        "rgb(1, 2, 3)|rgb(1, 2, 3)|4px|true|true",
        "CSSOM §6.5.1: camel-cased attributes are aliases of the dashed properties"
    );
}
