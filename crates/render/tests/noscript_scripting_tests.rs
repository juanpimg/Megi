//! `<noscript>` must be raw text when scripting is enabled.
//!
//! WHATWG HTML §13.2.6.4.7 («The "in body" insertion mode», `noscript`): when the
//! scripting flag is enabled the tokenizer switches to RAWTEXT for the element's
//! contents, so a `<style>`/`<div>` inside it never becomes a DOM node and never
//! reaches the cascade. Google's homepage starts `<body><noscript><meta …><style>
//! table,div,span,p{display:none}</style>`; applying that sheet collapsed the whole
//! page (search box, buttons and footer stacked at the left edge).

use megi_display::DisplayItem;
use megi_render::{RenderOptions, ScriptingMode, Viewport, render_url};

/// `<noscript>` whose `<style>` would hide the following `<div>` if it were parsed
/// as an element.
const NOSCRIPT_STYLE_PAGE: &str = "data:text/html,<body><noscript><style>div{display:none}</style></noscript><div>VISIBLE</div></body>";

fn options(scripting: ScriptingMode) -> RenderOptions {
    RenderOptions {
        viewport: Viewport::new(400, 240).expect("viewport"),
        scripting,
        ..RenderOptions::default()
    }
}

fn painted_text(scripting: ScriptingMode) -> Vec<String> {
    let output = render_url(NOSCRIPT_STYLE_PAGE, &options(scripting)).expect("page renders");
    output
        .display_list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { text, .. } => Some(text.clone()),
            _ => None,
        })
        .collect()
}

#[cfg(feature = "js")]
#[test]
fn noscript_contents_are_raw_text_when_scripting_is_enabled() {
    let runs = painted_text(ScriptingMode::Enabled);
    assert!(
        runs.iter().any(|text| text == "VISIBLE"),
        "with scripting enabled the <noscript> sheet must not be applied; painted {runs:?}"
    );
}

#[test]
fn noscript_contents_are_markup_when_scripting_is_disabled() {
    let runs = painted_text(ScriptingMode::Disabled);
    assert!(
        !runs.iter().any(|text| text == "VISIBLE"),
        "with scripting disabled the <noscript> sheet applies and hides the div; painted {runs:?}"
    );
}
