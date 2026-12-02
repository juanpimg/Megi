//! A `@font-face` whose `unicode-range` never meets the page's text is not downloaded.
//!
//! CSS Fonts 4 §4.5 makes `unicode-range` a selection filter: a face only supplies glyphs for
//! those codepoints. Google-Fonts-style sheets ship five subsets per weight, so a Latin page was
//! downloading Cyrillic and Greek glyf tables it could never use — 20 MB on youtube.com
//! (#perf-audit).

use std::path::PathBuf;

use megi_render::{RenderOptions, RenderOutput, Viewport, render_url};

fn fixture(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/fixtures/render")
        .join(name)
}

fn options(width: u32, height: u32) -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(width, height).expect("valid viewport"),
        ..RenderOptions::default()
    }
}

fn render_fixture(name: &str) -> RenderOutput {
    let url = format!("file://{}", fixture(name).display());
    render_url(&url, &options(420, 160)).expect("render fixture")
}

#[test]
fn a_face_whose_subset_cannot_match_the_text_is_not_fetched() {
    let output = render_fixture("webfont-unicode-range.html");
    let stats = &output.stats;
    assert_eq!(
        stats.fonts_failed, 0,
        "a filtered face is not a failure: {:?}",
        stats.warnings
    );
    assert!(
        stats.fonts_loaded <= 1,
        "only the latin face may load for latin text, loaded {}",
        stats.fonts_loaded
    );
    assert_eq!(
        stats.fonts_skipped, 1,
        "the cyrillic subset must be filtered out"
    );
}

#[test]
fn a_face_without_unicode_range_is_always_loaded() {
    let output = render_fixture("webfont.html");
    assert!(
        output.stats.fonts_loaded >= 1,
        "a plain @font-face must still load: {:?}",
        output.stats.warnings
    );
    assert_eq!(
        output.stats.fonts_skipped, 0,
        "nothing to filter without a range"
    );
}

#[test]
fn a_weight_the_page_never_selects_is_not_fetched() {
    let output = render_fixture("webfont-unused-weight.html");
    assert_eq!(
        output.stats.fonts_failed, 0,
        "the 700 face must never be requested: {:?}",
        output.stats.warnings
    );
    assert_eq!(output.stats.fonts_skipped, 1, "the bold face is unused");
    assert_eq!(output.stats.fonts_loaded, 1, "the regular face still loads");
}
