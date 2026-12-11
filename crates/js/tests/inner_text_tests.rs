//! WHATWG HTML §7.4.2 — `innerText` is the *rendered* text of an element, not an alias of
//! `textContent`.
//!
//! The getter collects the text of the boxes the cascade produces: `display: none` and
//! `visibility: hidden` subtrees contribute nothing, a block-level box starts and ends a
//! line, `<br>` is a hard break, and collapsible whitespace becomes a single space. When the
//! element itself is not rendered the getter falls back to `textContent` (step 1 of the
//! spec's getter). The setter replaces the children with the given value, turning every
//! U+000A into a `<br>` element.

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::sync::Arc;

use megi_js::JsRuntime;

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "inner_text.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// HTML §7.4.2: block-level children are separated by newlines, `textContent` is not.
#[test]
fn blocks_are_separated_by_newlines_unlike_text_content() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.innerHTML = '<div>x</div><div>y</div>';
                 return [el.innerText, el.textContent].join('|');
             })()"
        ),
        "x\ny|xy",
        "HTML §7.4.2: rendered text collection breaks lines between block boxes"
    );
}

/// HTML §7.4.2: `display: none` and `visibility: hidden` are skipped, `<br>` is a hard break
/// (`CSS` `white-space`, initial value `normal`), and collapsible whitespace collapses.
#[test]
fn hidden_boxes_are_skipped_and_br_is_a_hard_break() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.innerHTML = 'a  \\n  b' +
                                '<span style=\"display:block\">c</span>' +
                                '<span style=\"visibility:hidden\">h</span>' +
                                '<span style=\"display:none\">g</span>' +
                                'd<br>e';
                 return el.innerText;
             })()"
        ),
        "a b\nc\nd\ne",
        "HTML §7.4.2: skipped boxes, hard breaks and collapsed whitespace"
    );
}

/// HTML §7.4.2 setter: "replace all with the given value, with newlines converted to `br`
/// elements" — so `'a\\nb'` yields three children, not one text node.
#[test]
fn setter_converts_newlines_to_br_elements() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.innerHTML = '<b>x</b>';
                 el.innerText = 'a\\nb';
                 return [el.childNodes.length,
                         el.childNodes[1].nodeName,
                         el.innerHTML,
                         el.textContent].join('|');
             })()"
        ),
        "3|BR|a<br>b|ab",
        "HTML §7.4.2: the innerText setter converts newlines to <br>"
    );
}

/// HTML §7.4.2 getter step 1: an element that is not being rendered answers `textContent`.
#[test]
fn unrendered_element_falls_back_to_text_content() {
    let mut runtime = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.style.display = 'none';
                 el.innerHTML = 'a<b>b</b>';
                 return [el.innerText, el.textContent].join('|');
             })()"
        ),
        "ab|ab",
        "HTML §7.4.2: an unrendered element returns textContent"
    );
}

/// HTML §7.4.2 reads the *boxes*, so a computed-style provider that reports `display: block`
/// for an otherwise inline element must produce the line break — the JS-only fallback, with
/// no provider, sees the inline default and does not.
#[test]
fn computed_style_provider_supplies_the_box_information() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.set_computed_style_provider(Arc::new(|_document, _node| {
        vec![("display".to_string(), "block".to_string())]
    }));
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var el = document.createElement('div');
                 el.innerHTML = '<span>a</span><span>b</span>';
                 return el.innerText;
             })()"
        ),
        "a\nb",
        "HTML §7.4.2: the rendered text collection uses the computed display"
    );

    let mut plain = JsRuntime::new().expect("runtime");
    assert_eq!(
        eval(
            &mut plain,
            "(function () {
                 var el = document.createElement('div');
                 el.innerHTML = '<span>a</span><span>b</span>';
                 return el.innerText;
             })()"
        ),
        "ab",
        "HTML §7.4.2: inline boxes stay on one line without a provider"
    );
}
