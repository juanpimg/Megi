//! CSSOM §3.1: adopted style sheets, as the document keeps them.
//!
//! The document owns the adopted list: callers read it sheet by sheet and
//! replace it whole, so a sheet's text, media and disabled flag are readable
//! but never writable from outside the sheet itself.

use megi_core::{AdoptedStyleSheet, Document};

#[test]
fn adopted_style_sheets_keep_text_media_and_disabled() {
    let mut document = Document::new();
    document.set_adopted_style_sheets(vec![
        AdoptedStyleSheet::new("p { color: red }".to_string(), String::new(), false),
        AdoptedStyleSheet::new(
            "p { color: blue }".to_string(),
            "screen and (min-width: 1px)".to_string(),
            true,
        ),
    ]);

    let sheets = document.adopted_style_sheets();
    assert_eq!(sheets.len(), 2);
    assert_eq!(sheets[0].css_text(), "p { color: red }");
    assert_eq!(sheets[0].media(), "");
    assert!(!sheets[0].disabled());
    assert_eq!(sheets[1].css_text(), "p { color: blue }");
    assert_eq!(sheets[1].media(), "screen and (min-width: 1px)");
    assert!(sheets[1].disabled());
}

#[test]
fn replacing_the_adopted_list_keeps_only_the_new_sheets() {
    let mut document = Document::new();
    document.set_adopted_style_sheets(vec![AdoptedStyleSheet::new(
        "a { color: red }".to_string(),
        String::new(),
        false,
    )]);
    document.set_adopted_style_sheets(vec![AdoptedStyleSheet::new(
        "b { color: blue }".to_string(),
        String::new(),
        false,
    )]);

    let sheets = document.adopted_style_sheets();
    assert_eq!(sheets.len(), 1, "the replaced sheet must not linger");
    assert_eq!(sheets[0].css_text(), "b { color: blue }");
}

#[test]
fn an_empty_sheet_reports_only_its_size() {
    let sheet = AdoptedStyleSheet::new(String::new(), String::new(), false);
    assert!(sheet.estimate_bytes() >= std::mem::size_of::<AdoptedStyleSheet>());
    assert_eq!(sheet.css_text(), "");
    assert_eq!(sheet.media(), "");
    assert!(!sheet.disabled());
}
