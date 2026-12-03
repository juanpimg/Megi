//! First-paint scripting is progressive: oversized scripts move to the full-page pass.

#![cfg(feature = "full")]

use std::time::{SystemTime, UNIX_EPOCH};

use megi_core::{NodeId, NodeKind};
use megi_webview::{WebView, WebViewOptions};

fn stage(document: &megi_core::Document) -> String {
    fn visit(document: &megi_core::Document, id: NodeId, found: &mut Option<String>) {
        let Some(node) = document.try_node(id) else {
            return;
        };
        if let NodeKind::Element(element) = &node.kind
            && element.local_name == "body"
        {
            *found = element
                .attributes
                .iter()
                .find(|attribute| attribute.local_name == "data-stage")
                .map(|attribute| attribute.value.clone());
        }
        let mut child = node.first_child;
        while let Some(next) = child {
            visit(document, next, found);
            child = document.try_node(next).and_then(|n| n.next_sibling);
        }
    }
    let mut found = None;
    visit(document, document.root(), &mut found);
    found.unwrap_or_default()
}

#[test]
fn oversized_scripts_run_in_the_full_page_pass_not_before_the_first_frame() {
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("clock")
        .as_nanos();
    let dir =
        std::env::temp_dir().join(format!("megi-progressive-{}-{unique}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let page = dir.join("index.html");
    let bundle = dir.join("big.js");
    std::fs::write(
        &page,
        "<body><script>document.body.setAttribute('data-stage','viewport')</script>\
         <script src='big.js'></script></body>",
    )
    .expect("html");
    let padding = "x".repeat(900_000);
    std::fs::write(
        &bundle,
        format!("/*{padding}*/document.body.setAttribute('data-stage','full');"),
    )
    .expect("bundle");
    let url = format!("file://{}", page.display());
    let mut view = WebView::new(WebViewOptions::new(320, 200).expect("viewport")).expect("view");

    let viewport = view.load_viewport(&url).expect("viewport load");
    assert_eq!(
        stage(&viewport.document),
        "viewport",
        "the oversized script must not block or pre-empt the first paint"
    );
    assert_eq!(viewport.stats.scripts_skipped, 1);

    let full = view.render_full_page().expect("full page");
    assert_eq!(
        stage(&full.document),
        "full",
        "the deferred script still runs in the final document"
    );

    let _ = std::fs::remove_dir_all(&dir);
}
