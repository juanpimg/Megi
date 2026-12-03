//! `naturalWidth`/`naturalHeight` come from the decoded resource, not from the
//! element (WHATWG HTML §4.8.4).

#![cfg(feature = "js")]

use megi_js::JsRuntime;

const SETUP: &str = "var img = document.createElement('img'); \
                     document.body.appendChild(img); \
                     var other = document.createElement('img');";

fn report(runtime: &mut JsRuntime) -> String {
    runtime
        .eval(
            "img.naturalWidth + 'x' + img.naturalHeight + '|' + \
             other.naturalWidth + 'x' + other.naturalHeight + '|' + \
             (document.createElement('div').naturalWidth === undefined)",
            "natural.js",
        )
        .expect("report")
}

#[test]
fn the_natural_size_comes_from_the_published_table() {
    let mut runtime = JsRuntime::new().expect("runtime");
    runtime.eval(SETUP, "natural.js").expect("setup");
    assert_eq!(
        report(&mut runtime),
        "0x0|0x0|true",
        "unloaded images report zero"
    );

    // The handle JavaScript sees indexes the runtime table, not the arena, so the node
    // identity has to come from the document itself.
    let document = runtime.take_document();
    let image = document
        .descendants_inclusive(document.root())
        .find(|node| {
            document
                .node(*node)
                .as_element()
                .is_some_and(|element| element.local_name == "img")
        })
        .expect("img element");
    runtime.install_document(document);
    runtime.set_image_sizes([(image, (320, 180))]);

    assert_eq!(
        report(&mut runtime),
        "320x180|0x0|true",
        "only the published node grows, and <div> keeps no such property"
    );
}
