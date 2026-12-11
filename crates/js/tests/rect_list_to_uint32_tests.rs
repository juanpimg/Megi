//! WebIDL `unsigned long` conversion for `DOMRectList.item(index)`.
//!
//! WebIDL §3.2.4 «ToUint32»: an `unsigned long` argument is converted with *ToUint32*, so
//! `-1` becomes 4294967295 and 2^32 becomes 0. Clamping a negative index to 0 instead would
//! make `list.item(-1)` return the first rectangle where a browser returns `null`
//! (Geometry Interfaces §4 `getter DOMRect? item(unsigned long index)`).

#![cfg(all(feature = "js", feature = "boa-tests"))]

use std::sync::Arc;

use megi_js::JsRuntime;
use megi_js::host::{LayoutProvider, LayoutRect};

fn eval(runtime: &mut JsRuntime, source: &str) -> String {
    runtime
        .eval(source, "rect_list_to_uint32.js")
        .unwrap_or_else(|error| panic!("{source}: {error}"))
}

/// WebIDL §3.2.4: the index wraps modulo 2^32 before the getter looks the rectangle up.
#[test]
fn dom_rect_list_item_applies_to_uint32() {
    let mut runtime = JsRuntime::new().expect("runtime");
    let provider: LayoutProvider = Arc::new(|_document: &megi_core::Document, _node| {
        Some(LayoutRect {
            border_box: (0.0, 0.0, 10.0, 20.0),
            content_box: (0.0, 0.0, 10.0, 20.0),
        })
    });
    runtime.set_layout_provider(provider);
    assert_eq!(
        eval(
            &mut runtime,
            "(function () {
                 var list = document.createElement('div').getClientRects();
                 return [list.length,
                         String(list.item(-1)),
                         list.item(Math.pow(2, 32)) === list[0],
                         String(list.item(Math.pow(2, 32) + 1)),
                         list.item('0') === list[0]].join('|');
             })()"
        ),
        "1|null|true|null|true",
        "WebIDL §3.2.4: unsigned long arguments wrap modulo 2^32"
    );
}
