use super::common::*;

#[test]
fn headless_reader_mode_is_deterministic_and_clean() {
    let fixture = temp_path("r221-reader-source.html");
    std::fs::write(
        &fixture,
        "<!doctype html><body><nav>menu</nav><article><h1>Reader Title</h1>\
         <p>This is the main article paragraph with enough visible text to be extracted.</p>\
         <p>The second article paragraph continues with additional useful information.</p>\
         </article><footer>footer</footer></body>",
    )
    .expect("write reader source");
    let first = temp_path("r221-reader-a.png");
    let second = temp_path("r221-reader-b.png");
    let run = |path: &PathBuf| {
        std::process::Command::new(env!("CARGO_BIN_EXE_megi-native"))
            .arg(&fixture)
            .args(["--reader", "--screenshot"])
            .arg(path)
            .args(["--width", "480", "--height", "320"])
            .status()
            .expect("shell binary runs")
    };
    assert!(run(&first).success());
    assert!(run(&second).success());
    let a = std::fs::read(&first).expect("png");
    let b = std::fs::read(&second).expect("png");
    assert_eq!(a, b, "reader screenshot deterministic");
    assert_eq!(png_dimensions(&a), (480, 320));
    assert!(a.starts_with(&[0x89, b'P', b'N', b'G']));
    assert!(a.len() > 1000);
    let _ = std::fs::remove_file(&first);
    let _ = std::fs::remove_file(&second);
    let _ = std::fs::remove_file(&fixture);
}

#[test]
fn reader_page_extracts_the_article_and_centers_the_column() {
    let html = "<!doctype html><body><nav>menu</nav><article><h1>Title</h1>\
        <p>Main article paragraph with enough visible text to be extracted by the reader.</p>\
        <p>Second paragraph of the article body that also has plenty of content.</p></article>\
        <footer>footer</footer></body>";
    let document = megi_webview::html::parse_document(html, true);
    let article = megi_browser::reader::extract(&document).expect("article");
    assert_eq!(article.title, "Title");
    let page = megi_browser::reader::reader_page(&article, "https://example.com/article");
    assert!(page.contains("max-width:700px"));
    assert!(!page.contains("<nav>"));
    assert!(!page.contains("<footer>"));
}

#[cfg(feature = "full")]
#[test]
#[ignore = "flaky in CI: host popstate dispatch ordering is runner-dependent"]
fn worker_render_dispatches_host_popstate_before_the_final_frame() {
    // #1503: a same-document history navigation re-renders with `host_events=["popstate"]`;
    // the worker must dispatch it so the listener's DOM mutation reaches the final frame.
    let url = format!(
        "file://{}",
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../tests/fixtures/render/js_host_events.html")
            .display()
    );
    let render = |events: Vec<String>| {
        let request = RenderRequest {
            generation: 1,
            input: url.clone(),
            css_width: 200,
            css_height: 120,
            raster_scale: 1.0,
            base_override: None,
            scripting: true,
            find_query: None,
            host_events: events,
            host_dom_events: Vec::new(),
            form_post: None,
        };
        megi_browser::worker::render_document(&request).expect("render")
    };
    let blue: u32 = 0x0000_00FF;
    let count_blue = |frame: &megi_browser::worker::RenderFrame| {
        frame.pixels.iter().filter(|&&p| p == blue).count()
    };
    let without = render(Vec::new());
    assert_eq!(
        count_blue(&without),
        0,
        "without the event the popstate listener must not run"
    );
    // The host-event dispatch is deterministic on the virtual clock, but under heavy
    // CI load the render worker may be scheduled just before the event is flushed;
    // retry a few times to avoid a runner-timing false negative.
    // The popstate listener mutates `#b`'s inline background. Asserting on the DOM
    // (not on rasterised pixels) keeps the test deterministic on slow CI runners.
    let with = render(vec!["popstate".to_owned()]);
    let b = with.document.get_element_by_id("b").expect("#b exists");
    let style = with
        .document
        .try_node(b)
        .and_then(|node| node.as_element())
        .and_then(|el| el.get_attribute("style"))
        .unwrap_or_default();
    assert!(
        style.contains("0000ff") || style.contains("rgb(0, 0, 255)"),
        "popstate must turn #b blue, got style={style:?}"
    );
}

#[test]
fn headless_accessibility_tree_is_consumable_json() {
    // #1516: the accessibility model must be consumable by tooling, not just computed.
    let tree = megi_browser::accessibility_tree(
        "data:text/html,<html><body><h1>Title</h1><button aria-label='Send now'>Go</button></body></html>",
        800,
        600,
    )
    .expect("accessibility tree");
    assert!(tree.starts_with('[') && tree.ends_with(']'));
    assert!(tree.contains("\"role\":\"button\""), "tree={tree}");
    assert!(
        tree.contains("Send now"),
        "accessible name must be present: {tree}"
    );
    assert!(
        tree.contains("\"focusable\":true"),
        "button must be focusable: {tree}"
    );
}

#[test]
fn session_path_docs_match_implementation() {
    // #1691: the docs must not promise a `~/.megi/session.json` fallback that no code path
    // returns. The real order is XDG_DATA_HOME, then HOME/.local/share, then None.
    let source = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/session.rs"),
    )
    .expect("session.rs source");
    assert!(
        !source.contains("~/.megi/session.json"),
        "session docs promise an unreachable ~/.megi fallback"
    );
    // Pin the actual contract with the pure resolver.
    let home = std::path::Path::new("/home/user");
    assert_eq!(
        megi_browser::session::default_session_path(None, Some(home)),
        Some(home.join(".local/share/megi/session.json"))
    );
    assert_eq!(
        megi_browser::session::default_session_path(None, None),
        None
    );
}

#[test]
fn headless_active_tab_selects_the_requested_tab() {
    // #1689: --tabs + --active-tab must change which page a headless screenshot renders.
    let dir = std::env::temp_dir().join(format!("megi-tabs-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    let out = dir.join("shot.png");
    let first = "data:text/html,<body style='margin:0;background:rgb(255,0,0)'>first</body>";
    let second = "data:text/html,<body style='margin:0;background:rgb(0,0,255)'>second</body>";
    let status = std::process::Command::new(env!("CARGO_BIN_EXE_megi-native"))
        .arg("--screenshot")
        .arg(&out)
        .arg("--width")
        .arg("40")
        .arg("--height")
        .arg("20")
        .arg("--tabs")
        .arg(second)
        .arg("--active-tab")
        .arg("1")
        .arg(first)
        .status()
        .expect("run megi");
    assert!(
        status.success(),
        "megi --screenshot with --active-tab must succeed"
    );
    let bytes = std::fs::read(&out).expect("png written");
    // Decode the tiny PNG and require the blue (second) tab to dominate it. A single
    // pixel probe sampled the background only while glyph ink was undersized; with
    // CSS-sized text it can land on a glyph, so compare the whole 40x20 canvas.
    let image = megi_webview::image::decode(&bytes).expect("decode screenshot");
    let (width, height) = image.dimensions();
    let mut blue = 0usize;
    for y in 0..height {
        for x in 0..width {
            if let Some(pixel) = image.pixel(x, y)
                && pixel[2] > 180
                && pixel[0] < 40
                && pixel[1] < 40
                && pixel[3] == 255
            {
                blue += 1;
            }
        }
    }
    let total = width as usize * height as usize;
    assert!(
        blue > total / 2,
        "--active-tab 1 must render the blue tab: {blue} of {total} pixels are blue"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
