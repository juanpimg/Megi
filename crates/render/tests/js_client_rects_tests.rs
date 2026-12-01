//! CSSOM View §3.3: `Element.getClientRects()` and the `document.defaultView` lookup that
//! jQuery's `.fn.offset()` getter performs right after it. DataTables 2.x `_fnBrowserDetect`
//! measures its scrollbar probe with `inner.offset()`, so a missing `getClientRects` aborts
//! the constructor and leaves the table container with `visibility: hidden`.

#![cfg(feature = "js")]

use megi_render::{RenderOptions, Viewport, render_url};

fn options() -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(400, 300).expect("viewport"),
        ..RenderOptions::default()
    }
}

fn fixture(name: &str) -> String {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render");
    format!("file://{}", dir.join(name).display())
}

fn text(output: &megi_render::RenderOutput, id: &str) -> String {
    let document = &output.document;
    let node = document
        .descendants(document.root())
        .find(|node_id| {
            document
                .node(*node_id)
                .as_element()
                .and_then(|element| element.get_attribute("id"))
                == Some(id)
        })
        .unwrap_or_else(|| panic!("missing #{id}"));
    document.text_content(node)
}

fn render_fixture(name: &str) -> megi_render::RenderOutput {
    render_url(&fixture(name), &options()).unwrap_or_else(|error| panic!("render {name}: {error}"))
}

#[test]
fn datatables_browser_detect_probe_runs() {
    let output = render_fixture("js_client_rects_offset.html");
    assert_eq!(
        text(&output, "out"),
        "length=1 item=120x40 same=true offset=20,30 view=true scroll=number/number empty=0"
    );
}

#[test]
fn get_client_rects_matches_the_bounding_rect() {
    let html = "<!doctype html><html><body style='margin:0'>\
        <div id='b' style='position:absolute;top:10px;left:15px;width:80px;height:40px'></div>\
        <div id='none' style='display:none;width:80px;height:40px'></div>\
        <div id='out'></div>\
        <script>\
        var el = document.getElementById('b');\
        var box = el.getBoundingClientRect();\
        var rects = el.getClientRects();\
        var rect = rects.item(0);\
        var same = rect.left === box.left && rect.top === box.top\
          && rect.width === box.width && rect.height === box.height;\
        var empty = document.getElementById('none').getClientRects().length;\
        document.getElementById('out').textContent =\
          [rects.length, rect.left, rect.top, rect.width, rect.height, same, empty].join(',');\
        </script></body></html>";
    let url = format!(
        "data:text/html;base64,{}",
        megi_net::base64_encode(html.as_bytes())
    );
    let output = render_url(&url, &options()).expect("render");
    assert_eq!(text(&output, "out"), "1,15,10,80,40,true,0");
}

#[test]
fn document_default_view_is_the_global_object() {
    let html = "<!doctype html><html><body><div id='out'></div><script>\
        var view = document.defaultView;\
        document.getElementById('out').textContent = [\
          view === window,\
          typeof view.pageYOffset,\
          typeof view.pageXOffset,\
          typeof view.getComputedStyle\
        ].join(',');\
        </script></body></html>";
    let url = format!(
        "data:text/html;base64,{}",
        megi_net::base64_encode(html.as_bytes())
    );
    let output = render_url(&url, &options()).expect("render");
    assert_eq!(text(&output, "out"), "true,number,number,function");
}
