//! WHATWG HTML §8.1.3.7 / CSSOM View §4: the viewport of a view is resizable, and the
//! next render uses the new width. The Rune shell drives page zoom through this path.

use megi_webview::{WebEvent, WebView, WebViewOptions};

fn page(width: u32, height: u32) -> WebView {
    let mut options = WebViewOptions::new(width, height).expect("valid viewport");
    options.no_network = true;
    let mut view = WebView::new(options).expect("view");
    view.load("data:text/html,<p>zoom target</p>")
        .expect("page");
    view
}

#[test]
fn resizing_the_view_changes_the_rendered_width() {
    let mut view = page(800, 600);
    let before = view.with_frame(|frame| frame.pixmap.width).expect("frame");
    view.enqueue_event(WebEvent::Resize {
        width: 400,
        height: 300,
    });
    let after = view
        .reload()
        .map(|frame| frame.pixmap.width)
        .expect("frame");
    assert!(
        after < before,
        "a narrower viewport must render narrower, got {after} from {before}"
    );
}
