//! CSSOM §6.1: `element.style` is a `CSSStyleDeclaration`, not a fixed accessor list.
//!
//! Regression: the runtime exposed six camel-cased accessors (`color`, `backgroundColor`,
//! `fontSize`, `width`, `height`, `display`). Every other property was inert, so
//! `el.style.opacity = '1'` — the reveal the github.com landing runs from GSAP — never
//! reached the `style` attribute and the cascade kept painting `opacity: 0`.
//!
//! Covered here: the camel-cased attribute (§6.5.1) and webkit-cased attribute (§6.5.2)
//! mappings, the dashed attribute (§6.5.3), custom properties, the reflected attribute
//! (§6.6 "update a style attribute of an element"), `getPropertyValue`, `setProperty` with
//! priority, `removeProperty`, `getPropertyPriority`, `item`/`length` and `cssText`.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use megi_js::runtime::JsRuntime;

fn eval(script: &str) -> String {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime
        .eval(script, "cssom_style_declaration.js")
        .expect("eval")
}

const ELEMENT: &str = "var el = document.createElement('div'); document.body.appendChild(el);";

#[test]
fn camel_cased_property_writes_the_style_attribute() {
    let value = eval(&format!(
        "{ELEMENT} el.style.opacity = '1'; el.getAttribute('style') + '|' + el.style.opacity"
    ));
    assert_eq!(value, "opacity: 1;|1");
}

#[test]
fn style_attribute_is_read_back_through_the_same_property() {
    let value = eval(&format!(
        "{ELEMENT} el.setAttribute('style', 'opacity: 0; background-color: red');
         el.style.opacity + '|' + el.style.backgroundColor"
    ));
    assert_eq!(value, "0|red");
}

#[test]
fn dashed_and_webkit_cased_attributes_map_to_the_same_property() {
    let value = eval(&format!(
        "{ELEMENT} el.style.backgroundColor = 'red';
         el.style['-webkit-mask-image'] = 'none';
         el.style.webkitMaskImage = 'url(a.png)';
         el.getAttribute('style') + '|' + el.style.webkitMaskImage"
    ));
    assert_eq!(
        value,
        "background-color: red; -webkit-mask-image: url(a.png);|url(a.png)"
    );
}

#[test]
fn css_float_maps_to_the_float_property() {
    let value = eval(&format!(
        "{ELEMENT} el.style.cssFloat = 'left'; el.getAttribute('style')"
    ));
    assert_eq!(value, "float: left;");
}

#[test]
fn set_property_accepts_priority_and_reports_it() {
    let value = eval(&format!(
        "{ELEMENT} el.style.setProperty('color', 'red', 'important');
         el.style.getPropertyValue('color') + '|' + el.style.getPropertyPriority('color')
           + '|' + el.getAttribute('style')"
    ));
    assert_eq!(value, "red|important|color: red !important;");
}

#[test]
fn remove_property_returns_the_previous_value() {
    let value = eval(&format!(
        "{ELEMENT} el.style.setProperty('color', 'red');
         el.style.removeProperty('color') + '|' + el.style.length + '|' + el.getAttribute('style')"
    ));
    assert_eq!(value, "red|0|");
}

#[test]
fn custom_properties_round_trip_through_the_attribute() {
    let value = eval(&format!(
        "{ELEMENT} el.style.setProperty('--x-gap', '1px');
         el.style.getPropertyValue('--x-gap') + '|' + el.getAttribute('style')"
    ));
    assert_eq!(value, "1px|--x-gap: 1px;");
}

#[test]
fn indexed_access_and_length_follow_the_declaration_order() {
    let value = eval(&format!(
        "{ELEMENT} el.setAttribute('style', 'color: red; opacity: 0.5');
         el.style.length + '|' + el.style.item(0) + '|' + el.style[1] + '|' + el.style.cssText"
    ));
    assert_eq!(value, "2|color|opacity|color: red; opacity: 0.5;");
}

#[test]
fn css_text_setter_replaces_every_declaration() {
    let value = eval(&format!(
        "{ELEMENT} el.setAttribute('style', 'color: red');
         el.style.cssText = 'opacity: 0.25; background-color: blue';
         el.getAttribute('style') + '|' + el.style.length"
    ));
    assert_eq!(value, "opacity: 0.25; background-color: blue;|2");
}

#[test]
fn a_value_with_a_semicolon_is_not_injected_into_the_attribute() {
    let value = eval(&format!(
        "{ELEMENT} el.setAttribute('style', 'opacity: 1');
         el.style.setProperty('color', 'red; background-color: blue');
         el.getAttribute('style')"
    ));
    // The rejected value writes nothing, so the attribute keeps the text it was given.
    assert_eq!(value, "opacity: 1");
}

#[test]
fn an_empty_value_removes_the_declaration() {
    let value = eval(&format!(
        "{ELEMENT} el.setAttribute('style', 'opacity: 1');
         el.style.setProperty('opacity', '');
         '[' + el.style.opacity + ']'"
    ));
    assert_eq!(value, "[]");
}
