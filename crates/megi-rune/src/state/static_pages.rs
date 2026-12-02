//! Pages the shell renders without the network and their cached frames.

use std::sync::OnceLock;

use megi_webview::net::base64_encode;
use megi_webview::{WebView, WebViewOptions};

use super::worker::{FrameParts, PAGE_H, PAGE_W};

/// Built-in offline start HTML page.
pub const START_HTML: &str = include_str!("../start.html");

/// The page a freshly opened tab shows.
pub const NEW_TAB_HTML: &str = include_str!("../new_tab.html");

/// Prefix of the `data:` URL that carries the new-tab page.
pub(crate) const NEW_TAB_PREFIX: &str = "data:text/html;charset=utf-8;base64,";

/// Wraps [`START_HTML`] in a base64 `data:` URL so Unicode/symbols never break `load()`.
pub(crate) fn start_url() -> String {
    format!(
        "data:text/html;base64,{}",
        base64_encode(START_HTML.as_bytes())
    )
}

/// Wraps [`NEW_TAB_HTML`] in a recognisable, base64 `data:` URL.
pub(crate) fn new_tab_url() -> String {
    format!("{NEW_TAB_PREFIX}{}", base64_encode(NEW_TAB_HTML.as_bytes()))
}

/// Renders the built-in start page once and caches its pixels and interactive regions.
pub(crate) fn start_page_data() -> &'static FrameParts {
    static CACHE: OnceLock<FrameParts> = OnceLock::new();
    CACHE.get_or_init(|| render_static(&start_url()))
}

/// Renders the new-tab page once and caches its pixels and interactive regions.
pub(crate) fn new_tab_page_data() -> &'static FrameParts {
    static CACHE: OnceLock<FrameParts> = OnceLock::new();
    CACHE.get_or_init(|| render_static(&new_tab_url()))
}

fn render_static(url: &str) -> FrameParts {
    let mut opts = WebViewOptions::new(PAGE_W, PAGE_H).expect("valid viewport dimensions");
    opts.full_page = true;
    let mut web = WebView::new(opts).expect("engine initialises");
    web.load(url).expect("the built-in page always renders");
    web.with_frame(|frame| FrameParts::read(&web, frame))
        .expect("frame just loaded")
}
