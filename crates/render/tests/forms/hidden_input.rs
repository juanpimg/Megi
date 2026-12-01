//! WHATWG HTML §15.3.2, "Hidden elements": the UA stylesheet must hide
//! `input[type=hidden i]`, so a hidden control generates no box and consumes no
//! inline space.
//!
//! Live symptom motivating this test: www.google.com serves its legacy table
//! home page to the `Megi/0.1` user agent, whose search form starts with five
//! `<input type=hidden>` fields (`ie`, `hl`, `source`, `biw`, `bih`). Megi
//! painted them as five 20x20 grey squares and pushed the `name=q` field 140px
//! to the right, out of its table cell.

use megi_display::DisplayItem;
use megi_render::{RenderOptions, Viewport, render_url};

fn html_data_url(html: &str) -> String {
    let mut encoded = String::with_capacity(html.len());
    for byte in html.bytes() {
        match byte {
            b'#' => encoded.push_str("%23"),
            b'%' => encoded.push_str("%25"),
            b'?' => encoded.push_str("%3F"),
            b'\n' => encoded.push_str("%0A"),
            b'\r' => encoded.push_str("%0D"),
            b' ' => encoded.push_str("%20"),
            _ if byte.is_ascii() => encoded.push(byte as char),
            _ => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    format!("data:text/html;charset=utf-8,{encoded}")
}

fn text_left_edges(html: &str) -> Vec<(String, f32)> {
    let output = render_url(
        &html_data_url(html),
        &RenderOptions {
            viewport: Viewport::new(400, 100).expect("viewport"),
            ..RenderOptions::default()
        },
    )
    .expect("render");
    output
        .display_list
        .items
        .iter()
        .filter_map(|item| match item {
            DisplayItem::Text { text, rect, .. } => Some((text.clone(), rect.x)),
            _ => None,
        })
        .collect()
}

#[test]
fn hidden_input_takes_no_inline_space() {
    let items = text_left_edges(
        "<body style=\"margin:0\">\
         <form>\
         <input type=hidden name=ie value=ISO-8859-1>\
         <input type=hidden name=hl value=es>\
         <input type=hidden name=source value=hp>\
         <span id=probe>X</span>\
         </form></body>",
    );
    let (text, x) = items
        .iter()
        .find(|(text, _)| text == "X")
        .expect("the probe text must be painted");
    assert_eq!(text, "X");
    assert!(
        *x < 0.5,
        "hidden inputs must not push following inline content; \
         the probe started at x={x}"
    );
}

#[test]
fn hidden_input_has_case_insensitive_type_match() {
    let items = text_left_edges(
        "<body style=\"margin:0\">\
         <form><input type=HIDDEN name=ie value=es><span id=probe>X</span></form>\
         </body>",
    );
    let (_, x) = items
        .iter()
        .find(|(text, _)| text == "X")
        .expect("the probe text must be painted");
    assert!(
        *x < 0.5,
        "`type=HIDDEN` must match the hidden rule case-insensitively; \
         the probe started at x={x}"
    );
}
