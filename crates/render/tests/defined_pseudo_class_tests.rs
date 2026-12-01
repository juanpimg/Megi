//! `:defined` (Selectors Level 4 §5.4) from parsing to the cascade.
//!
//! The regression that motivated this file: GitHub's JS queries
//! `':not(:defined),react-partial,.js-sub-dependencies'`, and before the engine knew the
//! pseudo-class the whole list was invalid, so every rule GitHub attached to it was lost.
//! These tests drive the whole pipeline (HTML → `<style>` → script → cascade) because the
//! interesting half of the answer — whether a custom element's name has a definition — is
//! produced by `customElements.define()` inside the JS realm (WHATWG HTML §4.13.5) and has
//! to reach the document the style pass reads.

#![cfg(feature = "js")]

use std::path::Path;

use megi_render::{RenderOptions, RenderOutput, ScriptingMode, Viewport, render_url};

const BLUE: megi_css::Color = megi_css::Color::new(0x00, 0x00, 0xFF, 0xFF);
const RED: megi_css::Color = megi_css::Color::new(0xFF, 0x00, 0x00, 0xFF);
const GREEN: megi_css::Color = megi_css::Color::new(0x00, 0x80, 0x00, 0xFF);
const YELLOW: megi_css::Color = megi_css::Color::new(0xFF, 0xFF, 0x00, 0xFF);
const TRANSPARENT: megi_css::Color = megi_css::Color::new(0x00, 0x00, 0x00, 0x00);

fn render_fixture(name: &str) -> RenderOutput {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/render");
    let options = RenderOptions {
        viewport: Viewport::new(240, 120).expect("viewport"),
        scripting: ScriptingMode::Enabled,
        no_network: true,
        ..RenderOptions::default()
    };
    render_url(&format!("file://{}", dir.join(name).display()), &options)
        .unwrap_or_else(|error| panic!("render {name}: {error}"))
}

fn id_style<'a>(output: &'a RenderOutput, wanted: &str) -> &'a megi_css::ComputedStyle {
    let node = output
        .document
        .get_element_by_id(wanted)
        .unwrap_or_else(|| panic!("missing #{wanted}"));
    output
        .styles
        .get(&node)
        .unwrap_or_else(|| panic!("#{wanted} has no computed style"))
}

fn count_color(output: &RenderOutput, color: megi_css::Color) -> usize {
    output
        .pixmap
        .pixels
        .iter()
        .filter(|pixel| **pixel == color)
        .count()
}

/// Every built-in element is defined, whether or not a script ever runs.
#[test]
fn builtin_elements_match_defined_without_any_script() {
    let output = render_fixture("defined_pseudo_class_undefined.html");
    assert_eq!(
        id_style(&output, "builtin").color,
        BLUE,
        "`div:defined` must apply to a built-in element"
    );
    assert!(count_color(&output, BLUE) > 0, "the blue glyphs must paint");
}

/// The pattern from the spec example: a custom element stays in its `:not(:defined)` state
/// until the definition exists.
#[test]
fn an_undefined_custom_element_matches_not_defined() {
    let output = render_fixture("defined_pseudo_class_undefined.html");
    let widget = id_style(&output, "widget");
    assert_eq!(widget.color, RED, "`my-widget` still applies");
    assert_eq!(
        widget.background_color, YELLOW,
        "`my-widget:not(:defined)` must match while the name has no definition"
    );
    assert!(
        count_color(&output, YELLOW) > 0,
        "the undefined-state background must paint"
    );
}

/// After `customElements.define()` the name has a definition, so `:defined` matches and
/// `:not(:defined)` stops matching — the definition has to survive the trip out of the realm.
#[test]
fn defining_the_custom_element_flips_defined_and_not_defined() {
    let output = render_fixture("defined_pseudo_class_defined.html");
    assert_eq!(
        output.stats.console_errors, 0,
        "an unchanged page must not report selector errors"
    );
    let widget = id_style(&output, "widget");
    assert_eq!(
        widget.color, GREEN,
        "`my-widget:defined` must win once the name has a definition"
    );
    assert_eq!(
        widget.background_color, TRANSPARENT,
        "`my-widget:not(:defined)` must stop matching after the definition"
    );
    assert_eq!(
        count_color(&output, YELLOW),
        0,
        "no pixel may keep the undefined-state background"
    );
    assert_eq!(id_style(&output, "builtin").color, BLUE);
}
