//! Integration tests for full-page rendering and DOM/form/JS interaction in `megi-webview`.

use megi_webview::{ClickOutcome, CursorKind, KeyOutcome, WebView, WebViewOptions};

#[test]
fn full_page_option_renders_tall_document_beyond_viewport() {
    let mut opts = WebViewOptions::new(400, 300).unwrap();
    opts.full_page = true;
    let mut view = WebView::new(opts).unwrap();
    let frame = view
        .load("data:text/html,<body style='margin:0'><div style='height:1400px'>Tall</div></body>")
        .unwrap();
    assert!(
        frame.pixmap.height >= 1400,
        "expected full-page height >= 1400, got {}",
        frame.pixmap.height
    );
}

#[test]
fn click_input_focuses_and_typing_updates_dom_value() {
    let opts = WebViewOptions::new(600, 300).unwrap();
    let mut view = WebView::new(opts).unwrap();
    view.load(
        "data:text/html,<body style='margin:0'><input id='q' type='text' style='display:block;width:240px;height:40px'></body>",
    )
    .unwrap();

    assert_eq!(view.cursor_at(40.0, 20.0), CursorKind::Text);
    let outcome = view.click_at(40.0, 20.0).unwrap();
    assert_eq!(outcome, ClickOutcome::FocusedInput);
    assert!(view.has_focused_input());

    assert!(view.type_text("megi").unwrap());
    let val = value_of(&view, "q");
    assert_eq!(val, "megi");

    let key_res = view
        .key_down("Backspace", "Backspace", false, false, false, false)
        .unwrap();
    assert_eq!(key_res, KeyOutcome::Updated);
    let val = value_of(&view, "q");
    assert_eq!(val, "meg");
}

/// The `value` attribute of `#id` in the frame `view` currently shows.
fn value_of(view: &WebView, id: &str) -> String {
    view.with_frame(|frame| {
        let doc = &frame.document;
        let node = doc.get_element_by_id(id).expect("element exists");
        doc.node(node)
            .as_element()
            .and_then(|el| el.get_attribute("value"))
            .unwrap_or("")
            .to_owned()
    })
    .expect("a frame is loaded")
}

#[test]
fn click_checkbox_toggles_checked_attribute() {
    let opts = WebViewOptions::new(400, 200).unwrap();
    let mut view = WebView::new(opts).unwrap();
    view.load(
        "data:text/html,<body style='margin:0'><input id='cb' type='checkbox' style='display:block;width:40px;height:40px'></body>",
    )
    .unwrap();

    assert_eq!(view.cursor_at(20.0, 20.0), CursorKind::Pointer);
    let outcome = view.click_at(20.0, 20.0).unwrap();
    assert_eq!(outcome, ClickOutcome::Updated);

    let is_checked = |v: &WebView| {
        v.with_frame(|frame| {
            let doc = &frame.document;
            let cb = doc.get_element_by_id("cb").expect("checkbox #cb exists");
            doc.node(cb)
                .as_element()
                .is_some_and(|el| el.get_attribute("checked").is_some())
        })
        .expect("a frame is loaded")
    };
    assert!(
        is_checked(&view),
        "checkbox should be checked after first click"
    );

    view.click_at(20.0, 20.0).unwrap();
    assert!(
        !is_checked(&view),
        "checkbox should be unchecked after second click"
    );
}

#[test]
fn click_link_reports_navigate_link() {
    let opts = WebViewOptions::new(400, 200).unwrap();
    let mut view = WebView::new(opts).unwrap();
    view.load(
        "data:text/html,<body style='margin:0'><a href='https://example.org/docs' style='display:block;width:200px;height:40px'>Docs</a></body>",
    )
    .unwrap();

    assert_eq!(view.cursor_at(50.0, 20.0), CursorKind::Pointer);
    let outcome = view.click_at(50.0, 20.0).unwrap();
    assert_eq!(
        outcome,
        ClickOutcome::NavigateLink("https://example.org/docs".to_owned())
    );
}

#[cfg(feature = "full")]
#[test]
fn click_button_dispatches_js_click_listener() {
    let opts = WebViewOptions::new(500, 300).unwrap();
    let mut view = WebView::new(opts).unwrap();
    view.load(
        "data:text/html,<body style='margin:0'>\
         <button id='btn' style='display:block;width:200px;height:50px'>Go</button>\
         <p id='out'>before</p>\
         <script>\
         document.getElementById('btn').addEventListener('click', function(){\
           document.getElementById('out').textContent = 'after';\
         });\
         </script></body>",
    )
    .unwrap();

    let outcome = view.click_at(50.0, 25.0).unwrap();
    assert_eq!(outcome, ClickOutcome::Updated);

    let text = view
        .with_frame(|frame| {
            let doc = &frame.document;
            let out = doc.get_element_by_id("out").expect("#out exists");
            doc.text_content(out)
        })
        .expect("a frame is loaded");
    assert_eq!(text, "after");
}
