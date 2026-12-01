//! Custom element reactions on upgrade: the github.com landing hero, reduced.
//!
//! WHATWG HTML §4.13.5 ("custom element reactions"): defining a custom element runs the
//! upgrade algorithm for every matching candidate, and a successful upgrade *enqueues a
//! `connectedCallback` reaction* when the element is connected. Insertion and removal
//! enqueue `connectedCallback`/`disconnectedCallback` the same way. Nothing in that
//! algorithm throws, so an engine that upgrades the wrapper but never invokes the callback
//! fails silently: the server-rendered markup keeps `style="opacity:0"` and no error is
//! reported anywhere (WHATWG HTML §4.13.5 "invoke custom element reactions": exceptions
//! from callbacks are reported, never propagated to the caller).

#![cfg(feature = "js")]

use std::path::PathBuf;

use megi_render::{RenderOptions, ScriptingMode, Viewport, render_url};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|path| path.parent())
        .expect("workspace root")
        .join("tests/fixtures/render")
        .join(name)
}

fn render_fixture(name: &str) -> megi_render::RenderOutput {
    let path = fixture(name);
    let options = RenderOptions {
        viewport: Viewport::new(200, 120).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    render_url(&format!("file://{}", path.display()), &options).expect("render")
}

fn attribute(output: &megi_render::RenderOutput, id: &str, name: &str) -> Option<String> {
    let document = &output.document;
    let node = document.get_element_by_id(id)?;
    document
        .try_node(node)
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute(name).map(str::to_owned))
}

/// Dark pixels in the top band, i.e. the glyphs of the hero heading.
fn dark_pixels(output: &megi_render::RenderOutput) -> usize {
    let width = output.pixmap.width as usize;
    output
        .pixmap
        .pixels
        .iter()
        .take(width * 60)
        .filter(|pixel| pixel.r < 128 && pixel.g < 128 && pixel.b < 128)
        .count()
}

#[test]
fn defining_a_custom_element_upgrades_the_incumbent_and_reveals_the_hero() {
    let output = render_fixture("custom_element_hero_reveal.html");

    // The definition arrives after the markup: the incumbent element must be upgraded and
    // its `connectedCallback` must run (WHATWG HTML §4.13.5, upgrade reaction).
    assert_eq!(
        attribute(&output, "hero", "data-paused"),
        None,
        "`onStart` in the reveal timeline clears `data-paused`"
    );
    assert_eq!(
        attribute(&output, "hero", "data-revealed"),
        Some("1".to_owned()),
        "the rAF-stepped fromTo tween must reach its end"
    );
    assert_eq!(
        attribute(&output, "hero", "aria-label"),
        Some("HERO".to_owned()),
        "`onSplit` sets the accessible name on the split element"
    );
    assert_eq!(
        attribute(&output, "hero", "data-content"),
        None,
        "`data-content` belongs to the line wrappers, not the split element"
    );

    let document = &output.document;
    let hero = document.get_element_by_id("hero").expect("hero");
    let line_count = document
        .descendants(hero)
        .filter(|node| {
            document
                .try_node(*node)
                .and_then(|node| node.as_element())
                .and_then(|element| element.get_attribute("data-content").map(|_| ()))
                .is_some()
        })
        .count();
    assert_eq!(line_count, 1, "the split produced one line wrapper");

    assert!(
        dark_pixels(&output) > 40,
        "the hero glyphs must be painted after the reveal, not left at opacity 0"
    );
}

#[test]
fn a_connected_custom_element_added_later_also_starts() {
    // WHATWG HTML §4.13.5: the insertion steps enqueue `connectedCallback` for a custom
    // element that is already defined when it reaches a connected tree.
    let dir = std::env::temp_dir().join(format!("megi-ce-insert-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let document = dir.join("index.html");
    std::fs::write(
        &document,
        "<!doctype html><body style=\"margin:0\">\
         <div id=\"host\"></div>\
         <script type=\"module\">\
           class LateStart extends HTMLElement {\
             connectedCallback() { this.setAttribute('data-started', '1'); }\
           }\
           customElements.define('late-start', LateStart);\
           var made = document.createElement('late-start');\
           document.getElementById('host').appendChild(made);\
         </script></body>",
    )
    .expect("write document");
    let options = RenderOptions {
        viewport: Viewport::new(200, 120).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    let output = render_url(&format!("file://{}", document.display()), &options).expect("render");
    let _ = std::fs::remove_dir_all(&dir);

    let started = output
        .document
        .get_element_by_id("host")
        .and_then(|host| output.document.children(host).next())
        .and_then(|child| output.document.try_node(child))
        .and_then(|node| node.as_element())
        .and_then(|element| element.get_attribute("data-started").map(str::to_owned));
    assert_eq!(
        started,
        Some("1".to_owned()),
        "appending a defined custom element must run its connectedCallback"
    );
}

#[test]
fn reactions_queue_drains_after_a_nested_insertion() {
    // WHATWG HTML §4.13.5 "invoke custom element reactions": the element queue is drained
    // after the triggering mutation returns, so a callback that mutates the tree (or a second
    // insertion made from the page) still delivers every queued reaction. A depth counter that
    // is not reset between flushes wedges the queue after the first nested insertion.
    let dir = std::env::temp_dir().join(format!("megi-ce-nested-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let document = dir.join("index.html");
    std::fs::write(
        &document,
        "<!doctype html><body style=\"margin:0\">\
         <div id=\"host\"></div>\
         <script type=\"module\">\
           class InnerCe extends HTMLElement {\
             connectedCallback() { this.setAttribute('data-inner', '1'); }\
           }\
           class OuterCe extends HTMLElement {\
             connectedCallback() {\
               this.setAttribute('data-outer', '1');\
               this.appendChild(document.createElement('inner-ce'));\
             }\
           }\
           customElements.define('inner-ce', InnerCe);\
           customElements.define('outer-ce', OuterCe);\
           var host = document.getElementById('host');\
           host.appendChild(document.createElement('outer-ce'));\
           host.appendChild(document.createElement('outer-ce'));\
         </script></body>",
    )
    .expect("write document");
    let options = RenderOptions {
        viewport: Viewport::new(200, 120).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    let output = render_url(&format!("file://{}", document.display()), &options).expect("render");
    let _ = std::fs::remove_dir_all(&dir);

    let document = &output.document;
    let host = document.get_element_by_id("host").expect("host");
    let mut outers = 0;
    let mut inners = 0;
    for child in document.descendants(host) {
        let Some(element) = document.try_node(child).and_then(|node| node.as_element()) else {
            continue;
        };
        if element.has_attribute("data-outer") {
            outers += 1;
        }
        if element.has_attribute("data-inner") {
            inners += 1;
        }
    }
    assert_eq!(
        outers, 2,
        "both outer elements must run their connectedCallback"
    );
    assert_eq!(
        inners, 2,
        "the elements inserted from inside a callback must be upgraded and connected too"
    );
}
