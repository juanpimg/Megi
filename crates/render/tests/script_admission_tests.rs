#![cfg(feature = "js")]

//! Script admission: oversized scripts are skipped, counted and keep the noscript text.

use megi_render::{RenderOptions, render_url};

fn contains_text(document: &megi_html::Document, needle: &str) -> bool {
    document.descendants(document.root()).any(|node| {
        document
            .node(node)
            .as_text()
            .is_some_and(|text| text.contains(needle))
    })
}

#[test]
fn an_oversized_script_is_skipped_and_counted() {
    let dir = std::env::temp_dir().join(format!("megi-script-admission-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("big.html");
    let filler = format!("/*{}*/", "x".repeat(3 * 1024 * 1024));
    let html = format!(
        "<!doctype html><body><script>{filler}window.__run=1;</script>\
         <noscript><p>fallback</p></noscript></body>"
    );
    std::fs::write(&path, html).expect("fixture");
    let url = format!("file://{}", path.display());
    let options = RenderOptions {
        max_document_bytes: 8 * 1024 * 1024,
        encode_png: false,
        ..RenderOptions::default()
    };
    let output = render_url(&url, &options).expect("render");
    let _ = std::fs::remove_dir_all(&dir);

    assert_eq!(
        output.stats.scripts_skipped, 1,
        "the 3 MiB script is skipped"
    );
    assert_eq!(output.stats.scripts_executed, 0);
    assert!(
        contains_text(&output.document, "fallback"),
        "the noscript fallback stays in the document"
    );
    assert!(
        output
            .stats
            .warnings
            .iter()
            .any(|warning| warning.contains("max_script_bytes")),
        "the skip is explained in the warnings"
    );
}

#[test]
fn a_small_script_still_runs() {
    let url = "data:text/html,<body><script>document.title='ran'</script></body>";
    let options = RenderOptions {
        encode_png: false,
        ..RenderOptions::default()
    };
    let output = render_url(url, &options).expect("render");
    assert_eq!(output.stats.scripts_executed, 1);
    assert_eq!(output.stats.scripts_skipped, 0);
}
